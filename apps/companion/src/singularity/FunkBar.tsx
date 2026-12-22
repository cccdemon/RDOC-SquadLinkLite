// The "Im Funk" bar under every tab while I am in a voice channel: where I am
// and over which path, mute / deafen / hold-to-talk / leave, and below it the
// line-quality warning and the encryption-mode notices. Also the per-person
// volume dialog of Funk.
//
// Mute, deafen and the transmit intent are the app's own state (App.tsx owns
// them for the mesh as well); the bar only shows and drives them.

import { useState, type PointerEvent as ReactPointerEvent } from "react";
import { clampPeerVol, funkStatusLabel, modeMismatchText, parsePeerVol, peerVolKey, unlistedNotice, type Funk } from "../lib/singularity";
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
}

export function FunkBar(props: {
  funk: Funk;
  channelName: string;
  /** The channel's flag in the server snapshot (may differ from `funk.e2e`). */
  channelE2e: boolean | undefined;
  /** Peers my client has in the channel that the server has long not shown. */
  unlistedCount: number;
  serverName: string;
  audio: FunkAudio;
  onLeave(): void;
  onDismissNotice(index: number): void;
}) {
  const { funk, audio } = props;
  const status = funkStatusLabel(funk);
  // Same three states as the mesh PTT button: idle, sending, latched.
  const latched = !audio.micMuted && audio.latched;
  const mismatch = modeMismatchText(funk.e2e, props.channelE2e);
  const live = !audio.micMuted && audio.transmitting;
  const unlisted = unlistedNotice(props.unlistedCount, funk.e2e);

  return (
    <section className="sg-funkbar" aria-label="Funk">
      <div className="sg-funkrow">
        <div className="sg-funkwhere">
          Im Funk: <b><bdi>{props.channelName}</bdi></b>
          {funk.e2e === true && <span className="sg-kind sg-e2e sg-funke2e">E2E</span>} · <bdi>{props.serverName}</bdi> ·{" "}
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
            className={`btn sm sg-talk${live ? " live" : ""}${latched ? " latched" : ""}`}
            aria-pressed={live}
            title={latched ? "Klicken oder Taste drücken zum Beenden" : "Halten zum Sprechen · lang drücken = Dauersenden"}
            disabled={audio.micMuted || funk.state !== "in"}
            onPointerDown={audio.pttDown}
            onPointerUp={audio.pttUp}
            onPointerCancel={audio.pttUp}
            onPointerLeave={audio.pttUp}
            onContextMenu={(e) => e.preventDefault()}
          >
            {latched ? "DAUERSENDEN" : live ? "SENDET" : "Sprechen"}
          </button>
          <button type="button" className="btn sm" onClick={props.onLeave}>
            Verlassen
          </button>
        </div>
      </div>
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
