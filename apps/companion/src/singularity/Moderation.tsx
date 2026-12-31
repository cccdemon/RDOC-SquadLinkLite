// Moderation dialogs: a member's roles, kick and ban, moving a member into
// another voice channel, the roles of the server, the ban list and the
// moderation log. What is offered follows `lib/moderation.ts`; what is
// allowed is decided by the server on every command.

import { useEffect, useRef, useState, type FormEvent } from "react";
import { permsOf, type AuditEntry, type Ban, type ClientMsg, type Consent, type Member, type Role, type ServerMsg, type Snapshot } from "../lib/singularity";
import {
  BAN_ADDRESS_HINT,
  BAN_ADDRESS_LABEL,
  PERM_LIST,
  RANK_MAX,
  TRANSFER_OWNER_TEXT,
  banAddressText,
  REASON_MAX,
  assignableRoles,
  auditText,
  cleanReason,
  filterAudit,
  groupedPerms,
  editableRoles,
  mayShapeRole,
  moveTargets,
  passwordProblem,
  rankOf,
  rolesByRank,
  rolesToSet,
} from "../lib/moderation";
import { SELF_ASSIGN_ALLOWED, normalizeFingerprint } from "../lib/onboarding";
import { ConsentLines } from "./Onboarding";
import { ChannelIcon, ErrorLine, Modal, asCode, useAlive, useInPage, useOnReconnect } from "./common";

type Request = (msg: ClientMsg) => Promise<ServerMsg>;

function when(secs: number): string {
  return new Date(secs * 1000).toLocaleString("de-DE", { dateStyle: "short", timeStyle: "short" });
}

/** Runs one command; reports its error code, calls `done` on success. */
function useCommand(done: () => void) {
  const alive = useAlive();
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const run = async (send: () => Promise<ServerMsg>) => {
    if (working) return;
    setErr(null);
    setWorking(true);
    try {
      await send();
      if (alive.current) done();
    } catch (e) {
      if (alive.current) setErr(asCode(e));
    } finally {
      if (alive.current) setWorking(false);
    }
  };
  return { err, working, run };
}

export function MemberRolesDialog(props: { snapshot: Snapshot; me: string; target: Member; request: Request; onClose(): void }) {
  const { snapshot, me, target, request } = props;
  const mine = assignableRoles(snapshot, me);
  const [chosen, setChosen] = useState<string[]>(() => target.roles.filter((r) => mine.some((x) => x.id === r)));
  const cmd = useCommand(props.onClose);
  const fixed = snapshot.roles.filter((r) => r.id !== "member" && target.roles.includes(r.id) && !mine.some((x) => x.id === r.id));
  return (
    <Modal label="Rollen" onClose={props.onClose}>
      <h4>
        Rollen von <bdi>{target.name}</bdi>
      </h4>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void cmd.run(() => request({ t: "set_member_roles", user_id: target.user_id, roles: rolesToSet(snapshot, me, target, chosen) }));
        }}
      >
        <div className="sg-checks">
          {mine.map((r) => (
            <label key={r.id} className="sg-check">
              <input
                type="checkbox"
                checked={chosen.includes(r.id)}
                onChange={(e) => setChosen((c) => (e.target.checked ? [...c, r.id] : c.filter((x) => x !== r.id)))}
              />
              <bdi>{r.name}</bdi>
              <span className="sg-dim">Rang {r.rank}</span>
              {r.self_assign && <span className="sg-dim">frei wählbar</span>}
            </label>
          ))}
        </div>
        {fixed.length > 0 && (
          <div className="sg-dim">
            Bleibt, weil du diese Rolle nicht vergeben darfst: {fixed.map((r) => r.name).join(", ")}
          </div>
        )}
        <div className="sg-dim">Du kannst nur Rollen unterhalb deines eigenen Rangs vergeben.</div>
        <ErrorLine code={cmd.err} />
        <button className="btn primary sg-wide" type="submit" disabled={cmd.working}>
          Speichern
        </button>
      </form>
    </Modal>
  );
}

export function RemoveDialog(props: { target: Member; fingerprint: string | null; ban: boolean; request: Request; onClose(): void }) {
  const { target, ban, request } = props;
  const [reason, setReason] = useState("");
  const [withAddress, setWithAddress] = useState(false);
  const [local, setLocal] = useState<string | null>(null);
  const cmd = useCommand(props.onClose);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const r = cleanReason(reason);
    if (r === null) {
      setLocal(`Der Grund darf höchstens ${REASON_MAX} Zeichen in einer Zeile haben.`);
      return;
    }
    setLocal(null);
    void cmd.run(() => request(ban ? { t: "ban", user_id: target.user_id, reason: r, ip: withAddress } : { t: "kick", user_id: target.user_id, reason: r }));
  };
  return (
    <Modal label={ban ? "Bannen" : "Entfernen"} onClose={props.onClose}>
      <h4>
        <bdi>{target.name}</bdi> {ban ? "bannen" : "entfernen"}
      </h4>
      <form onSubmit={submit}>
        <div>
          {ban
            ? "Das Mitglied wird entfernt und sein Schlüssel gesperrt. Mit dieser Identität kommt es nicht mehr auf den Server, auch nicht mit einer Einladung."
            : "Das Mitglied wird entfernt. Mit einer neuen Einladung kann es wieder beitreten."}
        </div>
        {props.fingerprint && (
          <div className="sg-dim">
            Fingerprint: <span className="mono">{props.fingerprint}</span>
          </div>
        )}
        <label htmlFor="sg-mod-reason">Grund (optional, steht im Protokoll)</label>
        <input id="sg-mod-reason" autoComplete="off" maxLength={REASON_MAX} value={reason} onChange={(e) => setReason(e.target.value)} autoFocus />
        {ban && (
          <>
            <label className="sg-check">
              <input type="checkbox" checked={withAddress} onChange={(e) => setWithAddress(e.target.checked)} />
              {BAN_ADDRESS_LABEL}
            </label>
            {withAddress && <div className="sg-dim">{target.online ? BAN_ADDRESS_HINT : `Das Mitglied ist gerade nicht verbunden. ${BAN_ADDRESS_HINT}`}</div>}
          </>
        )}
        {local && <div className="sg-notice warn">{local}</div>}
        <ErrorLine code={cmd.err} />
        <button className="btn sg-danger sg-wide" type="submit" disabled={cmd.working}>
          {ban ? "Bannen" : "Entfernen"}
        </button>
      </form>
    </Modal>
  );
}

/** Hands the owner role to `target`, after a plain warning. */
export function TransferOwnerDialog(props: { target: Member; fingerprint: string | null; request: Request; onClose(): void }) {
  const { target, request } = props;
  const [sure, setSure] = useState(false);
  const cmd = useCommand(props.onClose);
  return (
    <Modal label="Besitz übertragen" onClose={props.onClose}>
      <h4>
        Besitz an <bdi>{target.name}</bdi> übertragen
      </h4>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (sure) void cmd.run(() => request({ t: "transfer_owner", user_id: target.user_id }));
        }}
      >
        <div className="sg-notice warn">{TRANSFER_OWNER_TEXT}</div>
        {props.fingerprint && (
          <div className="sg-dim">
            Der Name allein sagt nicht, wer das ist. Fingerprint: <span className="mono">{props.fingerprint}</span>
          </div>
        )}
        <label className="sg-check">
          <input type="checkbox" checked={sure} onChange={(e) => setSure(e.target.checked)} />
          Ich habe verstanden, dass ich das nicht selbst rückgängig machen kann.
        </label>
        <ErrorLine code={cmd.err} />
        <button className="btn sg-danger sg-wide" type="submit" disabled={!sure || cmd.working}>
          Besitz übertragen
        </button>
      </form>
    </Modal>
  );
}

export function MoveDialog(props: { snapshot: Snapshot; target: Member; request: Request; onClose(): void }) {
  const { snapshot, target, request } = props;
  const cmd = useCommand(props.onClose);
  const targets = moveTargets(snapshot, target.user_id);
  return (
    <Modal label="Verschieben" onClose={props.onClose}>
      <h4>
        <bdi>{target.name}</bdi> verschieben nach
      </h4>
      {targets.length === 0 && <div className="sg-dim">Das Mitglied ist in keinem Funkkanal, oder es gibt keinen anderen.</div>}
      <div className="sg-invlist">
        {targets.map((c) => (
          <button
            key={c.id}
            type="button"
            className="btn alt"
            disabled={cmd.working}
            onClick={() => void cmd.run(() => request({ t: "voice_move", user_id: target.user_id, channel_id: c.id }))}
          >
            <ChannelIcon kind="voice" /> <bdi>{c.name}</bdi>
          </button>
        ))}
      </div>
      <ErrorLine code={cmd.err} />
    </Modal>
  );
}

export function PasswordDialog(props: { snapshot: Snapshot; request: Request; onClose(): void }) {
  const { snapshot, request } = props;
  const inPage = useInPage();
  const [password, setPassword] = useState("");
  const [show, setShow] = useState(false);
  const [local, setLocal] = useState<string | null>(null);
  // On the settings page the dialog stays open after saving and says so.
  const [saved, setSaved] = useState(false);
  // Removing opens the server to everyone with an invite: asked once more.
  const [removeAsk, setRemoveAsk] = useState(false);
  const cmd = useCommand(() => {
    setPassword("");
    setSaved(true);
    setRemoveAsk(false);
    props.onClose();
  });
  const send = (pw: string | null) => {
    setSaved(false);
    void cmd.run(() => request({ t: "set_server_password", password: pw }));
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const problem = passwordProblem(password);
    setLocal(problem);
    if (problem === null) send(password);
  };
  return (
    // A typed password is not dropped by Escape or a stray click.
    <Modal label="Serverpasswort" onClose={props.onClose} dismissable={password === ""}>
      <h4>Serverpasswort</h4>
      <div>
        {snapshot.password_set
          ? "Zurzeit ist ein Passwort gesetzt: Wer beitreten will, braucht es zusätzlich zur Einladung."
          : "Zurzeit ist kein Passwort gesetzt: Eine Einladung genügt zum Beitreten."}
      </div>
      <div className="sg-dim">Wer schon Mitglied ist, bleibt es. Das Passwort gilt nur für neue Beitritte; das bisherige lässt sich nicht anzeigen.</div>
      <form onSubmit={submit}>
        <label htmlFor="sg-srv-pw">Neues Passwort</label>
        <input
          id="sg-srv-pw"
          type={show ? "text" : "password"}
          autoComplete="new-password"
          value={password}
          onChange={(e) => {
            setPassword(e.target.value);
            setSaved(false);
          }}
          autoFocus={!inPage}
        />
        <label className="sg-check">
          <input type="checkbox" checked={show} onChange={(e) => setShow(e.target.checked)} />
          Passwort anzeigen
        </label>
        {local && <div className="sg-notice warn">{local}</div>}
        <ErrorLine code={cmd.err} />
        {saved && (
          <div className="sg-hint" role="status">
            Gespeichert.
          </div>
        )}
        <button className={`btn primary sg-wide${password !== "" ? " sg-due" : ""}`} type="submit" disabled={cmd.working}>
          {snapshot.password_set ? "Passwort ändern" : "Passwort setzen"}
        </button>
        {snapshot.password_set && !removeAsk && (
          <div className="sg-row">
            <span />
            <button type="button" className="sg-link sg-danger" disabled={cmd.working} onClick={() => setRemoveAsk(true)}>
              Passwort entfernen
            </button>
          </div>
        )}
        {snapshot.password_set && removeAsk && (
          <div className="sg-notice warn">
            <div>Ohne Passwort genügt eine Einladung zum Beitreten.</div>
            <div className="sg-btnrow sg-gap">
              <button type="button" className="btn sm sg-danger" disabled={cmd.working} onClick={() => send(null)}>
                Wirklich entfernen
              </button>
              <button type="button" className="sg-link" autoFocus onClick={() => setRemoveAsk(false)}>
                Abbrechen
              </button>
            </div>
          </div>
        )}
      </form>
    </Modal>
  );
}

interface Draft {
  /** null: a new role. */
  id: string | null;
  name: string;
  rank: string;
  perms: number;
  builtin: boolean;
  selfAssign: boolean;
}

function draftOf(r: Role): Draft {
  return { id: r.id, name: r.name, rank: String(r.rank), perms: r.perms, builtin: r.builtin, selfAssign: r.self_assign };
}

export function RolesDialog(props: { snapshot: Snapshot; me: string; request: Request; onClose(): void }) {
  const { snapshot, me, request } = props;
  const inPage = useInPage();
  const myRank = rankOf(snapshot, me);
  const myPerms = permsOf(snapshot, me);
  const editable = editableRoles(snapshot, me);
  const [draft, setDraft] = useState<Draft | null>(null);
  // The role as it was opened: what differs from it is unsaved.
  const [orig, setOrig] = useState<Draft | null>(null);
  const [local, setLocal] = useState<string | null>(null);
  const [deleteAsk, setDeleteAsk] = useState(false);
  // Leaving the editor with unsaved changes asks: to the list ("back") or
  // to another role.
  const [leaveAsk, setLeaveAsk] = useState<Draft | "back" | null>(null);
  const root = useRef<HTMLDivElement>(null);
  // After the editor closes: the focus goes to the button that opened it.
  const refocus = useRef<string | null>(null);
  // The open role was just deleted: its button is not the one to return to.
  const deleted = useRef(false);
  const closeEditor = () => {
    refocus.current = (deleted.current ? null : draft?.id) ?? "new";
    deleted.current = false;
    setDraft(null);
    setDeleteAsk(false);
    setLeaveAsk(null);
  };
  const cmd = useCommand(closeEditor);
  useEffect(() => {
    if (draft !== null || refocus.current === null) return;
    const key = refocus.current;
    refocus.current = null;
    const button = (k: string) => root.current?.querySelector<HTMLButtonElement>(`[data-role-open="${CSS.escape(k)}"]`);
    // A deleted role has no button left: "new role" takes the focus.
    (button(key) ?? button("new"))?.focus();
  }, [draft]);
  const dirty = draft !== null && orig !== null && (draft.name !== orig.name || draft.rank !== orig.rank || draft.perms !== orig.perms);
  const show = (d: Draft) => {
    setLocal(null);
    setDeleteAsk(false);
    setLeaveAsk(null);
    setDraft(d);
    setOrig(d);
  };
  const open = (d: Draft) => {
    // The role already open stays as it is.
    if (draft !== null && d.id !== null && d.id === draft.id) return;
    if (dirty) setLeaveAsk(d);
    else show(d);
  };
  const back = () => {
    if (dirty) setLeaveAsk("back");
    else closeEditor();
  };
  const save = (e: FormEvent) => {
    e.preventDefault();
    if (!draft) return;
    const name = draft.name.trim();
    const rank = /^\d+$/.test(draft.rank.trim()) ? Number(draft.rank.trim()) : NaN;
    if (name === "" || [...name].length > 64) {
      setLocal("Der Name braucht 1 bis 64 Zeichen.");
      return;
    }
    if (!mayShapeRole(myRank, myPerms, rank, draft.perms)) {
      setLocal(`Der Rang muss eine ganze Zahl von 0 bis ${Math.min(RANK_MAX, myRank - 1)} sein (unter deinem eigenen: ${myRank}).`);
      return;
    }
    setLocal(null);
    const id = draft.id;
    void cmd.run(() =>
      request(id === null ? { t: "create_role", name, perms: draft.perms, rank } : { t: "update_role", id, name, perms: draft.perms, rank }),
    );
  };
  const newRole = (): Draft => ({ id: null, name: "", rank: "100", perms: 31 & myPerms, builtin: false, selfAssign: false });
  // On the page the list stays beside the editor (side by side where the
  // width allows it); in a dialog it is one or the other.
  const showList = draft === null || inPage;
  const editingName = draft?.id === null ? null : snapshot.roles.find((r) => r.id === draft?.id)?.name ?? draft?.name ?? "";

  const list = (
    <div className="sg-roleslist">
      <div className="sg-dim">
        Wer einen höheren Rang hat, steht über den anderen: Entfernen, Bannen, Verschieben und Rollen vergeben geht nur nach unten. Dein Rang: {myRank}.
      </div>
      <div className="sg-invlist">
        {rolesByRank(snapshot.roles).map((r) => {
          const can = editable.some((x) => x.id === r.id);
          const holders = snapshot.members.filter((m) => m.roles.includes(r.id)).length;
          return (
            <div key={r.id} className={`sg-inv${draft?.id === r.id ? " sel" : ""}`}>
              <div className="sg-invmeta">
                <span>
                  <bdi>{r.name}</bdi>
                  {r.builtin && <span className="sg-dim"> · fest eingebaut</span>}
                  {r.self_assign && <span className="sg-invstate"> FREI WÄHLBAR</span>}
                </span>
                <span className="sg-dim">
                  Rang {r.rank} · {holders} {holders === 1 ? "Mitglied" : "Mitglieder"}
                </span>
              </div>
              {can && (
                <button
                  type="button"
                  className="btn alt sm"
                  data-role-open={r.id}
                  aria-pressed={inPage ? draft?.id === r.id : undefined}
                  onClick={() => open(draftOf(r))}
                >
                  Bearbeiten
                </button>
              )}
            </div>
          );
        })}
      </div>
      <button type="button" className="btn alt sg-wide" data-role-open="new" onClick={() => open(newRole())}>
        Neue Rolle
      </button>
    </div>
  );

  return (
    <Modal label="Rollen" onClose={props.onClose} dismissable={!dirty}>
      <h4>Rollen</h4>
      <div ref={root} className={`sg-roles${draft !== null ? " editing" : ""}`}>
        {showList && list}
        {draft !== null && (
          <form className="sg-roleed" onSubmit={save}>
            <div className="hsec sg-roleedttl">
              {draft.id === null ? (
                "Neue Rolle"
              ) : (
                <>
                  Rolle „<bdi>{editingName}</bdi>“ bearbeiten
                </>
              )}
            </div>
            <label htmlFor="sg-role-name">Name</label>
            <input id="sg-role-name" autoComplete="off" maxLength={64} value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} autoFocus />
            <label htmlFor="sg-role-rank">Rang (0 bis {Math.min(RANK_MAX, myRank - 1)})</label>
            <input
              id="sg-role-rank"
              inputMode="numeric"
              autoComplete="off"
              value={draft.rank}
              disabled={draft.builtin || draft.selfAssign}
              onChange={(e) => setDraft({ ...draft, rank: e.target.value })}
            />
            {draft.builtin && <div className="sg-dim">Der Rang einer fest eingebauten Rolle ist fest.</div>}
            {draft.selfAssign && (
              <div className="sg-notice">
                Diese Rolle ist frei wählbar: Ihr Rang und die weiteren Rechte sind gesperrt. Nimm zuerst unter „Aufnahme“ die Marke weg.
              </div>
            )}
            <div className="hsec">
              Rechte <span className="sg-permcount">{PERM_LIST.filter((p) => (draft.perms & p.bit) !== 0).length} von {PERM_LIST.length}</span>
            </div>
            <div className="sg-permgrps">
              {groupedPerms().map((g) => (
                <fieldset key={g.name} className="sg-permgrp">
                  <legend>
                    {g.name} <span className="sg-permcount">{g.perms.filter((p) => (draft.perms & p.bit) !== 0).length}/{g.perms.length}</span>
                  </legend>
                  {g.perms.map((p) => {
                    const mineToo = (myPerms & p.bit) !== 0;
                    const locked = draft.selfAssign && (SELF_ASSIGN_ALLOWED & p.bit) === 0;
                    const why = !mineToo ? "Dieses Recht hast du selbst nicht." : locked ? "Nicht für eine frei wählbare Rolle." : undefined;
                    return (
                      <label key={p.bit} className={`sg-check${why ? " off" : ""}`} title={why}>
                        <input
                          type="checkbox"
                          checked={(draft.perms & p.bit) !== 0}
                          disabled={!mineToo || locked}
                          onChange={(e) => setDraft({ ...draft, perms: e.target.checked ? draft.perms | p.bit : draft.perms & ~p.bit })}
                        />
                        {p.label}
                      </label>
                    );
                  })}
                </fieldset>
              ))}
            </div>
            <div className="sg-dim">Grau: Rechte, die du selbst nicht hast{draft.selfAssign ? ", oder die eine frei wählbare Rolle nicht haben kann" : ""}.</div>
            {local && <div className="sg-notice warn">{local}</div>}
            <ErrorLine code={cmd.err} />
            {leaveAsk !== null && (
              <div className="sg-notice warn" role="alert">
                <div>Die Änderungen an dieser Rolle sind nicht gespeichert. Verwerfen?</div>
                <div className="sg-btnrow sg-gap">
                  <button type="button" className="btn sm sg-danger" onClick={() => (leaveAsk === "back" ? closeEditor() : show(leaveAsk))}>
                    Verwerfen
                  </button>
                  <button type="button" className="btn alt sm" autoFocus onClick={() => setLeaveAsk(null)}>
                    Weiter bearbeiten
                  </button>
                </div>
              </div>
            )}
            <button className={`btn primary sg-wide${dirty || draft.id === null ? " sg-due" : ""}`} type="submit" disabled={cmd.working}>
              {draft.id === null ? "Anlegen" : "Speichern"}
            </button>
            <div className="sg-row">
              <button type="button" className="sg-link" onClick={back}>
                {inPage ? "Schließen" : "Zurück"}
              </button>
              {draft.id !== null && !draft.builtin && !deleteAsk && (
                <button type="button" className="sg-link sg-danger" onClick={() => setDeleteAsk(true)}>
                  Rolle löschen
                </button>
              )}
              {draft.id !== null && deleteAsk && (
                <button
                  type="button"
                  className="btn sm sg-danger"
                  disabled={cmd.working}
                  onClick={() => {
                    const id = draft.id;
                    if (id === null) return;
                    void cmd.run(async () => {
                      const r = await request({ t: "delete_role", id });
                      deleted.current = true;
                      return r;
                    });
                  }}
                >
                  Wirklich löschen
                </button>
              )}
            </div>
          </form>
        )}
      </div>
    </Modal>
  );
}

/** Loads a list once per opening; the latest load wins. */
function useLoaded<T>(load: () => Promise<T>): { data: T | null; err: string | null; reload(): void } {
  const alive = useAlive();
  const [data, setData] = useState<T | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const seq = useRef(0);
  const reload = () => {
    const mine = ++seq.current;
    setErr(null);
    load()
      .then((d) => {
        if (alive.current && mine === seq.current) setData(d);
      })
      .catch((e) => {
        if (alive.current && mine === seq.current) setErr(asCode(e));
      });
  };
  useEffect(() => {
    reload(); // once per opening
  }, []);
  // A list holds no input: it loads again when the connection is back.
  useOnReconnect(reload);
  return { data, err, reload };
}

/** A load error with the way to try again; above a loaded list the way to
 *  load it again. */
function ListState(props: { err: string | null; loading: boolean; onReload(): void }) {
  if (props.err)
    return (
      <div className="sg-loaderr">
        <ErrorLine code={props.err} />
        <button type="button" className="btn alt sm" onClick={props.onReload}>
          Erneut laden
        </button>
      </div>
    );
  if (props.loading) return <div className="sg-dim">Lade …</div>;
  return (
    <div className="sg-btnrow">
      <button type="button" className="btn alt sm" onClick={props.onReload}>
        Aktualisieren
      </button>
    </div>
  );
}

export function BansDialog(props: { request: Request; onClose(): void }) {
  const { request } = props;
  const alive = useAlive();
  const list = useLoaded<Ban[]>(async () => {
    const r = await request({ t: "list_bans" });
    if (r.t !== "bans") throw `error:unerwartete Antwort (${r.t})`;
    return r.bans;
  });
  const [err, setErr] = useState<string | null>(null);
  const [lifting, setLifting] = useState<string | null>(null);
  // Lifting lets the person back in: asked once more, per entry.
  const [liftAsk, setLiftAsk] = useState<string | null>(null);
  const lift = async (id: string) => {
    if (lifting) return;
    setLifting(id);
    setErr(null);
    try {
      await request({ t: "unban", id });
      if (alive.current) {
        setLiftAsk(null);
        list.reload();
      }
    } catch (e) {
      if (alive.current) setErr(asCode(e));
    } finally {
      if (alive.current) setLifting(null);
    }
  };
  return (
    <Modal label="Bannliste" onClose={props.onClose}>
      <h4>Bannliste</h4>
      <div className="sg-dim">
        Gesperrt ist der Schlüssel, nicht der Name, und bei manchen Einträgen zusätzlich eine Adresse. Wer den Bann aufhebt, hebt beides auf und lässt die
        Person mit einer Einladung wieder herein.
      </div>
      <ListState err={list.err} loading={list.data === null} onReload={list.reload} />
      <ErrorLine code={err} />
      {list.data !== null && list.data.length === 0 && <div className="sg-dim">Niemand ist gebannt.</div>}
      <div className="sg-invlist">
        {(list.data ?? []).map((b) => (
          <div key={b.id} className="sg-inv">
            <div className="sg-invmeta">
              <span>
                <bdi>{b.name}</bdi> · <span className="mono">{b.fingerprint}</span>
              </span>
              <span className="sg-dim">
                {when(b.at)} von <bdi>{b.by_name}</bdi>
                {b.reason && (
                  <>
                    {" "}
                    · <bdi>{b.reason}</bdi>
                  </>
                )}
              </span>
              {banAddressText(b) && <span className="sg-dim mono">{banAddressText(b)}</span>}
            </div>
            {liftAsk === b.id ? (
              <span className="sg-btnrow">
                <button type="button" className="btn sm sg-danger" disabled={lifting !== null} onClick={() => void lift(b.id)}>
                  Wirklich aufheben
                </button>
                <button type="button" className="sg-link" autoFocus onClick={() => setLiftAsk(null)}>
                  Abbrechen
                </button>
              </span>
            ) : (
              <button type="button" className="btn alt sm" disabled={lifting !== null} onClick={() => setLiftAsk(b.id)}>
                Aufheben
              </button>
            )}
          </div>
        ))}
      </div>
    </Modal>
  );
}

/** The proof of consent of a key, also of a former member. */
function ConsentLookup({ request }: { request: Request }) {
  const [raw, setRaw] = useState("");
  const [found, setFound] = useState<{ fingerprint: string; consents: Consent[] } | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const alive = useAlive();
  const fingerprint = normalizeFingerprint(raw);
  const search = async (e: FormEvent) => {
    e.preventDefault();
    if (!fingerprint) return;
    setErr(null);
    setFound(null);
    try {
      const r = await request({ t: "find_consents", fingerprint });
      if (alive.current && r.t === "consents") setFound(r);
    } catch (e2) {
      if (alive.current) setErr(asCode(e2));
    }
  };
  return (
    <form onSubmit={search}>
      <label htmlFor="sg-consent-fp" className="sg-lbl-long">
        Fingerabdruck des Mitglieds
      </label>
      <input id="sg-consent-fp" className="mono" autoComplete="off" spellCheck={false} placeholder="AB12 CD34 EF56 7890 ABCD" value={raw} onChange={(e) => setRaw(e.target.value)} />
      <div className="sg-btnrow sg-gap">
        <button type="submit" className="btn alt sm" disabled={!fingerprint}>
          Nachweis suchen
        </button>
      </div>
      {found && (
        <>
          <div className="sg-dim mono">{found.fingerprint}</div>
          <ConsentLines consents={found.consents} />
        </>
      )}
      <ErrorLine code={err} />
    </form>
  );
}

export function AuditDialog(props: { request: Request; onClose(): void }) {
  const { request } = props;
  const list = useLoaded<AuditEntry[]>(async () => {
    const r = await request({ t: "list_audit" });
    if (r.t !== "audit") throw `error:unerwartete Antwort (${r.t})`;
    return r.entries;
  });
  const [query, setQuery] = useState("");
  const shown = filterAudit(list.data ?? [], query);
  return (
    <Modal label="Moderationsprotokoll" onClose={props.onClose}>
      <h4>Moderationsprotokoll</h4>
      <div className="sg-dim">Die letzten 200 Einträge, neueste zuerst. Namen stehen so da, wie sie zum Zeitpunkt lauteten.</div>
      <ListState err={list.err} loading={list.data === null} onReload={list.reload} />
      {list.data !== null && list.data.length === 0 && <div className="sg-dim">Noch keine Einträge.</div>}
      {list.data !== null && list.data.length > 0 && (
        <>
          <label htmlFor="sg-audit-q">Filtern</label>
          <input
            id="sg-audit-q"
            type="search"
            autoComplete="off"
            spellCheck={false}
            placeholder="Name oder Wort"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              // Escape empties a filled filter first; only then does it close.
              if (e.key !== "Escape" || query === "") return;
              e.preventDefault();
              e.stopPropagation();
              setQuery("");
            }}
          />
          {shown.length === 0 && <div className="sg-dim">Kein Eintrag passt.</div>}
          {shown.length > 0 && (
            <table className="sg-audit">
              <thead>
                <tr>
                  <th scope="col">Zeit</th>
                  <th scope="col">Wer</th>
                  <th scope="col">Was</th>
                </tr>
              </thead>
              <tbody>
                {shown.map((e) => (
                  <tr key={e.id}>
                    <td className="sg-audit-at">{when(e.at)}</td>
                    <td>
                      <bdi>{e.actor_name}</bdi>
                    </td>
                    <td>
                      <bdi>{auditText(e)}</bdi>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </>
      )}
      <div className="hsec">Zustimmung zu den Regeln nachweisen</div>
      <ConsentLookup request={request} />
    </Modal>
  );
}
