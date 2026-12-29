// Interests and self-assignable roles. `InterestsPage` is the member's page
// "Kanäle & Rollen": the questions with my choice, and "Weitere".
// `OnboardingDialog` is the admin page "Aufnahme": which roles are free to
// choose, and the questions. What is offered follows `lib/onboarding.ts`;
// the server decides on every command.

import { useEffect, useRef, useState } from "react";
import {
  MAX_ANSWERS,
  MAX_QUESTIONS,
  SELF_ASSIGN_NOTE,
  addAnswer,
  addQuestion,
  answerRoles,
  answersToSend,
  badRoles,
  changeAnswer,
  changeQuestion,
  draftOfQuestions,
  draftProblem,
  markableRoles,
  moveAnswer,
  moveQuestion,
  opensText,
  otherSelfRoles,
  previewQuestions,
  questionsToSend,
  removeAnswer,
  removeQuestion,
  toggleAnswerRole,
  type EditorQuestion,
} from "../lib/onboarding";
import type { ClientMsg, Question, ServerMsg, Snapshot } from "../lib/singularity";
import { ErrorLine, Modal, asCode, useAlive } from "./common";

type Request = (msg: ClientMsg) => Promise<ServerMsg>;

async function getQuestions(request: Request) {
  const r = await request({ t: "get_questions" });
  if (r.t !== "questions") throw `error:unerwartete Antwort (${r.t})`;
  return r;
}

/** `preview`: show these questions as a new member is asked them; nothing is
 *  loaded or saved. `atJoin`: only those asked when joining. */
export function InterestsPage(props: { snapshot: Snapshot; me: string; request: Request; preview?: Question[]; atJoin?: boolean; onSaved?(): void }) {
  const { snapshot, me, request, preview } = props;
  const [loaded, setLoaded] = useState<Question[] | null>(null);
  const [chosen, setChosen] = useState<string[]>([]);
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const alive = useAlive();
  const rev = snapshot.onboarding.questions_rev;
  const isPreview = preview !== undefined;

  useEffect(() => {
    if (isPreview) return;
    let current = true;
    getQuestions(request).then(
      (r) => {
        if (!current) return;
        setLoaded(r.questions);
        setChosen(r.chosen);
      },
      (e) => {
        if (current) setErr(asCode(e));
      },
    );
    return () => {
      current = false;
    };
    // Again when the questions change; `request` is new on every render and
    // is left out on purpose.
  }, [rev, isPreview]);

  const questions = preview ?? loaded;
  const shown = questions?.filter((q) => !props.atJoin || q.at_join) ?? null;
  const toggle = (id: string) => setChosen((c) => answersToSend(questions ?? [], c, id));
  const run = async (msg: ClientMsg, done?: () => void) => {
    if (working) return;
    setErr(null);
    setWorking(true);
    try {
      await request(msg);
      if (alive.current) done?.();
    } catch (e) {
      if (alive.current) setErr(asCode(e));
    } finally {
      if (alive.current) setWorking(false);
    }
  };
  const others = !isPreview && loaded ? otherSelfRoles(snapshot, loaded, me) : [];

  return (
    <div className="sg-onb">
      {shown === null && !err && <div className="sg-dim">Lade …</div>}
      {shown !== null && shown.length === 0 && <div className="sg-dim">Es gibt keine Fragen.</div>}
      {shown?.map((q) => (
        <fieldset key={q.id} className="sg-q">
          <legend>
            <bdi>{q.title}</bdi>
          </legend>
          {q.hint && (
            <div className="sg-dim">
              <bdi>{q.hint}</bdi>
            </div>
          )}
          {q.answers.map((a) => (
            <label key={a.id} className="sg-check">
              <input type={q.multi ? "checkbox" : "radio"} name={`sg-q-${q.id}`} checked={chosen.includes(a.id)} onChange={() => toggle(a.id)} />
              <span>
                <bdi>{a.title}</bdi>
                {a.hint && (
                  <span className="sg-qhint">
                    <bdi>{a.hint}</bdi>
                  </span>
                )}
              </span>
            </label>
          ))}
          {!q.multi && q.answers.some((a) => chosen.includes(a.id)) && (
            <button type="button" className="sg-link" onClick={() => toggle(q.answers.find((a) => chosen.includes(a.id))!.id)}>
              Auswahl aufheben
            </button>
          )}
        </fieldset>
      ))}
      {others.length > 0 && (
        <>
          <div className="hsec">Weitere</div>
          <div className="sg-invlist">
            {others.map((r) => (
              <div key={r.id} className="sg-inv">
                <div className="sg-invmeta">
                  <bdi>{r.name}</bdi>
                </div>
                <button type="button" className="btn alt sm" disabled={working} onClick={() => void run({ t: "drop_self_role", role_id: r.id })}>
                  Ablegen
                </button>
              </div>
            ))}
          </div>
        </>
      )}
      <ErrorLine code={err} />
      {isPreview ? (
        <div className="sg-dim">Vorschau: Nichts wird gespeichert.</div>
      ) : (
        <button
          type="button"
          className="btn primary sg-wide"
          disabled={working || loaded === null || loaded.length === 0}
          onClick={() => void run({ t: "set_answers", answers: answersToSend(loaded ?? [], chosen, null) }, props.onSaved)}
        >
          Speichern
        </button>
      )}
    </div>
  );
}

/** What a role opens. Asked once per role shown; `onShown` once the answer
 *  is on screen. */
function Opens(props: { snapshot: Snapshot; roleId: string; request: Request; onShown?(): void }) {
  const [reply, setReply] = useState<{ categories: string[]; channels: string[]; more: boolean } | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    props.request({ t: "role_opens", id: props.roleId }).then(
      (m) => {
        if (!current || m.t !== "role_opens") return;
        setReply(m);
        props.onShown?.();
      },
      (e) => {
        if (current) setErr(asCode(e));
      },
    );
    return () => {
      current = false;
    };
  }, [props.roleId]);
  if (err) return <ErrorLine code={err} />;
  return reply ? (
    <div className="sg-qhint">
      <bdi>{opensText(reply, props.snapshot)}</bdi>
    </div>
  ) : null;
}

function FreeRoles(props: { snapshot: Snapshot; me: string; request: Request }) {
  const { snapshot, me, request } = props;
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const alive = useAlive();
  const list = markableRoles(snapshot, me);
  // The role about to be marked; `seen`: what it opens is on screen.
  const [asking, setAsking] = useState<string | null>(null);
  const [seen, setSeen] = useState(false);
  const ask = (id: string | null) => {
    setErr(null);
    setSeen(false);
    setAsking(id);
  };
  const mark = async (id: string, on: boolean) => {
    if (working) return;
    setErr(null);
    setWorking(true);
    try {
      await request({ t: "set_role_self_assign", id, on });
      if (alive.current) setAsking(null);
    } catch (e) {
      if (alive.current) setErr(asCode(e));
    } finally {
      if (alive.current) setWorking(false);
    }
  };
  return (
    <>
      <div className="hsec">Frei wählbare Rollen</div>
      <div className="sg-dim">{SELF_ASSIGN_NOTE}</div>
      {list.length === 0 && <div className="sg-dim">Noch keine eigene Rolle. Lege sie im Dialog „Rollen“ an.</div>}
      <div className="sg-checks">
        {list.map(({ role, why }) => (
          <div key={role.id}>
            <label className={`sg-check${why ? " off" : ""}`} title={why ?? undefined}>
              <input
                type="checkbox"
                checked={role.self_assign || asking === role.id}
                disabled={why !== null || working}
                onChange={(e) => {
                  // Taking the mark away is immediate; setting it is confirmed.
                  if (role.self_assign) void mark(role.id, false);
                  else ask(e.target.checked ? role.id : null);
                }}
              />
              <bdi>{role.name}</bdi>
            </label>
            {why && <div className="sg-qhint">{why}</div>}
            {role.self_assign && <Opens snapshot={snapshot} roleId={role.id} request={request} />}
            {!role.self_assign && why === null && asking === role.id && (
              <div className="sg-notice warn">
                <Opens snapshot={snapshot} roleId={role.id} request={request} onShown={() => setSeen(true)} />
                <div>Wer die Rolle wählt, bekommt diesen Zugang.</div>
                <div className="sg-qtools">
                  <button type="button" className="sg-link" onClick={() => ask(null)}>
                    Abbrechen
                  </button>
                  <button type="button" className="btn alt sm" disabled={!seen || working} onClick={() => void mark(role.id, true)}>
                    Als frei wählbar markieren
                  </button>
                </div>
              </div>
            )}
          </div>
        ))}
      </div>
      <ErrorLine code={err} />
    </>
  );
}

export function OnboardingDialog(props: { snapshot: Snapshot; me: string; request: Request; onClose(): void }) {
  const { snapshot, me, request } = props;
  const [draft, setDraft] = useState<EditorQuestion[] | null>(null);
  const [dirty, setDirty] = useState(false);
  const [preview, setPreview] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const rev = useRef(0);
  const alive = useAlive();

  const load = async () => {
    const r = await getQuestions(request);
    if (!alive.current) return;
    rev.current = r.rev;
    setDraft(draftOfQuestions(r.questions));
    setDirty(false);
  };
  useEffect(() => {
    load().catch((e) => {
      if (alive.current) setErr(asCode(e));
    });
  }, []); // once per opening

  const edit = (next: EditorQuestion[]) => {
    setDraft(next);
    setDirty(true);
  };
  const problem = draft ? draftProblem(draft, snapshot.roles) : null;
  const save = async () => {
    if (!draft || working || problem) return;
    setErr(null);
    setWorking(true);
    try {
      await request({ t: "set_questions", rev: rev.current, questions: questionsToSend(draft) });
      await load();
    } catch (e) {
      const code = asCode(e);
      // Somebody else saved first: show theirs.
      if (code === "stale") await load().catch(() => {});
      if (alive.current) setErr(code);
    } finally {
      if (alive.current) setWorking(false);
    }
  };
  const offered = answerRoles(snapshot.roles);
  const nameOf = (id: string) => snapshot.roles.find((r) => r.id === id)?.name ?? "gelöschte Rolle";

  return (
    // With unsaved changes only "Schließen" closes, not Escape or a stray click.
    <Modal label="Aufnahme" onClose={props.onClose} dismissable={!dirty}>
      <h4>Aufnahme</h4>
      {preview && draft ? (
        <>
          <div className="hsec">So sieht es ein neues Mitglied</div>
          <InterestsPage snapshot={snapshot} me={me} request={request} preview={previewQuestions(draft)} atJoin />
          <div className="sg-row">
            <button type="button" className="sg-link" onClick={() => setPreview(false)}>
              Zurück
            </button>
          </div>
        </>
      ) : (
        <div className="sg-onb">
          <FreeRoles snapshot={snapshot} me={me} request={request} />
          <div className="hsec">Fragen</div>
          {offered.length === 0 && <div className="sg-dim">Markiere zuerst oben unter „Frei wählbare Rollen“ eine Rolle.</div>}
          {draft === null && !err && <div className="sg-dim">Lade …</div>}
          {draft?.map((q, i) => (
            <fieldset key={q.key} className="sg-q">
              <legend>Frage {i + 1}</legend>
              <input aria-label="Frage" placeholder="Frage" maxLength={64} value={q.title} onChange={(e) => edit(changeQuestion(draft, q.key, { title: e.target.value }))} />
              <input aria-label="Hinweis zur Frage" placeholder="Hinweis (optional)" maxLength={140} value={q.hint} onChange={(e) => edit(changeQuestion(draft, q.key, { hint: e.target.value }))} />
              <label className="sg-check">
                <input type="checkbox" checked={q.multi} onChange={(e) => edit(changeQuestion(draft, q.key, { multi: e.target.checked }))} />
                Mehrfachauswahl
              </label>
              <label className="sg-check">
                <input type="checkbox" checked={q.at_join} onChange={(e) => edit(changeQuestion(draft, q.key, { at_join: e.target.checked }))} />
                Beim Beitritt fragen
              </label>
              {q.answers.map((a, j) => {
                const bad = badRoles(a.roles, snapshot.roles);
                return (
                  <div key={a.key} className="sg-a">
                    <input aria-label={`Antwort ${j + 1}`} placeholder={`Antwort ${j + 1}`} maxLength={64} value={a.title} onChange={(e) => edit(changeAnswer(draft, q.key, a.key, { title: e.target.value }))} />
                    <input aria-label={`Hinweis zur Antwort ${j + 1}`} placeholder="Hinweis (optional)" maxLength={140} value={a.hint} onChange={(e) => edit(changeAnswer(draft, q.key, a.key, { hint: e.target.value }))} />
                    {offered.map((r) => (
                      <label key={r.id} className="sg-check">
                        <input type="checkbox" checked={a.roles.includes(r.id)} onChange={(e) => edit(toggleAnswerRole(draft, q.key, a.key, r.id, e.target.checked))} />
                        <bdi>{r.name}</bdi>
                      </label>
                    ))}
                    {bad.map((id) => (
                      <div key={id} className="sg-dim bad">
                        <bdi>{nameOf(id)}</bdi>: nicht mehr frei wählbar{" "}
                        <button type="button" className="sg-link" onClick={() => edit(toggleAnswerRole(draft, q.key, a.key, id, false))}>
                          Entfernen
                        </button>
                      </div>
                    ))}
                    {a.roles.length === 0 && <div className="sg-dim">Ohne Rolle: ohne Wirkung.</div>}
                    <div className="sg-qtools">
                      <button type="button" className="sg-link" disabled={j === 0} onClick={() => edit(moveAnswer(draft, q.key, a.key, -1))}>
                        Nach oben
                      </button>
                      <button type="button" className="sg-link" disabled={j === q.answers.length - 1} onClick={() => edit(moveAnswer(draft, q.key, a.key, 1))}>
                        Nach unten
                      </button>
                      <button type="button" className="sg-link sg-danger" onClick={() => edit(removeAnswer(draft, q.key, a.key))}>
                        Antwort löschen
                      </button>
                    </div>
                  </div>
                );
              })}
              <button type="button" className="btn alt sm" disabled={q.answers.length >= MAX_ANSWERS} onClick={() => edit(addAnswer(draft, q.key))}>
                Antwort hinzufügen
              </button>
              <div className="sg-qtools">
                <button type="button" className="sg-link" disabled={i === 0} onClick={() => edit(moveQuestion(draft, q.key, -1))}>
                  Nach oben
                </button>
                <button type="button" className="sg-link" disabled={i === draft.length - 1} onClick={() => edit(moveQuestion(draft, q.key, 1))}>
                  Nach unten
                </button>
                <button type="button" className="sg-link sg-danger" onClick={() => edit(removeQuestion(draft, q.key))}>
                  Frage löschen
                </button>
              </div>
            </fieldset>
          ))}
          {draft !== null && (
            <>
              <button type="button" className="btn alt sm" disabled={draft.length >= MAX_QUESTIONS} onClick={() => edit(addQuestion(draft))}>
                Frage hinzufügen
              </button>
              <div className="sg-dim">
                Wer eine gelöschte Antwort gewählt hatte, behält die Rolle. Geänderte Rollen einer Antwort gelten sofort für alle, die sie gewählt haben.
              </div>
            </>
          )}
          {problem && <div className="sg-notice warn">{problem}</div>}
          <ErrorLine code={err} />
          <button type="button" className="btn primary sg-wide" disabled={!dirty || working || problem !== null} onClick={() => void save()}>
            {working ? "Bitte warten …" : "Speichern"}
          </button>
          <div className="sg-row">
            <button type="button" className="sg-link" disabled={draft === null} onClick={() => setPreview(true)}>
              So sieht es ein neues Mitglied
            </button>
            <button type="button" className="sg-link" onClick={props.onClose}>
              Schließen
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
}
