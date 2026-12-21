// Connection notice for one server (it replaces the right pane of the server
// view while the server is not online) and the unsaved-identity warning.

import { useState, type ReactNode } from "react";
import { errorText, type ServerView } from "../lib/singularity";
import { ErrorLine, asCode, groupHex, type Call } from "./common";

const SUPERSEDED = "Diese Identität ist auf einem anderen Gerät angemeldet.";
const CERT_WARNING = "Das Zertifikat dieses Servers hat sich geändert. Bestätige nur, wenn der Betreiber das angekündigt hat.";

/** One shell command behind a button: running flag and the error it left. */
function useAction(call: Call) {
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const run = async (cmd: string, args: Record<string, unknown>) => {
    setWorking(true);
    setErr(null);
    try {
      await call(cmd, args);
    } catch (e) {
      setErr(asCode(e));
    } finally {
      setWorking(false);
    }
  };
  return { err, working, run };
}

/** State notice for a server that is not online. Renders nothing while online.
 *  - connecting: a neutral line
 *  - offline: the retry line and `Neu verbinden`
 *  - stopped: the reason and `Neu verbinden`; after leaving only
 *    `Aus der Liste entfernen`
 *  - cert_changed: both fingerprints and the explicit confirmation */
export function ConnNotice({ view, call }: { view: ServerView; call: Call }) {
  const { err, working, run } = useAction(call);
  const c = view.conn;
  if (c.state === "online") return null;
  if (c.state === "cert_changed") return <CertChanged view={view} expected={c.expected} presented={c.presented} call={call} />;

  const id = { serverId: view.server_id };
  const reconnect = (
    <button type="button" className="btn alt sm" onClick={() => run("sg_reconnect", id)} disabled={working}>
      Neu verbinden
    </button>
  );

  let body: ReactNode;
  switch (c.state) {
    case "connecting":
      body = <div>Verbinde …</div>;
      break;
    case "offline":
      body = (
        <>
          <div>Keine Verbindung, neuer Versuch läuft.</div>
          {reconnect}
        </>
      );
      break;
    case "stopped":
      body =
        c.code === "left" ? (
          <>
            <div>{errorText("left")}</div>
            <button type="button" className="btn alt sm" onClick={() => run("sg_remove_local", id)} disabled={working}>
              Aus der Liste entfernen
            </button>
          </>
        ) : (
          <>
            <div>{errorText(c.code)}</div>
            {c.code === "superseded" && <div>{SUPERSEDED}</div>}
            {reconnect}
          </>
        );
      break;
  }

  return (
    <div className={`sg-notice ${c.state === "connecting" ? "" : "warn"}`} role="status">
      {body}
      <ErrorLine code={err} />
    </div>
  );
}

/** The certificate changed since it was pinned. Nothing is focused, and
 *  confirming is a plain button outside any form: Enter never re-pins. */
function CertChanged(props: { view: ServerView; expected: string; presented: string; call: Call }) {
  const { view, expected, presented, call } = props;
  const { err, working, run } = useAction(call);
  const [askRemove, setAskRemove] = useState(false);
  const id = view.server_id;
  return (
    <div className="sg-notice bad" role="alert">
      <div>{CERT_WARNING}</div>
      <div className="sg-fpgrid">
        <span className="sg-dim">Bisher</span>
        <span className="sg-fp">{expected ? groupHex(expected) : "kein gespeicherter Fingerabdruck"}</span>
        <span className="sg-dim">Jetzt</span>
        <span className="sg-fp">{groupHex(presented)}</span>
      </div>
      {askRemove ? (
        <div className="sg-btnrow">
          <span>Deine Identität für diesen Server wird auf diesem Gerät gelöscht.</span>
          <button type="button" className="btn sm sg-danger" onClick={() => run("sg_remove_local", { serverId: id })} disabled={working}>
            Entfernen
          </button>
          <button type="button" className="sg-link" onClick={() => setAskRemove(false)}>
            Abbrechen
          </button>
        </div>
      ) : (
        <div className="sg-btnrow">
          <button
            type="button"
            className="btn primary sm"
            onClick={() => run("sg_accept_cert", { serverId: id, sha256: presented })}
            disabled={working}
          >
            Neues Zertifikat bestätigen
          </button>
          <button type="button" className="btn sm sg-danger" onClick={() => setAskRemove(true)} disabled={working}>
            Server entfernen
          </button>
        </div>
      )}
      <ErrorLine code={err} />
    </div>
  );
}

/** Persistent warning for a server whose identity could not be written to the
 *  vault (`saved === false`). `exportSlot` holds the export button. */
export function UnsavedNotice({ exportSlot }: { exportSlot?: ReactNode }) {
  return (
    <div className="sg-notice bad" role="alert">
      <div>Diese Identität konnte nicht gespeichert werden. Exportiere sie jetzt, sonst ist sie nach dem Beenden weg.</div>
      {exportSlot}
    </div>
  );
}
