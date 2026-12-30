// Body of one server tab, after the approved mockup: status line, the channel
// tree on the left (250 px), the right pane, the encryption footer.
//
// A click on a voice channel enters it (the shell runs that flow). A text
// channel, or "Chat" on a voice channel, opens its history in the right
// pane; forum does not exist yet. While the server is not online the right
// pane is replaced by the connection notice; the tree keeps the last known
// structure.
//
// "Servereinstellungen" from the gear menu takes the place of tree, right
// pane and member column; closing it shows the channel that was open.

import { useEffect, useMemo, useRef, useState } from "react";
import {
  buildTree,
  encFooterText,
  funkInE2e,
  kindLabel,
  permsOf,
  PERM,
  type ClientMsg,
  type Funk,
  type ServerMsg,
  type ServerView as View,
  type VaultStatus,
  type Confirmed,
} from "../lib/singularity";
import { topRole } from "../lib/moderation";
import { lastReadKey, loadLastRead, markRead, unreadChannels, unreadMark, type TextAction, type TextState } from "../lib/sgtext";
import { shownCount } from "../lib/notify";
import { START_WAITED, consentDueText, showRulesLine, startFlagKey, startStep, waitingMember } from "../lib/onboarding";
import { AdmissionPage, RulesDialog, WelcomeDialog } from "./Onboarding";
import { COLUMN_KEY, COLUMN_NARROW_PX, COLUMN_TITLE, columnOpen, columnShown, type ViewersRev } from "../lib/members";
import { MemberColumn } from "./MemberColumn";
import { readMentionPrefs, useMentionSwitches } from "./mentionPrefs";
import { ChannelTree } from "./ChannelTree";
import { TextView } from "./TextView";
import { ConnNotice, UnsavedNotice } from "./ConnNotice";
import { MemberList } from "./MemberList";
import { ExportDialog, LeaveDialog, ServerMenu } from "./ServerMenu";
import { SettingsPage } from "./SettingsPage";
import { settingsSections } from "../lib/settings";
import { ChannelIcon, ErrorLine, type Call, asCode } from "./common";

const COMING = "Forum folgt in einem späteren Ausbauschritt.";
const NARROW_QUERY = `(max-width: ${COLUMN_NARROW_PX - 1}px)`;

export function readLastRead(serverId: string): Record<string, number> {
  try {
    return loadLastRead(localStorage.getItem(lastReadKey(serverId)));
  } catch {
    return {};
  }
}

/** `wss://host:port/ws` -> `host:port` for the status line. */
function hostOf(url: string): string {
  return url.replace(/^wss?:\/\//, "").replace(/\/ws$/, "");
}

export function ServerView({
  view,
  vault,
  call,
  funk,
  sending,
  unlisted,
  onVoice,
  onPeerVolume,
  confirmed,
  onConfirm,
  onSettings,
  texts,
  textDispatch,
  viewersRev,
  open,
  onOpened,
  onShown,
  guard,
}: {
  view: View;
  vault: VaultStatus | null;
  call: Call;
  /** Opens the app's settings. */
  onSettings(): void;
  /** My voice session if it is on this server. */
  funk: Funk | null;
  /** I am sending right now. */
  sending: boolean;
  /** Peers of that session the server does not list in its channel (no grace). */
  unlisted: string[];
  onVoice(channelId: string): void;
  onPeerVolume(userId: string, percent: number): void;
  /** The fingerprints I confirmed on this server. */
  confirmed: Confirmed;
  onConfirm(userId: string, fingerprint: string | null): void;
  /** The loaded text history of this server, by channel. */
  texts: TextState;
  textDispatch(a: TextAction): void;
  /** Moves on, per channel, when who sees a restricted channel changed. */
  viewersRev: ViewersRev;
  /** A channel to open now (the Funk bar's "Chat"); taken once. */
  open: string | null;
  onOpened(): void;
  /** Tells which channel the right pane shows; null = the member list. */
  onShown(channelId: string | null): void;
  /** Receives, while the settings page is open, a way to ask it before
   *  another tab replaces this view (unsaved input); null otherwise. */
  guard?(ask: ((go: () => void) => void) | null): void;
}) {
  const [selected, setSelected] = useState<string | null>(null);
  // The settings page; `selected` stays as it was, so closing returns to it.
  const [settingsOpen, setSettingsOpen] = useState(false);
  // Moves on to ask an open page to close (it asks about unsaved input).
  const [closeAsk, setCloseAsk] = useState(0);
  const settingsOpenRef = useRef(settingsOpen);
  settingsOpenRef.current = settingsOpen;
  const onOpenedRef = useRef(onOpened);
  onOpenedRef.current = onOpened;
  useEffect(() => {
    if (open === null) return;
    setSelected(open);
    if (settingsOpenRef.current) setCloseAsk((n) => n + 1);
    onOpenedRef.current();
  }, [open]);
  const [exporting, setExporting] = useState(false);
  const [menuErr, setMenuErr] = useState<string | null>(null);

  const snap = view.snapshot;
  const me = snap?.members.find((m) => m.user_id === view.user_id);
  const perms = snap ? permsOf(snap, view.user_id) : 0;
  const settingsAllowed = settingsSections(perms).length > 0;
  // The page closes itself when no section is allowed any more (a role was
  // taken, or the member waits again); the focus goes back to the gear.
  const root = useRef<HTMLDivElement>(null);
  const pageShown = settingsOpen && settingsAllowed && snap !== null;
  const wasShown = useRef(pageShown);
  useEffect(() => {
    if (settingsOpen && !settingsAllowed) setSettingsOpen(false);
  }, [settingsOpen, settingsAllowed]);
  useEffect(() => {
    if (wasShown.current && !pageShown) root.current?.querySelector<HTMLButtonElement>(".sg-gear")?.focus();
    wasShown.current = pageShown;
  }, [pageShown]);
  // Stable per structure: ChannelTree closes an open menu when `tree`
  // changes, and voice-state deltas (someone joins, mutes) keep the
  // categories and channels arrays, so they must not close it.
  const categories = snap?.categories;
  const channels = snap?.channels;
  const tree = useMemo(
    () => (categories && channels ? buildTree({ categories, channels }) : []),
    [categories, channels],
  );
  const online = view.conn.state === "online";
  const request = (msg: ClientMsg) => call<ServerMsg>("sg_request", { serverId: view.server_id, msg });
  const onBlock = (userId: string, on: boolean) =>
    call<void>("sg_whisper_block", { serverId: view.server_id, userId, on }).catch((e) => setMenuErr(asCode(e)));

  // Waiting for admission: only the admission page. After joining the
  // welcome is shown once (a waiting member reads it on that page), and
  // then, as after an admission, the start channel is opened. The flag
  // survives a restart of the app (`startStep`).
  const [leaving, setLeaving] = useState(false);
  const [readingRules, setReadingRules] = useState(false);
  const waiting = snap !== null && waitingMember(snap, view.user_id);
  const joined = me !== undefined;
  const [startFlag, setStartFlag] = useState<string | null>(() => {
    try {
      return localStorage.getItem(startFlagKey(view.server_id));
    } catch {
      return null;
    }
  });
  const storeStartFlag = (flag: string | null) => {
    setStartFlag(flag);
    try {
      if (flag === null) localStorage.removeItem(startFlagKey(view.server_id));
      else localStorage.setItem(startFlagKey(view.server_id), flag);
    } catch {
      /* ignore */
    }
  };
  const step = joined ? startStep(startFlag, waiting) : "none";
  const [welcome, setWelcome] = useState<string | null>(null);
  const openStart = () => {
    setWelcome(null);
    storeStartFlag(null);
    const id = snap?.onboarding.start_channel;
    if (id) setSelected(id);
  };
  useEffect(() => {
    if (step === "remember") {
      storeStartFlag(START_WAITED);
      setSelected(null);
      setWelcome(null);
    } else if (step === "open") openStart();
    else if (step === "welcome" && online && welcome === null) {
      let current = true;
      request({ t: "get_rules" }).then(
        (r) => {
          if (!current || r.t !== "rules") return;
          if (r.welcome === "") openStart();
          else setWelcome(r.welcome);
        },
        () => {}, // still owed: asked again at the next opening
      );
      return () => {
        current = false;
      };
    }
    // `request` and the two helpers are new on every render; left out on purpose.
  }, [step, online, view.server_id]);

  // A selection whose channel was deleted falls back to the member list.
  const channel = snap?.channels.find((c) => c.id === selected) ?? null;
  // While the settings page covers it, no channel is shown (not read, and its
  // mentions still notify).
  const shownId = pageShown ? null : (channel?.id ?? null);
  const onShownRef = useRef(onShown);
  onShownRef.current = onShown;
  useEffect(() => onShownRef.current(shownId), [shownId]);

  // "Read up to" per channel, on this device. The open channel counts as
  // read as far as it is loaded.
  const [read, setRead] = useState<Record<string, number>>(() => readLastRead(view.server_id));
  useEffect(() => setRead(readLastRead(view.server_id)), [view.server_id]);
  const channelIds = snap?.channels.map((c) => c.id);
  const onRead = (channelId: string, seq: number) => {
    setRead((cur) => {
      const next = markRead(cur, channelId, seq, channelIds);
      if (next !== cur) {
        try {
          localStorage.setItem(lastReadKey(view.server_id), JSON.stringify(next));
        } catch {
          /* ignore */
        }
      }
      return next;
    });
  };
  const unread = useMemo(() => {
    const u = unreadChannels(snap?.text_heads ?? [], read);
    if (selected !== null) u.delete(selected);
    return u;
  }, [snap?.text_heads, read, selected]);
  // Unread mentions: what the tree shows (the mute switches take a kind
  // out), and the report to the server that the open channel is read.
  const switches = useMentionSwitches();
  const mentionPrefs = useMemo(() => readMentionPrefs(view.server_id), [view.server_id, switches]);
  const heads = snap?.mentions;
  const mentionCounts = useMemo(() => {
    const out: Record<string, number> = {};
    for (const h of heads ?? []) {
      const n = shownCount(h, mentionPrefs);
      if (n > 0) out[h.channel_id] = n;
    }
    return out;
  }, [heads, mentionPrefs]);
  // The open channel is read as far as the read mark goes: the server
  // forgets my mentions up to there (muted or not: read is read). A
  // failure is silent; the next change of the mark, the count or the
  // focus tries again.
  const openHead = shownId !== null ? heads?.find((h) => h.channel_id === shownId) : undefined;
  const readUpto = shownId !== null && channel?.kind !== "forum" ? (read[shownId] ?? 0) : 0;
  const headKey = openHead ? `${openHead.direct}:${openHead.broad}` : null;
  const reported = useRef("");
  const serverId = view.server_id;
  // Only while the window has the focus: a mention that arrives while I
  // am away keeps its mark until I am back, also in the open channel.
  const [focused, setFocused] = useState(() => document.hasFocus());
  useEffect(() => {
    const on = () => setFocused(true);
    const off = () => setFocused(false);
    window.addEventListener("focus", on);
    window.addEventListener("blur", off);
    return () => {
      window.removeEventListener("focus", on);
      window.removeEventListener("blur", off);
    };
  }, []);
  useEffect(() => {
    if (!focused || !online || shownId === null || headKey === null || readUpto <= 0) return;
    const key = `${shownId}:${readUpto}:${headKey}`;
    if (reported.current === key) return;
    reported.current = key;
    call<ServerMsg>("sg_request", { serverId, msg: { t: "mentions_read", channel_id: shownId, upto: readUpto } satisfies ClientMsg }).catch(() => {
      if (reported.current === key) reported.current = "";
    });
  }, [focused, online, shownId, headKey, readUpto, serverId, call]);
  // The member column next to an open channel. In a wide window it stands
  // beside the text and the choice is kept on this device; in a narrow one
  // it lies over the text, only on request, and goes with the channel.
  const [colStored, setColStored] = useState(() => {
    try {
      return columnOpen(localStorage.getItem(COLUMN_KEY));
    } catch {
      return true;
    }
  });
  const [narrow, setNarrow] = useState(() => window.matchMedia(NARROW_QUERY).matches);
  useEffect(() => {
    const mq = window.matchMedia(NARROW_QUERY);
    const on = () => setNarrow(mq.matches);
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, []);
  const [colNarrowOpen, setColNarrowOpen] = useState(false);
  useEffect(() => setColNarrowOpen(false), [shownId]);
  // A forum channel's pane already is the member list.
  const colFor = snap && channel && channel.kind !== "forum" ? channel : null;
  const colShown = colFor !== null && columnShown(narrow, colStored, colNarrowOpen);
  const toggleCol = () => {
    if (narrow) {
      setColNarrowOpen((o) => !o);
      return;
    }
    const next = !colStored;
    setColStored(next);
    try {
      if (next) localStorage.removeItem(COLUMN_KEY);
      else localStorage.setItem(COLUMN_KEY, "0");
    } catch {
      /* ignore */
    }
  };
  const category = channel ? snap?.categories.find((c) => c.id === channel.category_id) : undefined;

  let right: JSX.Element;
  // Offline with a text or voice-chat channel open: the notice goes above
  // the channel, which stays, so nothing typed or attached is lost.
  const keepChannel = !online && !!snap && !!channel && channel.kind !== "forum";
  if (!online && !keepChannel) {
    right = <ConnNotice view={view} call={call} />;
  } else if (!snap) {
    right = <div className="sg-dim">Lade …</div>;
  } else if (channel) {
    right = (
      <>
        {!online && <ConnNotice view={view} call={call} />}
        <div className="sg-ttl">
          <b className="sg-ttlname">
            <ChannelIcon kind={channel.kind} />
            <bdi>{channel.name}</bdi>
          </b>
          <span className="sg-mono sg-dim sg-ttlkind">
            {channel.kind === "voice" ? "Chat des Funkkanals" : kindLabel(channel.kind)} · <bdi>{category?.name ?? ""}</bdi>
          </span>
          {colFor !== null && (
            <button type="button" className={`btn alt sm sg-tog sg-colbtn${colShown ? " on" : ""}`} aria-pressed={colShown} title={COLUMN_TITLE} onClick={toggleCol}>
              Mitglieder <i>{colShown ? "AN" : "AUS"}</i>
            </button>
          )}
        </div>
        {channel.kind === "forum" ? (
          <>
            <div className="sg-notice">{COMING}</div>
            <MemberList snapshot={snap} me={view.user_id} onBlock={onBlock} confirmed={confirmed} onConfirm={onConfirm} request={online ? request : undefined} />
          </>
        ) : (
          <TextView
            key={channel.id}
            serverId={view.server_id}
            channel={channel}
            snapshot={snap}
            me={view.user_id}
            perms={perms}
            online={online}
            call={call}
            state={texts[channel.id]}
            dispatch={textDispatch}
            onRead={(seq) => onRead(channel.id, seq)}
            onOpenChannel={(id) => setSelected(id)}
            unreadFrom={unreadMark(snap.text_heads, read, channel.id)}
            mentionMute={mentionPrefs}
          />
        )}
      </>
    );
  } else {
    right = <MemberList snapshot={snap} me={view.user_id} onBlock={onBlock} confirmed={confirmed} onConfirm={onConfirm} request={online ? request : undefined} />;
  }

  return (
    <div ref={root} className="sg-view">
      <div className="sg-status">
        <span>
          Server <b>
            <bdi>{hostOf(view.url)}</bdi>
          </b>
        </span>
        <span>
          Online <b>{snap && online && !waiting ? snap.members.filter((m) => m.online).length : "–"}</b>
        </span>
        <span>
          {/* No role is guessed until the own member row is known. */}
          Ich <b>{me ? <bdi>{me.name}</bdi> : "…"}</b>
          {me && snap && !waiting && (
            <>
              {" "}
              · <bdi>{topRole(snap, me)?.name ?? "Mitglied"}</bdi>
            </>
          )}
        </span>
        <span className="sg-statusend">
          <ServerMenu
            view={view}
            vault={vault}
            perms={perms}
            call={call}
            request={request}
            onError={setMenuErr}
            onSettings={onSettings}
            serverSettingsOpen={pageShown}
            onServerSettings={() => (pageShown ? setCloseAsk((n) => n + 1) : setSettingsOpen(true))}
            greeting={step === "welcome"}
          />
        </span>
      </div>
      {(!view.saved || menuErr || (snap?.consent_due != null && !waiting)) && (
        <div className="sg-notices">
          {snap?.consent_due != null && !waiting && (
            <div className="sg-notice warn">
              <span>{consentDueText(snap.consent_due)}</span>{" "}
              <button type="button" className="btn alt sm" onClick={() => setReadingRules(true)}>
                Regeln lesen
              </button>
            </div>
          )}
          {!view.saved && (
            <UnsavedNotice
              exportSlot={
                <button type="button" className="btn alt sm" onClick={() => setExporting(true)}>
                  Identität exportieren
                </button>
              }
            />
          )}
          <ErrorLine code={menuErr} />
        </div>
      )}
      {snap && waiting ? (
        <div className="sg-main">
          <div className="sg-right">
            {!online && <ConnNotice view={view} call={call} />}
            <AdmissionPage serverId={view.server_id} serverName={view.server_name} snapshot={snap} request={request} call={call} online={online} onLeave={() => setLeaving(true)} />
          </div>
        </div>
      ) : pageShown && snap ? (
        <div className="sg-main">
          <SettingsPage view={view} snapshot={snap} me={view.user_id} request={request} call={call} closeAsk={closeAsk}
            guard={guard}
            onClose={() => setSettingsOpen(false)}
          />
        </div>
      ) : (
        <div className="sg-main">
          <ChannelTree
            tree={tree}
            loaded={snap !== null}
            canManage={online && (perms & PERM.MANAGE_CHANNELS) !== 0}
            perms={online ? perms : 0}
            selected={channel?.id ?? null}
            unread={unread}
            mentions={mentionCounts}
            onSelect={(id) => {
              setMenuErr(null);
              setSelected((s) => (s === id ? null : id));
            }}
            snapshot={snap}
            funk={funk}
            sending={sending}
            unlisted={unlisted}
            onVoice={(id) => {
              setMenuErr(null);
              onVoice(id);
            }}
            me={view.user_id}
            onPeerVolume={onPeerVolume}
            onCommander={(userId, on) => call<void>("sg_voice_commander", { serverId: view.server_id, userId, on })}
            onBlock={(userId, on) => call<void>("sg_whisper_block", { serverId: view.server_id, userId, on })}
            onRules={snap && showRulesLine(snap, view.user_id) ? () => setReadingRules(true) : undefined}
            rulesDue={snap?.consent_due != null}
            request={request}
          />
          <div className="sg-right">{right}</div>
          {snap && colFor !== null && colShown && (
            <MemberColumn
              key={colFor.id}
              snapshot={snap}
              me={view.user_id}
              channel={colFor}
              onBlock={onBlock}
              confirmed={confirmed}
              onConfirm={onConfirm}
              request={online ? request : undefined}
              online={online}
              viewersRev={viewersRev[colFor.id] ?? 0}
              onClose={toggleCol}
            />
          )}
        </div>
      )}
      <div className="encfoot">{encFooterText(funkInE2e(funk, view.server_id))}</div>
      {snap && step === "welcome" && welcome !== null && <WelcomeDialog serverName={view.server_name} welcome={welcome} snapshot={snap} call={call} onClose={openStart} />}
      {leaving && <LeaveDialog view={view} call={call} localOnly={false} onExport={() => setExporting(true)} onClose={() => setLeaving(false)} />}
      {exporting && <ExportDialog view={view} call={call} onClose={() => setExporting(false)} />}
      {readingRules && snap && <RulesDialog snapshot={snap} request={request} call={call} onClose={() => setReadingRules(false)} />}
    </div>
  );
}
