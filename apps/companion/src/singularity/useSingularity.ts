// State hook for the Singularity server mode: listens on the shell's
// "singularity" event, folds it with `reduce`, and seeds the views from
// `sg_state` on mount and whenever the vault becomes unlocked.
//
// Only mounted while server mode is on (inside ServerShell), so with the mode
// off no sg_* command beyond `sg_supported` is ever sent.

import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  funkReducer,
  readE2eOnly,
  reduce,
  voiceCurrentGone,
  voiceLeftText,
  type ClientEvent,
  type Funk,
  type FunkAction,
  type ServerView,
  type VaultStatus,
  type VoiceCurrent,
  type Views,
} from "../lib/singularity";
import { waitingMember } from "../lib/onboarding";
import { textReducer, type TextAction, type TextState } from "../lib/sgtext";
import { recentPut, recentText, type RecentText } from "../lib/notify";
import { bumpViewers, type ViewersRev } from "../lib/members";
import { asCode, type Call } from "./common";

export interface Singularity {
  /** null until the first `sg_vault_status` answer. */
  vault: VaultStatus | null;
  /** Error of the last `sg_vault_status` other than `unavailable`; cleared by
   *  `refreshVault` and by any vault event. */
  vaultError: string | null;
  views: Views;
  /** invoke wrapper; rejects with the shell's error string. */
  call: Call;
  /** `"unavailable"` when the feature could not start on this machine. */
  failure: string | null;
  /** Re-reads `sg_vault_status` (the shell also pushes "vault" events). */
  refreshVault(): void;
  /** My own voice session, on whichever server; null when not in Funk. */
  funk: Funk | null;
  /** Enters a voice channel (leaving the current one first). Rejects with the
   *  shell's error code; `busy` while another join is still on its way. */
  joinFunk(serverId: string, channelId: string): Promise<void>;
  leaveFunk(): Promise<void>;
  dismissFunkNotice(index: number): void;
  dismissCommanderLost(): void;
  /** The shell confirmed my agreement to send in the standard mode. */
  funkStandardAllowed(): void;
  /** The shell answered a hand-over of the whisper setup. */
  funkTrustAck(distrusted: string[]): void;
  /** Why the last voice session ended without my doing (`voiceLeftText`). */
  funkEnded: string | null;
  clearFunkEnded(): void;
  /** Set when a moderator moved me: the channel to join now. */
  funkMoved: { serverId: string; channelId: string; seq: number } | null;
  /** The loaded text history per server and channel (only channels that
   *  were opened). New, edited and deleted messages arrive by themselves. */
  texts: Record<string, TextState>;
  textDispatch(serverId: string, a: TextAction): void;
  /** Per server and channel: moves on when the server said that who sees
   *  a restricted channel changed (the member column asks again). */
  viewersRev: Record<string, ViewersRev>;
}

function toViews(list: ServerView[]): Views {
  const out: Views = {};
  for (const v of list) out[v.server_id] = v;
  return out;
}

/** Device names the mesh `connect` uses (the gear settings, "sa.audio"). */
export function storedDevices(): { inputDevice: string | null; outputDevice: string | null } {
  try {
    const s = JSON.parse(localStorage.getItem("sa.audio") || "{}") as { input?: unknown; output?: unknown };
    return {
      inputDevice: typeof s.input === "string" && s.input ? s.input : null,
      outputDevice: typeof s.output === "string" && s.output ? s.output : null,
    };
  } catch {
    return { inputDevice: null, outputDevice: null };
  }
}

/** A `mentioned` event as the caller gets it: with the text of the message
 *  if it came by a moment before (it does: the mentioned member reads the
 *  channel), else null. */
export interface MentionEvent {
  serverId: string;
  channel_id: string;
  author: string;
  broad: boolean;
  text: string | null;
}

/** `onRestored`: a reloaded webview took over a Funk session the shell still
 *  runs; the caller re-sends its audio settings and transmit state.
 *  `onMention`: somebody mentioned me (the caller decides what tells me). */
export function useSingularity(enabled: boolean, onRestored?: () => void, onMention?: (ev: MentionEvent) => void): Singularity {
  const onRestoredRef = useRef(onRestored);
  onRestoredRef.current = onRestored;
  const onMentionRef = useRef(onMention);
  onMentionRef.current = onMention;
  // The newest messages by id: a `mentioned` event names its message only.
  const recent = useRef<RecentText[]>([]);
  const [vault, setVault] = useState<VaultStatus | null>(null);
  const [vaultError, setVaultError] = useState<string | null>(null);
  const [views, setViews] = useState<Views>({});
  const [failure, setFailure] = useState<string | null>(null);

  const call = useCallback(<T,>(cmd: string, args?: Record<string, unknown> | Uint8Array, options?: { headers: Record<string, string> }): Promise<T> => {
    return invoke<T>(cmd, args, options).catch((e: unknown) => {
      const code = asCode(e);
      if (code === "unavailable") setFailure(code);
      throw code;
    });
  }, []) as Call;

  const refreshVault = useCallback(() => {
    setVaultError(null);
    call<VaultStatus>("sg_vault_status")
      .then((s) => {
        setVaultError(null);
        setVault(s);
      })
      .catch((e: unknown) => {
        // "unavailable" is recorded by call() as `failure`.
        const code = asCode(e);
        if (code !== "unavailable") setVaultError(code);
      });
  }, [call]);

  // Events that arrive while an sg_state answer is in flight are replayed on
  // top of it, so the seed never rolls a newer event back. Only the newest
  // seed may land: an older, slower answer is dropped (its events are in the
  // newer seed's buffer as well, since `seeding` points at the newest).
  const seeding = useRef<ClientEvent[] | null>(null);
  const seed = useCallback(() => {
    const buf: ClientEvent[] = [];
    seeding.current = buf;
    call<ServerView[]>("sg_state")
      .then((list) => {
        if (seeding.current !== buf) return; // superseded by a newer seed
        seeding.current = null;
        let v = toViews(list);
        for (const ev of buf) v = reduce(v, ev);
        setViews(v);
      })
      .catch(() => {
        if (seeding.current === buf) seeding.current = null;
      });
  }, [call]);

  // ---------------------------------------------------------------- funk
  // Kept in a ref as well, so the event listener and the join flow always
  // fold onto the newest state (the reducer is applied outside setState).
  const [funk, setFunkState] = useState<Funk | null>(null);
  const funkRef = useRef<Funk | null>(null);
  const viewsRef = useRef(views);
  viewsRef.current = views;
  const commitFunk = useCallback((next: Funk | null) => {
    funkRef.current = next;
    setFunkState(next);
  }, []);
  const dispatchFunk = useCallback(
    (a: FunkAction) => {
      const sid = a.t === "voice" || a.t === "removed" || a.t === "join" ? a.serverId : funkRef.current?.serverId ?? "";
      const names = (userId: string) =>
        viewsRef.current[sid]?.snapshot?.members.find((m) => m.user_id === userId)?.name ?? "";
      commitFunk(funkReducer(funkRef.current, a, names));
    },
    [commitFunk],
  );
  const [funkEnded, setFunkEnded] = useState<string | null>(null);
  // A moderator moved me: the server ended my session and named the channel
  // to join. `seq` makes two moves into the same channel two events.
  const [funkMoved, setFunkMoved] = useState<{ serverId: string; channelId: string; seq: number } | null>(null);

  /** The session ended without my doing: fold a `left` and say why. */
  const endFunk = useCallback(
    (serverId: string, reason: string) => {
      const before = funkRef.current;
      dispatchFunk({ t: "voice", serverId, ev: { t: "left", reason } });
      if (before && !funkRef.current) {
        const why = voiceLeftText(reason);
        if (why) setFunkEnded(why);
      }
    },
    [dispatchFunk],
  );

  // One join at a time. `joinSeq` moves on with every join and every leave,
  // so a join that resolves after the user already left is undone. Voice
  // events carry no session identity; the reducer drops them while the join
  // is on its way (they may belong to the session being left) and "commit"
  // starts the new session clean. This relies on the shell resolving
  // `sg_voice_join` only after the previous session's events were emitted,
  // and on it emitting `transport` after each join.
  const joinSeq = useRef(0);
  const joinInFlight = useRef(false);

  const joinFunk = useCallback(
    async (serverId: string, channelId: string): Promise<void> => {
      if (joinInFlight.current) throw "busy";
      joinInFlight.current = true;
      const seq = ++joinSeq.current;
      const prev = funkRef.current;
      setFunkEnded(null);
      dispatchFunk({ t: "join", serverId, channelId });
      try {
        // Switching channels (or servers) leaves first; the shell opens the
        // audio devices once per session.
        if (prev) await call("sg_voice_leave").catch(() => {});
        if (joinSeq.current !== seq) return;
        // "Nur E2E senden" goes along: the session starts locked, the voice
        // core enforces it from the first frame.
        await call("sg_voice_join", { serverId, channelId, ...storedDevices(), e2eOnly: readE2eOnly(serverId) });
        if (joinSeq.current !== seq) {
          // Left while the join was on its way: undo it, and only then let
          // the next join start.
          await call("sg_voice_leave").catch(() => {});
          return;
        }
        dispatchFunk({ t: "commit", serverId, channelId });
        // Ask the shell once whether the session is still there: a `Left`
        // lost on the way must not leave a bar for a session nobody runs.
        call<VoiceCurrent | null>("sg_voice_current")
          .then((cur) => {
            const f = funkRef.current;
            if (joinSeq.current !== seq || !f || f.serverId !== serverId || f.channelId !== channelId) return;
            if (voiceCurrentGone(cur, serverId, channelId)) endFunk(serverId, "offline");
          })
          .catch(() => {});
      } catch (e) {
        if (joinSeq.current === seq) dispatchFunk({ t: "join_failed" });
        throw e;
      } finally {
        joinInFlight.current = false;
      }
    },
    [call, dispatchFunk, endFunk],
  );

  const leaveFunk = useCallback(async (): Promise<void> => {
    joinSeq.current++;
    commitFunk(null);
    await call("sg_voice_leave").catch(() => {});
  }, [call, commitFunk]);

  const dismissFunkNotice = useCallback((index: number) => dispatchFunk({ t: "dismiss_notice", index }), [dispatchFunk]);
  const dismissCommanderLost = useCallback(() => dispatchFunk({ t: "dismiss_commander_lost" }), [dispatchFunk]);
  const funkStandardAllowed = useCallback(() => dispatchFunk({ t: "standard_allowed" }), [dispatchFunk]);
  const funkTrustAck = useCallback((distrusted: string[]) => dispatchFunk({ t: "trust_ack", distrusted }), [dispatchFunk]);
  const clearFunkEnded = useCallback(() => setFunkEnded(null), []);

  // ---------------------------------------------------------------- text
  const [texts, setTexts] = useState<Record<string, TextState>>({});
  const textDispatch = useCallback((serverId: string, a: TextAction) => {
    setTexts((all) => {
      const cur = all[serverId] ?? {};
      const next = textReducer(cur, a);
      return next === cur ? all : { ...all, [serverId]: next };
    });
  }, []);

  const [viewersRev, setViewersRev] = useState<Record<string, ViewersRev>>({});

  useEffect(() => {
    if (!enabled) return;
    let alive = true;
    const off = listen<ClientEvent>("singularity", (e) => {
      if (!alive) return;
      const ev = e.payload;
      if (ev.t === "vault") {
        setVaultError(null);
        setVault(ev.status);
        return;
      }
      seeding.current?.push(ev);
      setViews((v) => reduce(v, ev));
      // Waiting for admission (again): the history I loaded is not mine to
      // keep; it is loaded afresh afterwards.
      if (ev.t === "view" && ev.view.snapshot && waitingMember(ev.view.snapshot, ev.view.user_id)) textDispatch(ev.view.server_id, { t: "reset" });
      if (ev.t === "voice") {
        if (ev.ev.t === "left") endFunk(ev.server_id, ev.ev.reason);
        else dispatchFunk({ t: "voice", serverId: ev.server_id, ev: ev.ev });
      } else if (ev.t === "removed") {
        dispatchFunk({ t: "removed", serverId: ev.server_id });
        setTexts((all) => {
          if (!(ev.server_id in all)) return all;
          const { [ev.server_id]: _gone, ...rest } = all;
          return rest;
        });
      } else if (ev.t === "delta") {
        const m = ev.msg;
        if (m.t === "viewers_changed") setViewersRev((all) => ({ ...all, [ev.server_id]: bumpViewers(all[ev.server_id] ?? {}, m.channel_id) }));
        if (m.t === "msg_posted") recent.current = recentPut(recent.current, { id: m.message.id, text: m.message.text });
        if (m.t === "mentioned") onMentionRef.current?.({ serverId: ev.server_id, channel_id: m.channel_id, author: m.author, broad: m.broad, text: recentText(recent.current, m.id) });
        if (m.t === "msg_posted" || m.t === "msg_sent" || m.t === "msg_changed") textDispatch(ev.server_id, { t: "message", message: m.message });
        else if (m.t === "msg_reaction") textDispatch(ev.server_id, { t: "reaction", channelId: m.channel_id, id: m.id, emoji: m.emoji, userId: m.user_id, on: m.on });
        else if (m.t === "channel_deleted") textDispatch(ev.server_id, { t: "drop", channelId: m.id });
        else if (m.t === "voice_moved") setFunkMoved((prev) => ({ serverId: ev.server_id, channelId: m.channel_id, seq: (prev?.seq ?? 0) + 1 }));
      }
    });
    // Seed only once the listener is in place, so nothing falls in between.
    off.then(() => {
      if (!alive) return;
      refreshVault();
      seed();
      // A reloaded webview: the shell may still be in a voice channel.
      // Its mode and path come along; the caller re-sends the audio state.
      call<VoiceCurrent | null>("sg_voice_current")
        .then((cur) => {
          if (!alive || !cur || funkRef.current || joinInFlight.current) return;
          dispatchFunk({ t: "restore", serverId: cur.server_id, channelId: cur.channel_id, e2e: cur.e2e, udp: cur.udp });
          onRestoredRef.current?.();
        })
        .catch(() => {});
    });
    return () => {
      alive = false;
      off.then((f) => f());
    };
  }, [enabled, refreshVault, seed, call, dispatchFunk, endFunk, textDispatch]);

  // Re-seed when the vault flips to unlocked (the servers start then).
  const unlocked = vault?.unlocked === true;
  const wasUnlocked = useRef(unlocked);
  useEffect(() => {
    if (enabled && unlocked && !wasUnlocked.current) seed();
    wasUnlocked.current = unlocked;
  }, [enabled, unlocked, seed]);

  return {
    vault,
    vaultError,
    views,
    call,
    failure,
    refreshVault,
    funk,
    joinFunk,
    leaveFunk,
    dismissFunkNotice,
    dismissCommanderLost,
    funkStandardAllowed,
    funkTrustAck,
    funkEnded,
    clearFunkEnded,
    funkMoved,
    texts,
    textDispatch,
    viewersRev,
  };
}
