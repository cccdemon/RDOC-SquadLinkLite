// The "Im Funk" bar under every tab while I am in a voice channel: where I am
// and over which path, mute / deafen / hold-to-talk / leave, and below it the
// line-quality warning and the encryption-mode notices.
//
// Mute and deafen are the app's own state (App.tsx owns them for the mesh as
// well); the bar only shows and toggles them.

import { useEffect, useState, type PointerEvent as ReactPointerEvent } from "react";
import { funkStatusLabel, type Funk } from "../lib/singularity";

export interface FunkAudio {
  micMuted: boolean;
  deafened: boolean;
  toggleMic(): void;
  toggleDeaf(): void;
  transmitting: boolean;
  pttDown(e: ReactPointerEvent): void;
  pttUp(e: ReactPointerEvent): void;
}

export function FunkBar(props: {
  funk: Funk;
  channelName: string;
  serverName: string;
  audio: FunkAudio;
  onLeave(): void;
  onDismissNotice(index: number): void;
}) {
  const { funk, audio } = props;
  // The shell reports transmit state for the mesh only; a press on this
  // button is shown right away.
  const [held, setHeld] = useState(false);
  // Muting stops transmitting (App's toggleMic) and disables the button, so
  // its pointer-up never arrives.
  useEffect(() => {
    if (audio.micMuted) setHeld(false);
  }, [audio.micMuted]);
  const live = !audio.micMuted && (held || audio.transmitting);
  const status = funkStatusLabel(funk);

  const down = (e: ReactPointerEvent) => {
    if (audio.micMuted) return;
    setHeld(true);
    audio.pttDown(e);
  };
  const up = (e: ReactPointerEvent) => {
    if (!held) return;
    setHeld(false);
    audio.pttUp(e);
  };

  return (
    <section className="sg-funkbar" aria-label="Funk">
      <div className="sg-funkrow">
        <div className="sg-funkwhere">
          Im Funk: <b><bdi>{props.channelName}</bdi></b> · <bdi>{props.serverName}</bdi> ·{" "}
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
            className={`btn sm sg-talk${live ? " live" : ""}`}
            aria-pressed={live}
            disabled={audio.micMuted}
            onPointerDown={down}
            onPointerUp={up}
            onPointerCancel={up}
            onPointerLeave={up}
          >
            Sprechen{live && <i> SENDET</i>}
          </button>
          <button type="button" className="btn sm" onClick={props.onLeave}>
            Verlassen
          </button>
        </div>
      </div>
      {funk.lossBad && <div className="sg-notice warn">Leitung reicht nicht, Stimmen setzen aus.</div>}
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
