import { describe, expect, it } from "vitest";
import {
  ACCESS_NOTE,
  LOCK_LABEL,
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
} from "./access";
import { MAX_ACCESS_USERS, MAX_ROLES, PERM, applyDelta, voiceLeftText, type Member, type Role, type Snapshot } from "./singularity";

const ALL = 2 ** 20 - 1;
const roles: Role[] = [
  { id: "member", name: "Mitglied", perms: 31, builtin: true, rank: 0, self_assign: false },
  { id: "owner", name: "Besitzer", perms: ALL, builtin: true, rank: 1000, self_assign: false },
  { id: "war", name: "Warcrafter", perms: 31, builtin: false, rank: 100, self_assign: false },
  { id: "cit", name: "Citizen", perms: 31, builtin: false, rank: 100, self_assign: false },
  { id: "mgr", name: "Verwalter", perms: 31 | PERM.MANAGE_CHANNELS, builtin: false, rank: 200, self_assign: false },
];

function member(id: string, name: string): Member {
  return { user_id: id, name, sign_pub: "", kem_pub: "", online: true, roles: ["member"], server_muted: false, pending: false };
}

function snap(): Snapshot {
  return {
    server_id: "s",
    server_name: "S",
    me: "o",
    categories: [{ id: "k", name: "Einsatz", position: 0, restricted: false }],
    channels: [{ id: "c", category_id: "k", kind: "text", name: "Log", position: 0, e2e: false, restricted: false }],
    roles,
    members: [member("u1", "Nova"), member("u2", "Kira"), member("u3", "Nova"), member("u4", "anna")],
    voice: [],
    whisper_blocks: [],
    text_heads: [],
    gif_key: null,
    password_set: false,
    onboarding: { questions_rev: 0, has_questions: false, rules_version: null, start_channel: null },
    consent_due: null,
    mentions: [],
  };
}

const only = (r: string[], u: string[]): AccessDraft => ({ mode: "only", roles: r, users: u });

describe("access draft", () => {
  it("offers 'Wie die Kategorie' for a channel only", () => {
    expect(modesFor("channel")).toEqual(["inherit", "everyone", "only"]);
    expect(modesFor("category")).toEqual(["everyone", "only"]);
    expect(newChannelDraft()).toEqual({ mode: "inherit", roles: [], users: [] });
  });

  it("reads what the server said", () => {
    expect(draftOf({ kind: "everyone" })).toEqual({ mode: "everyone", roles: [], users: [] });
    expect(draftOf({ kind: "inherit" })).toEqual({ mode: "inherit", roles: [], users: [] });
    const access = { kind: "only" as const, roles: ["war"], users: ["u1"] };
    const d = draftOf(access);
    expect(d).toEqual(only(["war"], ["u1"]));
    d.roles.push("x");
    expect(access.roles).toEqual(["war"]);
  });

  it("sends ids, each once, and only what the server still has", () => {
    expect(accessOf({ mode: "everyone", roles: ["war"], users: ["u1"] }, snap())).toEqual({ kind: "everyone" });
    expect(accessOf({ mode: "inherit", roles: ["war"], users: [] }, snap())).toEqual({ kind: "inherit" });
    expect(accessOf(only(["war", "war", "deleted"], ["u1", "left", "u1", "u3"]), snap())).toEqual({ kind: "only", roles: ["war"], users: ["u1", "u3"] });
    expect(accessOf(only([], []), snap())).toEqual({ kind: "only", roles: [], users: [] });
  });

  it("keeps the lists when the mode is switched away and back", () => {
    const d = { ...only(["war"], ["u1"]), mode: "everyone" as const };
    expect(accessOf({ ...d, mode: "only" }, snap())).toEqual({ kind: "only", roles: ["war"], users: ["u1"] });
  });

  it("toggles without touching the list it was given", () => {
    const list = ["a", "b"];
    expect(toggled(list, "c", true)).toEqual(["a", "b", "c"]);
    expect(toggled(list, "a", true)).toEqual(["b", "a"]);
    expect(toggled(list, "a", false)).toEqual(["b"]);
    expect(toggled(list, "x", false)).toEqual(["a", "b"]);
    expect(list).toEqual(["a", "b"]);
  });

  it("knows the limits", () => {
    const ids = (n: number) => Array.from({ length: n }, (_, i) => `id${i}`);
    expect(draftProblem(only(ids(MAX_ROLES), ids(MAX_ACCESS_USERS)))).toBeNull();
    expect(draftProblem(only(ids(MAX_ROLES + 1), []))).toBe("Höchstens 50 Rollen.");
    expect(draftProblem(only([], ids(MAX_ACCESS_USERS + 1)))).toBe("Höchstens 200 einzelne Mitglieder.");
    expect(draftProblem({ mode: "everyone", roles: ids(99), users: [] })).toBeNull();
  });
});

describe("access choices", () => {
  it("lists the roles by rank, without 'member' unless it is chosen", () => {
    expect(roleChoices(snap(), only([], [])).map((r) => r.id)).toEqual(["owner", "mgr", "cit", "war"]);
    expect(roleChoices(snap(), only(["member"], [])).map((r) => r.id)).toEqual(["owner", "mgr", "cit", "war", "member"]);
    expect(roles.filter(seesAll).map((r) => r.id)).toEqual(["owner", "mgr"]);
  });

  it("finds members by any part of the name and leaves out the chosen", () => {
    expect(memberChoices(snap(), only([], []), "").map((m) => m.user_id)).toEqual(["u4", "u2", "u1", "u3"]);
    expect(memberChoices(snap(), only([], []), " NO ").map((m) => m.user_id)).toEqual(["u1", "u3"]);
    expect(memberChoices(snap(), only([], ["u1"]), "nova").map((m) => m.user_id)).toEqual(["u3"]);
    expect(memberChoices(snap(), only([], []), "zzz")).toEqual([]);
  });

  it("shows who is chosen and counts who is gone", () => {
    const d = only([], ["u3", "left", "u2"]);
    expect(chosenMembers(snap(), d).map((m) => m.user_id)).toEqual(["u2", "u3"]);
    expect(goneCount(snap(), d)).toBe(1);
    expect(goneCount(snap(), only([], ["u1"]))).toBe(0);
  });

  it("marks the names that do not say who is meant", () => {
    expect([...sharedNames(snap().members)]).toEqual(["Nova"]);
    expect(sharedNames([member("a", "A"), member("b", "B")]).size).toBe(0);
  });
});

describe("access wording", () => {
  it("sums a draft up in one line", () => {
    expect(accessSummary({ mode: "everyone", roles: [], users: [] }, snap())).toBe("Für alle sichtbar");
    expect(accessSummary({ mode: "inherit", roles: [], users: [] }, snap())).toBe("Wie die Kategorie");
    expect(accessSummary(only(["war"], ["u1", "u2"]), snap())).toBe("Nur für: Warcrafter, 2 Mitglieder");
    expect(accessSummary(only(["war", "cit"], []), snap())).toBe("Nur für: Citizen, Warcrafter");
    expect(accessSummary(only([], ["u1"]), snap())).toBe("Nur für: 1 Mitglied");
    // What is gone does not count, and an empty list is said plainly.
    expect(accessSummary(only(["deleted"], ["left"]), snap())).toBe("Nur für die, die Kanäle verwalten dürfen");
  });

  it("has the fixed texts", () => {
    expect(ACCESS_NOTE).toBe("Wer Kanäle verwalten darf, sieht jeden Kanal.");
    expect(LOCK_LABEL).toBe("Nicht für alle sichtbar");
    expect(voiceLeftText("no-access")).toBe("Du hast keinen Zugang mehr zu diesem Kanal.");
  });
});

describe("a hidden channel in the snapshot", () => {
  it("arrives as an upsert with its lock and leaves as a deletion", () => {
    let s = snap();
    s = applyDelta(s, { t: "channel_upserted", channel: { id: "p", category_id: "k", kind: "voice", name: "Stab", position: 1, e2e: false, restricted: true } });
    expect(s.channels.find((c) => c.id === "p")?.restricted).toBe(true);
    s = applyDelta(s, { t: "voice_state", user_id: "u1", state: { user_id: "u1", channel_id: "p", muted: false, deafened: false, commander: false, server_muted: false } });
    s = applyDelta(s, { t: "msg_posted", message: { origin: "s", id: "m", channel_id: "p", seq: 1, author: "u1", at: 1, edited_at: null, text: "x", reply: null, files: [], previews: [], gif: null, reactions: [], mentions: { everyone: false, roles: [] } } });
    s = applyDelta(s, { t: "category_upserted", category: { id: "k", name: "Einsatz", position: 0, restricted: true } });
    expect(s.categories[0].restricted).toBe(true);
    s = applyDelta(s, { t: "channel_deleted", id: "p" });
    expect(s.channels.map((c) => c.id)).toEqual(["c"]);
    expect(s.voice).toEqual([]);
    expect(s.text_heads).toEqual([]);
    // The answer to `get_access` is no event.
    expect(applyDelta(s, { t: "access", req: 1, target: { kind: "channel", id: "c" }, access: { kind: "everyone" } })).toBe(s);
  });
});
