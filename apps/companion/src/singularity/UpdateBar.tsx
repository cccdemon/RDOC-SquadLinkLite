// The beta's own update: a bar over every tab and a line in the settings.
// Nothing is downloaded or installed without a click.

import { useCallback, useEffect, useReducer } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { BETA } from "../lib/channel";
import { CHECK_EVERY_MS, IN_VOICE, NO_UPDATE, offerTitle, protoWarning, updateReducer, type Offer, type UpdateState } from "../lib/update";
import { mdToText } from "../lib/version";
import { asCode } from "./common";

export interface BetaUpdate {
  state: UpdateState;
  check(): void;
  install(): void;
  later(): void;
}

/** Asks at the start and every six hours; does nothing in the released app. */
export function useBetaUpdate(): BetaUpdate {
  const [state, dispatch] = useReducer(updateReducer, NO_UPDATE);
  const ask = useCallback((manual: boolean) => {
    dispatch({ t: "check", manual });
    invoke<Offer | null>("beta_check")
      .then((offer) => dispatch({ t: "checked", manual, offer }))
      .catch(() => dispatch({ t: "check-failed", manual }));
  }, []);
  useEffect(() => {
    if (!BETA) return;
    ask(false);
    const timer = window.setInterval(() => ask(false), CHECK_EVERY_MS);
    const off = listen<number>("beta-progress", (e) => dispatch({ t: "progress", percent: e.payload }));
    return () => {
      window.clearInterval(timer);
      off.then((f) => f()).catch(() => {});
    };
  }, [ask]);
  const check = useCallback(() => ask(true), [ask]);
  const later = useCallback(() => dispatch({ t: "later" }), []);
  const version = state.offer?.version;
  const install = useCallback(() => {
    if (version === undefined) return;
    dispatch({ t: "install" });
    invoke("beta_install", { version }).catch((e: unknown) => {
      const code = asCode(e);
      dispatch({ t: "install-failed", code });
      // The offer is outdated: show what there is now.
      if (code === "changed" || code === "no-update") ask(false);
    });
  }, [version, ask]);
  return { state, check, install, later };
}

export function UpdateBar({ update, inVoice }: { update: BetaUpdate; inVoice: boolean }) {
  const { offer, hidden, percent, note } = update.state;
  if (!offer || (hidden && percent === null)) return null;
  const warning = protoWarning(offer);
  const notes = mdToText(offer.notes);
  return (
    <div className="sg-updatebar" role="status">
      <div className="sg-updatetext">
        <b>{offerTitle(offer)}</b>
        {warning && <div className="warn">{warning}</div>}
        {note && <div className="warn">{note}</div>}
        {notes && (
          <details>
            <summary>Was ist neu?</summary>
            <div className="updnotes">{notes}</div>
          </details>
        )}
      </div>
      {percent !== null ? (
        <span className="sg-updatewait">{percent < 100 ? `Lädt … ${percent} %` : "Startet neu …"}</span>
      ) : (
        <>
          <button type="button" className="btn sm" disabled={inVoice} title={inVoice ? IN_VOICE : undefined} onClick={update.install}>
            {inVoice ? IN_VOICE : "Jetzt aktualisieren"}
          </button>
          <button type="button" className="sg-link" onClick={update.later}>
            Später
          </button>
        </>
      )}
    </div>
  );
}

/** Version and "Nach Updates suchen", for the settings panel. */
export function UpdateSettings({ update, version }: { update: BetaUpdate; version: string }) {
  const { offer, note, checking, percent } = update.state;
  return (
    <>
      <label>Version</label>
      <div className="pttrow">
        <span className="pttcur">subraum beta {version}</span>
        <button type="button" className="btn sm" disabled={checking || percent !== null} onClick={update.check}>
          {checking ? "Suche …" : "Nach Updates suchen"}
        </button>
      </div>
      {(note || offer) && (
        <div className="sub2" role="status">
          {note ?? (offer ? offerTitle(offer) : "")}
        </div>
      )}
    </>
  );
}
