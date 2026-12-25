import { describe, expect, it } from "vitest";
import { EMOJI_GROUPS, RECENT_MAX, emojiQuery, insertEmoji, parseRecent, pushRecent, searchEmoji } from "./emoji";

describe("emoji", () => {
  it("ships a list with names for everything", () => {
    const all = EMOJI_GROUPS.flatMap((g) => g.items);
    expect(EMOJI_GROUPS).toHaveLength(9);
    expect(all.length).toBeGreaterThan(1500);
    expect(all.every((e) => e.char !== "" && e.name !== "")).toBe(true);
    expect(new Set(all.map((e) => e.char)).size).toBe(all.length);
    // No skin-tone variants: the picker offers the neutral form.
    expect(all.some((e) => /[\u{1F3FB}-\u{1F3FF}]/u.test(e.char))).toBe(false);
  });

  it("finds by German name and search word, the name first", () => {
    expect(searchEmoji("grins", 3)[0].char).toBe("😀");
    expect(searchEmoji("Herz", 50).map((e) => e.char)).toContain("❤️");
    expect(searchEmoji("lol", 20).map((e) => e.char)).toContain("😀");
    expect(searchEmoji("affe", 5).map((e) => e.char)).toContain("🐵");
    expect(searchEmoji("deutschland", 5).map((e) => e.char)).toContain("🇩🇪");
    expect(searchEmoji("", 5)).toEqual([]);
    expect(searchEmoji("xqzzy", 5)).toEqual([]);
    expect(searchEmoji("a", 7)).toHaveLength(7);
  });

  it("opens only after a colon at a word start and two letters", () => {
    expect(emojiQuery("so :gri", 7)).toEqual({ query: "gri", from: 3 });
    expect(emojiQuery(":he", 3)).toEqual({ query: "he", from: 0 });
    expect(emojiQuery("(:he", 4)).toEqual({ query: "he", from: 1 });
    expect(emojiQuery(":h", 2)).toBeNull();
    expect(emojiQuery("um 10:30", 8)).toBeNull();
    expect(emojiQuery("gut :)", 6)).toBeNull();
    expect(emojiQuery(":zwei worte", 11)).toBeNull();
    expect(emojiQuery("https://ab", 10)).toBeNull();
    expect(emojiQuery(":" + "a".repeat(30), 31)).toBeNull();
  });

  it("puts the character in place of the query", () => {
    expect(insertEmoji("so :gri fein", 3, 7, "😀")).toEqual({ draft: "so 😀 fein", caret: 5 });
    expect(insertEmoji("ab", 1, 1, "❤️")).toEqual({ draft: "a❤️b", caret: 3 });
  });

  it("keeps a short, clean list of recent ones", () => {
    expect(pushRecent(["😀", "🐵"], "🐵")).toEqual(["🐵", "😀"]);
    expect(pushRecent(["😀"], "kein emoji")).toEqual(["😀"]);
    const many = EMOJI_GROUPS[0].items.slice(0, RECENT_MAX + 5).map((e) => e.char);
    expect(many.reduce(pushRecent, [] as string[])).toHaveLength(RECENT_MAX);
    expect(parseRecent('["😀","<b>","😀",7,"🐵"]')).toEqual(["😀", "🐵"]);
    expect(parseRecent("kaputt")).toEqual([]);
    expect(parseRecent('{"a":1}')).toEqual([]);
    expect(parseRecent(null)).toEqual([]);
  });
});
