// "Sichtbarkeit": who sees a category or a channel. The dialog loads the
// stored access (only who manages channels is told the lists), lets the
// user choose "Für alle sichtbar", "Wie die Kategorie" (a channel only) or
// "Nur für" with roles and members, and sends it. The same fields are part
// of the dialog that creates a channel, so a private channel is private
// from its first moment.
//
// The lists hold ids. A name only helps choosing: where two members carry
// the same name, the fingerprint next to it says who is meant.

import { useEffect, useState } from "react";
import {
  ACCESS_NOTE,
  LOCK_LABEL,
  MODE_LABEL,
  PICK_MAX,
  accessOf,
  accessSummary,
  chosenMembers,
  draftOf,
  draftProblem,
  goneCount,
  memberChoices,
  modesFor,
  newChannelDraft,
  roleChoices,
  seesAll,
  sharedNames,
  toggled,
  type AccessDraft,
} from "../lib/access";
import { MAX_ACCESS_USERS, type AccessTarget, type Category, type ChannelKind, type ClientMsg, type Member, type ServerMsg, type Snapshot } from "../lib/singularity";
import { ErrorLine, Modal, NameDialog, asCode, useAlive } from "./common";
import { keyOf, useFingerprints } from "./MemberList";

type Request = (msg: ClientMsg) => Promise<ServerMsg>;

/** The lock on a category or channel that not every member sees. */
export function Lock() {
  return (
    <span className="sg-lock" role="img" title={LOCK_LABEL} aria-label={LOCK_LABEL}>
      <svg viewBox="0 0 10 12" width="9" height="11" aria-hidden="true">
        <path d="M2.5 5V3.5a2.5 2.5 0 0 1 5 0V5" fill="none" stroke="currentColor" strokeWidth="1.3" />
        <rect x="1" y="5" width="8" height="6" fill="currentColor" />
      </svg>
    </span>
  );
}

/** The choice itself: the mode, and for "Nur für" the roles and members. */
export function AccessFields(props: { kind: "category" | "channel"; snapshot: Snapshot; draft: AccessDraft; onChange(draft: AccessDraft): void }) {
  const { snapshot, draft, onChange } = props;
  const [query, setQuery] = useState("");
  const fps = useFingerprints(snapshot.members);
  const shared = sharedNames(snapshot.members);
  const who = (m: Member) => (
    <>
      <bdi>{m.name}</bdi>
      {shared.has(m.name) && <span className="sg-mono sg-wl-dim"> {fps.get(keyOf(m)) || "…"}</span>}
    </>
  );
  const chosen = chosenMembers(snapshot, draft);
  const gone = goneCount(snapshot, draft);
  const found = memberChoices(snapshot, draft, query);
  const full = draft.users.length >= MAX_ACCESS_USERS;
  return (
    <>
      <fieldset className="sg-kinds sg-acc-modes">
        <legend>Sichtbarkeit</legend>
        {modesFor(props.kind).map((mode) => (
          <label key={mode} className="sg-ck">
            <input type="radio" name="sg-access-mode" checked={draft.mode === mode} onChange={() => onChange({ ...draft, mode })} /> {MODE_LABEL[mode]}
          </label>
        ))}
      </fieldset>
      {draft.mode === "only" && (
        <>
          <label>Rollen</label>
          <div className="sg-wl-pick">
            {roleChoices(snapshot, draft).map((r) => (
              <label key={r.id} className="sg-ck">
                <input type="checkbox" checked={draft.roles.includes(r.id)} onChange={(e) => onChange({ ...draft, roles: toggled(draft.roles, r.id, e.target.checked) })} />{" "}
                <bdi>{r.name}</bdi>
                {r.self_assign && <span className="sg-invstate"> FREI WÄHLBAR</span>}
                {seesAll(r) && <span className="sg-wl-dim"> sieht ohnehin jeden Kanal</span>}
              </label>
            ))}
          </div>
          <label>
            Einzelne Mitglieder{" "}
            <span className="sg-mono">
              {draft.users.length}/{MAX_ACCESS_USERS}
            </span>
          </label>
          {chosen.length > 0 && (
            <ul className="sg-acc-list" aria-label="Ausgewählte Mitglieder">
              {chosen.map((m) => (
                <li key={m.user_id}>
                  <span className="sg-acc-who">{who(m)}</span>
                  <button type="button" className="sg-link" onClick={() => onChange({ ...draft, users: toggled(draft.users, m.user_id, false) })}>
                    Entfernen
                  </button>
                </li>
              ))}
            </ul>
          )}
          {gone > 0 && (
            <div className="sg-dim">
              {gone === 1 ? "1 ausgewähltes Mitglied ist" : `${gone} ausgewählte Mitglieder sind`} nicht mehr auf dem Server und wird beim Speichern entfernt.
            </div>
          )}
          <input
            aria-label="Mitglied suchen"
            placeholder="Mitglied suchen"
            autoComplete="off"
            spellCheck={false}
            maxLength={64}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <div className="sg-wl-pick">
            {found.slice(0, PICK_MAX).map((m) => (
              <div key={m.user_id} className="sg-acc-row">
                <span className="sg-acc-who">{who(m)}</span>
                <button type="button" className="sg-link" disabled={full} onClick={() => onChange({ ...draft, users: toggled(draft.users, m.user_id, true) })}>
                  Hinzufügen
                </button>
              </div>
            ))}
            {found.length === 0 && <div className="sg-s sg-s0">{query.trim() === "" ? "Keine weiteren Mitglieder." : "Kein Mitglied mit diesem Namen."}</div>}
            {found.length > PICK_MAX && <div className="sg-dim">{found.length - PICK_MAX} weitere. Tippe einen Namen, um die Liste einzugrenzen.</div>}
          </div>
          <div className="sg-dim">Der Name hilft nur beim Auswählen. Bei gleichen Namen zeigt der Fingerabdruck, wer gemeint ist.</div>
        </>
      )}
      <div className="sg-s">{accessSummary(draft, snapshot)}</div>
      <div className="sg-dim">{ACCESS_NOTE}</div>
    </>
  );
}

/** Reads and sets who sees `target`. */
export function AccessDialog(props: { snapshot: Snapshot; target: AccessTarget; name: string; request: Request; onClose(): void }) {
  const { snapshot, target, request } = props;
  const [draft, setDraft] = useState<AccessDraft | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const alive = useAlive();
  const { kind, id } = target;

  useEffect(() => {
    let current = true;
    request({ t: "get_access", target: { kind, id } }).then(
      (m) => {
        if (!current) return;
        if (m.t === "access") setDraft(draftOf(m.access));
        else setErr("invalid");
      },
      (e) => {
        if (current) setErr(asCode(e));
      },
    );
    return () => {
      current = false;
    };
    // Loaded once per target: `request` is a new function on every render
    // and is left out of the dependencies on purpose.
  }, [kind, id]);

  const problem = draft ? draftProblem(draft) : null;
  const save = async () => {
    if (!draft || working || problem) return;
    setErr(null);
    setWorking(true);
    try {
      await request({ t: "set_access", target: { kind, id }, access: accessOf(draft, snapshot) });
      if (alive.current) props.onClose();
    } catch (e) {
      if (!alive.current) return;
      setErr(asCode(e));
      setWorking(false);
    }
  };

  return (
    <Modal label="Sichtbarkeit" onClose={props.onClose}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <h4>
          Sichtbarkeit von „<bdi>{props.name}</bdi>“
        </h4>
        {draft ? <AccessFields kind={kind} snapshot={snapshot} draft={draft} onChange={setDraft} /> : !err && <div className="sg-dim">Lade …</div>}
        {problem && <div className="sg-dim bad">{problem}</div>}
        <ErrorLine code={err} />
        <button className="btn primary sg-wide" type="submit" disabled={!draft || working || problem !== null}>
          {working ? "Bitte warten …" : "Speichern"}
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

/** Creates a channel in `category`, with its access from the start. */
export function NewChannelDialog(props: { snapshot: Snapshot; category: Category; request: Request; onClose(): void }) {
  const { snapshot, category, request } = props;
  const [draft, setDraft] = useState<AccessDraft>(newChannelDraft);
  const problem = draftProblem(draft);
  return (
    <NameDialog
      title="Kanal anlegen"
      note={
        <>
          In <bdi>{category.name}</bdi>
        </>
      }
      label="Name"
      submitLabel="Anlegen"
      withKind
      extra={
        <>
          <AccessFields kind="channel" snapshot={snapshot} draft={draft} onChange={setDraft} />
          {problem && <div className="sg-dim bad">{problem}</div>}
        </>
      }
      blocked={problem !== null}
      onSubmit={(name: string, kind: ChannelKind) => request({ t: "create_channel", category_id: category.id, kind, name, access: accessOf(draft, snapshot) })}
      onClose={props.onClose}
    />
  );
}
