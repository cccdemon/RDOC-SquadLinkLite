// The admission of a server. `AdmissionPage` is all a waiting member sees:
// welcome, rules, consent, the questions of joining. `InterestsPage` is the
// member's page "Kanäle & Rollen": the questions with my choice, and
// "Weitere". `RulesDialog` shows the rules to read again, `ConsentDialog`
// the proof of consent, `OnboardingDialog` is the admin page "Aufnahme".
// What is offered follows `lib/onboarding.ts`; the server decides on every
// command. Rules and welcome are untrusted text (`MarkdownText`).

import { useEffect, useRef, useState } from "react";
import {
  ASK_CHOICES,
  CONSENT_DAYS_DEFAULT,
  CONSENT_NOTE,
  MAX_ANSWERS,
  MAX_CONSENT_DAYS,
  MAX_PENDING_DAYS,
  MAX_QUESTIONS,
  MAX_RULES_CHARS,
  MAX_WELCOME_CHARS,
  SELF_ASSIGN_NOTE,
  admissionSteps,
  askNote,
  consentLine,
  countsLine,
  isoDay,
  onboardingFlagKey,
  rulesAsk,
  rulesProblem,
  startChannelOptions,
  textLength,
  addAnswer,
  addQuestion,
  addYesNoQuestion,
  answerRoleChoices,
  fitProblem,
  fitRole,
  holdersOf,
  rolesToMark,
  selfAssignReasons,
  MAX_ANSWER_ROLES,
  answersToSend,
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
  type AskChoice,
  type EditorQuestion,
} from "../lib/onboarding";
import { PERM_LIST, rankOf } from "../lib/moderation";
import { permsOf, type ClientMsg, type Consent, type Question, type Role, type RulesText, type ServerMsg, type Snapshot } from "../lib/singularity";
import { ErrorLine, Modal, asCode, useAlive, useInPage, useOnReconnect, type Call } from "./common";
import { MarkdownText } from "./TextView";

type Request = (msg: ClientMsg) => Promise<ServerMsg>;

async function getQuestions(request: Request) {
  const r = await request({ t: "get_questions" });
  if (r.t !== "questions") throw `error:unerwartete Antwort (${r.t})`;
  return r;
}

/** The questions with their answers. */
function QuestionList(props: { questions: Question[]; chosen: string[]; toggle(id: string): void; markRequired?: boolean }) {
  const { chosen, toggle } = props;
  return (
    <>
      {props.questions.map((q) => (
        <fieldset key={q.id} className="sg-q">
          <legend>
            <bdi>{q.title}</bdi>
            {props.markRequired && q.required && <span className="badge sg-role">Pflicht</span>}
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
    </>
  );
}

export function InterestsPage(props: { snapshot: Snapshot; me: string; request: Request; onSaved?(): void }) {
  const { snapshot, me, request } = props;
  const [loaded, setLoaded] = useState<Question[] | null>(null);
  const [chosen, setChosen] = useState<string[]>([]);
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const alive = useAlive();
  const rev = snapshot.onboarding.questions_rev;

  useEffect(() => {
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
  }, [rev]);

  const toggle = (id: string) => setChosen((c) => answersToSend(loaded ?? [], c, id));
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
  const others = loaded ? otherSelfRoles(snapshot, loaded, me) : [];

  return (
    <div className="sg-onb">
      {loaded === null && !err && <div className="sg-dim">Lade …</div>}
      {loaded !== null && loaded.length === 0 && <div className="sg-dim">Es gibt keine Fragen.</div>}
      <QuestionList questions={loaded ?? []} chosen={chosen} toggle={toggle} />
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
      <button
        type="button"
        className="btn primary sg-wide"
        disabled={working || loaded === null || loaded.length === 0}
        onClick={() => void run({ t: "set_answers", answers: answersToSend(loaded ?? [], chosen, null) }, props.onSaved)}
      >
        Speichern
      </button>
    </div>
  );
}

async function getRules(request: Request) {
  const r = await request({ t: "get_rules" });
  if (r.t !== "rules") throw `error:unerwartete Antwort (${r.t})`;
  return r;
}

const RULES_CHANGED = "Die Regeln wurden gerade geändert. Bitte lies die neue Fassung.";

function RulesBlock({ rules, snapshot, call }: { rules: RulesText; snapshot: Snapshot; call: Call }) {
  return (
    <section>
      <div className="hsec">
        Regeln dieses Servers · Fassung {rules.version} vom {isoDay(rules.at)}
      </div>
      <div className="sg-rules">
        <MarkdownText text={rules.text} snapshot={snapshot} call={call} />
      </div>
    </section>
  );
}

interface AdmissionContent {
  welcome: string;
  rules: RulesText | null;
  mine: Consent[];
}

/** All a waiting member sees. The server admits by itself once the consent
 *  and the required answers are there; the replaced snapshot then takes this
 *  page away. `preview`: show this content as a new member sees it, nothing
 *  is loaded or sent. */
export function AdmissionPage(props: {
  serverId: string;
  serverName: string;
  snapshot: Snapshot;
  request: Request;
  call: Call;
  online: boolean;
  onLeave?(): void;
  preview?: { welcome: string; rules: RulesText | null; questions: Question[] };
}) {
  const { snapshot, request, call, preview } = props;
  const [loaded, setLoaded] = useState<AdmissionContent | null>(null);
  const [asked, setAsked] = useState<Question[] | null>(null);
  const [chosen, setChosen] = useState<string[]>([]);
  // The version I ticked: a new version is not ticked.
  const [ticked, setTicked] = useState<number | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const alive = useAlive();
  const version = snapshot.onboarding.rules_version;
  const rev = snapshot.onboarding.questions_rev;
  const isPreview = preview !== undefined;
  const live = !isPreview && props.online;

  const loadRules = async () => {
    const r = await getRules(request);
    if (alive.current) setLoaded({ welcome: r.welcome, rules: r.rules, mine: r.mine });
  };
  const fail = (e: unknown) => {
    if (alive.current) setErr(asCode(e));
  };
  useEffect(() => {
    if (!live) return;
    setErr(null);
    loadRules().catch(fail);
    // `request` is new on every render and is left out on purpose.
  }, [version, live]);
  useEffect(() => {
    if (!live) return;
    let current = true;
    getQuestions(request).then(
      (r) => {
        if (!current) return;
        setAsked(r.questions);
        setChosen(r.chosen);
      },
      (e) => {
        if (current) fail(e);
      },
    );
    return () => {
      current = false;
    };
  }, [rev, live]);

  const content = preview ? { welcome: preview.welcome, rules: preview.rules, mine: [] } : loaded;
  const questions = preview ? preview.questions : asked;
  const ready = content !== null && questions !== null;
  const steps = admissionSteps(content?.rules ?? null, questions ?? [], {
    mine: content?.mine ?? [],
    ticked: ticked !== null && ticked === content?.rules?.version,
    chosen,
  });
  // The preview shows both steps at once.
  const shown = preview ? preview.questions.filter((q) => q.at_join) : steps.questions;
  const toggle = (id: string) => setChosen((c) => answersToSend(questions ?? [], c, id));

  const run = async (f: () => Promise<void>) => {
    if (working) return;
    setErr(null);
    setNote(null);
    setWorking(true);
    try {
      await f();
    } catch (e) {
      fail(e);
    } finally {
      if (alive.current) setWorking(false);
    }
  };
  const accept = () =>
    run(async () => {
      if (!content?.rules) return;
      try {
        await request({ t: "accept_rules", version: content.rules.version });
      } catch (e) {
        if (asCode(e) !== "stale") throw e;
        if (alive.current) setNote(RULES_CHANGED);
      }
      if (alive.current) await loadRules();
    });
  const finish = () =>
    run(async () => {
      // Asked here: "Kanäle & Rollen" need not open by itself afterwards.
      try {
        localStorage.setItem(onboardingFlagKey(props.serverId), "done");
      } catch {
        /* ignore */
      }
      await request({ t: "set_answers", answers: answersToSend(questions ?? [], chosen, null) });
    });

  return (
    <div className="sg-onb sg-admission">
      <h4>
        <bdi>{props.serverName}</bdi>
      </h4>
      {!ready && !err && props.online && <div className="sg-dim">Lade …</div>}
      {content && content.welcome !== "" && <MarkdownText text={content.welcome} snapshot={snapshot} call={call} />}
      {content?.rules && <RulesBlock rules={content.rules} snapshot={snapshot} call={call} />}
      {note && <div className="sg-notice warn">{note}</div>}
      {ready && steps.rules === "ask" && (
        <>
          <div className="sg-dim">{CONSENT_NOTE}</div>
          <label className="sg-check">
            <input
              type="checkbox"
              checked={ticked !== null && ticked === content.rules?.version}
              disabled={isPreview}
              onChange={(e) => setTicked(e.target.checked ? (content.rules?.version ?? null) : null)}
            />
            Ich habe die Regeln gelesen und stimme zu
          </label>
          <button type="button" className="btn primary sg-wide" disabled={!steps.canAccept || working || !live} onClick={() => void accept()}>
            Zustimmen
          </button>
        </>
      )}
      {!preview && ready && steps.rules === "done" && <div className="sg-dim">{consentLine(content.mine, version)}</div>}
      {ready && shown.length > 0 && (
        <section>
          <div className="hsec">Was interessiert dich?</div>
          <QuestionList questions={shown} chosen={chosen} toggle={toggle} markRequired />
          <div className="sg-dim">Du kannst das später unter „Kanäle & Rollen“ ändern.</div>
          <button type="button" className="btn primary sg-wide" disabled={!steps.canFinish || working || !live} onClick={() => void finish()}>
            Fertig
          </button>
        </section>
      )}
      <ErrorLine code={err} />
      {isPreview ? (
        <div className="sg-dim">Vorschau: Nichts wird gespeichert.</div>
      ) : (
        <div className="sg-row">
          <button type="button" className="sg-link sg-danger" onClick={props.onLeave}>
            Server verlassen
          </button>
        </div>
      )}
    </div>
  );
}

/** The welcome of a server, shown once after joining to who does not wait. */
export function WelcomeDialog(props: { serverName: string; welcome: string; snapshot: Snapshot; call: Call; onClose(): void }) {
  return (
    <Modal label="Willkommen" onClose={props.onClose}>
      <h4>
        <bdi>{props.serverName}</bdi>
      </h4>
      <div className="sg-onb">
        <MarkdownText text={props.welcome} snapshot={props.snapshot} call={props.call} />
        <button type="button" className="btn primary sg-wide" onClick={props.onClose}>
          Weiter
        </button>
      </div>
    </Modal>
  );
}

/** "Regeln": the rules in force, to read again, and where I stand. */
export function RulesDialog(props: { snapshot: Snapshot; request: Request; call: Call; onClose(): void }) {
  const { snapshot, request, call } = props;
  const [loaded, setLoaded] = useState<AdmissionContent | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [ticked, setTicked] = useState<number | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const alive = useAlive();
  const version = snapshot.onboarding.rules_version;
  useEffect(() => {
    let current = true;
    getRules(request).then(
      (r) => {
        if (current) setLoaded(r);
      },
      (e) => {
        if (current) setErr(asCode(e));
      },
    );
    return () => {
      current = false;
    };
  }, [version]);
  // Asked to consent again before a deadline: the same step as on the
  // admission page.
  const steps = admissionSteps(loaded?.rules ?? null, [], { mine: loaded?.mine ?? [], ticked: ticked !== null && ticked === loaded?.rules?.version, chosen: [] });
  const asking = snapshot.consent_due !== null && steps.rules === "ask";
  const accept = async () => {
    if (working || !loaded?.rules) return;
    setErr(null);
    setNote(null);
    setWorking(true);
    try {
      await request({ t: "accept_rules", version: loaded.rules.version });
    } catch (e) {
      if (!alive.current) return;
      if (asCode(e) === "stale") setNote(RULES_CHANGED);
      else setErr(asCode(e));
    }
    try {
      const r = await getRules(request);
      if (alive.current) setLoaded(r);
    } catch (e) {
      if (alive.current) setErr(asCode(e));
    } finally {
      if (alive.current) setWorking(false);
    }
  };
  return (
    <Modal label="Regeln" onClose={props.onClose}>
      <h4>Regeln</h4>
      <div className="sg-onb">
        {loaded === null && !err && <div className="sg-dim">Lade …</div>}
        {loaded && loaded.rules === null && <div className="sg-dim">Dieser Server hat keine Regeln.</div>}
        {loaded?.rules && (
          <>
            <RulesBlock rules={loaded.rules} snapshot={snapshot} call={call} />
            {note && <div className="sg-notice warn">{note}</div>}
            <div className="sg-dim">{consentLine(loaded.mine, loaded.rules.version)}</div>
            <div className="sg-dim">{CONSENT_NOTE}</div>
            {asking && (
              <>
                <label className="sg-check">
                  <input type="checkbox" checked={ticked !== null && ticked === loaded.rules.version} onChange={(e) => setTicked(e.target.checked ? (loaded.rules?.version ?? null) : null)} />
                  Ich habe die Regeln gelesen und stimme zu
                </label>
                <button type="button" className="btn primary sg-wide" disabled={!steps.canAccept || working} onClick={() => void accept()}>
                  Zustimmen
                </button>
              </>
            )}
          </>
        )}
        <ErrorLine code={err} />
        <div className="sg-row">
          <button type="button" className="sg-link" onClick={props.onClose}>
            Schließen
          </button>
        </div>
      </div>
    </Modal>
  );
}

/** The consents of one key, one line each. */
export function ConsentLines({ consents }: { consents: Consent[] }) {
  if (consents.length === 0) return <div className="sg-dim">Keine Zustimmung gespeichert.</div>;
  return (
    <>
      {consents.map((c, i) => (
        <div key={i}>
          Fassung {c.version} zugestimmt am {isoDay(c.at)}.
        </div>
      ))}
    </>
  );
}

/** The proof of consent of a member: my own, or anyone's for who may read
 *  the moderation log. */
export function ConsentDialog(props: { userId: string; name: string; own: boolean; current: number | null; request: Request; onClose(): void }) {
  const [reply, setReply] = useState<{ fingerprint: string; consents: Consent[] } | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    props.request({ t: "get_consents", user_id: props.userId }).then(
      (r) => {
        if (current && r.t === "consents") setReply(r);
      },
      (e) => {
        if (current) setErr(asCode(e));
      },
    );
    return () => {
      current = false;
    };
  }, [props.userId]);
  return (
    <Modal label="Zustimmung zu den Regeln" onClose={props.onClose}>
      <h4>Zustimmung zu den Regeln</h4>
      <div className="sg-s sg-s0">
        <bdi>{props.name}</bdi>
      </div>
      {reply === null && !err && <div className="sg-dim">Lade …</div>}
      {reply && (
        <>
          <div className="sg-fp">{reply.fingerprint}</div>
          {/* "Before the rules" only says something while there are rules. */}
          {props.own && (reply.consents.length > 0 || props.current !== null) ? <div>{consentLine(reply.consents, props.current)}</div> : <ConsentLines consents={reply.consents} />}
        </>
      )}
      <ErrorLine code={err} />
      <div className="sg-row">
        <button type="button" className="sg-link" onClick={props.onClose}>
          Schließen
        </button>
      </div>
    </Modal>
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

/** One role of an answer: fits (and is marked on saving), or why not, with
 *  "Passend machen" where I may change the role. */
function AnswerRole(props: { snapshot: Snapshot; me: string; request: Request; id: string; where: string; onRemove(): void; onShown(id: string): void }) {
  const { snapshot, me, request, id } = props;
  const role = snapshot.roles.find((r) => r.id === id);
  const [confirm, setConfirm] = useState(false);
  const [working, setWorking] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const alive = useAlive();
  const fitButton = useRef<HTMLButtonElement>(null);
  const cancel = () => {
    setConfirm(false);
    setErr(null);
    requestAnimationFrame(() => fitButton.current?.focus());
  };
  const remove = (
    <button type="button" className="sg-link" aria-label={`Rolle ${role?.name ?? ""} von ${props.where} entfernen`} onClick={props.onRemove}>
      Entfernen
    </button>
  );
  if (!role) {
    return (
      <div className="sg-arole">
        <div className="sg-arole-head">
          <span className="bad">gelöschte Rolle</span>
          {remove}
        </div>
      </div>
    );
  }
  const reasons = selfAssignReasons(role);
  const problem = reasons.length > 0 ? fitProblem(role, rankOf(snapshot, me), permsOf(snapshot, me)) : null;
  const fit = fitRole(role);
  const lost = PERM_LIST.filter((p) => (role.perms & p.bit) !== 0 && (fit.perms & p.bit) === 0).map((p) => p.label);
  const holders = holdersOf(snapshot, role.id);
  const makeFit = async () => {
    if (working) return;
    setErr(null);
    setWorking(true);
    try {
      await request({ t: "update_role", id: role.id, name: role.name, perms: fit.perms, rank: fit.rank });
      if (alive.current) setConfirm(false);
    } catch (e) {
      if (alive.current) setErr(asCode(e));
    } finally {
      if (alive.current) setWorking(false);
    }
  };
  return (
    <div className="sg-arole">
      <div className="sg-arole-head">
        <span className="sg-arole-name">
          Rolle: <bdi>{role.name}</bdi>
        </span>
        {remove}
      </div>
      {reasons.length === 0 && !role.self_assign && (
        <div className="sg-qhint">
          <Opens snapshot={snapshot} roleId={role.id} request={request} onShown={() => props.onShown(role.id)} />
          <div>Wird beim Speichern freigegeben: Wer diese Antwort wählt, bekommt diesen Zugang.</div>
        </div>
      )}
      {reasons.length > 0 && (
        <div className="sg-notice warn">
          <div>Passt nicht: {reasons.join(", ")}.</div>
          {problem !== null && <div>{problem}</div>}
          {problem === null && !confirm && (
            <div className="sg-qtools">
              <button type="button" ref={fitButton} className="btn alt sm" aria-label={`${role.name} passend machen`} onClick={() => setConfirm(true)}>
                Passend machen
              </button>
            </div>
          )}
          {problem === null && confirm && (
            <>
              <div>
                <bdi>{role.name}</bdi> bekommt Rang 0{role.rank !== 0 ? ` (bisher ${role.rank})` : ""}
                {lost.length > 0 ? ` und verliert: ${lost.join(", ")}` : ""}. {holders === 1 ? "1 Mitglied hat" : `${holders} Mitglieder haben`} diese Rolle.
              </div>
              <div className="sg-qtools">
                <button type="button" className="sg-link" onClick={cancel}>
                  Abbrechen
                </button>
                <button type="button" className="btn alt sm" autoFocus disabled={working} onClick={() => void makeFit()}>
                  Passend machen
                </button>
              </div>
            </>
          )}
          <ErrorLine code={err} />
        </div>
      )}
    </div>
  );
}

/** The roles of one answer and the choice of another: picked in the list,
 *  added with the button (a list that adds on change adds while one browses
 *  it with the arrow keys). */
function AnswerRoles(props: {
  snapshot: Snapshot;
  me: string;
  request: Request;
  roles: string[];
  choices: Role[];
  set(ids: string[]): void;
  where: string;
  onShown(id: string): void;
}) {
  const { roles, choices } = props;
  const rest = choices.filter((r) => !roles.includes(r.id));
  const [picked, setPicked] = useState("");
  const pick = rest.some((r) => r.id === picked) ? picked : "";
  return (
    <>
      {roles.length === 0 && <div className="sg-dim">Vergibt keine Rolle.</div>}
      {roles.map((id) => (
        <AnswerRole
          key={id}
          snapshot={props.snapshot}
          me={props.me}
          request={props.request}
          id={id}
          where={props.where}
          onShown={props.onShown}
          onRemove={() => props.set(roles.filter((r) => r !== id))}
        />
      ))}
      {roles.length < MAX_ANSWER_ROLES && rest.length > 0 && (
        <div className="sg-arole-pick">
          <select aria-label={`Rolle für ${props.where}`} value={pick} onChange={(e) => setPicked(e.target.value)}>
            <option value="">Rolle wählen …</option>
            {rest.map((r) => (
              <option key={r.id} value={r.id}>
                {r.name}
                {selfAssignReasons(r).length > 0 ? " (passt noch nicht)" : ""}
              </option>
            ))}
          </select>
          <button
            type="button"
            className="btn alt sm"
            aria-label={`Rolle zu ${props.where} hinzufügen`}
            disabled={pick === ""}
            onClick={() => {
              props.set([...roles, pick]);
              setPicked("");
            }}
          >
            Hinzufügen
          </button>
        </div>
      )}
    </>
  );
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
      <div className="hsec" data-jump="roles">
        Freigegebene Rollen
      </div>
      <div className="sg-dim">
        Nur eine freigegebene Rolle kann eine Antwort vergeben. Eine Rolle an einer Antwort wird beim Speichern der Fragen von selbst freigegeben. Ohne
        Antwort kann ein Mitglied eine Rolle nicht nehmen, nur ablegen. Nimmst du einer Rolle an einer Antwort hier die Freigabe, vergibt die Antwort sie
        nicht mehr, bis du die Fragen wieder speicherst. {SELF_ASSIGN_NOTE}
      </div>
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

/** What the admin page shows of the server's settings. */
type Settings = Extract<ServerMsg, { t: "onboarding" }>;

export function OnboardingDialog(props: { snapshot: Snapshot; me: string; request: Request; call: Call; onClose(): void }) {
  const { snapshot, me, request, call } = props;
  const inPage = useInPage();
  const [draft, setDraft] = useState<EditorQuestion[] | null>(null);
  const [dirty, setDirty] = useState(false);
  const [preview, setPreview] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  // A failed load is shown where the content is missing, with "Erneut laden";
  // which one failed is kept, so that exactly that one is loaded again.
  const [failed, setFailed] = useState<{ questions?: string; settings?: string }>({});
  const loadErr = failed.settings ?? failed.questions ?? null;
  const loaded = (what: "questions" | "settings") => setFailed((f) => ({ ...f, [what]: undefined }));
  const [working, setWorking] = useState(false);
  const rev = useRef(0);
  const root = useRef<HTMLDivElement>(null);
  const alive = useAlive();
  // The settings as the server has them; what I changed is kept apart, so a
  // reload does not overwrite it.
  const [settings, setSettings] = useState<Settings | null>(null);
  const [inForce, setInForce] = useState<RulesText | null>(null);
  const [rulesDraft, setRulesDraft] = useState<string | null>(null);
  const [drafting, setDrafting] = useState(false);
  const [askOff, setAskOff] = useState(false);
  // Whom the next version asks; "for new members" is the default.
  const [ask, setAsk] = useState<AskChoice>("new");
  const [askDays, setAskDays] = useState(String(CONSENT_DAYS_DEFAULT));
  const [changed, setChanged] = useState<{ welcome?: string; start?: string; days?: string }>({});
  const version = snapshot.onboarding.rules_version;

  const load = async () => {
    const r = await getQuestions(request);
    if (!alive.current) return;
    rev.current = r.rev;
    setDraft(draftOfQuestions(r.questions));
    setDirty(false);
    loaded("questions");
  };
  const loadSettings = async () => {
    const o = await request({ t: "get_onboarding" });
    if (o.t !== "onboarding") throw `error:unerwartete Antwort (${o.t})`;
    const r = await getRules(request);
    if (!alive.current) return;
    setSettings(o);
    setInForce(r.rules);
    loaded("settings");
  };
  const fail = (e: unknown) => {
    if (alive.current) setErr(asCode(e));
  };
  const failLoad = (what: "questions" | "settings") => (e: unknown) => {
    if (alive.current) setFailed((f) => ({ ...f, [what]: asCode(e) }));
  };
  useEffect(() => {
    load().catch(failLoad("questions"));
  }, []); // once per opening
  useEffect(() => {
    loadSettings().catch(failLoad("settings"));
    // Again when the rules change.
  }, [version]);
  // The settings and rules are kept apart from what I changed, and the
  // questions can only fail before there is a draft: nothing typed is lost.
  const retry = () => {
    setFailed({});
    if (failed.questions !== undefined) load().catch(failLoad("questions"));
    if (failed.settings !== undefined) loadSettings().catch(failLoad("settings"));
  };
  useOnReconnect(() => {
    if (loadErr !== null) retry();
  });
  // On the page Escape leaves the preview first, the page only after that.
  // In the capture phase, so that it comes before the page's own handler.
  useEffect(() => {
    if (!inPage || !preview) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      if (document.querySelector(".sg-modal, .sg-menu, .settings-overlay")) return;
      const t = e.target;
      if (!(t === document.body || (t instanceof Element && t.closest(".sg-settings")))) return;
      e.preventDefault();
      setPreview(false);
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [inPage, preview]);
  const jump = (key: string) => root.current?.querySelector(`[data-jump="${key}"]`)?.scrollIntoView({ block: "start" });

  const edit = (next: EditorQuestion[]) => {
    setDraft(next);
    setDirty(true);
  };
  const run = async (f: () => Promise<void>) => {
    if (working) return;
    setErr(null);
    setWorking(true);
    try {
      await f();
    } catch (e) {
      fail(e);
    } finally {
      if (alive.current) setWorking(false);
    }
  };
  const problem = draft ? draftProblem(draft, snapshot.roles) : null;
  // The draft's problem shows after the first try to save, not while typing.
  const [tried, setTried] = useState(false);
  // Roles whose openings were on screen: saving releases a role only after
  // the admin saw what it opens.
  const [shown, setShown] = useState<ReadonlySet<string>>(new Set());
  const onShown = (id: string) => setShown((s) => (s.has(id) ? s : new Set(s).add(id)));
  const toMark = draft ? rolesToMark(draft, snapshot.roles) : [];
  const unseen = toMark.some((id) => !shown.has(id));
  const save = () => {
    if (!draft) return;
    setTried(true);
    if (problem || unseen) return;
    void run(async () => {
      // Roles at an answer become self-assignable first; the server refuses
      // questions that give a role not marked.
      for (const id of toMark) await request({ t: "set_role_self_assign", id, on: true });
      try {
        await request({ t: "set_questions", rev: rev.current, questions: questionsToSend(draft) });
      } catch (e) {
        // Somebody else saved first: show theirs.
        if (asCode(e) === "stale") await load().catch(() => {});
        throw e;
      }
      await load();
      if (alive.current) setTried(false);
    });
  };

  // ----- rules
  const rulesOn = inForce !== null || drafting;
  const rulesText = rulesDraft ?? inForce?.text ?? "";
  const rulesBad = rulesOn ? rulesProblem(rulesText) : null;
  const rulesNew = inForce === null || rulesText.trim() !== inForce.text;
  const asked = rulesAsk(ask, askDays);
  const publish = () =>
    run(async () => {
      if (asked === null) return;
      await request({ t: "publish_rules", text: rulesText, ask: asked });
      if (!alive.current) return;
      setRulesDraft(null);
      setDrafting(false);
      setAsk("new");
      setAskDays(String(CONSENT_DAYS_DEFAULT));
      await loadSettings();
    });
  const retire = () =>
    run(async () => {
      await request({ t: "retire_rules" });
      if (!alive.current) return;
      setAskOff(false);
      setRulesDraft(null);
      setDrafting(false);
      await loadSettings();
    });
  const toggleRules = (on: boolean) => {
    if (on) {
      setAskOff(false);
      setDrafting(true);
    } else if (inForce !== null) setAskOff(true);
    else {
      setDrafting(false);
      setRulesDraft(null);
    }
  };

  // ----- welcome and clean-up
  const textChannels = startChannelOptions(snapshot);
  const welcome = changed.welcome ?? settings?.welcome ?? "";
  const startWanted = changed.start ?? settings?.start_channel ?? "";
  // A channel that is gone counts as the default.
  const start = textChannels.some((c) => c.id === startWanted) ? startWanted : "";
  const days = changed.days ?? String(settings?.pending_days ?? "");
  const welcomeBad = textLength(welcome) > MAX_WELCOME_CHARS ? `Der Willkommenstext darf höchstens ${MAX_WELCOME_CHARS} Zeichen haben.` : null;
  const daysBad = /^\d+$/.test(days) && Number(days) <= MAX_PENDING_DAYS ? null : `Gib eine Zahl von 0 bis ${MAX_PENDING_DAYS} an.`;
  const settingsDirty = Object.keys(changed).length > 0;
  const saveSettings = () =>
    run(async () => {
      await request({ t: "set_onboarding", welcome, start_channel: start === "" ? null : start, pending_days: Number(days) });
      if (!alive.current) return;
      await loadSettings();
      if (alive.current) setChanged({});
    });

  const choices = answerRoleChoices(snapshot, me);

  return (
    // With unsaved changes only "Schließen" closes, not Escape or a stray click.
    <Modal label="Aufnahme" onClose={props.onClose} dismissable={!dirty && !settingsDirty && rulesDraft === null}>
      <h4>Aufnahme</h4>
      {preview && draft ? (
        <>
          <div className="hsec">So sieht es ein neues Mitglied</div>
          <AdmissionPage
            serverId={snapshot.server_id}
            serverName={snapshot.server_name}
            snapshot={snapshot}
            request={request}
            call={call}
            online
            preview={{
              welcome,
              rules: rulesOn && !rulesProblem(rulesText) ? { version: rulesNew ? (version ?? 0) + 1 : (version ?? 1), text: rulesText.trim(), at: rulesNew || !inForce ? Date.now() / 1000 : inForce.at } : null,
              questions: previewQuestions(draft),
            }}
          />
          <div className="sg-row">
            <button type="button" className="sg-link" onClick={() => setPreview(false)}>
              Zurück
            </button>
          </div>
        </>
      ) : (
        <div className="sg-onb" ref={root}>
          {inPage && (
            <nav className="sg-jumps" aria-label="Teile von Aufnahme">
              {(
                [
                  ["rules", "Regeln"],
                  ["welcome", "Willkommen"],
                  ["start", "Startkanal"],
                  ["questions", "Fragen"],
                  ["roles", "Freigegebene Rollen"],
                ] as const
              ).map(([key, label]) => (
                <button key={key} type="button" className="sg-link" onClick={() => jump(key)}>
                  {label}
                </button>
              ))}
              <button type="button" className="btn alt sm sg-jumpprev" disabled={draft === null || settings === null} onClick={() => setPreview(true)}>
                So sieht es ein neues Mitglied
              </button>
            </nav>
          )}
          {loadErr && (
            <div className="sg-loaderr">
              <ErrorLine code={loadErr} />
              <button type="button" className="btn alt sm" onClick={retry}>
                Erneut laden
              </button>
            </div>
          )}
          <div className="hsec" data-jump="rules">
            Regeln
          </div>
          {settings === null && !loadErr && <div className="sg-dim">Lade …</div>}
          {settings !== null && (
            <>
              <label className="sg-check">
                <input type="checkbox" checked={rulesOn && !askOff} disabled={working} onChange={(e) => toggleRules(e.target.checked)} />
                Neue Mitglieder müssen den Regeln zustimmen
              </label>
              {askOff && (
                <div className="sg-notice warn">
                  <div>Die Regeln ausschalten? Wem nur die Zustimmung fehlt, wird sofort aufgenommen. Die gespeicherten Zustimmungen bleiben.</div>
                  <div className="sg-qtools">
                    <button type="button" className="sg-link" onClick={() => setAskOff(false)}>
                      Abbrechen
                    </button>
                    <button type="button" className="btn alt sm" disabled={working} onClick={() => void retire()}>
                      Ausschalten
                    </button>
                  </div>
                </div>
              )}
              {rulesOn && !askOff && (
                <>
                  <div className={`sg-rulesed${textLength(rulesText) > 0 ? " two" : ""}`}>
                    <div>
                      <textarea aria-label="Regeltext" rows={8} placeholder="Regeltext" value={rulesText} onChange={(e) => setRulesDraft(e.target.value)} />
                      <div className={`sg-dim${textLength(rulesText) > MAX_RULES_CHARS ? " bad" : ""}`}>
                        {textLength(rulesText)} / {MAX_RULES_CHARS} Zeichen
                      </div>
                    </div>
                    {textLength(rulesText) > 0 && (
                      <div className="sg-rulesprev">
                        <div className="sg-dim">Vorschau</div>
                        <div className="sg-rules">
                          <MarkdownText text={rulesText.trim()} snapshot={snapshot} call={call} />
                        </div>
                      </div>
                    )}
                  </div>
                  {rulesBad && rulesDraft !== null && <div className="sg-notice warn">{rulesBad}</div>}
                  <fieldset className="sg-kinds">
                    <legend>Wen die neue Fassung fragt</legend>
                    {ASK_CHOICES.map((c) => (
                      <label key={c.value} className="sg-ck">
                        <input type="radio" name="sg-rules-ask" checked={ask === c.value} onChange={() => setAsk(c.value)} /> {c.label}
                      </label>
                    ))}
                  </fieldset>
                  {ask === "deadline" && (
                    <>
                      <label htmlFor="sg-ask-days">Frist in Tagen</label>
                      <input id="sg-ask-days" type="number" min={1} max={MAX_CONSENT_DAYS} value={askDays} onChange={(e) => setAskDays(e.target.value)} />
                      {asked === null && <div className="sg-notice warn">Gib eine Zahl von 1 bis {MAX_CONSENT_DAYS} an.</div>}
                    </>
                  )}
                  <div className={ask === "now" ? "sg-notice warn" : "sg-dim"}>{askNote(ask)}</div>
                  <button
                    type="button"
                    className={`btn primary sg-wide${rulesNew && rulesBad === null ? " sg-due" : ""}`}
                    disabled={working || rulesBad !== null || !rulesNew || asked === null}
                    onClick={() => void publish()}
                  >
                    Regeln veröffentlichen
                  </button>
                </>
              )}
              {inForce !== null && <div>{countsLine(settings)}</div>}
              {settings.versions.map((v) => (
                <div key={v.version} className="sg-dim">
                  Fassung {v.version} · {isoDay(v.at)} · <bdi>{v.by_name}</bdi>
                  {v.due_at !== null && <> · alle gefragt, Frist {isoDay(v.due_at)}</>}
                </div>
              ))}

              <div className="hsec" data-jump="welcome">
                Willkommen
              </div>
              <textarea aria-label="Willkommenstext" rows={4} placeholder="Willkommenstext (optional)" value={welcome} onChange={(e) => setChanged((c) => ({ ...c, welcome: e.target.value }))} />
              {welcomeBad && <div className="sg-notice warn">{welcomeBad}</div>}
              <div className="hsec" data-jump="start">
                Startkanal
              </div>
              <div className="sg-dim">Hier landet ein neues Mitglied nach der Aufnahme. Standard: der erste Textkanal, den es sieht.</div>
              <label htmlFor="sg-start">Kanal</label>
              <select id="sg-start" value={start} onChange={(e) => setChanged((c) => ({ ...c, start: e.target.value }))}>
                <option value="">Standard (erster Textkanal)</option>
                {textChannels.map((c) => (
                  <option key={c.id} value={c.id}>
                    {c.name}
                  </option>
                ))}
              </select>

              <div className="hsec">Aufräumen</div>
              <label htmlFor="sg-days" className="sg-lbl-long">
                Wartende entfernen nach (Tagen)
              </label>
              <input id="sg-days" type="number" min={0} max={MAX_PENDING_DAYS} value={days} onChange={(e) => setChanged((c) => ({ ...c, days: e.target.value }))} />
              <div className="sg-dim">0 = nie. Gilt für neue Mitglieder, die nie aufgenommen wurden.</div>
              {daysBad && <div className="sg-notice warn">{daysBad}</div>}
              <button
                type="button"
                className={`btn primary sg-wide${settingsDirty ? " sg-due" : ""}`}
                disabled={!settingsDirty || working || welcomeBad !== null || daysBad !== null}
                onClick={() => void saveSettings()}
              >
                Willkommen, Startkanal und Aufräumen speichern
              </button>
            </>
          )}
          <div className="hsec" data-jump="questions">
            Fragen
          </div>
          <div className="sg-dim">Jede Antwort kann Rollen vergeben. Wer die Antwort wählt, bekommt sie.</div>
          {choices.length === 0 && <div className="sg-dim">Noch keine eigene Rolle unter deinem Rang. Lege sie unter „Rollen“ an.</div>}
          {draft === null && !loadErr && <div className="sg-dim">Lade …</div>}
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
              <label className={`sg-check${q.at_join ? "" : " off"}`} title="Ein neues Mitglied wartet, bis es eine Antwort gewählt hat. Gilt nur für Fragen beim Beitritt.">
                <input type="checkbox" checked={q.at_join && q.required} disabled={!q.at_join} onChange={(e) => edit(changeQuestion(draft, q.key, { required: e.target.checked }))} />
                Pflicht
              </label>
              {q.answers.map((a, j) => {
                return (
                  <div key={a.key} className="sg-a">
                    <input aria-label={`Antwort ${j + 1}`} placeholder={`Antwort ${j + 1}`} maxLength={64} value={a.title} onChange={(e) => edit(changeAnswer(draft, q.key, a.key, { title: e.target.value }))} />
                    <input aria-label={`Hinweis zur Antwort ${j + 1}`} placeholder="Hinweis (optional)" maxLength={140} value={a.hint} onChange={(e) => edit(changeAnswer(draft, q.key, a.key, { hint: e.target.value }))} />
                    <AnswerRoles
                      snapshot={snapshot}
                      me={me}
                      request={request}
                      roles={a.roles}
                      choices={choices}
                      where={`Frage ${i + 1}, Antwort ${j + 1}`}
                      onShown={onShown}
                      set={(ids) => edit(changeAnswer(draft, q.key, a.key, { roles: ids }))}
                    />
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
              <div className="sg-qadd">
                <button type="button" className="btn alt sm" disabled={draft.length >= MAX_QUESTIONS} onClick={() => edit(addYesNoQuestion(draft))}>
                  Ja/Nein-Frage
                </button>
                <button type="button" className="btn alt sm" disabled={draft.length >= MAX_QUESTIONS} onClick={() => edit(addQuestion(draft))}>
                  Leere Frage
                </button>
              </div>
              <div className="sg-dim">
                Wer eine gelöschte Antwort gewählt hatte, behält die Rolle. Geänderte Rollen einer Antwort gelten sofort für alle, die sie gewählt haben.
              </div>
            </>
          )}
          {tried && problem && <div className="sg-notice warn">{problem}</div>}
          {!dirty && toMark.length > 0 && <div className="sg-dim">Eine Rolle an einer Antwort ist nicht freigegeben. Speichern gibt sie wieder frei.</div>}
          <ErrorLine code={err} />
          <button type="button" className={`btn primary sg-wide${dirty ? " sg-due" : ""}`} disabled={(!dirty && toMark.length === 0) || working || unseen || (tried && problem !== null)} onClick={() => void save()}>
            {working ? "Bitte warten …" : "Fragen speichern"}
          </button>
          <FreeRoles snapshot={snapshot} me={me} request={request} />
          <div className="sg-row">
            <button type="button" className="sg-link" disabled={draft === null || settings === null} onClick={() => setPreview(true)}>
              So sieht es ein neues Mitglied
            </button>
            {!inPage && (
              <button type="button" className="sg-link" onClick={props.onClose}>
                Schließen
              </button>
            )}
          </div>
        </div>
      )}
    </Modal>
  );
}
