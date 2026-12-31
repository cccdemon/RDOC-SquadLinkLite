// Passphrase dialog for the identity vault: create, unlock, change.
//
// The passphrase lives only in this component's state: it is never stored,
// never logged, and is cleared after every attempt that leaves the dialog and
// when the dialog unmounts (its state goes with it).

import { useState, type FormEvent, type KeyboardEvent } from "react";
import { errorText, type VaultStatus } from "../lib/singularity";
import { BETA } from "../lib/channel";
import { ErrorLine, asCode, isBusy, type Call } from "./common";

export type VaultMode = "create" | "unlock" | "change";

const MIN_LEN = 8;
const VAULT_FILE = "identities.vault";

/** Errors that mean the file itself cannot be used. No action of this dialog
 *  may write the file then. */
function isDamaged(code: string | null): boolean {
  return code === "vault-corrupt" || code === "vault-newer";
}

export function VaultDialog(props: {
  mode: VaultMode;
  status: VaultStatus;
  call: Call;
  /** An error that happened before the dialog opened (e.g. the silent unlock). */
  initialError?: string | null;
  onDone(): void;
  onCancel?(): void;
}) {
  const { mode, status, call } = props;
  const [pass, setPass] = useState("");
  const [pass2, setPass2] = useState("");
  const [old, setOld] = useState("");
  const [remember, setRemember] = useState(mode === "unlock" ? status.remembered : false);
  const [err, setErr] = useState<string | null>(props.initialError ?? null);
  const [local, setLocal] = useState<string | null>(null);
  const [working, setWorking] = useState(false);

  const clear = () => {
    setPass("");
    setPass2("");
    setOld("");
  };
  const damaged = isDamaged(err);

  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (working || damaged) return;
    setLocal(null);
    setErr(null);
    // create and change: `pass` is the new passphrase, `pass2` its repetition.
    if (mode !== "unlock") {
      if ([...pass].length < MIN_LEN) {
        setLocal("Die Passphrase braucht mindestens 8 Zeichen.");
        return;
      }
      if (pass !== pass2) {
        setLocal("Die beiden Passphrasen stimmen nicht überein.");
        return;
      }
    }
    setWorking(true);
    try {
      if (mode === "create") {
        await call("sg_vault_create", { passphrase: pass, remember: status.remember_available && remember });
      } else if (mode === "unlock") {
        await call("sg_vault_unlock", { passphrase: pass, remember: status.remember_available && remember });
      } else {
        await call("sg_vault_change_passphrase", { old, new: pass });
      }
      clear();
      props.onDone();
    } catch (e2) {
      const code = asCode(e2);
      // A busy shell keeps what was typed; anything else starts over.
      if (!isBusy(code)) clear();
      setErr(code);
    } finally {
      setWorking(false);
    }
  };

  const cancel = () => {
    clear();
    props.onCancel?.();
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape" && props.onCancel) {
      e.preventDefault();
      cancel();
    }
  };

  const title = mode === "create" ? "Passphrase festlegen" : mode === "unlock" ? "Schlüsselbund entsperren" : "Passphrase ändern";
  const submitLabel = mode === "create" ? "Festlegen" : mode === "unlock" ? "Entsperren" : "Ändern";

  return (
    <form className="sg-dlg" onSubmit={submit} onKeyDown={onKey} aria-label={title}>
      <h4>{title}</h4>
      {mode === "create" && (
        <div className="sg-s sg-s0">Schützt deine Server-Identitäten. Ohne sie kommst du nicht mehr an deine Identitäten.</div>
      )}
      {mode === "unlock" && <div className="sg-s sg-s0">Deine Server-Identitäten sind mit einer Passphrase geschützt.</div>}

      {damaged ? (
        <>
          <div className="err sg-err" role="alert">{errorText(err!)}</div>
          <div className="sg-s">
            Die Datei <span className="sg-mono">{VAULT_FILE}</span> im Konfigurationsordner{" "}
            {BETA ? <span className="sg-mono">org.raumdock.subraum.beta</span> : "von subraum"} bleibt unverändert. Sichere sie, bevor du etwas daran änderst.{" "}
            {BETA
              ? "Verschiebst du sie an einen anderen Ort und startest die App neu, legst du neue Identitäten an und trittst den Servern neu bei."
              : "Der Mesh-Reiter funktioniert weiterhin."}
          </div>
        </>
      ) : (
        <>
          {mode === "change" && (
            <>
              <label htmlFor="sg-vault-old">Aktuelle Passphrase</label>
              <input
                id="sg-vault-old"
                type="password"
                autoComplete="off"
                autoFocus
                value={old}
                onChange={(e) => setOld(e.target.value)}
              />
            </>
          )}
          <label htmlFor="sg-vault-pass">{mode === "change" ? "Neue Passphrase" : "Passphrase"}</label>
          <input
            id="sg-vault-pass"
            type="password"
            autoComplete="off"
            autoFocus={mode !== "change"}
            value={pass}
            onChange={(e) => setPass(e.target.value)}
          />
          {mode !== "unlock" && (
            <>
              <label htmlFor="sg-vault-pass2">Passphrase wiederholen</label>
              <input id="sg-vault-pass2" type="password" autoComplete="off" value={pass2} onChange={(e) => setPass2(e.target.value)} />
            </>
          )}
          {mode !== "change" && status.remember_available && (
            <label className="sg-ck">
              <input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} /> Passphrase merken
            </label>
          )}
          {local && <div className="err sg-err" role="alert">{local}</div>}
          <ErrorLine code={err} />
          <button className="btn primary sg-wide" type="submit" disabled={working}>
            {working ? "Bitte warten …" : submitLabel}
          </button>
        </>
      )}
      {props.onCancel && (
        <button type="button" className="sg-link" onClick={cancel}>
          Abbrechen
        </button>
      )}
    </form>
  );
}
