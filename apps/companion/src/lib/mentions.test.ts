import { describe, expect, it } from "vitest";
import { EVERYONE_ID, broadRefused, decodeMentions, encodeMentions, honoured, insertMention, mentionAt, mentionLabel, mentionQuery, mentionToken, mentionsMe, mentionsUser, plainMentions, suggest, type Names, type MentionPick } from "./mentions";
import { parseInline } from "./markdown";

const U1 = "11111111-1111-4111-8111-111111111111";
const U2 = "22222222-2222-4222-8222-222222222222";
const C1 = "33333333-3333-4333-8333-333333333333";
const names: Names = {
  user: (id) => (id === U1 ? "Kira" : id === U2 ? "Kira" : null),
  channel: (id) => (id === C1 ? "raid-planung" : null),
};
const snap = {
  members: [
    { user_id: U1, name: "Kira", sign_pub: "", kem_pub: "", online: true, roles: [] },
    { user_id: U2, name: "Akira Kurosawa", sign_pub: "", kem_pub: "", online: true, roles: [] },
  ],
  channels: [
    { id: C1, category_id: "c", kind: "text" as const, name: "raid-planung", position: 0, e2e: false },
    { id: "44444444-4444-4444-8444-444444444444", category_id: "c", kind: "voice" as const, name: "Raid", position: 1, e2e: false },
  ],
};

describe("mentions", () => {
  it("reads a token only in its exact shape", () => {
    expect(mentionAt(`<@${U1}>`, 0)).toEqual({ kind: "@", id: U1, len: 39 });
    expect(mentionAt(`x<#${C1}>`, 1)).toEqual({ kind: "#", id: C1, len: 39 });
    expect(mentionAt("<@Kira>", 0)).toBeNull();
    expect(mentionAt("<@ABCDEF12-1111-4111-8111-111111111111>", 0)).toBeNull();
    expect(mentionAt(`<@${U1}`, 0)).toBeNull();
    expect(mentionAt(`<!${U1}>`, 0)).toBeNull();
  });

  it("names a mention, and says so when it cannot", () => {
    expect(mentionLabel("@", U1, names)).toBe("@Kira");
    expect(mentionLabel("#", C1, names)).toBe("#raid-planung");
    expect(mentionLabel("@", C1, names)).toBe("@unbekannt");
    expect(mentionLabel("#", U1, names)).toBe("#unbekannter-kanal");
    expect(plainMentions(`Hi <@${U1}>, siehe <#${C1}> und <@${C1}>`, names)).toBe("Hi @Kira, siehe #raid-planung und @unbekannt");
    // An excerpt that was cut inside a token loses the rest of it.
    expect(plainMentions(`Hi <@${U1}> und <@1111111…`, names)).toBe("Hi @Kira und …");
    expect(plainMentions("a <…", names)).toBe("a …");
    expect(plainMentions("3 < 4 …", names)).toBe("3 < 4 …");
    expect(mentionsUser(`a <@${U1}> b`, U1)).toBe(true);
    expect(mentionsUser("a @Kira b", U1)).toBe(false);
  });

  it("finds the mention being typed", () => {
    expect(mentionQuery("Hallo @Ki", 9)).toEqual({ kind: "@", query: "Ki", from: 6 });
    expect(mentionQuery("@", 1)).toEqual({ kind: "@", query: "", from: 0 });
    expect(mentionQuery("siehe (#ra", 10)).toEqual({ kind: "#", query: "ra", from: 7 });
    // Not inside a word (an e-mail address), not after a space, not too long.
    expect(mentionQuery("a@b", 3)).toBeNull();
    expect(mentionQuery("@Ki ra", 6)).toBeNull();
    expect(mentionQuery("@" + "x".repeat(40), 41)).toBeNull();
    expect(mentionQuery("kein Zeichen", 5)).toBeNull();
  });

  it("suggests by name, prefix first, only from the snapshot", () => {
    expect(suggest("@", "ki", snap).map((s) => s.name)).toEqual(["Kira", "Akira Kurosawa"]);
    expect(suggest("@", "", snap)).toHaveLength(2);
    expect(suggest("@", "zz", snap)).toEqual([]);
    expect(suggest("#", "raid", snap).map((s) => [s.name, s.channelKind])).toEqual([
      ["Raid", "voice"],
      ["raid-planung", "text"],
    ]);
  });

  it("inserts a label and encodes it as a token", () => {
    const q = mentionQuery("Hallo @Ki", 9)!;
    const r = insertMention("Hallo @Ki", q, 9, { kind: "@", id: U1, name: "Kira" }, []);
    expect(r.draft).toBe("Hallo @Kira ");
    expect(r.caret).toBe(12);
    expect(encodeMentions(r.draft + "wie gehts", r.picks)).toBe(`Hallo <@${U1}> wie gehts`);
    // A name typed by hand is no mention.
    expect(encodeMentions("Hallo @Kira", [])).toBe("Hallo @Kira");
    // A label the user edited no longer stands for anyone.
    expect(encodeMentions("Hallo @Kiras Haus", r.picks)).toBe("Hallo @Kiras Haus");
    expect(encodeMentions("mail@Kira", r.picks)).toBe("mail@Kira");
    expect(encodeMentions("(@Kira)", r.picks)).toBe(`(<@${U1}>)`);
  });

  it("keeps two members of the same name apart", () => {
    const a = insertMention("@", { from: 0 }, 1, { kind: "@", id: U1, name: "Kira" }, []);
    const b = insertMention(a.draft + "@", { from: a.draft.length }, a.draft.length + 1, { kind: "@", id: U2, name: "Kira" }, a.picks);
    expect(b.draft).toBe("@Kira @Kira (2) ");
    expect(encodeMentions(b.draft, b.picks)).toBe(`<@${U1}> <@${U2}> `);
    // The same member twice shares one label.
    const c = insertMention(a.draft + "@", { from: a.draft.length }, a.draft.length + 1, { kind: "@", id: U1, name: "Kira" }, a.picks);
    expect(c.picks).toHaveLength(1);
    expect(encodeMentions(c.draft, c.picks)).toBe(`<@${U1}> <@${U1}> `);
  });

  it("never rewrites inside a token", () => {
    const picks: MentionPick[] = [{ label: "@1111", kind: "@", id: U2 }];
    const text = `<@${U1}> und (@1111)`;
    expect(encodeMentions(text, picks)).toBe(`<@${U1}> und (<@${U2}>)`);
  });

  it("decodes a sent text back into labels", () => {
    const sent = `Hi <@${U1}> und <@${U2}>, siehe <#${C1}> <@${C1}>`;
    const d = decodeMentions(sent, names);
    expect(d.draft).toBe(`Hi @Kira und @Kira (2), siehe #raid-planung <@${C1}>`);
    expect(encodeMentions(d.draft, d.picks)).toBe(sent);
  });

  it("is a node of its own in the Markdown tree, never inside code", () => {
    expect(parseInline(`Hi <@${U1}>!`)).toEqual([
      { t: "text", text: "Hi " },
      { t: "mention", kind: "@", id: U1 },
      { t: "text", text: "!" },
    ]);
    expect(parseInline(`**<#${C1}>**`)).toEqual([{ t: "bold", children: [{ t: "mention", kind: "#", id: C1 }] }]);
    expect(parseInline("`" + mentionToken("@", U1) + "`")).toEqual([{ t: "code", text: mentionToken("@", U1) }]);
    expect(parseInline("<@Kira> <script>")).toEqual([{ t: "text", text: "<@Kira> <script>" }]);
  });
});

describe("mentions of roles and of everyone (stage 2)", () => {
  const R1 = "55555555-5555-4555-8555-555555555555";
  const names2: Names = { ...names, role: (id) => (id === R1 ? "Raidlead" : id === "moderator" ? "Moderator" : null) };
  const known = { ...snap, roles: [{ id: "owner", name: "Besitzer" }, { id: "moderator", name: "Moderator" }, { id: R1, name: "Raidlead" }, { id: "member", name: "Mitglied" }] };

  it("reads the new tokens, built-in role ids included", () => {
    expect(mentionAt(`<@&${R1}>`, 0)).toEqual({ kind: "role", id: R1, len: 40 });
    expect(mentionAt("<@&moderator>", 0)).toEqual({ kind: "role", id: "moderator", len: 13 });
    expect(mentionAt("<@&owner>", 0)).toEqual({ kind: "role", id: "owner", len: 9 });
    expect(mentionAt("x<@everyone>", 1)).toEqual({ kind: "everyone", id: EVERYONE_ID, len: 11 });
    for (const bad of ["<@&>", "<@>", "<@&Moderator>", "<@&moderators>", "<@&chef>", "<@everyone", "<@Everyone>", "<@here>", "<#everyone>", "<#&moderator>", "<@&ABCDEF12-5555-4555-8555-555555555555>"]) {
      expect(mentionAt(bad, 0), bad).toBeNull();
    }
    expect(mentionToken("role", "admin")).toBe("<@&admin>");
    expect(mentionToken("everyone", EVERYONE_ID)).toBe("<@everyone>");
  });

  it("names them from my snapshot", () => {
    expect(mentionLabel("role", R1, names2)).toBe("@Raidlead");
    expect(mentionLabel("role", "admin", names2)).toBe("@unbekannte-rolle");
    expect(mentionLabel("role", R1, names)).toBe("@unbekannte-rolle");
    expect(mentionLabel("everyone", EVERYONE_ID, names2)).toBe("@alle");
    expect(plainMentions(`<@&${R1}> und <@everyone> und <@&admin>`, names2)).toBe("@Raidlead und @alle und @unbekannte-rolle");
    // Cut inside one of the new tokens: the rest is dropped.
    expect(plainMentions("Hi <@&moder…", names2)).toBe("Hi …");
    expect(plainMentions("Hi <@every…", names2)).toBe("Hi …");
    expect(plainMentions(`Hi <@&5555…`, names2)).toBe("Hi …");
  });

  it("offers roles and alle only to who may mention them, members first", () => {
    expect(suggest("@", "", known).map((x) => x.kind)).toEqual(["@", "@"]);
    const all = suggest("@", "", known, { canMentionRoles: true });
    expect(all.map((x) => [x.kind, x.name])).toEqual([
      ["@", "Akira Kurosawa"],
      ["@", "Kira"],
      ["everyone", "alle"],
      ["role", "Besitzer"],
      ["role", "Mitglied"],
      ["role", "Moderator"],
      ["role", "Raidlead"],
    ]);
    expect(all.find((x) => x.kind === "role")?.tag).toBe("Rolle");
    expect(suggest("@", "mod", known, { canMentionRoles: true }).map((x) => x.id)).toEqual(["moderator"]);
    expect(suggest("@", "all", known, { canMentionRoles: true }).map((x) => x.kind)).toEqual(["everyone"]);
    expect(suggest("@", "mod", known, { canMentionRoles: false })).toEqual([]);
    // Channels are not touched by the switch.
    expect(suggest("#", "", known, { canMentionRoles: true }).every((x) => x.kind === "#")).toBe(true);
  });

  it("writes a chosen role or alle as its token and reads it back", () => {
    const role = suggest("@", "raid", known, { canMentionRoles: true })[0];
    let r = insertMention("Los @raid", { from: 4 }, 9, role, []);
    expect(r.draft).toBe("Los @Raidlead ");
    const every = suggest("@", "alle", known, { canMentionRoles: true })[0];
    r = insertMention(`${r.draft}@alle`, { from: r.draft.length }, r.draft.length + 5, every, r.picks);
    expect(r.draft).toBe("Los @Raidlead @alle ");
    const text = encodeMentions(r.draft, r.picks);
    expect(text).toBe(`Los <@&${R1}> <@everyone> `);
    const back = decodeMentions(text, names2);
    expect(back.draft).toBe("Los @Raidlead @alle ");
    expect(encodeMentions(back.draft, back.picks)).toBe(text);
    // A name typed by hand stays text.
    expect(encodeMentions("@alle @Raidlead", [])).toBe("@alle @Raidlead");
    // A role this client does not know stays a token in the field.
    expect(decodeMentions("<@&admin>", names2).draft).toBe("<@&admin>");
  });

  it("keeps a member called like a role apart from the role", () => {
    const twin = { ...known, members: [...known.members, { user_id: "66666666-6666-4666-8666-666666666666", name: "Raidlead", sign_pub: "", kem_pub: "", online: true, roles: [] }] };
    const [member, role] = suggest("@", "raidl", twin, { canMentionRoles: true });
    expect([member.kind, role.kind]).toEqual(["@", "role"]);
    let r = insertMention("@raidl", { from: 0 }, 6, member, []);
    r = insertMention(`${r.draft}@raidl`, { from: r.draft.length }, r.draft.length + 6, role, r.picks);
    expect(r.draft).toBe("@Raidlead @Raidlead (2) ");
    expect(encodeMentions(r.draft, r.picks)).toBe(`<@66666666-6666-4666-8666-666666666666> <@&${R1}> `);
  });

  it("counts a role or everyone mention only if the server honoured it", () => {
    const none = { everyone: false, roles: [] };
    expect(honoured(none, { kind: "@", id: U1 })).toBe(true);
    expect(honoured(none, { kind: "#", id: C1 })).toBe(true);
    expect(honoured(none, { kind: "role", id: R1 })).toBe(false);
    expect(honoured(none, { kind: "everyone", id: EVERYONE_ID })).toBe(false);
    expect(honoured({ everyone: true, roles: [R1] }, { kind: "role", id: R1 })).toBe(true);
    expect(honoured({ everyone: true, roles: [R1] }, { kind: "role", id: "admin" })).toBe(false);
    expect(honoured({ everyone: true, roles: [] }, { kind: "everyone", id: EVERYONE_ID })).toBe(true);
    // What the composer says after sending.
    expect(broadRefused(`<@&${R1}> <@${U1}>`, none)).toBe(true);
    expect(broadRefused("<@everyone>", none)).toBe(true);
    expect(broadRefused(`<@&${R1}> <@everyone>`, { everyone: true, roles: [R1] })).toBe(false);
    expect(broadRefused(`<@&${R1}> <@everyone>`, { everyone: true, roles: [] })).toBe(true);
    expect(broadRefused(`<@${U1}> <#${C1}> @alle`, none)).toBe(false);
    // Twice in a row gives the same answer (the pattern keeps no position).
    expect(broadRefused("<@everyone>", none)).toBe(true);
  });

  it("knows whether a message mentions me", () => {
    const msg = (text: string | null, mentions = { everyone: false, roles: [] as string[] }, author = "other") => ({ text, author, mentions });
    expect(mentionsMe(msg(`Hi <@${U1}>`), U1, [])).toBe("direct");
    expect(mentionsMe(msg(`Hi <@${U2}>`), U1, [])).toBeNull();
    expect(mentionsMe(msg(null), U1, [])).toBeNull();
    // Through a role I hold, or everyone: only when honoured.
    expect(mentionsMe(msg(`<@&${R1}>`), U1, [R1])).toBeNull();
    expect(mentionsMe(msg(`<@&${R1}>`, { everyone: false, roles: [R1] }), U1, [R1])).toBe("broad");
    expect(mentionsMe(msg(`<@&${R1}>`, { everyone: false, roles: [R1] }), U1, ["member"])).toBeNull();
    expect(mentionsMe(msg("<@everyone>", { everyone: true, roles: [] }), U1, [])).toBe("broad");
    expect(mentionsMe(msg("<@everyone>"), U1, [])).toBeNull();
    // By name wins over broad; my own broad mention is not one of me.
    expect(mentionsMe(msg(`<@${U1}> <@everyone>`, { everyone: true, roles: [] }), U1, [])).toBe("direct");
    expect(mentionsMe(msg("<@everyone>", { everyone: true, roles: [] }, U1), U1, [])).toBeNull();
    expect(mentionsMe(msg(`<@${U1}>`, { everyone: false, roles: [] }, U1), U1, [])).toBe("direct");
  });

  it("is a node of the Markdown tree, also in a spoiler, but not in code", () => {
    expect(parseInline(`a <@&${R1}> b <@everyone>`)).toEqual([
      { t: "text", text: "a " },
      { t: "mention", kind: "role", id: R1 },
      { t: "text", text: " b " },
      { t: "mention", kind: "everyone", id: EVERYONE_ID },
    ]);
    expect(parseInline("||<@&moderator>||")).toEqual([{ t: "spoiler", children: [{ t: "mention", kind: "role", id: "moderator" }] }]);
    expect(parseInline("`<@everyone>`")).toEqual([{ t: "code", text: "<@everyone>" }]);
    expect(parseInline("<@&chef> <@here>")).toEqual([{ t: "text", text: "<@&chef> <@here>" }]);
  });
});
