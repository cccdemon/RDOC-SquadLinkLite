import { describe, expect, it } from "vitest";
import { PERM, applyDelta, errorText, permsOf, voiceLeftText, type Question, type Role, type Snapshot } from "./singularity";
import { PERM_LIST, auditText, mayShapeRole, rankOf } from "./moderation";
import {
  MAX_ANSWERS,
  MAX_QUESTIONS,
  SELF_ASSIGN_ALLOWED,
  addAnswer,
  addQuestion,
  addYesNoQuestion,
  answerRoleChoices,
  fitProblem,
  fitRole,
  holdersOf,
  rolesToMark,
  selfAssignReasons,
  answersToSend,
  badRoles,
  changeAnswer,
  changeQuestion,
  draftOfQuestions,
  draftProblem,
  interestsDue,
  markableRoles,
  maySelfAssign,
  moveAnswer,
  moveQuestion,
  onboardingFlagKey,
  opensText,
  otherSelfRoles,
  previewQuestions,
  questionsToSend,
  removeAnswer,
  removeQuestion,
  toggleAnswerRole,
  type EditorQuestion,
  CONSENT_NOTE,
  admissionSteps,
  consentLine,
  countsLine,
  isoDay,
  normalizeFingerprint,
  rulesProblem,
  startChannelOptions,
  START_JOINED,
  START_WAITED,
  startFlagKey,
  startStep,
  waitingMember,
  ASK_CHOICES,
  CONSENT_DAYS_DEFAULT,
  MAX_CONSENT_DAYS,
  askNote,
  consentDueText,
  rulesAsk,
  showRulesLine,
} from "./onboarding";

const role = (id: string, more: Partial<Role> = {}): Role => ({ id, name: id, perms: 1, builtin: false, rank: 0, self_assign: true, ...more });
const roles: Role[] = [
  role("owner", { perms: 2 ** 22 - 1, builtin: true, rank: 1000, self_assign: false }),
  role("wow"),
  role("eve"),
  role("raid", { rank: 5, self_assign: false }),
  role("plain", { self_assign: false }),
];

function question(id: string, multi: boolean, answers: string[], at_join = true): Question {
  return { id, title: id, hint: "", multi, at_join, required: false, answers: answers.map((a) => ({ id: a, title: a, hint: "", roles: ["wow"] })) };
}

function snap(mine: string[]): Snapshot {
  return {
    roles,
    members: [
      { user_id: "o", name: "o", sign_pub: "", kem_pub: "", online: true, roles: ["owner"], server_muted: false, pending: false },
      { user_id: "u", name: "u", sign_pub: "", kem_pub: "", online: true, roles: ["member", ...mine], server_muted: false, pending: false },
    ],
    categories: [{ id: "k", name: "World of Warcraft", position: 0, restricted: true }],
    channels: [{ id: "c", category_id: "k", kind: "text", name: "raid-planung", position: 0, e2e: false, restricted: true }],
    onboarding: { questions_rev: 1, has_questions: false, rules_version: null, start_channel: null },
    consent_due: null,
  } as unknown as Snapshot;
}

describe("maySelfAssign", () => {
  it("is the rule of may_self_assign", () => {
    const r = (perms: number, rank = 0, builtin = false) => role("r", { perms, rank, builtin, self_assign: false });
    expect(maySelfAssign(r(0))).toBe(true);
    expect(maySelfAssign(r(SELF_ASSIGN_ALLOWED))).toBe(true);
    expect(maySelfAssign(r(0, 0, true))).toBe(false);
    expect(maySelfAssign(r(0, 1))).toBe(false);
    for (const bit of Object.values(PERM).filter((b) => (b & SELF_ASSIGN_ALLOWED) === 0)) {
      expect(maySelfAssign(r(bit))).toBe(false);
      expect(maySelfAssign(r(SELF_ASSIGN_ALLOWED | bit))).toBe(false);
    }
    expect(maySelfAssign(r(2 ** 40))).toBe(false);
  });
  it("allows exactly the six basic rights", () => {
    expect(SELF_ASSIGN_ALLOWED).toBe(PERM.SEE_CHANNEL | PERM.JOIN | PERM.SPEAK | PERM.WRITE | PERM.ATTACH | PERM.OPEN_THREAD);
  });
});

describe("the editor's draft", () => {
  const two = (): EditorQuestion[] => draftOfQuestions([question("q1", true, ["a", "b"]), question("q2", false, ["c"])]);

  it("keeps ids and sends what it was made of", () => {
    const stored = [question("q1", true, ["a", "b"])];
    expect(questionsToSend(draftOfQuestions(stored))).toEqual(stored);
  });
  it("adds a new question and answer without ids, trimmed", () => {
    let d = addQuestion([]);
    d = changeQuestion(d, d[0].key, { title: " Was? ", hint: " x " });
    d = addAnswer(d, d[0].key);
    d = changeAnswer(d, d[0].key, d[0].answers[0].key, { title: " PvP " });
    d = toggleAnswerRole(d, d[0].key, d[0].answers[0].key, "wow", true);
    expect(questionsToSend(d)).toEqual([
      { id: null, title: "Was?", hint: "x", multi: false, at_join: true, required: false, answers: [{ id: null, title: "PvP", hint: "", roles: ["wow"] }] },
    ]);
    d = toggleAnswerRole(d, d[0].key, d[0].answers[0].key, "wow", false);
    expect(d[0].answers[0].roles).toEqual([]);
  });
  it("moves and deletes", () => {
    const d = two();
    expect(moveQuestion(d, d[1].key, -1).map((q) => q.id)).toEqual(["q2", "q1"]);
    expect(moveQuestion(d, d[0].key, -1)).toBe(d);
    expect(moveQuestion(d, d[1].key, 1)).toBe(d);
    expect(moveAnswer(d, d[0].key, d[0].answers[1].key, -1)[0].answers.map((a) => a.id)).toEqual(["b", "a"]);
    expect(removeAnswer(d, d[0].key, d[0].answers[0].key)[0].answers.map((a) => a.id)).toEqual(["b"]);
    expect(removeQuestion(d, d[0].key).map((q) => q.id)).toEqual(["q2"]);
  });
  it("finds roles the server would refuse on an answer", () => {
    // "plain" is harmless and only not marked yet: saving marks it.
    expect(badRoles(["wow", "plain", "raid", "gone"], roles)).toEqual(["raid", "gone"]);
    expect(badRoles(["x"], [role("x", { rank: 1 })])).toEqual(["x"]);
  });
  it("reports problems before sending", () => {
    expect(draftProblem(two(), roles)).toBeNull();
    const d = two();
    const q = d[0].key;
    const a = d[0].answers[0].key;
    expect(draftProblem(changeQuestion(d, q, { title: " " }), roles)).toContain("Frage 1");
    expect(draftProblem(changeQuestion(d, q, { hint: "h".repeat(141) }), roles)).toContain("Hinweis");
    expect(draftProblem(changeAnswer(d, q, a, { title: "" }), roles)).toContain("Antwort 1");
    expect(draftProblem(changeAnswer(d, q, a, { hint: "a\nb" }), roles)).toContain("Hinweis");
    expect(draftProblem(toggleAnswerRole(d, q, a, "raid", true), roles)).toContain("passt nicht");
    expect(draftProblem(toggleAnswerRole(d, q, a, "plain", true), roles)).toBeNull();
    expect(draftProblem(changeAnswer(d, q, a, { roles: ["1", "2", "3", "4", "5", "6"] }), roles)).toContain("höchstens 5 Rollen");
    let many = d;
    for (let i = many.length; i <= MAX_QUESTIONS; i++) many = addQuestion(many);
    expect(draftProblem(many, roles)).toContain("Höchstens 10 Fragen");
    let wide = d;
    for (let i = wide[0].answers.length; i <= MAX_ANSWERS; i++) wide = addAnswer(wide, q);
    expect(draftProblem(wide, roles)).toContain("höchstens 12 Antworten");
  });
  it("keeps a draft below the serialized size limit", () => {
    const hint = "ü".repeat(140);
    const big: Question[] = Array.from({ length: 10 }, (_, i) => ({
      ...question(`q${i}`, true, []),
      hint,
      answers: Array.from({ length: 12 }, (_, j) => ({ id: `a${i}-${j}`, title: "ü".repeat(64), hint, roles: ["wow"] })),
    }));
    expect(draftProblem(draftOfQuestions(big), roles)).toContain("zu groß");
  });
  it("feeds the preview with the draft", () => {
    const d = addQuestion(two());
    const p = previewQuestions(d);
    expect(p.map((q) => q.id)).toEqual(["q1", "q2", d[2].key]);
  });
});

describe("answersToSend", () => {
  const qs = [question("m", true, ["a", "b"]), question("s", false, ["c", "d"])];
  it("toggles in a multiple choice", () => {
    expect(answersToSend(qs, ["a"], "b")).toEqual(["a", "b"]);
    expect(answersToSend(qs, ["a", "b"], "a")).toEqual(["b"]);
  });
  it("replaces in a single choice", () => {
    expect(answersToSend(qs, ["a", "c"], "d")).toEqual(["a", "d"]);
    expect(answersToSend(qs, ["d"], "d")).toEqual([]);
  });
  it("drops answers that are gone and a second choice of a single question", () => {
    expect(answersToSend(qs, ["x", "c", "d"], "a")).toEqual(["a", "c"]);
    expect(answersToSend(qs, ["x", "c", "d"], null)).toEqual(["c"]);
  });
});

describe("the page around the answers", () => {
  it("lists as Weitere my marked roles that no answer names", () => {
    expect(otherSelfRoles(snap(["wow", "eve", "plain"]), [question("q", true, ["a"])], "u").map((r) => r.id)).toEqual(["eve"]);
  });
  it("says what a role opens", () => {
    const s = snap([]);
    const reply = (categories: string[], channels: string[], more: boolean) => opensText({ categories, channels, more }, s);
    expect(reply(["k"], ["c"], false)).toBe("Diese Rolle öffnet: World of Warcraft (Kategorie), raid-planung");
    expect(reply(["k"], [], true)).toBe("Diese Rolle öffnet: World of Warcraft (Kategorie) und weitere, die du nicht siehst");
    expect(reply([], [], true)).toBe("Diese Rolle öffnet nur Kategorien oder Kanäle, die du nicht siehst.");
    expect(reply([], [], false)).toBe("Diese Rolle öffnet keine Kategorie und keinen Kanal.");
  });
  it("offers to mark only custom roles, and says why not", () => {
    const list = markableRoles(snap([]), "o");
    expect(list.map((e) => e.role.id)).toEqual(["raid", "eve", "plain", "wow"]);
    expect(list.find((e) => e.role.id === "raid")?.why).toBe("Passt nicht: Rang 5 statt 0.");
    expect(list.find((e) => e.role.id === "wow")?.why).toBeNull();
    expect(markableRoles(snap([]), "u").every((e) => e.why !== null)).toBe(true);
  });
  it("opens once after joining, if a question is asked then", () => {
    expect(onboardingFlagKey("s1")).toBe("sa.sg.onboarding.s1");
    expect(interestsDue("pending", [question("q", true, [])])).toBe(true);
    expect(interestsDue("pending", [question("q", true, [], false)])).toBe(false);
    expect(interestsDue("done", [question("q", true, [])])).toBe(false);
    expect(interestsDue(null, [question("q", true, [])])).toBe(false);
  });
});

describe("what the rest of the app learns", () => {
  it("knows the right, the audit lines and the stale error", () => {
    expect(PERM.MANAGE_ONBOARDING).toBe(1 << 21);
    const labels = PERM_LIST.map((p) => p.label);
    expect(labels.indexOf("Einstieg verwalten")).toBe(labels.indexOf("Rollen verwalten") - 1);
    expect(mayShapeRole(1000, 2 ** 22 - 1, 900, PERM.MANAGE_ONBOARDING)).toBe(true);
    const e = (action: string, target: string, detail = "") => auditText({ id: 1, at: 0, actor_name: "a", action, target, detail });
    expect(e("role-self-assign", "WoW")).toBe("hat die Rolle WoW als frei wählbar markiert");
    expect(e("role-self-assign-off", "WoW")).toBe("hat der Rolle WoW die Marke „frei wählbar“ genommen");
    expect(e("questions", "Fragen", "PvP: +WoW")).toBe("hat die Fragen geändert (PvP: +WoW)");
    expect(errorText("stale")).toBe("Jemand anderes hat inzwischen gespeichert. Die Seite wurde neu geladen.");
  });
  it("applies onboarding_changed", () => {
    const s = applyDelta(snap([]), { t: "onboarding_changed", info: { questions_rev: 2, has_questions: true, rules_version: null, start_channel: null } });
    expect(s.onboarding).toEqual({ questions_rev: 2, has_questions: true, rules_version: null, start_channel: null });
  });
});

// Noon UTC, so the local day is the same in every test time zone.
const noon = (day: string) => Date.parse(`${day}T12:00:00Z`) / 1000;

describe("waiting for admission", () => {
  const waiting = (): Snapshot => {
    const s = snap(["wow"]);
    return { ...s, members: s.members.map((m) => ({ ...m, pending: true })) };
  };
  it("counts no role: no rights, rank 0", () => {
    expect(permsOf(waiting(), "o")).toBe(0);
    expect(rankOf(waiting(), "o")).toBe(0);
    expect(permsOf(snap(["wow"]), "o")).not.toBe(0);
  });
  it("is known from my own row", () => {
    expect(waitingMember(waiting(), "u")).toBe(true);
    expect(waitingMember(snap([]), "u")).toBe(false);
    expect(waitingMember(snap([]), "gone")).toBe(false);
  });
  it("has its sentence", () => {
    expect(errorText("pending")).toBe("Bitte stimme zuerst den Regeln zu.");
  });
  it("is replaced by the snapshot of the admission", () => {
    const next = snap(["eve"]);
    expect(applyDelta(waiting(), { t: "snapshot", snapshot: next })).toBe(next);
  });
});

describe("admissionSteps", () => {
  const rules = { version: 2, text: "Seid nett.", at: 0 };
  const req = (q: Question, required = true): Question => ({ ...q, required });
  const qs = [req(question("q1", false, ["a", "b"])), question("q2", true, ["c"]), req(question("later", false, ["d"], false))];
  const me = (more: Partial<Parameters<typeof admissionSteps>[2]> = {}) => ({ mine: [], ticked: false, chosen: [], ...more });

  it("asks for the consent first and shows no question yet", () => {
    const s = admissionSteps(rules, qs, me());
    expect(s.rules).toBe("ask");
    expect(s.canAccept).toBe(false);
    expect(s.questions).toEqual([]);
    expect(admissionSteps(rules, qs, me({ ticked: true })).canAccept).toBe(true);
  });
  it("asks again for another version", () => {
    expect(admissionSteps(rules, qs, me({ mine: [{ version: 1, at: 0 }] })).rules).toBe("ask");
  });
  it("then asks the questions of joining, and Fertig needs the required ones", () => {
    const mine = [{ version: 2, at: 0 }];
    const s = admissionSteps(rules, qs, me({ mine }));
    expect(s.rules).toBe("done");
    expect(s.canAccept).toBe(false);
    expect(s.questions.map((q) => q.id)).toEqual(["q1", "q2"]);
    expect(s.canFinish).toBe(false);
    expect(admissionSteps(rules, qs, me({ mine, chosen: ["c"] })).canFinish).toBe(false);
    expect(admissionSteps(rules, qs, me({ mine, chosen: ["a"] })).canFinish).toBe(true);
  });
  it("goes straight to the questions without rules", () => {
    const s = admissionSteps(null, qs, me({ chosen: ["b"] }));
    expect(s.rules).toBe("none");
    expect(s.questions.map((q) => q.id)).toEqual(["q1", "q2"]);
    expect(s.canFinish).toBe(true);
  });
  it("has nothing to finish without questions", () => {
    expect(admissionSteps(null, [], me()).canFinish).toBe(false);
  });
});

describe("what the consent says", () => {
  it("is the owner's sentence", () => {
    expect(CONSENT_NOTE).toBe("Der Server merkt sich, dass und wann du zugestimmt hast, und bewahrt das noch ein Jahr auf, nachdem du ihn verlassen hast.");
  });
  it("writes a day", () => {
    expect(isoDay(noon("2026-11-03"))).toBe("2026-11-03");
  });
  it("names my newest consent", () => {
    const mine = [
      { version: 1, at: noon("2026-10-01") },
      { version: 2, at: noon("2026-11-03") },
    ];
    expect(consentLine(mine, 2)).toBe("Du hast Fassung 2 am 2026-11-03 zugestimmt.");
    expect(consentLine(mine, null)).toBe("Du hast Fassung 2 am 2026-11-03 zugestimmt.");
    expect(consentLine(mine, 3)).toBe("Du hast Fassung 2 am 2026-11-03 zugestimmt. Der aktuellen Fassung 3 hast du nicht zugestimmt.");
  });
  it("says so for a member from before the rules", () => {
    expect(consentLine([], 1)).toBe("Mitglied seit vor den Regeln: Du hast keiner Fassung zugestimmt.");
  });
  it("counts", () => {
    expect(countsLine({ accepted: 41, members: 48, waiting: 3 })).toBe("41 von 48 Mitgliedern haben der aktuellen Fassung zugestimmt, 3 warten.");
    expect(countsLine({ accepted: 1, members: 2, waiting: 1 })).toBe("1 von 2 Mitgliedern haben der aktuellen Fassung zugestimmt, 1 wartet.");
  });
});

describe("the admin page", () => {
  it("checks a text like the server", () => {
    expect(rulesProblem("  ")).not.toBeNull();
    expect(rulesProblem("x".repeat(8000))).toBeNull();
    expect(rulesProblem(`  ${"x".repeat(8000)}  `)).toBeNull();
    expect(rulesProblem("x".repeat(8001))).toContain("8000");
  });
  it("offers the text channels as start channel, in tree order", () => {
    const s = {
      categories: [
        { id: "k2", name: "B", position: 1, restricted: false },
        { id: "k1", name: "A", position: 0, restricted: false },
      ],
      channels: [
        { id: "t2", category_id: "k2", kind: "text", name: "zwei", position: 0, e2e: false, restricted: false },
        { id: "v", category_id: "k1", kind: "voice", name: "funk", position: 0, e2e: false, restricted: false },
        { id: "t1", category_id: "k1", kind: "text", name: "eins", position: 1, e2e: false, restricted: false },
      ],
    } as unknown as Snapshot;
    expect(startChannelOptions(s).map((c) => c.id)).toEqual(["t1", "t2"]);
  });
  it("requires an answer for a required question", () => {
    const d = draftOfQuestions([{ ...question("q", false, []), required: true }]);
    expect(draftProblem(d, roles)).toBe("Frage 1: Eine Pflichtfrage braucht mindestens eine Antwort.");
  });
  it("sends Pflicht only for a question asked at join", () => {
    const d = draftOfQuestions([{ ...question("q", false, ["a"], false), required: true }]);
    expect(questionsToSend(d)[0].required).toBe(false);
    expect(questionsToSend(changeQuestion(d, "q", { at_join: true }))[0].required).toBe(true);
  });
  it("takes a fingerprint as typed", () => {
    expect(normalizeFingerprint(" ab12 cd34ef56 7890 abcd ")).toBe("AB12 CD34 EF56 7890 ABCD");
    expect(normalizeFingerprint("AB12 CD34")).toBeNull();
    expect(normalizeFingerprint("zz12 CD34 EF56 7890 ABCD")).toBeNull();
  });
  it("names its log lines", () => {
    const e = (action: string, target: string, detail: string) => auditText({ id: 1, at: 0, actor_name: "a", action, target, detail });
    expect(e("rules-publish", "Regeln", "2")).toBe("hat Fassung 2 der Regeln veröffentlicht");
    expect(e("rules-off", "Regeln", "")).toBe("hat die Regeln ausgeschaltet");
    expect(e("onboarding", "Aufnahme", "7")).toBe("hat Willkommen und Aufräumen geändert (Wartende nach 7 Tagen entfernen)");
    expect(e("onboarding", "Aufnahme", "0")).toBe("hat Willkommen und Aufräumen geändert (Wartende nie entfernen)");
    expect(e("pending-removed", "Bob", "")).toBe("hat Bob entfernt (nie aufgenommen)");
  });
});

describe("the start channel flag", () => {
  it("is per server", () => {
    expect(startFlagKey("s1")).toBe("sa.sg.startchannel.s1");
  });
});

describe("the start of a membership", () => {
  it("owes nothing without the flag", () => {
    expect(startStep(null, false)).toBe("none");
  });
  it("greets once after joining, when I do not wait", () => {
    expect(startStep(START_JOINED, false)).toBe("welcome");
  });
  it("remembers that I wait, also right after joining", () => {
    expect(startStep(START_JOINED, true)).toBe("remember");
    expect(startStep(null, true)).toBe("remember");
    expect(startStep(START_WAITED, true)).toBe("none");
  });
  it("opens the start channel after the admission, without greeting again", () => {
    expect(startStep(START_WAITED, false)).toBe("open");
  });
});

describe("existing members consent again", () => {
  const info = (rules_version: number | null, questions_rev = 1) => ({ questions_rev, has_questions: false, rules_version, start_channel: null });
  it("keeps my deadline as the server tells it", () => {
    let s = applyDelta(snap([]), { t: "onboarding_changed", info: info(2) });
    s = applyDelta(s, { t: "consent_due", version: 2, due_at: noon("2027-01-08") });
    expect(s.consent_due).toBe(noon("2027-01-08"));
    // Another question: the deadline stays.
    expect(applyDelta(s, { t: "onboarding_changed", info: info(2, 7) }).consent_due).toBe(noon("2027-01-08"));
    // My consent in time.
    expect(applyDelta(s, { t: "consent_due", version: 2, due_at: null }).consent_due).toBeNull();
    // A newer version, or no rules: the old deadline is over.
    expect(applyDelta(s, { t: "onboarding_changed", info: info(3) }).consent_due).toBeNull();
    expect(applyDelta(s, { t: "onboarding_changed", info: info(null) }).consent_due).toBeNull();
  });
  it("says until when", () => {
    expect(consentDueText(noon("2027-01-08"))).toBe("Die Regeln wurden geändert. Bitte stimme bis zum 2027-01-08 zu.");
  });
  it("tells why voice ended", () => {
    expect(voiceLeftText("rules")).toBe("Bitte stimme zuerst den Regeln zu.");
  });
  it("offers the three choices of a publication", () => {
    expect(ASK_CHOICES.map((c) => c.label)).toEqual(["Gilt für neue Mitglieder", "Alle fragen, mit Frist", "Alle fragen, sofort"]);
    expect(ASK_CHOICES[0].value).toBe("new");
    expect(CONSENT_DAYS_DEFAULT).toBe(14);
    expect(MAX_CONSENT_DAYS).toBe(90);
    expect(rulesAsk("new", "")).toEqual({ kind: "new_members" });
    expect(rulesAsk("deadline", "14")).toEqual({ kind: "everyone", days: 14 });
    expect(rulesAsk("deadline", "90")).toEqual({ kind: "everyone", days: 90 });
    // "With a deadline" has one: 0 is "at once".
    for (const bad of ["0", "91", "", "1.5", "x", "-3"]) expect(rulesAsk("deadline", bad)).toBeNull();
    expect(rulesAsk("now", "whatever")).toEqual({ kind: "everyone", days: 0 });
  });
  it("explains each choice and warns of the one at once", () => {
    expect(askNote("new")).toBe("Wer schon Mitglied ist, wird nicht gefragt. Für Tippfehler und Ergänzungen.");
    expect(askNote("deadline")).toBe("Alle bekommen einen Hinweis und behalten ihre Rechte bis zum Ablauf der Frist. Wer bis dahin nicht zustimmt, wartet wieder auf die Aufnahme.");
    expect(askNote("now")).toBe("Wer nicht zugestimmt hat, wartet sofort wieder auf die Aufnahme. Wer gerade im Funk ist, fliegt heraus.");
  });
});

describe("the rules line of the tree", () => {
  const withRules = (s: Snapshot): Snapshot => ({ ...s, onboarding: { ...s.onboarding, rules_version: 1 } });
  it("is not there without rules", () => {
    expect(showRulesLine(snap([]), "u")).toBe(false);
  });
  it("is not there while I wait for admission", () => {
    const s = withRules(snap([]));
    expect(showRulesLine({ ...s, members: s.members.map((m) => ({ ...m, pending: true })) }, "u")).toBe(false);
  });
  it("is there while rules are in force", () => {
    expect(showRulesLine(withRules(snap([])), "u")).toBe(true);
  });
});

describe("roles at an answer (B26)", () => {
  const citizen = role("citizen", { rank: 100, perms: PERM.SEE_CHANNEL | PERM.WRITE | PERM.MENTION_ROLES, self_assign: false });
  it("names every reason a role does not fit", () => {
    expect(selfAssignReasons(roles[1])).toEqual([]);
    expect(selfAssignReasons(roles[0])).toEqual(["eingebaute Rolle"]);
    expect(selfAssignReasons(citizen)).toEqual(["Rang 100 statt 0", "Recht „Rollen und alle erwähnen“ ist nicht frei wählbar"]);
  });
  it("offers my custom roles below my rank, fitting or not", () => {
    expect(answerRoleChoices(snap([]), "o").map((r) => r.id)).toEqual(["raid", "eve", "plain", "wow"]);
    expect(answerRoleChoices(snap([]), "u")).toEqual([]);
  });
  it("makes a role fit: rank 0, only the allowed rights", () => {
    expect(fitRole(citizen)).toEqual({ rank: 0, perms: PERM.SEE_CHANNEL | PERM.WRITE });
    expect(maySelfAssign({ ...citizen, ...fitRole(citizen) })).toBe(true);
  });
  it("says why I may not make a role fit", () => {
    const all = 2 ** 22 - 1;
    expect(fitProblem(citizen, 1000, all)).toBeNull();
    expect(fitProblem(citizen, 200, all & ~PERM.MANAGE_ROLES)).toContain("Rollen verwalten");
    expect(fitProblem(citizen, 100, all)).toContain("nicht unter deinem Rang");
    // Removing a right I do not hold is refused by update_role.
    expect(fitProblem(citizen, 200, all & ~PERM.MENTION_ROLES)).toContain("selbst nicht hast");
    expect(fitProblem(roles[0], 2000, all)).toContain("eingebaute");
  });
  it("marks on saving the harmless roles that are not marked yet, once each", () => {
    let d = addYesNoQuestion([]);
    d = toggleAnswerRole(d, d[0].key, d[0].answers[0].key, "plain", true);
    d = toggleAnswerRole(d, d[0].key, d[0].answers[0].key, "wow", true);
    d = toggleAnswerRole(d, d[0].key, d[0].answers[1].key, "plain", true);
    d = toggleAnswerRole(d, d[0].key, d[0].answers[1].key, "raid", true);
    expect(rolesToMark(d, roles)).toEqual(["plain"]);
  });
  it("adds a yes/no question", () => {
    const d = addYesNoQuestion([]);
    expect(d[0].answers.map((a) => [a.title, a.roles])).toEqual([["Ja", []], ["Nein", []]]);
    expect(d[0].at_join).toBe(true);
    expect(draftProblem(d, roles)).toContain("Titel");
    expect(draftProblem(changeQuestion(d, d[0].key, { title: "Spielst du Star Citizen?" }), roles)).toBeNull();
  });
  it("counts the holders of a role", () => {
    expect(holdersOf(snap(["wow"]), "wow")).toBe(1);
    expect(holdersOf(snap([]), "wow")).toBe(0);
  });
});
