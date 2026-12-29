// "Add server" flow behind the "+" tab, in the three steps of the mockup:
//   1. invite link -> sg_prepare_join,
//      with the self-signed-certificate interstitial and identity import;
//   2. display name + the new identity's fingerprint, and the server
//      password if the server asks for one -> sg_join;
//   3. only on a server without owner: owner code -> claim_owner.
// Leaving before step 2 completed cancels the prepared join.
//
// Request discipline: every awaited call takes a ticket (`begin()`). Closing
// the dialog, unmounting it or starting a newer request invalidates older
// tickets; an answer for a dead ticket updates no state and stores no handle —
// a pending join it produced is cancelled on the spot, so a late answer can
// never block the server for the pending TTL.
//
// Passphrase and owner code live only in this component's state.

import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import {
  cleanName,
  errorPayload,
  errorText,
  parseServerLink,
  type ImportReport,
  type Prepared,
  type ServerLink,
} from "../lib/singularity";
import { START_JOINED, onboardingFlagKey, startFlagKey } from "../lib/onboarding";
import { ErrorLine, asCode, groupHex, type Call } from "./common";
import { BAD_SERVER_LINK } from "./useServerMode";

type Step = "link" | "cert" | "import-pass" | "import-replace" | "who" | "owner";

/** sg_join errors after which the shell has dropped the prepared join. */
function dropsPending(code: string): boolean {
  return (
    code === "join-expired" ||
    code === "too-many-attempts" ||
    code === "already-member" ||
    code === "server-id-changed" ||
    code === "protocol-mismatch" ||
    code === "bad-signature" ||
    code.startsWith("cert-changed:") ||
    code.startsWith("cert-untrusted:")
  );
}

/** Back to the text a user would paste, for prefilling from a deep link. */
export function linkToText(l: ServerLink): string {
  const host = l.url.replace(/^wss?:\/\//, "").replace(/\/ws$/, "");
  return `subraum://s/${host}/${l.invite}${l.certSha256 ? `?fp=${l.certSha256}` : ""}`;
}

/** The mesh display name from `sa.form`, as the starting value here. */
function meshName(): string {
  try {
    const s = localStorage.getItem("sa.form");
    const n = s ? (JSON.parse(s) as { name?: unknown }).name : "";
    return typeof n === "string" ? n.slice(0, 64) : "";
  } catch {
    return "";
  }
}

export function AddServerDialog(props: {
  call: Call;
  prefill: ServerLink | null;
  onJoined(serverId: string): void;
  onClose(): void;
}) {
  const { call } = props;
  const [step, setStep] = useState<Step>("link");
  const [linkText, setLinkText] = useState(props.prefill ? linkToText(props.prefill) : "");
  const [password, setPassword] = useState("");
  const [err, setErr] = useState<string | null>(null);
  // Errors of the identity-file import: the vault codes there mean the file.
  const [fileErr, setFileErr] = useState<string | null>(null);
  const [local, setLocal] = useState<string | null>(null);
  const [info, setInfo] = useState<string | null>(null);
  const [working, setWorking] = useState(false);

  const [cert, setCert] = useState<{ url: string; fp: string; invite: string } | null>(null);
  const [prepared, setPrepared] = useState<(Prepared & { url: string }) | null>(null);
  const [invite, setInvite] = useState("");
  const [name, setName] = useState(meshName);
  const [joinedId, setJoinedId] = useState<string | null>(null);
  const [ownerCode, setOwnerCode] = useState("");

  const [importName, setImportName] = useState("");
  const [importPass, setImportPass] = useState("");
  const [firstReport, setFirstReport] = useState<ImportReport | null>(null);

  const callRef = useRef(call);
  callRef.current = call;
  const fire = (cmd: string, args?: Record<string, unknown>) => {
    callRef.current(cmd, args).catch(() => {});
  };

  // Tickets: see the header comment.
  const mounted = useRef(true);
  const gen = useRef(0);
  const begin = () => ++gen.current;
  const live = (t: number) => mounted.current && gen.current === t;

  // The prepared join not yet consumed by sg_join.
  const pendingRef = useRef<number | null>(null);
  const cancelPending = () => {
    const p = pendingRef.current;
    pendingRef.current = null;
    if (p !== null) fire("sg_cancel_join", { pending: p });
  };
  // A file picked for import that the shell still remembers.
  const importHeld = useRef(false);
  const cancelImport = () => {
    if (!importHeld.current) return;
    importHeld.current = false;
    fire("sg_import_cancel");
  };

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      gen.current++;
      cancelPending();
      cancelImport();
    };
  }, []);

  const reset = () => {
    setErr(null);
    setFileErr(null);
    setLocal(null);
    setInfo(null);
  };

  const close = () => {
    gen.current++;
    cancelPending();
    cancelImport();
    setPassword("");
    setImportPass("");
    setOwnerCode("");
    setWorking(false);
    props.onClose();
  };

  // ---------------------------------------------------------------- step 1

  const prepare = async (url: string, fp: string | null, inv: string) => {
    const t = begin();
    setWorking(true);
    let p: Prepared;
    try {
      p = await call<Prepared>("sg_prepare_join", { url, certSha256: fp });
    } catch (e) {
      if (!live(t)) return;
      setWorking(false);
      const code = asCode(e);
      const presented = code.startsWith("cert-untrusted:") ? errorPayload(code) : null;
      if (presented) {
        setCert({ url, fp: presented, invite: inv });
        setStep("cert");
      } else {
        setErr(code);
        setStep("link");
      }
      return;
    }
    if (!live(t)) {
      // Closed or superseded meanwhile: nobody will use this join.
      fire("sg_cancel_join", { pending: p.pending });
      return;
    }
    setWorking(false);
    pendingRef.current = p.pending;
    setPrepared({ ...p, url });
    setInvite(inv);
    setCert(null);
    setStep("who");
  };

  const submitLink = async (e?: FormEvent) => {
    e?.preventDefault();
    if (working) return;
    reset();
    const l = parseServerLink(linkText);
    if (!l) {
      setLocal(BAD_SERVER_LINK);
      return;
    }
    // Same server after a refused invite or password: keep the prepared
    // identity (the shell restored the pending join) and just retry.
    if (prepared && prepared.url === l.url && pendingRef.current !== null) {
      setInvite(l.invite);
      setStep("who");
      return;
    }
    cancelPending();
    setPrepared(null);
    await prepare(l.url, l.certSha256, l.invite);
  };

  const trustCert = async () => {
    if (!cert || working) return;
    reset();
    await prepare(cert.url, cert.fp, cert.invite);
  };

  // ---------------------------------------------------------------- import

  const startImport = async () => {
    if (working) return;
    reset();
    cancelImport();
    const t = begin();
    let file: string | null;
    try {
      file = await call<string | null>("sg_import_pick");
    } catch (e) {
      if (live(t)) setFileErr(asCode(e));
      return;
    }
    if (file === null) return;
    if (!live(t)) {
      fire("sg_import_cancel");
      return;
    }
    importHeld.current = true;
    setImportName(file);
    setImportPass("");
    setFirstReport(null);
    setStep("import-pass");
  };

  const finishImport = (added: string[]) => {
    setImportPass("");
    setFirstReport(null);
    if (added.length > 0) {
      props.onJoined(added[0]);
      return;
    }
    setStep("link");
    setInfo("Es wurde keine Identität importiert.");
  };

  const leaveImport = () => {
    cancelImport();
    reset();
    setImportPass("");
    setFirstReport(null);
    setStep("link");
  };

  const submitImport = async (e?: FormEvent) => {
    e?.preventDefault();
    if (working) return;
    reset();
    const t = begin();
    setWorking(true);
    let r: ImportReport;
    try {
      r = await call<ImportReport>("sg_import", { passphrase: importPass, replace: false });
    } catch (e2) {
      if (!live(t)) return;
      setWorking(false);
      const code = asCode(e2);
      if (code !== "busy") setImportPass("");
      setFileErr(code);
      return;
    }
    // A dead ticket returns before touching `importHeld`: unmount/close
    // already released this file, and a newer pick may own the flag now.
    if (!live(t)) return;
    // With conflicts the shell keeps the file for the replace call.
    if (r.conflicts.length === 0) importHeld.current = false;
    setWorking(false);
    if (r.conflicts.length > 0) {
      setFirstReport(r);
      setStep("import-replace");
    } else {
      finishImport(r.added);
    }
  };

  const replaceImport = async () => {
    if (working) return;
    reset();
    const t = begin();
    setWorking(true);
    let r: ImportReport;
    try {
      r = await call<ImportReport>("sg_import", { passphrase: importPass, replace: true });
    } catch (e) {
      if (!live(t)) return;
      setWorking(false);
      setFileErr(asCode(e));
      return;
    }
    if (!live(t)) return; // see submitImport: a newer pick may own the flag
    importHeld.current = false; // the shell forgets the file after a replace
    setWorking(false);
    finishImport([...(firstReport?.added ?? []), ...r.added]);
  };

  const keepImport = () => {
    cancelImport();
    finishImport(firstReport?.added ?? []);
  };

  // ---------------------------------------------------------------- step 2

  const joined = (id: string, hasOwner: boolean) => {
    // The page "Kanäle & Rollen" opens once after this first join.
    try {
      localStorage.setItem(onboardingFlagKey(id), "pending");
      // And the welcome is shown and the start channel opened, once.
      localStorage.setItem(startFlagKey(id), START_JOINED);
    } catch {
      /* ignore */
    }
    setPassword("");
    setJoinedId(id);
    if (!hasOwner) setStep("owner");
    else props.onJoined(id);
  };

  const submitJoin = async (e?: FormEvent) => {
    e?.preventDefault();
    if (working || !prepared) return;
    reset();
    const clean = cleanName(name);
    if (!clean) {
      setLocal(errorText("invalid-name"));
      return;
    }
    const { pending, server_id, has_owner } = prepared;
    const t = begin();
    setWorking(true);
    try {
      const id = await call<string>("sg_join", { pending, invite, password: password === "" ? null : password, name: clean });
      pendingRef.current = null;
      if (!live(t)) return; // a member now; the server's tab appears anyway
      setWorking(false);
      joined(id, has_owner);
    } catch (e2) {
      const code = asCode(e2);
      if (code === "vault-io") {
        // Registered and connected; only the vault write failed. The entry
        // runs unsaved and its tab warns about it — the join itself is done.
        pendingRef.current = null;
        if (!live(t)) return;
        setWorking(false);
        joined(server_id, has_owner);
        return;
      }
      if (!live(t)) {
        // The shell may have restored the pending join; nobody will use it.
        // Forget it here too, or re-submitting the same URL would jump to
        // step 2 with a handle that was just cancelled.
        fire("sg_cancel_join", { pending });
        if (pendingRef.current === pending) {
          pendingRef.current = null;
          if (mounted.current) setPrepared(null);
        }
        return;
      }
      setWorking(false);
      const untrusted = code.startsWith("cert-untrusted:") ? errorPayload(code) : null;
      if (code === "bad-password") {
        // The pending join was restored by the shell: the field is right
        // here in step 2.
        setErr(code);
      } else if (code === "bad-invite") {
        // Restored as well: fix the link in step 1, keep the join.
        setErr(code);
        setStep("link");
      } else if (untrusted) {
        // The certificate is not trusted (any more): the same check as in
        // step 1. Trusting it prepares a fresh join; the name is kept.
        cancelPending();
        setPrepared(null);
        setCert({ url: prepared.url, fp: untrusted, invite });
        setStep("cert");
      } else if (dropsPending(code)) {
        cancelPending();
        setPrepared(null);
        setErr(code);
        setStep("link");
      } else {
        setErr(code);
      }
    }
  };

  // ---------------------------------------------------------------- step 3

  const submitOwner = async (e?: FormEvent) => {
    e?.preventDefault();
    if (working || !joinedId) return;
    reset();
    const code = ownerCode.trim();
    if (!code) {
      setLocal("Bitte gib den Besitzer-Code ein.");
      return;
    }
    const t = begin();
    setWorking(true);
    try {
      await call("sg_request", { serverId: joinedId, msg: { t: "claim_owner", code } });
    } catch (e2) {
      if (!live(t)) return;
      setWorking(false);
      setErr(asCode(e2));
      return;
    }
    if (!live(t)) return;
    setWorking(false);
    setOwnerCode("");
    props.onJoined(joinedId);
  };

  const skipOwner = () => {
    gen.current++;
    setWorking(false);
    setOwnerCode("");
    if (joinedId) props.onJoined(joinedId);
  };

  // ---------------------------------------------------------------- render

  const backToLink = () => {
    gen.current++;
    setWorking(false);
    reset();
    setStep("link");
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    switch (step) {
      case "link":
        close();
        break;
      case "cert":
      case "who":
        backToLink();
        break;
      case "import-pass":
        gen.current++;
        setWorking(false);
        leaveImport();
        break;
      case "import-replace":
        if (!working) keepImport();
        break;
      case "owner":
        skipOwner();
        break;
    }
  };

  const messages = (
    <>
      {local && <div className="err sg-err" role="alert">{local}</div>}
      <ErrorLine code={err} />
      <ErrorLine code={fileErr} file />
      {info && <div className="sg-hint" role="status">{info}</div>}
    </>
  );

  let body: JSX.Element;
  switch (step) {
    case "link":
      body = (
        <form onSubmit={submitLink}>
          <h4>1 · Server hinzufügen</h4>
          <label htmlFor="sg-add-link">Einladungslink</label>
          <input
            id="sg-add-link"
            className="mono"
            autoFocus
            spellCheck={false}
            autoComplete="off"
            placeholder="subraum://s/…"
            value={linkText}
            onChange={(e) => setLinkText(e.target.value)}
          />
          {messages}
          <button className="btn primary sg-wide" type="submit" disabled={working}>
            {working ? "Verbinde …" : "Verbinden"}
          </button>
          <div className="sg-row">
            <button type="button" className="sg-link" onClick={startImport} disabled={working}>
              Identität importieren
            </button>
            <button type="button" className="sg-link" onClick={close}>
              Abbrechen
            </button>
          </div>
        </form>
      );
      break;

    case "cert":
      // Trusting is the styled action, but never the default: focus starts on
      // "Abbrechen" and there is no form, so Enter only presses what has focus.
      body = (
        <div>
          <h4>Zertifikat prüfen</h4>
          <div className="sg-s sg-s0">Dieser Server benutzt ein selbst ausgestelltes Zertifikat.</div>
          <label>Fingerabdruck</label>
          <div className="sg-fp">{groupHex(cert?.fp ?? "")}</div>
          <div className="sg-s">Vergleiche ihn mit dem Fingerabdruck aus dem Server-Log.</div>
          {messages}
          <button className="btn primary sg-wide" type="button" onClick={trustCert} disabled={working}>
            {working ? "Verbinde …" : "Vertrauen und fortfahren"}
          </button>
          <div className="sg-row">
            <button type="button" className="sg-link" autoFocus onClick={backToLink}>
              Abbrechen
            </button>
          </div>
        </div>
      );
      break;

    case "import-pass":
      body = (
        <form onSubmit={submitImport}>
          <h4>Identität importieren</h4>
          <div className="sg-s sg-s0">
            Datei <span className="sg-mono">{importName}</span>
          </div>
          <label htmlFor="sg-imp-pass">Passphrase der Datei</label>
          <input
            id="sg-imp-pass"
            type="password"
            autoComplete="off"
            autoFocus
            value={importPass}
            onChange={(e) => setImportPass(e.target.value)}
          />
          {messages}
          <button className="btn primary sg-wide" type="submit" disabled={working || importPass === ""}>
            {working ? "Bitte warten …" : "Importieren"}
          </button>
          <div className="sg-row">
            <button
              type="button"
              className="sg-link"
              onClick={() => {
                gen.current++;
                setWorking(false);
                leaveImport();
              }}
            >
              Abbrechen
            </button>
          </div>
        </form>
      );
      break;

    case "import-replace":
      // Replacing overwrites keys: the safe "Behalten" has the focus.
      body = (
        <div>
          <h4>Vorhandene Identität ersetzen?</h4>
          <div className="sg-s sg-s0">
            Für {firstReport?.conflicts.length ?? 0} Server aus der Datei hast du hier schon eine Identität. Ersetzen
            überschreibt sie mit der aus der Datei.
          </div>
          {messages}
          <button className="btn primary sg-wide" type="button" onClick={replaceImport} disabled={working}>
            {working ? "Bitte warten …" : "Ersetzen"}
          </button>
          <div className="sg-row">
            <button type="button" className="sg-link" autoFocus onClick={keepImport} disabled={working}>
              Behalten
            </button>
          </div>
        </div>
      );
      break;

    case "who":
      body = (
        <form onSubmit={submitJoin}>
          <h4>2 · Wer bist du hier?</h4>
          <div className="sg-s sg-s0">
            Für <b className="sg-name">
              <bdi>{prepared?.server_name}</bdi>
            </b> wird eine neue Identität erzeugt.
          </div>
          <label htmlFor="sg-add-name">Anzeigename</label>
          <input id="sg-add-name" autoFocus autoComplete="off" maxLength={64} value={name} onChange={(e) => setName(e.target.value)} />
          <label htmlFor="sg-add-fp">Fingerabdruck</label>
          <input id="sg-add-fp" className="mono sg-fpin" readOnly value={prepared?.fingerprint ?? ""} />
          {/* Asked only when the server said it wants one. */}
          {prepared?.password_required && (
            <>
              <label htmlFor="sg-add-pw">Server-Passwort</label>
              <input id="sg-add-pw" type="password" autoComplete="off" value={password} onChange={(e) => setPassword(e.target.value)} />
              <div className="sg-s sg-s0">Dieser Server verlangt zusätzlich zur Einladung ein Passwort. Du bekommst es von dem, der dich eingeladen hat.</div>
            </>
          )}
          {messages}
          <button className="btn primary sg-wide" type="submit" disabled={working || (prepared?.password_required === true && password === "")}>
            {working ? "Trete bei …" : "Beitreten"}
          </button>
          <div className="sg-row">
            <button type="button" className="sg-link" onClick={backToLink} disabled={working}>
              Zurück
            </button>
            <button type="button" className="sg-link" onClick={close}>
              Abbrechen
            </button>
          </div>
        </form>
      );
      break;

    case "owner":
      body = (
        <form onSubmit={submitOwner}>
          <h4>3 · Dieser Server hat noch keinen Besitzer</h4>
          <div className="sg-s sg-s0">Wenn du diesen Server betreibst: Hol dir den Code auf dem Host mit „subraum-singularity owner-code“.</div>
          <label htmlFor="sg-add-owner">Besitzer-Code</label>
          <input
            id="sg-add-owner"
            className="mono"
            autoFocus
            autoComplete="off"
            spellCheck={false}
            maxLength={128}
            value={ownerCode}
            onChange={(e) => setOwnerCode(e.target.value)}
          />
          {messages}
          <button className="btn primary sg-wide" type="submit" disabled={working}>
            {working ? "Bitte warten …" : "Besitz übernehmen"}
          </button>
          <div className="sg-row">
            <button type="button" className="sg-link" onClick={skipOwner}>
              Überspringen, ich bin nur Mitglied
            </button>
          </div>
        </form>
      );
      break;
  }

  return (
    <div className="sg-dlg" onKeyDown={onKey}>
      {body}
    </div>
  );
}
