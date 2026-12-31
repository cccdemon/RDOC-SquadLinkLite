import { describe, expect, it } from "vitest";
import { PERM, applyDelta, type Member, type Role, type Snapshot } from "./singularity";
import { banAddressText, mayDeleteMessage, mayRemoveReaction, passwordProblem } from "./moderation";
import { PERM_GROUPS, PERM_LIST, groupedPerms, assignableRoles, auditText, filterAudit, cleanReason, editableRoles, mayShapeRole, memberActions, moveTargets, rankOf, rolesToSet, topRole } from "./moderation";

const ALL = 2 ** 22 - 1;
const MOD = 31 | PERM.MUTE_MEMBERS | PERM.KICK_MEMBERS | PERM.BAN_MEMBERS | PERM.MANAGE_INVITES | PERM.MANAGE_MESSAGES | PERM.MOVE_MEMBERS | PERM.VIEW_AUDIT;

const roles: Role[] = [
  { id: "owner", name: "Besitzer", perms: ALL, builtin: true, rank: 1000, self_assign: false },
  { id: "admin", name: "Admin", perms: ALL, builtin: true, rank: 900, self_assign: false },
  { id: "moderator", name: "Moderator", perms: MOD, builtin: true, rank: 500, self_assign: false },
  { id: "r1", name: "Raidlead", perms: PERM.MOVE_MEMBERS, builtin: false, rank: 300, self_assign: false },
  { id: "member", name: "Mitglied", perms: 31, builtin: true, rank: 0, self_assign: false },
];

function member(id: string, ...r: string[]): Member {
  return { user_id: id, name: id, sign_pub: "", kem_pub: "", online: true, roles: ["member", ...r], server_muted: false, pending: false };
}

function snap(): Snapshot {
  return {
    server_id: "s",
    server_name: "S",
    me: "o",
    categories: [],
    channels: [
      { id: "v1", category_id: "c", kind: "voice", name: "Eins", position: 0, e2e: false },
      { id: "v2", category_id: "c", kind: "voice", name: "Zwei", position: 1, e2e: false },
      { id: "t1", category_id: "c", kind: "text", name: "Text", position: 2, e2e: false },
    ],
    roles,
    members: [member("o", "owner"), member("a", "admin"), member("m1", "moderator"), member("m2", "moderator"), member("u"), member("rl", "r1")],
    voice: [{ user_id: "u", channel_id: "v1", muted: false, deafened: false, commander: false, server_muted: false, pending: false }],
    whisper_blocks: [],
    text_heads: [],
    gif_key: null,
    password_set: false,
    onboarding: { questions_rev: 0, has_questions: false, rules_version: null, start_channel: null },
    consent_due: null,
    mentions: [],
  } as unknown as Snapshot;
}

describe("moderation", () => {
  it("ranks by the highest role", () => {
    const s = snap();
    expect(rankOf(s, "o")).toBe(1000);
    expect(rankOf(s, "m1")).toBe(500);
    expect(rankOf(s, "u")).toBe(0);
    expect(rankOf(s, "nobody")).toBe(0);
  });

  it("offers to remove reactions of lower ranks only", () => {
    const s = snap();
    // The right and somebody below me.
    expect(mayRemoveReaction(s, "m1", ["u"])).toBe(true);
    expect(mayRemoveReaction(s, "m1", ["gone"])).toBe(true);
    expect(mayRemoveReaction(s, "m1", ["m2", "a", "u"])).toBe(true);
    // Nobody below me, or only myself (my own I take back with a click).
    expect(mayRemoveReaction(s, "m1", ["m2", "a", "o"])).toBe(false);
    expect(mayRemoveReaction(s, "m1", ["m1"])).toBe(false);
    expect(mayRemoveReaction(s, "m1", [])).toBe(false);
    // Rank without the right.
    expect(mayRemoveReaction(s, "rl", ["u"])).toBe(false);
    expect(mayRemoveReaction(s, "u", ["u"])).toBe(false);
    expect(mayRemoveReaction(s, "o", ["a", "m1"])).toBe(true);
  });

  it("deletes messages of lower ranks only", () => {
    const s = snap();
    expect(mayDeleteMessage(s, "u", "u")).toBe(true);
    expect(mayDeleteMessage(s, "u", "rl")).toBe(false);
    expect(mayDeleteMessage(s, "m1", "u")).toBe(true);
    expect(mayDeleteMessage(s, "m1", "gone")).toBe(true);
    expect(mayDeleteMessage(s, "m1", "m2")).toBe(false);
    expect(mayDeleteMessage(s, "m1", "a")).toBe(false);
    expect(mayDeleteMessage(s, "m1", "o")).toBe(false);
    expect(mayDeleteMessage(s, "a", "m1")).toBe(true);
    expect(mayDeleteMessage(s, "o", "a")).toBe(true);
  });

  it("offers nothing against oneself, equals and superiors", () => {
    const s = snap();
    const none = { roles: false, kick: false, ban: false, move: false, mute: false, muted: false, transferOwner: false };
    expect(memberActions(s, "m1", "m1")).toEqual(none);
    expect(memberActions(s, "m1", "m2")).toEqual(none);
    expect(memberActions(s, "m1", "a")).toEqual(none);
    expect(memberActions(s, "u", "rl")).toEqual(none);
    expect(memberActions(s, "o", "o")).toEqual(none);
  });

  it("offers what the rights allow", () => {
    const s = snap();
    // A moderator kicks, bans and moves, but manages no roles.
    expect(memberActions(s, "m1", "u")).toEqual({ roles: false, kick: true, ban: true, move: true, mute: true, muted: false, transferOwner: false });
    // Moving needs the member to be in voice.
    expect(memberActions(s, "m1", "rl").move).toBe(false);
    expect(memberActions(s, "a", "m1")).toEqual({ roles: true, kick: true, ban: true, move: false, mute: true, muted: false, transferOwner: false });
    // The role holder with only "move" moves and nothing else.
    expect(memberActions(s, "rl", "u")).toEqual({ roles: false, kick: false, ban: false, move: true, mute: false, muted: false, transferOwner: false });
  });

  it("offers the mute to who holds the right, and the unmute for a muted member", () => {
    const s = snap();
    // Not in voice: the mute is offered all the same, it waits for the member.
    expect(memberActions(s, "m1", "rl").mute).toBe(true);
    expect(memberActions(s, "rl", "u").mute).toBe(false);
    expect(memberActions(s, "m1", "m2").mute).toBe(false);
    expect(memberActions(s, "m1", "m1").mute).toBe(false);
    // Muted, known from the member list alone (the member is not in voice) ...
    s.members = s.members.map((m) => (m.user_id === "rl" ? { ...m, server_muted: true } : m));
    expect(memberActions(s, "m1", "rl")).toMatchObject({ mute: true, muted: true });
    // ... or from the channel list.
    s.voice = [{ ...s.voice[0], server_muted: true }];
    expect(memberActions(s, "m1", "u")).toMatchObject({ mute: true, muted: true });
    // Who may not lift it still sees that it is there, but is offered nothing.
    expect(memberActions(s, "rl", "u")).toMatchObject({ mute: false, muted: true });
  });

  it("offers the owner transfer to an owner only, and never to itself", () => {
    const s = snap();
    for (const target of ["a", "m1", "u", "rl"]) expect(memberActions(s, "o", target).transferOwner).toBe(true);
    expect(memberActions(s, "o", "o").transferOwner).toBe(false);
    expect(memberActions(s, "a", "u").transferOwner).toBe(false);
    expect(memberActions(s, "m1", "u").transferOwner).toBe(false);
    // A second owner is of my rank: nothing is offered against it.
    s.members = [...s.members, member("o2", "owner")];
    expect(memberActions(s, "o", "o2").transferOwner).toBe(false);
  });

  it("says what a ban blocks beside the key", () => {
    const ban = { id: "b", name: "n", fingerprint: "f", by_name: "o", at: 1, reason: "" };
    expect(banAddressText({ ...ban, address: null })).toBeNull();
    expect(banAddressText({ ...ban, address: "203.0.113.7" })).toBe("sperrt auch die Adresse 203.0.113.7");
    expect(banAddressText({ ...ban, address: "2001:db8:1:2::/64" })).toBe("sperrt auch das Netz 2001:db8:1:2::/64");
  });

  it("words the new log lines", () => {
    const e = { id: 1, at: 1, actor_name: "o", target: "B", detail: "" };
    expect(auditText({ ...e, action: "voice-mute" })).toBe("hat B stummgeschaltet");
    expect(auditText({ ...e, action: "voice-unmute" })).toBe("hat die Stummschaltung von B aufgehoben");
    expect(auditText({ ...e, action: "owner-transfer" })).toBe("hat den Besitz des Servers an B übertragen");
    expect(auditText({ ...e, action: "ban-address", detail: "Spam" })).toBe("hat B gebannt und dessen Adresse gesperrt (Spam)");
  });

  it("lists the roles below me, never owner or member", () => {
    const s = snap();
    expect(assignableRoles(s, "o").map((r) => r.id)).toEqual(["admin", "moderator", "r1"]);
    expect(assignableRoles(s, "a").map((r) => r.id)).toEqual(["moderator", "r1"]);
    expect(assignableRoles(s, "u")).toEqual([]);
    expect(editableRoles(s, "a").map((r) => r.id)).toEqual(["moderator", "r1", "member"]);
  });

  it("keeps the roles I cannot touch", () => {
    const s = snap();
    const target = member("x", "admin", "r1");
    // An admin cannot take "admin" away: it stays, whatever was chosen.
    expect(rolesToSet(s, "a", target, ["moderator"])).toEqual(["admin", "moderator"]);
    expect(rolesToSet(s, "o", target, [])).toEqual([]);
    expect(rolesToSet(s, "a", target, ["owner", "admin"])).toEqual(["admin"]);
  });

  it("shapes roles strictly below the actor", () => {
    expect(mayShapeRole(500, MOD, 499, PERM.KICK_MEMBERS)).toBe(true);
    expect(mayShapeRole(500, MOD, 500, PERM.KICK_MEMBERS)).toBe(false);
    expect(mayShapeRole(500, MOD, 1, PERM.MANAGE_ROLES)).toBe(false);
    expect(mayShapeRole(1000, ALL, 1000, 0)).toBe(false);
    expect(mayShapeRole(1000, ALL, 999, ALL)).toBe(true);
    expect(mayShapeRole(1000, ALL, 1.5, 0)).toBe(false);
    expect(mayShapeRole(1000, ALL, -1, 0)).toBe(false);
  });

  it("shows the highest role and the move targets", () => {
    const s = snap();
    expect(topRole(s, member("x", "moderator", "r1"))?.id).toBe("moderator");
    expect(topRole(s, member("x"))).toBeNull();
    expect(moveTargets(s, "u")).toEqual([{ id: "v2", name: "Zwei" }]);
    expect(moveTargets(s, "a")).toEqual([]);
  });

  it("cleans reasons like the server", () => {
    expect(cleanReason("  ")).toBe("");
    expect(cleanReason(" Spam ")).toBe("Spam");
    expect(cleanReason("a\nb")).toBeNull();
    expect(cleanReason("x".repeat(201))).toBeNull();
    expect(cleanReason("x".repeat(200))).toBe("x".repeat(200));
  });

  it("names every right once", () => {
    const bits = PERM_LIST.map((p) => p.bit);
    expect(new Set(bits).size).toBe(bits.length);
    expect(bits.reduce((a, b) => a | b, 0)).toBe(ALL);
    expect(Object.values(PERM).sort((a, b) => a - b)).toEqual([...bits].sort((a, b) => a - b));
  });

  it("puts every right in exactly one group", () => {
    expect(PERM_GROUPS.map((g) => g.name)).toEqual(["Grundlagen", "Moderation", "Funk", "Verwaltung"]);
    const grouped = PERM_GROUPS.flatMap((g) => g.bits);
    expect(new Set(grouped).size).toBe(grouped.length);
    expect([...grouped].sort((a, b) => a - b)).toEqual(PERM_LIST.map((p) => p.bit).sort((a, b) => a - b));
  });

  it("keeps the labels and the list order inside a group", () => {
    const g = groupedPerms();
    expect(g[0].perms[0]).toEqual({ bit: PERM.SEE_CHANNEL, label: "Kanäle sehen" });
    expect(g[2].perms.map((p) => p.bit)).toEqual([PERM.WHISPER_CHANNEL, PERM.CHANNEL_COMMANDER, PERM.MANAGE_COMMANDERS, PERM.MANAGE_VOICE_ENCRYPTION]);
    expect(g.reduce((n, x) => n + x.perms.length, 0)).toBe(PERM_LIST.length);
  });

  it("writes the log in words", () => {
    const e = { id: 1, at: 0, actor_name: "O", action: "kick", target: "B", detail: "Spam" };
    expect(auditText(e)).toBe("hat B entfernt (Spam)");
    expect(auditText({ ...e, detail: "" })).toBe("hat B entfernt");
    expect(auditText({ ...e, action: "voice-move", detail: "Hangar" })).toBe("hat B nach Hangar verschoben");
    expect(auditText({ ...e, action: "reaction-remove", target: "Log", detail: "💩" })).toBe("hat eine Reaktion 💩 in Log entfernt");
    expect(auditText({ ...e, actor_name: "Server", action: "rules-enforced", target: "Regeln", detail: "3" })).toBe("hat die Frist der Regeln durchgesetzt (3 Mitglieder warten auf die Zustimmung)");
    expect(auditText({ ...e, action: "rules-enforced", target: "Regeln", detail: "1" })).toBe("hat die Frist der Regeln durchgesetzt (ein Mitglied wartet auf die Zustimmung)");
    expect(auditText({ ...e, action: "rules-publish", target: "Regeln", detail: "2" })).toBe("hat Fassung 2 der Regeln veröffentlicht");
    expect(auditText({ ...e, action: "pending-removed", detail: "" })).toBe("hat B entfernt (nie aufgenommen)");
    expect(auditText({ ...e, action: "neu", detail: "" })).toBe("neu: B");
    expect(auditText({ ...e, action: "constructor" })).toBe("constructor: B Spam");
  });

  it("checks a password like the server", () => {
    expect(passwordProblem("Raid 2026!")).toBeNull();
    expect(passwordProblem("äöüß")).toBeNull();
    expect(passwordProblem("abc")).not.toBeNull();
    expect(passwordProblem(" abcd")).not.toBeNull();
    expect(passwordProblem("ab\tcd")).not.toBeNull();
    expect(passwordProblem("x".repeat(129))).not.toBeNull();
    const e = { id: 1, at: 0, actor_name: "O", action: "server-password", target: "gesetzt", detail: "" };
    expect(auditText(e)).toBe("hat das Serverpasswort gesetzt");
    expect(auditText({ ...e, target: "entfernt" })).toBe("hat das Serverpasswort entfernt");
    const s = applyDelta(snap(), { t: "server_password_changed", set: true });
    expect(s.password_set).toBe(true);
  });

  it("applies role events", () => {
    let s = snap();
    s = applyDelta(s, { t: "role_upserted", role: { id: "r2", name: "Neu", perms: 0, builtin: false, rank: 5, self_assign: false } });
    expect(s.roles.some((r) => r.id === "r2")).toBe(true);
    s = applyDelta(s, { t: "role_deleted", id: "r1" });
    expect(s.roles.some((r) => r.id === "r1")).toBe(false);
    expect(s.members.find((m) => m.user_id === "rl")?.roles).toEqual(["member"]);
  });
});

describe("filterAudit", () => {
  const log = [
    { id: 1, at: 1, actor_name: "Anna", action: "voice-mute", target: "Bert", detail: "" },
    { id: 2, at: 2, actor_name: "Carl", action: "owner-transfer", target: "Dora", detail: "" },
  ];
  it("keeps everything for an empty or blank query", () => {
    expect(filterAudit(log, "")).toHaveLength(2);
    expect(filterAudit(log, "   ")).toHaveLength(2);
  });
  it("matches actor and text, case ignored, every word", () => {
    expect(filterAudit(log, "anna").map((e) => e.id)).toEqual([1]);
    expect(filterAudit(log, "BESITZ").map((e) => e.id)).toEqual([2]);
    expect(filterAudit(log, "carl dora").map((e) => e.id)).toEqual([2]);
    expect(filterAudit(log, "anna dora")).toEqual([]);
  });
});
