import { describe, expect, it } from "vitest";
import { bumpViewers, columnCount, columnGroups, columnMembers, columnOpen, columnShown, needsViewers } from "./members";
import type { Member, Role, Snapshot } from "./singularity";

const roles: Role[] = [
  { id: "owner", name: "Besitzer", perms: 0, builtin: true, rank: 1000, self_assign: false },
  { id: "admin", name: "Admin", perms: 0, builtin: true, rank: 900, self_assign: false },
  { id: "moderator", name: "Moderator", perms: 0, builtin: true, rank: 500, self_assign: false },
  { id: "r1", name: "Raidlead", perms: 0, builtin: false, rank: 300, self_assign: false },
  { id: "member", name: "Mitglied", perms: 0, builtin: true, rank: 0, self_assign: false },
];
const m = (id: string, name: string, online: boolean, ...r: string[]): Member => ({ user_id: id, name, sign_pub: "", kem_pub: "", online, roles: ["member", ...r], server_muted: false, pending: false });
const members = [m("o", "Olga", true, "owner"), m("a", "Anton", false, "admin"), m("m1", "Zoe", true, "moderator"), m("m2", "Ben", true, "moderator", "r1"), m("u1", "Kira", true), m("u2", "Kira", true), m("u3", "Uwe", false), m("rl", "Rita", true, "r1")];
const snap = { roles, members } as unknown as Snapshot;

describe("who is in the column", () => {
  it("everyone for a channel that is not restricted, without asking", () => {
    expect(needsViewers({ restricted: false })).toBe(false);
    expect(columnMembers(snap, { restricted: false }, null)).toBe(members);
    // A stale list of another channel changes nothing.
    expect(columnMembers(snap, { restricted: false }, ["o"])).toBe(members);
  });

  it("the server's list for a restricted one, nothing while it loads", () => {
    expect(needsViewers({ restricted: true })).toBe(true);
    expect(columnMembers(snap, { restricted: true }, null)).toBeNull();
    expect(columnMembers(snap, { restricted: true }, ["o", "u1", "gone"])?.map((x) => x.user_id)).toEqual(["o", "u1"]);
    expect(columnMembers(snap, { restricted: true }, [])).toEqual([]);
  });

  it("never lists a member that waits for its admission", () => {
    const waiting = { ...snap, members: snap.members.map((m) => (m.user_id === "u1" ? { ...m, pending: true } : m)) };
    expect(columnMembers(waiting, { restricted: false }, null)?.some((m) => m.user_id === "u1")).toBe(false);
    expect(columnMembers(waiting, { restricted: true }, ["o", "u1"])?.map((m) => m.user_id)).toEqual(["o"]);
  });

  it("asks again when the server says the set changed, for that channel only", () => {
    const r0 = {};
    const r1 = bumpViewers(r0, "c1");
    const r2 = bumpViewers(r1, "c1");
    expect([r0, r1, r2].map((r: Record<string, number>) => r.c1 ?? 0)).toEqual([0, 1, 2]);
    expect(bumpViewers(r2, "c2")).toEqual({ c1: 2, c2: 1 });
    expect(r1).toEqual({ c1: 1 });
  });

  it("lies beside the text by choice, over it only on request", () => {
    expect(columnShown(false, true, false)).toBe(true);
    expect(columnShown(false, false, true)).toBe(false);
    expect(columnShown(true, true, false)).toBe(false);
    expect(columnShown(true, false, true)).toBe(true);
  });
});

describe("groups (D8: offline in a group of its own at the end)", () => {
  it("groups who is online by highest role, in rank order", () => {
    const g = columnGroups(snap, members);
    expect(g.map((x) => [x.key, x.title, x.members.map((y) => y.user_id)])).toEqual([
      ["owner", "Besitzer", ["o"]],
      ["moderator", "Moderator", ["m2", "m1"]],
      ["r1", "Raidlead", ["rl"]],
      ["member", "Mitglieder", ["u1", "u2"]],
      ["offline", "Offline", ["a", "u3"]],
    ]);
  });

  it("leaves empty groups out and sorts equal names by id", () => {
    expect(columnGroups(snap, [members[5], members[4]]).map((x) => [x.key, x.members.map((y) => y.user_id)])).toEqual([["member", ["u1", "u2"]]]);
    expect(columnGroups(snap, [])).toEqual([]);
    expect(columnGroups(snap, [members[1]]).map((x) => x.key)).toEqual(["offline"]);
  });

  it("counts", () => {
    expect(columnCount(members)).toBe("8 · 6 online");
    expect(columnCount([])).toBe("0 · 0 online");
  });

  it("is open unless closed", () => {
    expect(columnOpen(null)).toBe(true);
    expect(columnOpen("1")).toBe(true);
    expect(columnOpen("0")).toBe(false);
  });
});
