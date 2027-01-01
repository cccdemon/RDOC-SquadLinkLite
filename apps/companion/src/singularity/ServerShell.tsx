// Tab shell around the existing app while server mode is on: wordmark, then
// the tabs "Mesh", one per server (or "Entsperren" while the vault is locked),
// then "+". The Mesh tab is the unchanged app; it stays mounted (hidden) while
// another tab is open, so nothing in it resets, and it works in every vault
// state.
//
// Funk (server voice) is run from here: entering a channel (with the "leave
// the mesh room first?" question), the "Im Funk" bar under every tab, and the
// mute/deafen state sent to the server. Funk and a mesh room exclude each
// other; the shell refuses the second one, the questions here just ask first.

import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import { UserAttentionType, getCurrentWindow } from "@tauri-apps/api/window";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { namesOf } from "../lib/mentions";
import type { ViewersRev } from "../lib/members";
import { NOTIFY_KEY, SOUND_KEY, countAria, countLabel, mentionSignals, notifyText, tabCount } from "../lib/notify";
import { JOIN_SOUND_KEY, STREAMER_KEY, joinCue, occupantsOf, someoneJoined, type Occupants } from "../lib/joincue";
import { readJoinPrefs, readMentionPrefs, setMentionSwitch, useMentionSwitches } from "./mentionPrefs";
import { isFileDrag, unreadChannels, type TextState } from "../lib/sgtext";
import {
  CMD_KEY_STORAGE,
  confirmedKey,
  e2eOnlyKey,
  errorText,
  freeSlot,
  PERM,
  permsOf,
  WHISPER_MODE_LABEL,
  whisperMode,
  funkEndsTransmit,
  funkTalkKeys,
  isCommander,
  isServerMuted,
  nextTrustRev,
  readE2eOnly,
  loadConfirmed,
  loadWhisperLists,
  longHidden,
  nextHiddenDue,
  shortId,
  standardBlocked,
  trustForShell,
  tabMark,
  trackSince,
  unlistedPeers,
  whisperLine,
  whisperListsKey,
  type Confirmed,
  type Funk,
  type Member,
  type WhisperList,
  type ServerLink,
  type ServerView as View,
  type Snapshot,
} from "../lib/singularity";
import { IconSettings } from "@tabler/icons-react";
import { AddServerDialog } from "./AddServerDialog";
import { FunkBar, readPeerVol, storePeerVol } from "./FunkBar";
import { CommanderKeyDialog, WhisperEditor, type WhisperKeys } from "./WhisperEditor";
import { keyOf, useFingerprints } from "./MemberActions";
import { VaultDialog } from "./VaultDialog";
import { ServerView, readLastRead } from "./ServerView";
import { ErrorLine, Modal, asCode, isBusy, useAlive } from "./common";
import { BETA, betaHome } from "../lib/channel";
import { drafts } from "../lib/sgdrafts";
import { storedDevices, useSingularity, type MentionEvent } from "./useSingularity";
import "./singularity.css";

const TAB_KEY = "sa.sgtab";
const MESH = "mesh";
const ADD = "add";
const UNLOCK = "unlock";

function storedTab(): string {
  try {
    return localStorage.getItem(TAB_KEY) || MESH;
  } catch {
    return MESH;
  }
}

/** Servers in the same order as the shell's `sg_state` (name, then id). */
function sortedViews(views: Record<string, View>): View[] {
  return Object.values(views).sort(
    (a, b) => a.server_name.localeCompare(b.server_name) || (a.server_id < b.server_id ? -1 : a.server_id > b.server_id ? 1 : 0),
  );
}

/** Peers of my voice session that the server does not list in my channel:
 *  `now` = all of them (the occupant tag, shown at once, so toggling the
 *  list cannot keep it away); `long` = those unlisted for longer than the
 *  grace (`longHidden`, the bar notice), a timer re-renders when the next
 *  one passes it. */
function useUnlisted(funk: Funk | null, snapshot: Snapshot | null | undefined): { now: string[]; long: string[] } {
  const ids = funk && snapshot ? unlistedPeers(snapshot, funk.channelId, funk.peers) : [];
  const key = ids.join("\n");
  const since = useRef<Record<string, number>>({});
  const [tick, setTick] = useState(0);
  useEffect(() => {
    const list = key ? key.split("\n") : [];
    const now = Date.now();
    since.current = trackSince(since.current, list, now);
    const wait = nextHiddenDue(since.current, list, now);
    if (wait === null) return;
    const t = setTimeout(() => setTick((n) => n + 1), wait);
    return () => clearTimeout(t);
  }, [key, tick]);
  return { now: ids, long: longHidden(since.current, ids, Date.now()) };
}

/** What the shell needs of App's audio state (App owns mute, deafen and
 *  the transmit intent for the mesh and Funk alike). */
export interface ShellAudio {
  meshConnected: boolean;
  /** Ends the mesh session; resolves once the shell has dropped it. */
  leaveMesh(): Promise<void>;
  micMuted: boolean;
  deafened: boolean;
  toggleMic(): void;
  toggleDeaf(): void;
  /** Transmit intent (held or latched), not the mesh engine's status. */
  transmitting: boolean;
  latched: boolean;
  pttDown(e: ReactPointerEvent): void;
  pttUp(e: ReactPointerEvent): void;
  /** Clears hold, long-press timer and latch and sends `set_transmit(false)`. */
  stopTransmit(): void;
  /** Re-sends DSP, radio, volumes and earcon (as App does after a mesh connect). */
  pushSettings(): void;
  /** Where the voice goes right now (the transmit intent with its target). */
  target: number | null;
  whisperDown(slot: number): void;
  whisperUp(slot: number): void;
  /** Key assignment for whisper lists (global talk keys, Windows only). */
  keys: WhisperKeys;
  /** App feeds the overlay, the control API and the shell's talk keys from
   *  it; `leave` ends Funk. `talkKeys`: the whisper and commander keys the
   *  shell must watch while in Funk; `whispers`: who whispers to me, as
   *  ready-made lines. */
  onFunkChange(
    f: {
      channel: string;
      leave(): Promise<void>;
      talkKeys: { id: string; code: string }[];
      whispers: string[];
      /** "Nur E2E senden": the own channel must not be sent into right now. */
      channelBlocked: boolean;
    } | null,
  ): void;
}

function readConfirmed(serverId: string): Confirmed {
  try {
    return loadConfirmed(localStorage.getItem(confirmedKey(serverId)));
  } catch {
    return {};
  }
}

/** A notification of the operating system. The first one asks the system
 *  for its permission (macOS shows its own question). Title and body are
 *  plain text, built by `notifyText`; nothing here is markup. Where there
 *  is no notification plugin (a mobile build) the calls fail and nothing
 *  happens. */
async function toast(title: string, body: string): Promise<void> {
  try {
    let ok = await isPermissionGranted();
    if (!ok) ok = (await requestPermission()) === "granted";
    if (ok) sendNotification(body === "" ? { title } : { title, body });
  } catch {
    /* no notification on this system */
  }
}

const NO_MEMBERS: Member[] = [];
const NO_TEXTS: TextState = {};
const NO_REV: ViewersRev = {};

function readLists(serverId: string): WhisperList[] {
  try {
    return loadWhisperLists(localStorage.getItem(whisperListsKey(serverId)));
  } catch {
    return [];
  }
}

function readCmdKey(): string | null {
  try {
    return localStorage.getItem(CMD_KEY_STORAGE) || null;
  } catch {
    return null;
  }
}

export function ServerShell(props: {
  mesh: ReactNode;
  audio: ShellAudio;
  pendingLink: ServerLink | null;
  onLinkConsumed(): void;
  /** A link notice from useServerMode (e.g. an invalid server link). */
  notice?: string | null;
  onNoticeDismissed?(): void;
  /** The app's settings panel while it is open, else null. Rendered here so
   *  it shows over every tab, not only over the mesh pane. */
  settings: ReactNode;
  /** A node inside that panel for this shell's own section. */
  settingsSlot: HTMLElement | null;
  /** Shown under the tabs, over every one of them (the beta's update). */
  banner?: ReactNode;
  onSettings(): void;
  onCloseSettings(): void;
}) {
  const { audio } = props;
  const audioRef = useRef(audio);
  audioRef.current = audio;
  // A reloaded webview took over a running session: nothing is sent until
  // pressed again, and the shell gets this webview's audio settings (deafen
  // is the master volume). The server's mute/deafen follows on "in" below.
  // Somebody mentioned me. What tells me is decided by `mentionSignals`
  // (the switches, whether the window has the focus, which channel is
  // open): the window asks for attention, the system notifies, the shell
  // plays the sound (all audio is the shell's). The "@ n" marks follow the
  // snapshot by themselves.
  const mentionCtx = useRef<{ views: Record<string, View>; shown: string; shownChannel: { serverId: string; channelId: string | null } | null }>({ views: {}, shown: MESH, shownChannel: null });
  const onMention = (ev: MentionEvent) => {
    const ctx = mentionCtx.current;
    const snap = ctx.views[ev.serverId]?.snapshot;
    if (!snap) return;
    const open = ctx.shown === ev.serverId && ctx.shownChannel?.serverId === ev.serverId ? ctx.shownChannel.channelId : null;
    const sig = mentionSignals(ev, readMentionPrefs(ev.serverId), { focused: document.hasFocus(), shownChannel: open });
    if (sig.attention) getCurrentWindow().requestUserAttention(UserAttentionType.Informational).catch(() => {});
    if (sig.sound) invoke("mention_cue", { outputDevice: storedDevices().outputDevice, volume: 1 }).catch(() => {});
    if (sig.toast) {
      // Names from my own snapshot; the text only through the plain-text
      // path (`notifyText`), never as markup and never with a token in it.
      const author = snap.members.find((m) => m.user_id === ev.author)?.name ?? "Jemand";
      const channel = snap.channels.find((c) => c.id === ev.channel_id)?.name ?? "einem Kanal";
      const t = notifyText(ev, author, channel, ev.text, namesOf(snap));
      void toast(t.title, t.body);
    }
  };
  const sg = useSingularity(
    true,
    () => {
      audioRef.current.stopTransmit();
      audioRef.current.pushSettings();
    },
    onMention,
  );
  const { vault, vaultError, views, call, failure, funk } = sg;
  // Redraw the tabs when a mention switch flips.
  useMentionSwitches();
  // Somebody joined the voice channel I am in.
  const inChannel = useRef<Occupants | null>(null);
  const lastJoinCue = useRef(-Infinity);
  const funkHome = funk ? views[funk.serverId] : undefined;
  useEffect(() => {
    const now = occupantsOf(funk, funkHome?.snapshot?.voice, funkHome?.user_id);
    const joined = someoneJoined(inChannel.current, now);
    inChannel.current = now;
    const t = performance.now();
    if (!joinCue(joined, readJoinPrefs(), t - lastJoinCue.current)) return;
    lastJoinCue.current = t;
    invoke("join_cue").catch(() => {});
  }, [funk, funkHome]);
  // A server that left the list takes its unsent drafts with it; the files
  // they held in the shell are released.
  const knownServers = useRef<string[]>([]);
  useEffect(() => {
    const now = Object.keys(views);
    for (const id of knownServers.current) {
      if (now.includes(id)) continue;
      for (const handle of drafts.dropServer(id)) call<void>("sg_file_forget", { handle }).catch(() => {});
    }
    knownServers.current = now;
  }, [views, call]);
  const alive = useAlive();

  // A file dropped anywhere but on a text view is refused: left to itself
  // the webview would open the file in place of the app. The text view
  // handles its own drops first (these listeners run after React's).
  useEffect(() => {
    const over = (e: DragEvent) => {
      if (e.defaultPrevented || !isFileDrag(e.dataTransfer?.types)) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = "none";
    };
    const drop = (e: DragEvent) => {
      if (isFileDrag(e.dataTransfer?.types)) e.preventDefault();
    };
    window.addEventListener("dragover", over);
    window.addEventListener("drop", drop);
    return () => {
      window.removeEventListener("dragover", over);
      window.removeEventListener("drop", drop);
    };
  }, []);

  const [tab, setTabState] = useState<string>(storedTab);
  // While a server's settings page is open: asks it before another tab
  // replaces it (only the shown server view is mounted, so unsaved input
  // there would go without a word).
  const leaveGuard = useRef<((go: () => void) => void) | null>(null);
  const guarded = (go: () => void) => (leaveGuard.current ? leaveGuard.current(go) : go());
  const setTab = (t: string) => {
    setTabState(t);
    try {
      localStorage.setItem(TAB_KEY, t);
    } catch {
      /* ignore */
    }
  };

  // A dialog left by its "Abbrechen". In the beta the same tab may be the one
  // to go back to: it starts afresh then (`left` is part of the dialog's key).
  const [left, setLeft] = useState(0);
  const leaveDialog = () => {
    setLeft((n) => n + 1);
    setTab(MESH);
  };

  // A subraum://s/… deep link: open "+" with the link filled in. The seq
  // remounts the dialog so a second link starts a fresh flow.
  const [prefill, setPrefill] = useState<{ link: ServerLink; seq: number } | null>(null);
  // A link while the feature is unavailable cannot be followed; say so here,
  // the mesh log line is not visible from every tab.
  const [linkNotice, setLinkNotice] = useState<string | null>(null);
  const { pendingLink, onLinkConsumed } = props;
  useEffect(() => {
    if (!pendingLink) return;
    if (failure) {
      setLinkNotice(errorText(failure));
    } else {
      setLinkNotice(null);
      setPrefill((p) => ({ link: pendingLink, seq: (p?.seq ?? 0) + 1 }));
      guarded(() => setTab(ADD));
    }
    onLinkConsumed();
  }, [pendingLink, onLinkConsumed, failure]);
  const notice = linkNotice ?? props.notice ?? null;
  const dismissNotice = () => {
    setLinkNotice(null);
    props.onNoticeDismissed?.();
  };

  // Remembered passphrase: unlock silently once. A failure falls back to the
  // "Entsperren" tab, which shows what went wrong (e.g. a damaged file).
  const [autoErr, setAutoErr] = useState<string | null>(null);
  const autoTried = useRef(false);
  useEffect(() => {
    if (!vault || autoTried.current) return;
    if (vault.exists && !vault.unlocked && vault.remembered) {
      autoTried.current = true;
      call("sg_vault_unlock", { passphrase: null, remember: true }).catch((e) => {
        const code = asCode(e);
        if (code !== "busy" && !code.startsWith("error:")) setAutoErr(code);
      });
    }
  }, [vault, call]);

  const servers = vault?.unlocked ? sortedViews(views) : [];
  const locked = !!vault && vault.exists && !vault.unlocked;

  // The tab actually shown; the stored one is kept so a server tab comes back
  // once the vault is unlocked and the views are seeded.
  let shown = MESH;
  if (!failure && vault) {
    if (tab === ADD) shown = ADD;
    else if (tab === UNLOCK) shown = locked ? UNLOCK : servers[0]?.server_id ?? MESH;
    else if (views[tab] && vault.unlocked) shown = tab;
  }
  // The beta has no mesh pane to fall back to.
  if (BETA && shown === MESH) shown = betaHome({ ready: !failure && !!vault, locked, servers: servers.map((s) => s.server_id) });
  const current = shown !== MESH && shown !== ADD && shown !== UNLOCK ? views[shown] : undefined;

  // The Funk bar's "Chat": a channel the server view is asked to open
  // (taken once), and which channel the shown server view has open.
  const [openChat, setOpenChat] = useState<{ serverId: string; channelId: string } | null>(null);
  const [shownChannel, setShownChannel] = useState<{ serverId: string; channelId: string | null } | null>(null);
  mentionCtx.current = { views, shown, shownChannel };
  const funkChatOpen = !!funk && shown === funk.serverId && shownChannel?.serverId === funk.serverId && shownChannel.channelId === funk.channelId;
  // Read marks live per device in localStorage; the server view writes
  // them, and while the chat is open it counts as read.
  const funkChatUnread =
    !!funk && !funkChatOpen && unreadChannels(views[funk.serverId]?.snapshot?.text_heads ?? [], readLastRead(funk.serverId)).has(funk.channelId);
  const openFunkChat = () => {
    if (!funk) return;
    const f = funk;
    const show = () => {
      setOpenChat({ serverId: f.serverId, channelId: f.channelId });
      setTab(f.serverId);
    };
    // The same server's page asks through `open`; another server's view goes.
    if (f.serverId === shown) show();
    else guarded(show);
  };

  // ------------------------------------------------------------------ funk
  const [voiceAsk, setVoiceAsk] = useState<{ serverId: string; channelId: string } | null>(null);
  const [voiceErr, setVoiceErr] = useState<string | null>(null);
  const joining = useRef(false);

  const join = async (serverId: string, channelId: string, leaveMesh: boolean) => {
    if (joining.current) return;
    joining.current = true;
    setVoiceErr(null);
    try {
      audioRef.current.stopTransmit();
      if (leaveMesh) await audioRef.current.leaveMesh();
      await sg.joinFunk(serverId, channelId);
      audioRef.current.pushSettings();
    } catch (e) {
      const code = asCode(e);
      if (alive.current && !isBusy(code)) setVoiceErr(code);
    } finally {
      joining.current = false;
    }
  };
  // A moderator moved me into another channel: join it like a click would.
  // Shortly after, so the end of the old session has been reported first.
  const joinRef = useRef(join);
  joinRef.current = join;
  const moved = sg.funkMoved;
  const movedSeq = moved?.seq;
  useEffect(() => {
    if (!moved) return;
    const t = setTimeout(() => void joinRef.current(moved.serverId, moved.channelId, false), 200);
    return () => clearTimeout(t);
    // Only a new move, not a re-render, starts a join.
  }, [movedSeq]);

  const onVoice = (serverId: string, channelId: string) => {
    if (joining.current) return;
    if (funk && funk.serverId === serverId && funk.channelId === channelId) return;
    if (audio.meshConnected) setVoiceAsk({ serverId, channelId });
    else void join(serverId, channelId, false);
  };

  // The server learns my mute/deafen state once I am in, and on every change.
  const inVoice = funk?.state === "in";
  useEffect(() => {
    if (inVoice) call("sg_voice_set_state", { muted: audio.micMuted, deafened: audio.deafened }).catch(() => {});
  }, [inVoice, audio.micMuted, audio.deafened, call]);

  // Never send without the bar saying so: every end, switch, interruption and
  // failed join of the session stops transmitting (and drops a latch).
  const prevFunk = useRef<Funk | null>(null);
  useEffect(() => {
    if (funkEndsTransmit(prevFunk.current, funk)) audioRef.current.stopTransmit();
    prevFunk.current = funk;
  }, [funk]);

  // Key recipients the server does not show in my channel (B-C1).
  const unlisted = useUnlisted(funk, funk ? views[funk.serverId]?.snapshot : null);

  // Per-person volume: pushed for everyone in my channel (the server's list
  // and my client's peers) after a join and whenever someone (re)appears.
  const meId = funk ? views[funk.serverId]?.user_id : undefined;
  const occIds =
    inVoice && funk
      ? [
          ...new Set([
            ...(views[funk.serverId]?.snapshot?.voice ?? []).filter((v) => v.channel_id === funk.channelId).map((v) => v.user_id),
            ...Object.keys(funk.peers),
          ]),
        ]
          .filter((id) => id !== meId)
          .sort()
          .join("\n")
      : "";
  const volPushed = useRef(new Set<string>());
  const volServer = inVoice && funk ? funk.serverId : null;
  useEffect(() => {
    const ids = occIds ? occIds.split("\n") : [];
    const done = volPushed.current;
    for (const id of [...done]) if (!ids.includes(id)) done.delete(id);
    if (volServer === null) return;
    for (const id of ids) {
      if (done.has(id)) continue;
      done.add(id);
      const v = readPeerVol(volServer, id);
      if (v !== null) call("set_peer_volume", { userId: id, volume: v / 100 }).catch(() => {});
    }
  }, [occIds, volServer, call]);
  const onPeerVolume = (serverId: string, userId: string, percent: number) => {
    storePeerVol(serverId, userId, percent);
    call("set_peer_volume", { userId, volume: percent / 100 }).catch(() => {});
  };

  // Overlay and control API follow the Funk channel's name.
  const funkView = funk ? views[funk.serverId] : undefined;
  const funkChannel = funk ? funkView?.snapshot?.channels.find((c) => c.id === funk.channelId) : undefined;
  const funkChannelName = funk ? funkChannel?.name ?? "…" : null;

  // ---------------------------------------------------------------- whisper
  // The lists of the server I am in Funk on. They are the user's, stored
  // locally; the server only ever gets slot, channels and persons.
  const funkServer = funk?.serverId ?? null;
  const [lists, setLists] = useState<WhisperList[]>([]);
  useEffect(() => {
    setLists(funkServer === null ? [] : readLists(funkServer));
  }, [funkServer]);
  const [cmdKey, setCmdKeyState] = useState<string | null>(readCmdKey);
  const [editingCmdKey, setEditingCmdKey] = useState(false);
  // Settings: the list whose "Löschen" was pressed once (second press deletes).
  const [deleteAsk, setDeleteAsk] = useState<number | null>(null);
  const setCmdKey = (code: string | null) => {
    setCmdKeyState(code);
    try {
      if (code) localStorage.setItem(CMD_KEY_STORAGE, code);
      else localStorage.removeItem(CMD_KEY_STORAGE);
    } catch {
      /* ignore */
    }
  };
  // "Nur E2E senden", per server. The voice core holds the lock and the
  // agreement to send into a standard channel anyway (one session, one
  // mode); the bar shows what the core reports.
  const [e2eOnly, setE2eOnly] = useState(false);
  useEffect(() => {
    setE2eOnly(funkServer !== null && readE2eOnly(funkServer));
  }, [funkServer]);
  const channelBlocked = standardBlocked(funk, e2eOnly);
  const toggleE2eOnly = () => {
    if (funkServer === null) return;
    const next = !e2eOnly;
    setE2eOnly(next);
    try {
      if (next) localStorage.setItem(e2eOnlyKey(funkServer), "1");
      else localStorage.removeItem(e2eOnlyKey(funkServer));
    } catch {
      /* ignore */
    }
    // The core takes it over at once and reports its lock. If this fails
    // the bar keeps showing the channel as blocked until the core says
    // otherwise.
    call("sg_voice_set_e2e_only", { serverId: funkServer, on: next }).catch(() => {});
  };
  const allowStandard = () => {
    if (!funk) return;
    call("sg_voice_allow_standard", { serverId: funk.serverId, channelId: funk.channelId })
      .then(() => sg.funkStandardAllowed())
      .catch(() => {});
  };
  // Blocked from now on: whatever is held or latched stops at once.
  useEffect(() => {
    if (channelBlocked) audioRef.current.stopTransmit();
  }, [channelBlocked]);
  const [editing, setEditing] = useState<{ list: WhisperList; isNew: boolean } | null>(null);
  const saveLists = (next: WhisperList[]) => {
    const sorted = [...next].sort((a, b) => a.slot - b.slot);
    setLists(sorted);
    if (funkServer === null) return;
    try {
      localStorage.setItem(whisperListsKey(funkServer), JSON.stringify(sorted));
    } catch {
      /* ignore */
    }
  };
  const editList = (slot: number | null) => {
    if (slot === null) {
      const free = freeSlot(lists);
      if (free !== null) setEditing({ list: { slot: free, name: "", channels: [], users: [], pins: {}, key: null }, isNew: true });
      return;
    }
    const l = lists.find((x) => x.slot === slot);
    if (l) setEditing({ list: l, isNew: false });
  };
  const funkSnapshot = funkView?.snapshot ?? null;
  const amCommander = !!(funkSnapshot && meId && isCommander(funkSnapshot, meId));
  const mayCommand = !!(funkSnapshot && meId && permsOf(funkSnapshot, meId) & PERM.CHANNEL_COMMANDER);
  const nameOf = (userId: string) => funkSnapshot?.members.find((m) => m.user_id === userId)?.name ?? shortId(userId);
  // Confirmed contacts: who I confirmed by fingerprint, per server and on
  // this device. A confirmed member that shows other keys now gets no
  // whisper key from my voice session until I confirm the new ones.
  const [confirmedRev, setConfirmedRev] = useState(0);
  const confirm = (serverId: string, userId: string, fingerprint: string | null) => {
    const next = { ...readConfirmed(serverId) };
    if (fingerprint === null) delete next[userId];
    else next[userId] = fingerprint;
    try {
      localStorage.setItem(confirmedKey(serverId), JSON.stringify(next));
    } catch {
      /* ignore */
    }
    setConfirmedRev((n) => n + 1);
  };
  const funkMembers = funkSnapshot?.members ?? NO_MEMBERS;
  const funkFps = useFingerprints(funkMembers);
  // The fingerprint a member shows right now; null when the member is gone
  // or its fingerprint is not computed yet or does not compute.
  const currentFp = (id: string): string | null => {
    const m = funkMembers.find((x) => x.user_id === id);
    const fp = m ? funkFps.get(keyOf(m)) : undefined;
    return fp && fp !== "—" ? fp : null;
  };
  // The whole whisper setup goes to the voice core in one step: the lists
  // and, with them, the fingerprint each person was chosen with and each
  // contact was confirmed with. The core compares them with its own member
  // list; the name never identifies anyone. Handed over after every join
  // (also the rejoin after an interruption) and after every change, each
  // time with a newer revision. Until the core has answered for exactly
  // the setup shown here, the whisper keys and buttons are off.
  const trustJson = JSON.stringify(funkServer === null ? null : trustForShell(lists, readConfirmed(funkServer)));
  const trustRev = useRef(0);
  const [trustState, setTrustState] = useState<"ok" | "pending" | "failed">("pending");
  const [trustRetry, setTrustRetry] = useState(0);
  const trustAck = sg.funkTrustAck;
  useEffect(() => {
    if (!inVoice || funkServer === null) {
      setTrustState("pending");
      return;
    }
    const rev = (trustRev.current = nextTrustRev(trustRev.current, Date.now()));
    setTrustState((s) => (s === "failed" ? s : "pending"));
    let timer: number | undefined;
    call<{ rev: number; distrusted: string[] }>("sg_voice_set_trust", { serverId: funkServer, rev, ...JSON.parse(trustJson) })
      .then((ack) => {
        if (trustRev.current !== rev) return;
        trustAck(ack.distrusted);
        setTrustState("ok");
      })
      .catch(() => {
        if (trustRev.current !== rev) return;
        setTrustState("failed");
        timer = window.setTimeout(() => setTrustRetry((n) => n + 1), 2000);
      });
    return () => {
      if (timer !== undefined) window.clearTimeout(timer);
    };
    // `confirmedRev`: a confirmation changes what the storage holds.
  }, [inVoice, funkServer, trustJson, confirmedRev, trustRetry, call, trustAck]);
  const whisperReady = inVoice && trustState === "ok";
  // No longer confirmed: a whisper that is held or latched stops at once.
  useEffect(() => {
    const t = audioRef.current.target;
    if (!whisperReady && t !== null && t !== 0) audioRef.current.stopTransmit();
  }, [whisperReady]);
  const talkKeysJson = JSON.stringify(whisperReady ? funkTalkKeys(lists, cmdKey, amCommander) : []);
  const whisperLines = (funk?.whispers ?? []).map((w) => whisperLine(nameOf(w.userId), w.kind, w.keyMissing && !w.active));
  const whisperLinesJson = JSON.stringify(whisperLines);

  useEffect(() => {
    audioRef.current.onFunkChange(
      funkChannelName === null
        ? null
        : { channel: funkChannelName, leave: sg.leaveFunk, talkKeys: JSON.parse(talkKeysJson), whispers: JSON.parse(whisperLinesJson), channelBlocked },
    );
  }, [funkChannelName, sg.leaveFunk, talkKeysJson, whisperLinesJson, channelBlocked]);
  // Unmounted (server mode off): no Funk, and nothing keeps sending.
  useEffect(
    () => () => {
      audioRef.current.onFunkChange(null);
      audioRef.current.stopTransmit();
    },
    [],
  );

  const tabButton = (id: string, label: ReactNode, mark?: string, unread = false, mentions = 0) => (
    <button
      key={id}
      type="button"
      role="tab"
      aria-selected={shown === id}
      className={`sg-tab${shown === id ? " on" : ""}`}
      onClick={() => {
        if (id === shown) setTab(id);
        else guarded(() => setTab(id));
      }}
    >
      {label}
      {unread && <span className="sg-tabdot" role="img" aria-label="Ungelesene Nachrichten" title="Ungelesene Nachrichten" />}
      {mentions > 0 && (
        <span className="sg-atn sg-tabatn" aria-label={countAria(mentions)} title={countAria(mentions)}>
          @ {countLabel(mentions)}
        </span>
      )}
      {mark ? <i className={mark === "…" ? "wait" : ""}>{mark}</i> : null}
    </button>
  );

  let body: ReactNode = null;
  if (shown === ADD && vault) {
    body = (
      <div className="sg-center">
        {vault.unlocked ? (
          <AddServerDialog
            key={`${prefill?.seq ?? 0}:${left}`}
            call={call}
            prefill={prefill?.link ?? null}
            onJoined={(id) => setTab(id)}
            onClose={leaveDialog}
          />
        ) : (
          <VaultDialog
            key={`${vault.exists ? `unlock:${autoErr ?? ""}` : "create"}:${left}`}
            mode={vault.exists ? "unlock" : "create"}
            status={vault}
            call={call}
            initialError={vault.exists ? autoErr : null}
            onDone={sg.refreshVault}
            onCancel={leaveDialog}
          />
        )}
      </div>
    );
  } else if (shown === UNLOCK && vault) {
    body = (
      <div className="sg-center">
        <VaultDialog
          key={`${autoErr ?? ""}:${left}`}
          mode="unlock"
          status={vault}
          call={call}
          initialError={autoErr}
          onDone={sg.refreshVault}
          onCancel={leaveDialog}
        />
      </div>
    );
  } else if (current) {
    const sid = current.server_id;
    body = (
      <ServerView
        key={sid}
        view={current}
        vault={vault}
        call={call}
        funk={funk && funk.serverId === sid ? funk : null}
        sending={inVoice && audio.target !== null}
        unlisted={funk && funk.serverId === sid ? unlisted.now : []}
        onVoice={(channelId) => onVoice(sid, channelId)}
        onPeerVolume={(userId, percent) => onPeerVolume(sid, userId, percent)}
        confirmed={readConfirmed(sid)}
        onConfirm={(userId, fingerprint) => confirm(sid, userId, fingerprint)}
        onSettings={props.onSettings}
        texts={sg.texts[sid] ?? NO_TEXTS}
        textDispatch={(a) => sg.textDispatch(sid, a)}
        viewersRev={sg.viewersRev[sid] ?? NO_REV}
        open={openChat && openChat.serverId === sid ? openChat.channelId : null}
        onOpened={() => setOpenChat(null)}
        onShown={(channelId) => setShownChannel({ serverId: sid, channelId })}
        guard={(ask) => {
          leaveGuard.current = ask;
        }}
      />
    );
  }

  return (
    <div className="sg-shell">
      <div className="sg-head">
        <div className="brand sg-brand">
          sub<span>raum</span>
        </div>
        <div className="sg-tabs" role="tablist" aria-label="Server">
          {!BETA && tabButton(MESH, "Mesh")}
          {failure ? (
            <span className="sg-unavail" role="status">
              {errorText(failure)}
            </span>
          ) : vaultError && !vault ? (
            <span className="sg-unavail" role="alert">
              {errorText(vaultError)}{" "}
              <button type="button" className="btn alt sm sg-retry" onClick={sg.refreshVault}>
                Erneut versuchen
              </button>
            </span>
          ) : vault ? (
            <>
              {locked
                ? tabButton(UNLOCK, "Entsperren")
                : servers.map((v) =>
                    tabButton(
                      v.server_id,
                      <bdi>{v.server_name}</bdi>,
                      tabMark(v),
                      // The open server shows its unread channels in the tree.
                      v.server_id !== shown && unreadChannels(v.snapshot?.text_heads ?? [], readLastRead(v.server_id)).size > 0,
                      // Unread mentions, also for the open server: its tree
                      // may be scrolled away from the channel.
                      tabCount(v.snapshot?.mentions ?? [], readMentionPrefs(v.server_id)),
                    ),
                  )}
              {tabButton(ADD, "+")}
            </>
          ) : null}
        </div>
        {BETA && (
          <button type="button" className="hbtn" title="Einstellungen" aria-label="Einstellungen" onClick={props.onSettings}>
            <IconSettings size={17} />
          </button>
        )}
      </div>
      {props.banner}
      {notice && (
        <div className="sg-noticebar" role="status">
          <span>{notice}</span>
          <button type="button" className="sg-link" onClick={dismissNotice}>
            Schließen
          </button>
        </div>
      )}
      <div className="sg-body">
        {!BETA && (
          <div className="sg-pane" hidden={shown !== MESH}>
            {props.mesh}
          </div>
        )}
        {body}
      </div>
      {funk && (
        <FunkBar
          funk={funk}
          channelName={funkChannelName ?? "…"}
          channelE2e={funkChannel?.e2e}
          unlistedCount={unlisted.long.length}
          serverName={funkView?.server_name ?? "…"}
          onChat={openFunkChat}
          chatOpen={funkChatOpen}
          chatUnread={funkChatUnread}
          audio={audio}
          lists={lists}
          commander={amCommander}
          serverMuted={!!(funkSnapshot && meId && isServerMuted(funkSnapshot, meId))}
          nameOf={nameOf}
          onEditList={editList}
          onEditCommandKey={() => setEditingCmdKey(true)}
          onLeave={() => void sg.leaveFunk()}
          onDismissNotice={sg.dismissFunkNotice}
          onDismissCommanderLost={sg.dismissCommanderLost}
          e2eOnly={e2eOnly}
          onToggleE2eOnly={toggleE2eOnly}
          channelBlocked={channelBlocked}
          onAllowStandard={allowStandard}
          whisperOff={!whisperReady}
          whisperFailed={trustState === "failed"}
        />
      )}
      {props.settings}
      {props.settingsSlot &&
        createPortal(
          <div className="sg-setsec">
            <label>Erwähnungen (Server)</label>
            <label className="ckrow">
              <input type="checkbox" checked={readMentionPrefs("").notify} onChange={(e) => setMentionSwitch(NOTIFY_KEY, e.target.checked ? null : "0")} /> Benachrichtigung bei Erwähnung
            </label>
            <label className="ckrow">
              <input type="checkbox" checked={readMentionPrefs("").sound} onChange={(e) => setMentionSwitch(SOUND_KEY, e.target.checked ? null : "0")} /> Ton bei Erwähnung
            </label>
            <div className="sub2">
              Die Benachrichtigung des Systems zeigt, wer dich wo erwähnt hat, und den Anfang der Nachricht (140 Zeichen). Das kann auf dem Sperrbildschirm oder in einer
              Bildschirmübertragung zu sehen sein. Gilt für dieses Gerät. Einzelne Server schaltest du in deren Menü stumm.
            </div>
            <label>Funk (Server)</label>
            <label className="ckrow">
              <input type="checkbox" checked={readJoinPrefs().sound} onChange={(e) => setMentionSwitch(JOIN_SOUND_KEY, e.target.checked ? null : "0")} /> Ton, wenn jemand
              meinen Funkkanal betritt
            </label>
            <label className="ckrow">
              <input type="checkbox" checked={readJoinPrefs().streamer} onChange={(e) => setMentionSwitch(STREAMER_KEY, e.target.checked ? "1" : "0")} /> Streamer-Modus
            </label>
            <div className="sub2">Im Streamer-Modus bleibt der Beitrittston still{BETA ? "" : ", und Link und PIN einer Mesh-Sitzung sind verborgen"}.</div>
            <label>Flüstern und Führungskreis (Server-Funk)</label>
            {!funk || !funkSnapshot ? (
              <div className="sub2">
                Flüsterlisten und ihre Tasten richtest du ein, während du in einem Funk-Kanal bist: Kanal betreten, dann hier oder unten in der
                Funk-Leiste unter „Flüstern“.
              </div>
            ) : (
              <>
                {lists.length === 0 && <div className="sub2">Noch keine Flüsterliste.</div>}
                {lists.map((l) => (
                  <div key={l.slot} className="pttrow">
                    <span className="pttcur">
                      <bdi>{l.name}</bdi> · {WHISPER_MODE_LABEL[whisperMode(l)]} · Taste: {l.key ?? "keine"}
                    </span>
                    <button
                      type="button"
                      className="btn sm"
                      onClick={() => {
                        props.onCloseSettings();
                        editList(l.slot);
                      }}
                    >
                      Bearbeiten
                    </button>
                    <button
                      type="button"
                      className="btn sm"
                      onBlur={() => setDeleteAsk(null)}
                      onClick={() => {
                        if (deleteAsk !== l.slot) {
                          setDeleteAsk(l.slot);
                          return;
                        }
                        setDeleteAsk(null);
                        saveLists(lists.filter((x) => x.slot !== l.slot));
                      }}
                    >
                      {deleteAsk === l.slot ? "Wirklich löschen?" : "Löschen"}
                    </button>
                  </div>
                ))}
                <div className="pttrow">
                  <button
                    type="button"
                    className="btn sm"
                    disabled={freeSlot(lists) === null}
                    onClick={() => {
                      props.onCloseSettings();
                      editList(null);
                    }}
                  >
                    Neue Flüsterliste
                  </button>
                </div>
                <div className="pttrow">
                  <span className="pttcur">Führungskreis · Taste: {cmdKey ?? "keine"}</span>
                  <button
                    type="button"
                    className="btn sm"
                    onClick={() => {
                      props.onCloseSettings();
                      setEditingCmdKey(true);
                    }}
                  >
                    Taste belegen
                  </button>
                </div>
                <div className="pttrow">
                  <span className="pttcur">{amCommander ? "Du bist Commander dieses Kanals." : "Du bist kein Commander."}</span>
                  {(amCommander || mayCommand) && (
                    <button
                      type="button"
                      className="btn sm"
                      onClick={() => {
                        if (funkServer === null || !meId) return;
                        call("sg_voice_commander", { serverId: funkServer, userId: meId, on: !amCommander }).catch((e) => setVoiceErr(asCode(e)));
                      }}
                    >
                      {amCommander ? "Commander abgeben" : "Commander werden"}
                    </button>
                  )}
                </div>
                <div className="sub2">
                  {mayCommand
                    ? "Dasselbe geht im Kanalbaum: Rechtsklick auf deinen Namen im Funk-Kanal. Andere ernennst du dort mit „Zum Commander machen“, wenn du das Recht dazu hast."
                    : "Dir fehlt auf diesem Server das Recht „Commander sein“. Der Besitzer vergibt es über eine Rolle; ein anderer Commander-Verwalter kann dich im Kanalbaum per Rechtsklick auf deinen Namen ernennen."}
                </div>
              </>
            )}
          </div>,
          props.settingsSlot,
        )}
      {funk && editingCmdKey && (
        <CommanderKeyDialog
          cmdKey={cmdKey}
          lists={lists}
          keys={audio.keys}
          onSave={(code) => {
            setCmdKey(code);
            setEditingCmdKey(false);
          }}
          onClose={() => setEditingCmdKey(false)}
        />
      )}
      {funk && funkSnapshot && editing && (
        <WhisperEditor
          key={`${editing.list.slot}:${editing.isNew}`}
          snapshot={funkSnapshot}
          list={editing.list}
          isNew={editing.isNew}
          lists={lists}
          cmdKey={cmdKey}
          target={funk.targets[editing.list.slot]}
          keys={audio.keys}
          fingerprintOf={currentFp}
          onSave={(l) => {
            saveLists([...lists.filter((x) => x.slot !== l.slot), l]);
            setEditing(null);
          }}
          onDelete={(slot) => {
            saveLists(lists.filter((x) => x.slot !== slot));
            setEditing(null);
          }}
          onClose={() => setEditing(null)}
        />
      )}
      {!funk && (voiceErr || sg.funkEnded) && (
        <section className="sg-funkbar" aria-label="Funk">
          <div className="sg-notice sg-notice-row warn">
            {voiceErr ? <ErrorLine code={voiceErr} /> : <span role="status">{sg.funkEnded}</span>}
            <button
              type="button"
              className="sg-link"
              onClick={() => {
                setVoiceErr(null);
                sg.clearFunkEnded();
              }}
            >
              Schließen
            </button>
          </div>
        </section>
      )}
      {voiceAsk && (
        <Modal label="Funk-Kanal betreten" onClose={() => setVoiceAsk(null)}>
          <h4>Funk-Kanal betreten</h4>
          <div className="sg-s sg-s0">Du bist in einem Mesh-Raum. Raum verlassen und Funk-Kanal betreten?</div>
          <button
            type="button"
            className="btn primary sg-wide"
            onClick={() => {
              const ask = voiceAsk;
              setVoiceAsk(null);
              void join(ask.serverId, ask.channelId, true);
            }}
          >
            Verlassen und betreten
          </button>
          <div className="sg-row">
            <button type="button" className="sg-link" autoFocus onClick={() => setVoiceAsk(null)}>
              Abbrechen
            </button>
          </div>
        </Modal>
      )}
    </div>
  );
}
