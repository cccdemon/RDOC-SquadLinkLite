import { describe, expect, it } from "vitest";
import { PERM, applyDelta, errorText, type Question, type Role, type Snapshot } from "./singularity";
import { PERM_LIST, auditText, mayShapeRole } from "./moderation";
import {
  MAX_ANSWERS,
  MAX_QUESTIONS,
  SELF_ASSIGN_ALLOWED,
  addAnswer,
  addQuestion,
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
  return { id, title: id, hint: "", multi, at_join, answers: answers.map((a) => ({ id: a, title: a, hint: "", roles: ["wow"] })) };
}

function snap(mine: string[]): Snapshot {
  return {
    roles,
    members: [
      { user_id: "o", name: "o", sign_pub: "", kem_pub: "", online: true, roles: ["owner"], server_muted: false },
      { user_id: "u", name: "u", sign_pub: "", kem_pub: "", online: true, roles: ["member", ...mine], server_muted: false },
    ],
    categories: [{ id: "k", name: "World of Warcraft", position: 0, restricted: true }],
    channels: [{ id: "c", category_id: "k", kind: "text", name: "raid-planung", position: 0, e2e: false, restricted: true }],
    onboarding: { questions_rev: 1, has_questions: false },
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
      { id: null, title: "Was?", hint: "x", multi: false, at_join: true, answers: [{ id: null, title: "PvP", hint: "", roles: ["wow"] }] },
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
    expect(badRoles(["wow", "plain", "gone"], roles)).toEqual(["plain", "gone"]);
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
    expect(draftProblem(toggleAnswerRole(d, q, a, "plain", true), roles)).toContain("nicht (mehr) frei wählbar");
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
    expect(list.find((e) => e.role.id === "raid")?.why).toContain("Rang 0");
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
    const s = applyDelta(snap([]), { t: "onboarding_changed", info: { questions_rev: 2, has_questions: true } });
    expect(s.onboarding).toEqual({ questions_rev: 2, has_questions: true });
  });
});
