// Interests and self-assignable roles, the pure part: what is offered and
// what is sent. The server decides (store.rs, inside the transaction); this
// mirrors its rules so the UI does not offer what it would refuse.

import { PERM_LIST, mayShapeRole, rankOf, rolesByRank } from "./moderation";
import { PERM, buildTree, cleanName, type Channel, type Consent, type Question, type QuestionDraft, type Role, type RulesAsk, type RulesText, type Snapshot } from "./singularity";

export const MAX_QUESTIONS = 10;
export const MAX_ANSWERS = 12;
export const MAX_ANSWER_ROLES = 5;
export const HINT_MAX = 140;
/** All questions together, serialized, stay below this. */
export const MAX_QUESTIONS_BYTES = 48 * 1024;

/** The only rights a self-assignable role may carry. */
export const SELF_ASSIGN_ALLOWED = PERM.SEE_CHANNEL | PERM.JOIN | PERM.SPEAK | PERM.WRITE | PERM.ATTACH | PERM.OPEN_THREAD;

export const SELF_ASSIGN_NOTE =
  "Frei wählbar kann nur eine eigene Rolle mit Rang 0 sein, die höchstens Kanäle sehen, Funkkanäle betreten, sprechen, schreiben, Dateien anhängen und Forum-Themen eröffnen darf. Wer sie wählt, sieht alle Kanäle, die sie öffnet.";

/** The rule of `may_self_assign` in Rust. */
export function maySelfAssign(role: Role): boolean {
  // The bound first: `&` only sees the low 32 bits.
  return !role.builtin && role.rank === 0 && role.perms < 2 ** 31 && (role.perms & ~SELF_ASSIGN_ALLOWED) === 0;
}

/** Why a role cannot be self-assignable, each reason on its own; empty when
 *  it can. */
export function selfAssignReasons(role: Role): string[] {
  if (role.builtin) return ["eingebaute Rolle"];
  const out: string[] = [];
  if (role.rank !== 0) out.push(`Rang ${role.rank} statt 0`);
  if (role.perms >= 2 ** 31) out.push("unbekannte Rechte");
  for (const p of PERM_LIST) {
    if ((role.perms & p.bit) !== 0 && (p.bit & SELF_ASSIGN_ALLOWED) === 0) out.push(`Recht „${p.label}“ ist nicht frei wählbar`);
  }
  return out;
}

/** The roles an answer may be given in the editor: my custom roles below my
 *  rank, fitting or not (a role that does not fit says why). */
export function answerRoleChoices(s: Snapshot, me: string): Role[] {
  const mine = rankOf(s, me);
  return rolesByRank(s.roles.filter((r) => !r.builtin && r.rank < mine));
}

/** Rank and rights of a role made fit to be self-assignable. */
export function fitRole(role: Role): { rank: 0; perms: number } {
  return { rank: 0, perms: role.perms & SELF_ASSIGN_ALLOWED };
}

/** Why I may not make this role fit (`update_role` with `fitRole`), or null. */
export function fitProblem(role: Role, myRank: number, myPerms: number): string | null {
  if (role.builtin) return "Eine eingebaute Rolle kann nicht frei wählbar werden.";
  if ((myPerms & PERM.MANAGE_ROLES) === 0) return "Dafür brauchst du das Recht „Rollen verwalten“.";
  if (role.rank >= myRank) return "Die Rolle steht nicht unter deinem Rang.";
  const fit = fitRole(role);
  // `update_role` refuses to change a right the actor does not hold itself
  // (the bound first: `&` only sees the low 32 bits).
  const removedOk = role.perms < 2 ** 31 && (role.perms & ~fit.perms & ~myPerms) === 0;
  return removedOk && mayShapeRole(myRank, myPerms, fit.rank, fit.perms) ? null : "Die Rolle hat Rechte, die du selbst nicht hast. Ändern kann sie nur, wer sie hat.";
}

/** Those of an answer's roles the server would refuse: gone, or not
 *  harmless. A harmless role not marked yet is marked on saving. */
export function badRoles(ids: string[], roles: Role[]): string[] {
  const ok = new Set(roles.filter(maySelfAssign).map((r) => r.id));
  return ids.filter((id) => !ok.has(id));
}

/** The roles of the draft's answers to mark self-assignable before the
 *  questions are saved: harmless and not marked yet, first-seen order. */
export function rolesToMark(d: EditorQuestion[], roles: Role[]): string[] {
  const out: string[] = [];
  for (const id of d.flatMap((q) => q.answers.flatMap((a) => a.roles))) {
    const r = roles.find((x) => x.id === id);
    if (r && !r.self_assign && maySelfAssign(r) && !out.includes(id)) out.push(id);
  }
  return out;
}

export interface Markable {
  role: Role;
  /** Why I may not change the mark; null: I may. */
  why: string | null;
}

/** The custom roles, each with whether I may mark it or take the mark away. */
export function markableRoles(s: Snapshot, me: string): Markable[] {
  const mine = rankOf(s, me);
  return rolesByRank(s.roles.filter((r) => !r.builtin)).map((role) => {
    let why: string | null = null;
    if (role.rank >= mine) why = "Die Rolle steht nicht unter deinem Rang.";
    else if (!role.self_assign && !maySelfAssign(role)) why = `Passt nicht: ${selfAssignReasons(role).join(", ")}.`;
    return { role, why };
  });
}

/** How many members hold the role. */
export function holdersOf(s: Snapshot, roleId: string): number {
  return s.members.filter((m) => m.roles.includes(roleId)).length;
}

// ---------------------------------------------------------------------- editor

/** A question in the editor. `key` names it while it has no id. */
export interface EditorAnswer {
  key: string;
  id: string | null;
  title: string;
  hint: string;
  roles: string[];
}

export interface EditorQuestion {
  key: string;
  id: string | null;
  title: string;
  hint: string;
  multi: boolean;
  at_join: boolean;
  required: boolean;
  answers: EditorAnswer[];
}

let lastKey = 0;
const newKey = () => `neu-${++lastKey}`;

export function draftOfQuestions(questions: Question[]): EditorQuestion[] {
  return questions.map((q) => ({ ...q, key: q.id, answers: q.answers.map((a) => ({ ...a, key: a.id, roles: [...a.roles] })) }));
}

export function addQuestion(d: EditorQuestion[]): EditorQuestion[] {
  return [...d, { key: newKey(), id: null, title: "", hint: "", multi: false, at_join: true, required: false, answers: [] }];
}

/** A new question with the answers "Ja" and "Nein", no roles yet. */
export function addYesNoQuestion(d: EditorQuestion[]): EditorQuestion[] {
  const answer = (title: string): EditorAnswer => ({ key: newKey(), id: null, title, hint: "", roles: [] });
  return [...d, { key: newKey(), id: null, title: "", hint: "", multi: false, at_join: true, required: false, answers: [answer("Ja"), answer("Nein")] }];
}

export function changeQuestion(d: EditorQuestion[], key: string, change: Partial<Pick<EditorQuestion, "title" | "hint" | "multi" | "at_join" | "required" | "answers">>): EditorQuestion[] {
  return d.map((q) => (q.key === key ? { ...q, ...change } : q));
}

export function removeQuestion(d: EditorQuestion[], key: string): EditorQuestion[] {
  return d.filter((q) => q.key !== key);
}

/** The same list if there is nowhere to go. */
function moved<T extends { key: string }>(list: T[], key: string, by: -1 | 1): T[] {
  const i = list.findIndex((x) => x.key === key);
  const j = i + by;
  if (i < 0 || j < 0 || j >= list.length) return list;
  const out = [...list];
  [out[i], out[j]] = [out[j], out[i]];
  return out;
}

export function moveQuestion(d: EditorQuestion[], key: string, by: -1 | 1): EditorQuestion[] {
  return moved(d, key, by);
}

function withAnswers(d: EditorQuestion[], question: string, f: (a: EditorAnswer[]) => EditorAnswer[]): EditorQuestion[] {
  return d.map((q) => (q.key === question ? { ...q, answers: f(q.answers) } : q));
}

export function addAnswer(d: EditorQuestion[], question: string): EditorQuestion[] {
  return withAnswers(d, question, (a) => [...a, { key: newKey(), id: null, title: "", hint: "", roles: [] }]);
}

export function changeAnswer(d: EditorQuestion[], question: string, key: string, change: Partial<Pick<EditorAnswer, "title" | "hint" | "roles">>): EditorQuestion[] {
  return withAnswers(d, question, (list) => list.map((a) => (a.key === key ? { ...a, ...change } : a)));
}

export function toggleAnswerRole(d: EditorQuestion[], question: string, key: string, role: string, on: boolean): EditorQuestion[] {
  return withAnswers(d, question, (list) =>
    list.map((a) => (a.key === key ? { ...a, roles: on ? [...a.roles.filter((r) => r !== role), role] : a.roles.filter((r) => r !== role) } : a)),
  );
}

export function removeAnswer(d: EditorQuestion[], question: string, key: string): EditorQuestion[] {
  return withAnswers(d, question, (list) => list.filter((a) => a.key !== key));
}

export function moveAnswer(d: EditorQuestion[], question: string, key: string, by: -1 | 1): EditorQuestion[] {
  return withAnswers(d, question, (list) => moved(list, key, by));
}

/** What `set_questions` gets. */
export function questionsToSend(d: EditorQuestion[]): QuestionDraft[] {
  return d.map((q) => ({
    id: q.id,
    title: q.title.trim(),
    hint: q.hint.trim(),
    multi: q.multi,
    at_join: q.at_join,
    required: q.at_join && q.required,
    answers: q.answers.map((a) => ({ id: a.id, title: a.title.trim(), hint: a.hint.trim(), roles: a.roles })),
  }));
}

/** The draft as a member would be asked it, for the preview. */
export function previewQuestions(d: EditorQuestion[]): Question[] {
  return questionsToSend(d).map((q, i) => ({ ...q, id: q.id ?? d[i].key, answers: q.answers.map((a, j) => ({ ...a, id: a.id ?? d[i].answers[j].key })) }));
}

function hintOk(raw: string): boolean {
  const t = raw.trim();
  return [...t].length <= HINT_MAX && !/[\p{Cc}\u202A-\u202E\u2066-\u2069]/u.test(t);
}

/** Why the server would refuse this draft, or null. */
export function draftProblem(d: EditorQuestion[], roles: Role[]): string | null {
  if (d.length > MAX_QUESTIONS) return `Höchstens ${MAX_QUESTIONS} Fragen.`;
  const badHint = `Der Hinweis darf höchstens ${HINT_MAX} Zeichen in einer Zeile haben.`;
  for (const [i, q] of d.entries()) {
    const where = `Frage ${i + 1}`;
    if (cleanName(q.title) === null) return `${where}: Der Titel braucht 1 bis 64 Zeichen.`;
    if (!hintOk(q.hint)) return `${where}: ${badHint}`;
    if (q.required && q.at_join && q.answers.length === 0) return `${where}: Eine Pflichtfrage braucht mindestens eine Antwort.`;
    if (q.answers.length > MAX_ANSWERS) return `${where}: höchstens ${MAX_ANSWERS} Antworten.`;
    for (const [j, a] of q.answers.entries()) {
      const at = `${where}, Antwort ${j + 1}`;
      if (cleanName(a.title) === null) return `${at}: Der Titel braucht 1 bis 64 Zeichen.`;
      if (!hintOk(a.hint)) return `${at}: ${badHint}`;
      if (a.roles.length > MAX_ANSWER_ROLES) return `${at}: höchstens ${MAX_ANSWER_ROLES} Rollen.`;
      if (badRoles(a.roles, roles).length > 0) return `${at}: Eine Rolle passt nicht (mehr). Mach sie passend oder entferne sie.`;
    }
  }
  // As the server measures it: new entries get an id of 36 characters.
  const id = "0".repeat(36);
  const stored = questionsToSend(d).map((q) => ({ ...q, id: q.id ?? id, answers: q.answers.map((a) => ({ ...a, id: a.id ?? id })) }));
  if (new TextEncoder().encode(JSON.stringify(stored)).length > MAX_QUESTIONS_BYTES) return "Die Fragen sind zusammen zu groß. Kürze Hinweise oder lösche Antworten.";
  return null;
}

// -------------------------------------------------------------------- choosing

/** The whole choice after clicking answer `toggled` (null: nothing clicked),
 *  as `set_answers` takes it: only answers that exist, in the order of the
 *  questions, at most one of a single-choice question. */
export function answersToSend(questions: Question[], chosen: string[], toggled: string | null): string[] {
  const out: string[] = [];
  for (const q of questions) {
    const here = q.answers.map((a) => a.id);
    let mine = here.filter((id) => chosen.includes(id));
    if (toggled !== null && here.includes(toggled)) {
      if (mine.includes(toggled)) mine = mine.filter((id) => id !== toggled);
      else mine = q.multi ? here.filter((id) => mine.includes(id) || id === toggled) : [toggled];
    }
    out.push(...(q.multi ? mine : mine.slice(0, 1)));
  }
  return out;
}

/** "Weitere": my self-assignable roles that no answer gives. */
export function otherSelfRoles(s: Snapshot, questions: Question[], me: string): Role[] {
  const mine = s.members.find((m) => m.user_id === me)?.roles ?? [];
  const named = new Set(questions.flatMap((q) => q.answers.flatMap((a) => a.roles)));
  return rolesByRank(s.roles.filter((r) => r.self_assign && mine.includes(r.id) && !named.has(r.id)));
}

/** The hint at a marked role, from the server's answer to `role_opens`. */
export function opensText(reply: { categories: string[]; channels: string[]; more: boolean }, s: Snapshot): string {
  const names = [
    ...reply.categories.flatMap((id) => s.categories.filter((c) => c.id === id).map((c) => `${c.name} (Kategorie)`)),
    ...reply.channels.flatMap((id) => s.channels.filter((c) => c.id === id).map((c) => c.name)),
  ];
  if (names.length === 0) {
    return reply.more ? "Diese Rolle öffnet nur Kategorien oder Kanäle, die du nicht siehst." : "Diese Rolle öffnet keine Kategorie und keinen Kanal.";
  }
  return `Diese Rolle öffnet: ${names.join(", ")}${reply.more ? " und weitere, die du nicht siehst" : ""}`;
}

// ------------------------------------------------------------------ first join

/** localStorage: "pending" from joining a server until the page "Kanäle &
 *  Rollen" had its one chance to open, then "done". */
export function onboardingFlagKey(serverId: string): string {
  return `sa.sg.onboarding.${serverId}`;
}

export function interestsDue(flag: string | null, questions: Question[]): boolean {
  return flag === "pending" && questions.some((q) => q.at_join);
}

// ------------------------------------------------------------------- admission

export function waitingMember(s: Snapshot, me: string): boolean {
  return s.members.some((m) => m.user_id === me && m.pending);
}

/** The fixed "Regeln" row above the channels: rules are in force and I am not
 *  waiting (the admission page shows them then). */
export function showRulesLine(s: Snapshot, me: string): boolean {
  return s.onboarding.rules_version !== null && !waitingMember(s, me);
}

export interface Admission {
  /** "none": no rules; "ask": I have not consented to the version in force. */
  rules: "none" | "ask" | "done";
  canAccept: boolean;
  /** The questions on the page now: those of joining, after the rules. */
  questions: Question[];
  canFinish: boolean;
}

/** What the admission page shows and offers. The server admits by itself
 *  once the consent and the required answers are there. */
export function admissionSteps(
  rules: RulesText | null,
  questions: Question[],
  me: { mine: Consent[]; ticked: boolean; chosen: string[] },
): Admission {
  const state = rules === null ? "none" : me.mine.some((c) => c.version === rules.version) ? "done" : "ask";
  const shown = state === "ask" ? [] : questions.filter((q) => q.at_join);
  return {
    rules: state,
    canAccept: state === "ask" && me.ticked,
    questions: shown,
    canFinish: shown.length > 0 && shown.every((q) => !q.required || q.answers.some((a) => me.chosen.includes(a.id))),
  };
}

export const CONSENT_NOTE =
  "Der Server merkt sich, dass und wann du zugestimmt hast, und bewahrt das noch ein Jahr auf, nachdem du ihn verlassen hast.";

/** `at` in seconds -> "2026-11-03", local time. */
export function isoDay(at: number): string {
  const d = new Date(at * 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
}

/** My own state, from my consents and the version in force (null: none). */
export function consentLine(consents: Consent[], current: number | null): string {
  const last = consents.reduce<Consent | null>((a, c) => (a === null || c.version > a.version ? c : a), null);
  if (last === null) return "Mitglied seit vor den Regeln: Du hast keiner Fassung zugestimmt.";
  const line = `Du hast Fassung ${last.version} am ${isoDay(last.at)} zugestimmt.`;
  return current === null || last.version >= current ? line : `${line} Der aktuellen Fassung ${current} hast du nicht zugestimmt.`;
}

export function countsLine(o: { accepted: number; members: number; waiting: number }): string {
  return `${o.accepted} von ${o.members} Mitgliedern haben der aktuellen Fassung zugestimmt, ${o.waiting} ${o.waiting === 1 ? "wartet" : "warten"}.`;
}

/** localStorage: set while a server still owes me its start channel (after
 *  joining, and while I wait for admission). */
export function startFlagKey(serverId: string): string {
  return `sa.sg.startchannel.${serverId}`;
}

/** The values of that flag: just joined (the welcome is still unseen), or
 *  waited (the admission page showed it). */
export const START_JOINED = "join";
export const START_WAITED = "wait";

/** What is due now. "remember": write `START_WAITED`. "welcome": show the
 *  welcome if the server has one, then as "open". "open": open the start
 *  channel and remove the flag. */
export type StartStep = "none" | "remember" | "welcome" | "open";

export function startStep(flag: string | null, waiting: boolean): StartStep {
  if (waiting) return flag === START_WAITED ? "none" : "remember";
  if (flag === null) return "none";
  return flag === START_JOINED ? "welcome" : "open";
}

// ------------------------------------------------------------------ admin page

export const MAX_RULES_CHARS = 8000;
export const MAX_WELCOME_CHARS = 1000;
export const MAX_PENDING_DAYS = 365;
/** Days a member may be given to consent to a new version (`MAX_CONSENT_DAYS`). */
export const MAX_CONSENT_DAYS = 90;
export const CONSENT_DAYS_DEFAULT = 14;

/** Whom a new version of the rules asks, as the publish dialog offers it. */
export type AskChoice = "new" | "deadline" | "now";
export const ASK_CHOICES: { value: AskChoice; label: string }[] = [
  { value: "new", label: "Gilt für neue Mitglieder" },
  { value: "deadline", label: "Alle fragen, mit Frist" },
  { value: "now", label: "Alle fragen, sofort" },
];

/** The `ask` of `publish_rules`; null while the days of a deadline are not
 *  a whole number from 1 to `MAX_CONSENT_DAYS` (0 is "at once"). */
export function rulesAsk(choice: AskChoice, days: string): RulesAsk | null {
  if (choice === "new") return { kind: "new_members" };
  if (choice === "now") return { kind: "everyone", days: 0 };
  if (!/^\d+$/.test(days)) return null;
  const n = Number(days);
  return n >= 1 && n <= MAX_CONSENT_DAYS ? { kind: "everyone", days: n } : null;
}

/** What a choice does; the one at once is the warning. */
export function askNote(choice: AskChoice): string {
  switch (choice) {
    case "new":
      return "Wer schon Mitglied ist, wird nicht gefragt. Für Tippfehler und Ergänzungen.";
    case "deadline":
      return "Alle bekommen einen Hinweis und behalten ihre Rechte bis zum Ablauf der Frist. Wer bis dahin nicht zustimmt, wartet wieder auf die Aufnahme.";
    case "now":
      return "Wer nicht zugestimmt hat, wartet sofort wieder auf die Aufnahme. Wer gerade im Funk ist, fliegt heraus.";
  }
}

/** The line above the channel tree while my consent is due (`due` in seconds). */
export function consentDueText(due: number): string {
  return `Die Regeln wurden geändert. Bitte stimme bis zum ${isoDay(due)} zu.`;
}

export function textLength(raw: string): number {
  return [...raw.replace(/\r\n?/g, "\n").trim()].length;
}

/** Why the server would refuse these rules, or null. */
export function rulesProblem(raw: string): string | null {
  const n = textLength(raw);
  if (n === 0) return "Die Regeln brauchen einen Text.";
  return n > MAX_RULES_CHARS ? `Die Regeln dürfen höchstens ${MAX_RULES_CHARS} Zeichen haben.` : null;
}

/** The text channels I see, in the order of the tree. */
export function startChannelOptions(s: Snapshot): Channel[] {
  return buildTree(s).flatMap((c) => c.channels.filter((ch) => ch.kind === "text"));
}

/** Five groups of four hex digits, as the server writes a fingerprint;
 *  null if `raw` is none. */
export function normalizeFingerprint(raw: string): string | null {
  const hex = raw.replace(/\s/g, "").toUpperCase();
  return /^[0-9A-F]{20}$/.test(hex) ? hex.match(/.{4}/g)!.join(" ") : null;
}
