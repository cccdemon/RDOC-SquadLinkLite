import { describe, expect, it } from "vitest";
import { decodeMentions, encodeMentions, insertMention, mentionAt, mentionLabel, mentionQuery, mentionToken, mentionsUser, plainMentions, suggest, type Names, type MentionPick } from "./mentions";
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
