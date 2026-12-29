// The server menu (the gear in the status line) and the dialogs behind it:
// display name, server name, invites, owner code, identity export,
// passphrase change, "remember passphrase", leaving.
//
// Passphrases and the owner code live only in the dialog's state and go with
// it when it closes.

import { broadMuteKey, muteKey } from "../lib/notify";
import { readMentionPrefs, setMentionSwitch, useMentionSwitches } from "./mentionPrefs";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { interestsDue, onboardingFlagKey, waitingMember } from "../lib/onboarding";
import { InterestsPage, OnboardingDialog, RulesDialog } from "./Onboarding";
import { PERM, type ClientMsg, type ServerMsg, type ServerView, type VaultStatus } from "../lib/singularity";
import { ErrorLine, LOCAL_REMOVE_TEXT, Menu, Modal, NameDialog, asCode, isBusy, useAlive, type Call, type MenuItem } from "./common";
import { InvitesDialog } from "./InvitesDialog";
import { AuditDialog, BansDialog, PasswordDialog, RolesDialog } from "./Moderation";
import { VaultDialog } from "./VaultDialog";

type Request = (msg: ClientMsg) => Promise<ServerMsg>;

type Dialog = "rules" | "interests" | "onboarding" | "name" | "server-name" | "invites" | "password" | "roles" | "bans" | "audit" | "owner" | "export" | "passphrase" | "leave" | "remove-local";

const MIN_PASS = 8;
// Leaving is final in Part 1: the server answers every later login of this
// identity with `left`, so an export would not bring anyone back.
const LEAVE_TEXT =
  "Du verlässt diesen Server endgültig. Mit dieser Identität kannst du nicht zurückkehren; für einen neuen Beitritt brauchst du eine neue Einladung.";
const LAST_OWNER = "Du bist der einzige Besitzer und kannst den Server nicht verlassen.";
const UNREACHABLE = "Server nicht erreichbar. Deine Mitgliedschaft dort bleibt bestehen.";
const LOCAL_TEXT = LOCAL_REMOVE_TEXT;
/** The shell accepts 1..=128 bytes; owner codes are base32 groups with "-". */
const OWNER_CODE_MAX = 128;
const OWNER_CODE_RE = /^[A-Za-z0-9 -]+$/;

export function ServerMenu(props: {
  view: ServerView;
  vault: VaultStatus | null;
  perms: number;
  call: Call;
  request: Request;
  /** Errors of actions without a dialog (the remember toggle). */
  onError(code: string): void;
  /** Opens the app's settings (audio, keys, whisper lists). */
  onSettings(): void;
  /** The welcome is due: "Kanäle & Rollen" waits its turn. */
  greeting: boolean;
}) {
  const { view, vault, perms, call, request } = props;
  const [menuAt, setMenuAt] = useState<{ x: number; y: number } | null>(null);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  // "Vorher exportieren" in the local-removal dialog: return there once the
  // export closes (the membership survives, so an exported identity works).
  const [returnTo, setReturnTo] = useState<Dialog | null>(null);
  const gear = useRef<HTMLButtonElement>(null);
  const online = view.conn.state === "online";
  const myName = view.snapshot?.members.find((m) => m.user_id === view.user_id)?.name ?? "";

  // Once after joining: the page opens by itself if a question is asked then.
  const loaded = view.snapshot !== null;
  const hasQuestions = view.snapshot?.onboarding.has_questions === true;
  // While I wait, the admission page asks; this one comes after it.
  const waiting = view.snapshot !== null && waitingMember(view.snapshot, view.user_id);
  useEffect(() => {
    if (!online || !loaded || waiting || props.greeting) return;
    const key = onboardingFlagKey(view.server_id);
    let flag: string | null = null;
    const done = () => {
      try {
        localStorage.setItem(key, "done");
      } catch {
        /* ignore */
      }
    };
    try {
      flag = localStorage.getItem(key);
    } catch {
      return;
    }
    if (flag !== "pending") return;
    if (!hasQuestions) {
      done();
      return;
    }
    let current = true;
    request({ t: "get_questions" }).then(
      (m) => {
        if (!current || m.t !== "questions") return;
        done();
        if (interestsDue(flag, m.questions)) setDialog((d) => d ?? "interests");
      },
      () => {}, // still pending: tried again at the next opening
    );
    return () => {
      current = false;
    };
    // `request` is a new function on every render and is left out on purpose.
  }, [online, loaded, waiting, props.greeting, hasQuestions, view.server_id]);

  const items: MenuItem[] = [
    { label: "Einstellungen", onSelect: props.onSettings },
    { label: "Anzeigename ändern", onSelect: () => setDialog("name") },
  ];
  if (!waiting && view.snapshot && view.snapshot.onboarding.rules_version !== null) items.push({ label: "Regeln", onSelect: () => setDialog("rules") });
  if (!waiting && hasQuestions) items.push({ label: "Kanäle & Rollen", onSelect: () => setDialog("interests") });
  if (perms & PERM.MANAGE_ONBOARDING) items.push({ label: "Aufnahme", onSelect: () => setDialog("onboarding") });
  if (perms & PERM.MANAGE_SERVER) items.push({ label: "Servername ändern", onSelect: () => setDialog("server-name") });
  if (perms & PERM.MANAGE_SERVER) items.push({ label: "Serverpasswort", onSelect: () => setDialog("password") });
  if (perms & PERM.MANAGE_INVITES) items.push({ label: "Einladungen", onSelect: () => setDialog("invites") });
  if (perms & PERM.MANAGE_ROLES) items.push({ label: "Rollen", onSelect: () => setDialog("roles") });
  if (perms & PERM.BAN_MEMBERS) items.push({ label: "Bannliste", onSelect: () => setDialog("bans") });
  if (perms & PERM.VIEW_AUDIT) items.push({ label: "Moderationsprotokoll", onSelect: () => setDialog("audit") });
  // Mentions, on this device and for this server only (decisions D3, D4):
  // "stumm" turns off the notification, the sound, the "@ n" mark and the
  // highlight of the message.
  useMentionSwitches();
  const mp = readMentionPrefs(view.server_id);
  items.push({
    label: "Erwähnungen dieses Servers stumm",
    checked: mp.muted,
    onSelect: () => setMentionSwitch(muteKey(view.server_id), mp.muted ? null : "1"),
  });
  items.push({
    label: "Erwähnungen von Rollen und allen stumm",
    checked: mp.broadMuted,
    onSelect: () => setMentionSwitch(broadMuteKey(view.server_id), mp.broadMuted ? null : "1"),
  });
  items.push({ label: "Besitzer-Code eingeben", onSelect: () => setDialog("owner") });
  items.push({ label: "Identität exportieren", onSelect: () => setDialog("export") });
  if (vault?.unlocked) items.push({ label: "Passphrase ändern", onSelect: () => setDialog("passphrase") });
  if (vault?.unlocked && vault.remember_available) {
    const on = vault.remembered;
    items.push({
      label: "Passphrase merken",
      checked: on,
      onSelect: () => {
        call("sg_vault_set_remember", { on: !on }).catch((e) => props.onError(asCode(e)));
      },
    });
  }
  items.push(
    online
      ? { label: "Server verlassen", danger: true, onSelect: () => setDialog("leave") }
      : { label: "Nur lokal entfernen", danger: true, onSelect: () => setDialog("remove-local") },
  );

  const close = () => {
    setDialog(null);
    setReturnTo(null);
    gear.current?.focus();
  };
  const closeExport = () => {
    if (returnTo) {
      setDialog(returnTo);
      setReturnTo(null);
    } else close();
  };

  let dialogEl: JSX.Element | null = null;
  switch (dialog) {
    case "interests":
      dialogEl = view.snapshot ? (
        <Modal label="Kanäle & Rollen" onClose={close}>
          <h4>Kanäle & Rollen</h4>
          <InterestsPage snapshot={view.snapshot} me={view.user_id} request={request} onSaved={close} />
          <div className="sg-row">
            <button type="button" className="sg-link" onClick={close}>
              Schließen
            </button>
          </div>
        </Modal>
      ) : null;
      break;
    case "rules":
      dialogEl = view.snapshot ? <RulesDialog snapshot={view.snapshot} request={request} call={call} onClose={close} /> : null;
      break;
    case "onboarding":
      dialogEl = view.snapshot ? <OnboardingDialog snapshot={view.snapshot} me={view.user_id} request={request} call={call} onClose={close} /> : null;
      break;
    case "name":
      dialogEl = (
        <NameDialog
          title="Anzeigename ändern"
          label="Anzeigename"
          initial={myName}
          submitLabel="Ändern"
          onSubmit={(name) => request({ t: "set_name", name })}
          onClose={close}
        />
      );
      break;
    case "server-name":
      dialogEl = (
        <NameDialog
          title="Servername ändern"
          label="Servername"
          initial={view.server_name}
          submitLabel="Ändern"
          onSubmit={(name) => request({ t: "set_server_name", name })}
          onClose={close}
        />
      );
      break;
    case "invites":
      dialogEl = <InvitesDialog view={view} request={request} onClose={close} />;
      break;
    case "password":
      dialogEl = view.snapshot ? <PasswordDialog snapshot={view.snapshot} request={request} onClose={close} /> : null;
      break;
    case "roles":
      dialogEl = view.snapshot ? <RolesDialog snapshot={view.snapshot} me={view.user_id} request={request} onClose={close} /> : null;
      break;
    case "bans":
      dialogEl = <BansDialog request={request} onClose={close} />;
      break;
    case "audit":
      dialogEl = <AuditDialog request={request} onClose={close} />;
      break;
    case "owner":
      dialogEl = <OwnerDialog request={request} onClose={close} />;
      break;
    case "export":
      dialogEl = <ExportDialog view={view} call={call} onClose={closeExport} />;
      break;
    case "passphrase":
      dialogEl = vault ? (
        <Modal label="Passphrase ändern" onClose={close}>
          <VaultDialog mode="change" status={vault} call={call} onDone={close} onCancel={close} />
        </Modal>
      ) : null;
      break;
    case "leave":
    case "remove-local":
      dialogEl = (
        <LeaveDialog
          view={view}
          call={call}
          localOnly={dialog === "remove-local"}
          onExport={() => {
            setReturnTo("remove-local");
            setDialog("export");
          }}
          onClose={close}
        />
      );
      break;
    case null:
      break;
  }

  return (
    <>
      <button
        ref={gear}
        type="button"
        className="sg-ibtn sg-gear"
        title="Server-Menü"
        aria-label="Server-Menü"
        aria-haspopup="menu"
        aria-expanded={menuAt !== null}
        onClick={() => {
          // Toggles: the Menu ignores presses on its anchor, so this click
          // is the one that closes it.
          if (menuAt) {
            setMenuAt(null);
            return;
          }
          const r = gear.current!.getBoundingClientRect();
          setMenuAt({ x: r.right - 200, y: r.bottom + 2 });
        }}
      >
        ⚙
      </button>
      {menuAt && <Menu at={menuAt} items={items} label="Server-Menü" anchor={gear.current} onClose={() => setMenuAt(null)} />}
      {dialogEl}
    </>
  );
}

/** Owner code from the server log -> claim_owner. */
function OwnerDialog(props: { request: Request; onClose(): void }) {
  const [code, setCode] = useState("");
  const [local, setLocal] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const alive = useAlive();
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (working) return;
    setLocal(null);
    setErr(null);
    const c = code.trim();
    if (!c) {
      setLocal("Bitte gib den Besitzer-Code ein.");
      return;
    }
    // Checked here in bytes, as the shell does, so a bad input gets a
    // sentence instead of `invalid-request`.
    if (!OWNER_CODE_RE.test(c) || new TextEncoder().encode(c).length > OWNER_CODE_MAX) {
      setLocal("Der Besitzer-Code besteht nur aus Buchstaben, Ziffern und Bindestrichen (höchstens 128 Zeichen).");
      return;
    }
    setWorking(true);
    try {
      await props.request({ t: "claim_owner", code: c });
      if (alive.current) props.onClose();
    } catch (e2) {
      if (!alive.current) return;
      setWorking(false);
      setErr(asCode(e2));
    }
  };
  return (
    <Modal label="Besitzer-Code eingeben" onClose={props.onClose}>
      <form onSubmit={submit}>
        <h4>Besitzer-Code eingeben</h4>
        <div className="sg-s sg-s0">Wenn du diesen Server betreibst: Hol dir den Code auf dem Host mit „subraum-singularity owner-code“.</div>
        <label htmlFor="sg-owner-code">Besitzer-Code</label>
        <input
          id="sg-owner-code"
          className="mono"
          autoFocus
          autoComplete="off"
          spellCheck={false}
          maxLength={256}
          value={code}
          onChange={(e) => setCode(e.target.value)}
        />
        {local && (
          <div className="err sg-err" role="alert">
            {local}
          </div>
        )}
        <ErrorLine code={err} />
        <button className="btn primary sg-wide" type="submit" disabled={working}>
          {working ? "Bitte warten …" : "Besitz übernehmen"}
        </button>
        <div className="sg-row">
          <button type="button" className="sg-link" onClick={props.onClose}>
            Abbrechen
          </button>
        </div>
      </form>
    </Modal>
  );
}

/** Export this server's identity: passphrase twice, then sg_export opens the
 *  native save dialog itself. `false` = the user cancelled it: no message. */
export function ExportDialog(props: { view: ServerView; call: Call; onClose(): void }) {
  const [pass, setPass] = useState("");
  const [pass2, setPass2] = useState("");
  const [local, setLocal] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const [done, setDone] = useState(false);
  const alive = useAlive();

  const close = () => {
    setPass("");
    setPass2("");
    props.onClose();
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (working) return;
    setLocal(null);
    setErr(null);
    if ([...pass].length < MIN_PASS) {
      setLocal("Die Passphrase braucht mindestens 8 Zeichen.");
      return;
    }
    if (pass !== pass2) {
      setLocal("Die beiden Passphrasen stimmen nicht überein.");
      return;
    }
    setWorking(true);
    try {
      const saved = await props.call<boolean>("sg_export", { passphrase: pass, serverId: props.view.server_id });
      if (!alive.current) return;
      setWorking(false);
      if (saved) {
        setPass("");
        setPass2("");
        setDone(true);
      }
    } catch (e2) {
      if (!alive.current) return;
      setWorking(false);
      const code = asCode(e2);
      if (!isBusy(code)) {
        setPass("");
        setPass2("");
      }
      setErr(code);
    }
  };

  return (
    <Modal label="Identität exportieren" onClose={close}>
      {done ? (
        <>
          <h4>Identität exportieren</h4>
          <div className="sg-hint sg-s0" role="status">
            Die Identität für{" "}
            <b className="sg-name">
              <bdi>{props.view.server_name}</bdi>
            </b>{" "}
            ist exportiert. Bewahre die Datei und ihre
            Passphrase getrennt auf.
          </div>
          <button type="button" className="btn primary sg-wide" autoFocus onClick={close}>
            Schließen
          </button>
        </>
      ) : (
        <form onSubmit={submit}>
          <h4>Identität exportieren</h4>
          <div className="sg-s sg-s0">
            Sichert deine Identität für{" "}
            <b className="sg-name">
              <bdi>{props.view.server_name}</bdi>
            </b>{" "}
            in eine Datei. Die Datei wird mit
            dieser Passphrase verschlüsselt.
          </div>
          <label htmlFor="sg-exp-pass">Passphrase für die Datei</label>
          <input id="sg-exp-pass" type="password" autoComplete="off" autoFocus value={pass} onChange={(e) => setPass(e.target.value)} />
          <label htmlFor="sg-exp-pass2">Passphrase wiederholen</label>
          <input id="sg-exp-pass2" type="password" autoComplete="off" value={pass2} onChange={(e) => setPass2(e.target.value)} />
          {local && (
            <div className="err sg-err" role="alert">
              {local}
            </div>
          )}
          <ErrorLine code={err} file />
          <button className="btn primary sg-wide" type="submit" disabled={working}>
            {working ? "Bitte warten …" : "Speichern unter …"}
          </button>
          <div className="sg-row">
            <button type="button" className="sg-link" onClick={close}>
              Abbrechen
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}

/** Leaving deletes the identity only after the server confirmed it (the shell
 *  guarantees that), and it is final: no export is offered, since the server
 *  refuses the identity afterwards. If the server cannot be reached, removing
 *  the local entry is a separate, explicitly named action. `localOnly` opens
 *  that directly (the menu entry while the server is offline); only there is
 *  "Vorher exportieren" offered, because the membership survives and an
 *  exported identity works. Focus starts on "Abbrechen". */
export function LeaveDialog(props: { view: ServerView; call: Call; localOnly: boolean; onExport(): void; onClose(): void }) {
  const { view, call } = props;
  const [err, setErr] = useState<string | null>(null);
  // Only after an sg_leave attempt really failed with offline/timeout.
  const [unreachable, setUnreachable] = useState(false);
  const [working, setWorking] = useState(false);
  const alive = useAlive();
  const id = { serverId: view.server_id };

  const run = async (cmd: "sg_leave" | "sg_remove_local") => {
    setErr(null);
    setWorking(true);
    try {
      await call(cmd, id);
      // The "removed" event takes the tab away; nothing more to do here.
      if (alive.current) props.onClose();
    } catch (e) {
      if (!alive.current) return;
      setWorking(false);
      const code = asCode(e);
      if (cmd === "sg_leave" && (code === "offline" || code === "timeout")) setUnreachable(true);
      else setErr(code);
    }
  };

  const title = props.localOnly ? "Nur lokal entfernen" : "Server verlassen";
  return (
    <Modal label={title} onClose={props.onClose}>
      <h4>{title}</h4>
      <div className="sg-s sg-s0">{props.localOnly ? LOCAL_TEXT : LEAVE_TEXT}</div>
      {unreachable && (
        <div className="sg-notice warn sg-gap" role="status">
          <div>{UNREACHABLE}</div>
          <div>{LOCAL_TEXT}</div>
        </div>
      )}
      {err === "last-owner" ? (
        <div className="err sg-err" role="alert">
          {LAST_OWNER}
        </div>
      ) : (
        <ErrorLine code={err} />
      )}
      {props.localOnly && (
        <button type="button" className="btn primary sg-wide" onClick={props.onExport} disabled={working}>
          Vorher exportieren
        </button>
      )}
      <div className="sg-btnrow sg-gap">
        {!props.localOnly && (
          <button type="button" className="btn sm sg-danger" onClick={() => run("sg_leave")} disabled={working}>
            Verlassen
          </button>
        )}
        {(props.localOnly || unreachable) && (
          <button type="button" className="btn sm sg-danger" onClick={() => run("sg_remove_local")} disabled={working}>
            Nur lokal entfernen
          </button>
        )}
        <button type="button" className="sg-link" autoFocus onClick={props.onClose}>
          Abbrechen
        </button>
      </div>
    </Modal>
  );
}
