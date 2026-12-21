// Connection notice for one server and the unsaved-identity warning. Both are
// meant to be reused by the real server view (Task 12).

import { useState, type ReactNode } from "react";
import { errorText, type ServerView } from "../lib/singularity";
import { ErrorLine, asCode, type Call } from "./common";

/** State line for a server that is not online. `stopped` and `offline` offer
 *  a reconnect; `cert_changed` only names the state (the confirmation lives in
 *  the server view). Renders nothing while online. */
export function ConnNotice({ view, call }: { view: ServerView; call: Call }) {
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const c = view.conn;
  if (c.state === "online") return null;

  const reconnect = async () => {
    setWorking(true);
    setErr(null);
    try {
      await call("sg_reconnect", { serverId: view.server_id });
    } catch (e) {
      setErr(asCode(e));
    } finally {
      setWorking(false);
    }
  };

  let text: string;
  switch (c.state) {
    case "connecting":
      text = "Verbinde mit dem Server …";
      break;
    case "offline":
      text = errorText("offline");
      break;
    case "stopped":
      text = errorText(c.code);
      break;
    case "cert_changed":
      text = errorText("cert-changed");
      break;
  }
  const canReconnect = c.state === "offline" || c.state === "stopped";

  return (
    <div className={`sg-notice ${c.state === "connecting" ? "" : "warn"}`}>
      <div>{text}</div>
      {canReconnect && (
        <button type="button" className="btn alt sm" onClick={reconnect} disabled={working}>
          Neu verbinden
        </button>
      )}
      <ErrorLine code={err} />
    </div>
  );
}

/** Persistent warning for a server whose identity could not be written to the
 *  vault (`saved === false`). `exportSlot` is where the export button goes
 *  (Task 12). */
export function UnsavedNotice({ exportSlot }: { exportSlot?: ReactNode }) {
  return (
    <div className="sg-notice bad" role="alert">
      <div>Diese Identität konnte nicht gespeichert werden. Exportiere sie jetzt, sonst ist sie nach dem Beenden weg.</div>
      {exportSlot}
    </div>
  );
}
