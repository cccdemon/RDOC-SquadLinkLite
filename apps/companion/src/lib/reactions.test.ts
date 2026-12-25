import { describe, expect, it } from "vitest";
import { EMOJI_GROUPS } from "./emoji";
import { PERM } from "./singularity";
import { REACTIONS_MAX, canReact, chipLabel, chips, hasRoom, mayAdd, reactionErrorText, reactionOk, whoText } from "./reactions";

describe("reactionOk (the mirror of reaction_ok in the protocol crate)", () => {
  it("accepts one emoji of every shape", () => {
    for (const e of ["👍", "👍🏽", "❤️", "👨‍👩‍👧", "🇩🇪", "1️⃣", "#⃣", "🏴󠁧󠁢󠁥󠁮󠁧󠁿", "©️", "⬆️", "🧑🏿‍🚀"]) expect(reactionOk(e), e).toBe(true);
  });

  it("refuses text, more than one emoji and anything hidden", () => {
    for (const e of ["", "a", "1", "#", " ", "👍👍", "👍 ", " 👍", "👍a", "<b>", "\u202e", "\u0007", "👍\u200d", "\u200d👍", "©", "🏽", "🇩", "🇩🇪🇩🇪", "\ud83d"]) {
      expect(reactionOk(e), JSON.stringify(e)).toBe(false);
    }
  });

  it("is bounded at 64 bytes", () => {
    const family = "👨‍👩‍👧‍👦"; // 25 bytes
    expect(reactionOk(family)).toBe(true);
    expect(reactionOk(Array(10).fill("👨").join("\u200d"))).toBe(false); // 67 bytes
    expect(reactionOk(Array(9).fill("👨").join("\u200d"))).toBe(true); // 60 bytes
  });

  it("accepts every emoji the app ships", () => {
    const bad = EMOJI_GROUPS.flatMap((g) => g.items).filter((e) => !reactionOk(e.char));
    expect(bad.map((e) => e.char)).toEqual([]);
  });
});

describe("what is drawn and offered", () => {
  const msg = (reactions: { emoji: string; users: string[] }[], text: string | null = "x") => ({ text, reactions });

  it("makes one chip per emoji and marks mine", () => {
    const c = chips(msg([{ emoji: "👍", users: ["a", "b"] }, { emoji: "🎉", users: ["me"] }]), "me");
    expect(c).toEqual([
      { emoji: "👍", count: 2, mine: false, users: ["a", "b"] },
      { emoji: "🎉", count: 1, mine: true, users: ["me"] },
    ]);
  });

  it("draws nothing that is not an emoji", () => {
    const c = chips(msg([{ emoji: "<img src=x>", users: ["a"] }, { emoji: "abc", users: ["a"] }, { emoji: "👍", users: [] }, { emoji: "🎉", users: ["a"] }]), "me");
    expect(c.map((x) => x.emoji)).toEqual(["🎉"]);
  });

  it("lets react who may write, online only; a voice chat needs join as well", () => {
    const write = PERM.SEE_CHANNEL | PERM.WRITE;
    expect(canReact(write, { kind: "text" }, true)).toBe(true);
    expect(canReact(write, { kind: "text" }, false)).toBe(false);
    expect(canReact(PERM.SEE_CHANNEL, { kind: "text" }, true)).toBe(false);
    expect(canReact(PERM.WRITE, { kind: "text" }, true)).toBe(false);
    expect(canReact(write, { kind: "voice" }, true)).toBe(false);
    expect(canReact(write | PERM.JOIN, { kind: "voice" }, true)).toBe(true);
  });

  it("does not offer a 21st emoji, but one more of a kind that is there", () => {
    const flags = Array.from({ length: REACTIONS_MAX }, (_, i) => ({ emoji: `🇦${String.fromCodePoint(0x1f1e6 + i)}`, users: ["a"] }));
    const full = msg(flags);
    expect(hasRoom(full)).toBe(false);
    expect(mayAdd(full, "👍")).toBe(false);
    expect(mayAdd(full, flags[3].emoji)).toBe(true);
    const roomy = msg(flags.slice(1));
    expect(hasRoom(roomy)).toBe(true);
    expect(mayAdd(roomy, "👍")).toBe(true);
    expect(mayAdd(roomy, "abc")).toBe(false);
    // Nothing on a deleted message.
    expect(mayAdd(msg([], null), "👍")).toBe(false);
    expect(hasRoom(msg([], null))).toBe(false);
  });

  it("says who reacted, by the names of my own snapshot", () => {
    const names = (id: string) => ({ a: "Kira", b: "Tom", c: "Ada", d: "Bo", e: "Cy" })[id] ?? null;
    expect(whoText([], names)).toBe("");
    expect(whoText(["a"], names)).toBe("Kira");
    expect(whoText(["a", "b"], names)).toBe("Kira und Tom");
    expect(whoText(["a", "b", "c"], names)).toBe("Kira, Tom und Ada");
    expect(whoText(["a", "b", "c", "d", "e"], names)).toBe("Kira, Tom und 3 weitere");
    expect(whoText(["gone", "a"], names)).toBe("früheres Mitglied und Kira");
    expect(chipLabel({ emoji: "👍", count: 2, mine: false, users: ["a", "b"] }, names)).toBe("👍 2: Kira und Tom");
  });

  it("has a text of its own for a full message", () => {
    expect(reactionErrorText("limit")).toBe("Mehr Reaktionen passen nicht an diese Nachricht.");
    expect(reactionErrorText("not-found")).toBe("Diesen Kanal oder diese Nachricht gibt es nicht mehr.");
    expect(reactionErrorText("forbidden")).toContain("nicht reagieren");
  });
});
