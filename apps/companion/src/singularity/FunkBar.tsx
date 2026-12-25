// The "Im Funk" bar under every tab while I am in a voice channel: where I am
// and over which path, mute / deafen / hold-to-talk / leave, and below it the
// line-quality warning and the encryption-mode notices. Also the per-person
// volume dialog of Funk.
//
// Mute, deafen and the transmit intent are the app's own state (App.tsx owns
// them for the mesh as well); the bar only shows and drives them.

import { useState, type PointerEvent as ReactPointerEvent } from "react";
import {
  COMMAND_CIRCLE,
  COMMAND_SLOT,
  NOBODY_REACHABLE,
  STANDARD_BLOCKED_TEXT,
  TRUST_FAILED_TEXT,
  WHISPER_FOOTER,
  WHISPER_LISTS_MAX,
  SERVER_MUTED_TEXT,
  clampPeerVol,
  commanderLostText,
  funkStatusLabel,
  modeMismatchText,
  parsePeerVol,
  peerVolKey,
  E2E_MARK_TIP,
  STANDARD_MARK_TIP,
  holdTip,
  sendingLabel,
  talkLabel,
  targetUsers,
  targetCount,
  unlistedNotice,
  whisperLine,
  type Funk,
  type WhisperList,
} from "../lib/singularity";
import { Modal } from "./common";

export interface FunkAudio {
  micMuted: boolean;
  deafened: boolean;
  toggleMic(): void;
  toggleDeaf(): void;
  /** The transmit intent: held or latched, from the button or a global key. */
  transmitting: boolean;
  /** Latched ("Dauersenden"): keeps sending until the next press. */
  latched: boolean;
  pttDown(e: ReactPointerEvent): void;
  pttUp(e: ReactPointerEvent): void;
  /** Where the voice goes right now: null = nowhere, 0 = my channel,
   *  1..=8 a whisper list, 9 the command circle. One target at a time. */
  target: number | null;
  /** A whisper or commander hold button (or key) went down / up. */
  whisperDown(slot: number): void;
  whisperUp(slot: number): void;
}

/** A hold-to-talk button for one whisper target. It sends only while it
 *  reaches somebody; a whisper is never latched. */
function HoldButton(props: {
  label: string;
  slot: number;
  count: number;
  /** The names of who hears this target right now, for the tooltip. */
  heard: string[];
  sending: string | null;
  disabled: boolean;
  audio: FunkAudio;
}) {
  const { audio, slot } = props;
  const empty = props.count === 0;
  const up = () => audio.whisperUp(slot);
  return (
    <button
      type="button"
      className={`btn sm sg-talk sg-hold${props.sending ? " live" : ""}`}
      aria-pressed={props.sending !== null}
      title={empty ? NOBODY_REACHABLE : holdTip(props.heard)}
      disabled={props.disabled || empty}
      onPointerDown={() => audio.whisperDown(slot)}
      onPointerUp={up}
      onPointerCancel={up}
      onPointerLeave={up}
      onContextMenu={(e) => e.preventDefault()}
    >
      {props.sending ?? (
        <>
          <bdi>{props.label}</bdi> <i>{empty ? NOBODY_REACHABLE : props.count}</i>
        </>
      )}
    </button>
  );
}

export function FunkBar(props: {
  funk: Funk;
  channelName: string;
  /** The channel's flag in the server snapshot (may differ from `funk.e2e`). */
  channelE2e: boolean | undefined;
  /** Peers my client has in the channel that the server has long not shown. */
  unlistedCount: number;
  serverName: string;
  /** The chat of my voice channel: opens it, wherever the app is now. */
  onChat(): void;
  /** That chat is what the app shows right now. */
  chatOpen: boolean;
  /** It has messages I have not read. */
  chatUnread: boolean;
  audio: FunkAudio;
  /** My whisper lists on this server. */
  lists: WhisperList[];
  /** The channel list shows me as commander: the circle button exists. */
  commander: boolean;
  /** A moderator muted me: the server drops what I send. */
  serverMuted: boolean;
  nameOf(userId: string): string;
  /** Opens the list editor; null = a new list. */
  onEditList(slot: number | null): void;
  /** Opens the dialog for the command circle's talk key. */
  onEditCommandKey(): void;
  onLeave(): void;
  onDismissNotice(index: number): void;
  onDismissCommanderLost(): void;
  /** The per-server switch "Nur E2E senden". */
  e2eOnly: boolean;
  onToggleE2eOnly(): void;
  /** Sending into the channel is blocked by that switch until I agree. */
  channelBlocked: boolean;
  onAllowStandard(): void;
  /** The voice core has not confirmed the whisper setup shown here: the
   *  whisper buttons are off. `whisperFailed`: handing it over failed. */
  whisperOff: boolean;
  whisperFailed: boolean;
}) {
  const { funk, audio } = props;
  const status = funkStatusLabel(funk);
  // Same three states as the mesh PTT button: idle, sending, latched.
  const latched = !audio.micMuted && audio.latched;
  const mismatch = modeMismatchText(funk.e2e, props.channelE2e);
  // The main button shows the own channel only: while a whisper or
  // commander key is held the voice goes to that target and not here.
  const live = !audio.micMuted && audio.transmitting && (audio.target === 0 || audio.target === null);
  const unlisted = unlistedNotice(props.unlistedCount, funk.e2e);
  // Muted by a moderator: the server drops channel talk and every whisper,
  // so no control here pretends to send.
  const holdOff = audio.micMuted || funk.state !== "in" || props.whisperOff || props.serverMuted;
  const heard = (slot: number) => targetUsers(funk, slot).map(props.nameOf);
  const sendingTo = (slot: number) => (audio.target === slot && !props.serverMuted ? sendingLabel(slot, props.lists) : null);

  return (
    <section className="sg-funkbar" aria-label="Funk">
      <div className="sg-funkrow">
        <div className="sg-funkwhere">
          Im Funk: <b><bdi>{props.channelName}</bdi></b>
          {funk.e2e === true && (
            <span className="sg-kind sg-e2e sg-funke2e" title={E2E_MARK_TIP}>
              E2E
            </span>
          )}
          {funk.e2e === false && (
            <span className="sg-kind sg-std sg-funke2e" title={STANDARD_MARK_TIP}>
              STANDARD
            </span>
          )}{" "}
          · <bdi>{props.serverName}</bdi> ·{" "}
          <span className={`sg-mono sg-funkpath${status === "Unterbrochen" ? " bad" : status === "Rückfall" ? " warn" : ""}`}>{status}</span>
        </div>
        <div className="sg-btnrow">
          <button type="button" className={`btn sm sg-tog${audio.micMuted ? " on" : ""}`} aria-pressed={audio.micMuted} onClick={audio.toggleMic}>
            Mikro stumm <i>{audio.micMuted ? "AN" : "AUS"}</i>
          </button>
          <button type="button" className={`btn sm sg-tog${audio.deafened ? " on" : ""}`} aria-pressed={audio.deafened} onClick={audio.toggleDeaf}>
            Ton aus <i>{audio.deafened ? "AN" : "AUS"}</i>
          </button>
          <button
            type="button"
            className={`btn sm sg-talk${live && !props.serverMuted ? " live" : ""}${latched && !props.serverMuted ? " latched" : ""}`}
            aria-pressed={live && !props.serverMuted}
            title={
              props.serverMuted
                ? "Ein Moderator hat dich stummgeschaltet. Niemand hört dich, bis das aufgehoben wird."
                : latched
                  ? "Klicken oder Taste drücken zum Beenden"
                  : "Halten zum Sprechen · lang drücken = Dauersenden"
            }
            disabled={audio.micMuted || funk.state !== "in" || props.channelBlocked || props.serverMuted}
            onPointerDown={audio.pttDown}
            onPointerUp={audio.pttUp}
            onPointerCancel={audio.pttUp}
            onPointerLeave={audio.pttUp}
            onContextMenu={(e) => e.preventDefault()}
          >
            {talkLabel({ serverMuted: props.serverMuted, latched, live })}
          </button>
          <button
            type="button"
            className={`btn sm sg-tog${props.e2eOnly ? " on" : ""}`}
            aria-pressed={props.e2eOnly}
            title="In einen Kanal im Standard-Modus sendest du erst nach ausdrücklicher Bestätigung"
            onClick={props.onToggleE2eOnly}
          >
            Nur E2E senden <i>{props.e2eOnly ? "AN" : "AUS"}</i>
          </button>
          <button
            type="button"
            className={`btn sm sg-tog${props.chatOpen ? " on" : ""}`}
            title="Chat dieses Funkkanals öffnen"
            aria-label={`Chat von ${props.channelName}${props.chatUnread ? ", ungelesene Nachrichten" : ""}`}
            aria-pressed={props.chatOpen}
            onClick={props.onChat}
          >
            Chat{props.chatUnread ? " ●" : ""}
          </button>
          <button type="button" className="btn sm" onClick={props.onLeave}>
            Verlassen
          </button>
        </div>
      </div>
      <div className="sg-funkrow sg-whisperrow">
        <span className="sg-whisperlabel">Flüstern</span>
        <div className="sg-btnrow">
          {props.commander && (
            <span className="sg-holdgroup">
              <HoldButton
                label={`◆ ${COMMAND_CIRCLE}`}
                slot={COMMAND_SLOT}
                count={targetCount(funk, COMMAND_SLOT)}
                heard={heard(COMMAND_SLOT)}
                sending={sendingTo(COMMAND_SLOT)}
                disabled={holdOff}
                audio={audio}
              />
              <button type="button" className="sg-link" aria-label="Taste für den Führungskreis" title="Taste für den Führungskreis" onClick={props.onEditCommandKey}>
                Taste
              </button>
            </span>
          )}
          {props.lists.map((l) => (
            <span key={l.slot} className="sg-holdgroup">
              <HoldButton label={l.name} slot={l.slot} count={targetCount(funk, l.slot)} heard={heard(l.slot)} sending={sendingTo(l.slot)} disabled={holdOff} audio={audio} />
              <button type="button" className="sg-link" aria-label={`Liste ${l.name} bearbeiten`} title="Liste bearbeiten oder löschen" onClick={() => props.onEditList(l.slot)}>
                Bearbeiten
              </button>
            </span>
          ))}
          <button
            type="button"
            className="btn sm"
            title={props.lists.length >= WHISPER_LISTS_MAX ? "Höchstens acht Listen" : "Neue Flüsterliste"}
            aria-label="Neue Flüsterliste"
            disabled={props.lists.length >= WHISPER_LISTS_MAX}
            onClick={() => props.onEditList(null)}
          >
            + Flüsterliste
          </button>
        </div>
        <span className="sg-whisperhint">{WHISPER_FOOTER}</span>
      </div>
      {funk.whispers.map((w) => (
        <div key={`${w.userId}:${w.kind}`} className={`sg-whisperline${w.keyMissing && !w.active ? " warn" : ""}`} role="status">
          {whisperLine(props.nameOf(w.userId), w.kind, w.keyMissing && !w.active)}
        </div>
      ))}
      {props.serverMuted && (
        <div className="sg-notice warn" role="alert">
          {SERVER_MUTED_TEXT}
        </div>
      )}
      {funk.commanderLost && (
        <div className="sg-notice sg-notice-row warn" role="alert">
          <span>{commanderLostText(funk.commanderLost)}</span>
          <button type="button" className="sg-link" onClick={props.onDismissCommanderLost}>
            Schließen
          </button>
        </div>
      )}
      {props.channelBlocked && funk.state === "in" && funk.e2e === false && (
        <div className="sg-notice sg-notice-row warn" role="alert">
          <span>{STANDARD_BLOCKED_TEXT}</span>
          <button type="button" className="btn sm" onClick={props.onAllowStandard}>
            In diesem Kanal trotzdem senden
          </button>
        </div>
      )}
      {props.whisperFailed && funk.state === "in" && (
        <div className="sg-notice warn" role="alert">
          {TRUST_FAILED_TEXT}
        </div>
      )}
      {funk.lossBad && <div className="sg-notice warn">Leitung reicht nicht, Stimmen setzen aus.</div>}
      {mismatch && <div className="sg-notice warn" role="status">{mismatch}</div>}
      {unlisted && (
        <div className="sg-notice warn" role="alert">
          {unlisted}
        </div>
      )}
      {funk.notices.map((n, i) => (
        <div key={`${i}:${n}`} className="sg-notice sg-notice-row" role="status">
          <span>{n}</span>
          <button type="button" className="sg-link" onClick={() => props.onDismissNotice(i)}>
            Schließen
          </button>
        </div>
      ))}
    </section>
  );
}

/** The stored Funk volume of one person on one server (percent), or null. */
export function readPeerVol(serverId: string, userId: string): number | null {
  try {
    return parsePeerVol(localStorage.getItem(peerVolKey(serverId, userId)));
  } catch {
    return null;
  }
}

export function storePeerVol(serverId: string, userId: string, percent: number) {
  try {
    localStorage.setItem(peerVolKey(serverId, userId), String(clampPeerVol(percent)));
  } catch {
    /* ignore */
  }
}

/** "Lautstärke…" of one person in my voice channel: 0–200 %, applied while
 *  dragging. */
export function VolumeDialog(props: {
  serverId: string;
  userId: string;
  name: string;
  onChange(userId: string, percent: number): void;
  onClose(): void;
}) {
  const [v, setV] = useState(() => readPeerVol(props.serverId, props.userId) ?? 100);
  return (
    <Modal label="Lautstärke" onClose={props.onClose}>
      <h4>Lautstärke</h4>
      <div className="sg-s sg-s0">
        <b className="sg-name">
          <bdi>{props.name}</bdi>
        </b>
      </div>
      <div className="sg-volrow">
        <input
          type="range"
          min={0}
          max={200}
          value={v}
          aria-label="Lautstärke"
          autoFocus
          onChange={(e) => {
            const nv = clampPeerVol(Number(e.target.value));
            setV(nv);
            props.onChange(props.userId, nv);
          }}
        />
        <span className="sg-mono">{v}%</span>
      </div>
      <div className="sg-row">
        <button type="button" className="sg-link" onClick={props.onClose}>
          Schließen
        </button>
      </div>
    </Modal>
  );
}
