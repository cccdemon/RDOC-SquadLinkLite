import { describe, expect, it } from "vitest";
import { applyFormat, formatKey, linkSelection, prefixLines, wrapSelection } from "./format";
import { parseInline, parseMarkdown } from "./markdown";

describe("format", () => {
  it("wraps the selection and selects what it wrapped", () => {
    expect(wrapSelection("ein Wort hier", 4, 8, "**")).toEqual({ value: "ein **Wort** hier", start: 6, end: 10 });
    // Backwards selections too.
    expect(wrapSelection("ein Wort hier", 8, 4, "~~")).toEqual({ value: "ein ~~Wort~~ hier", start: 6, end: 10 });
    // Nothing selected: the caret stands between the marks.
    expect(wrapSelection("ab", 1, 1, "`")).toEqual({ value: "a``b", start: 2, end: 2 });
  });

  it("keeps spaces outside the marks, so the result is Markdown", () => {
    const e = wrapSelection("ein Wort hier", 3, 9, "**");
    expect(e.value).toBe("ein **Wort** hier");
    expect(e.value.slice(e.start, e.end)).toBe("Wort");
    expect(parseInline(e.value)[1]).toEqual({ t: "bold", children: [{ t: "text", text: "Wort" }] });
    expect(wrapSelection("a   b", 1, 4, "*")).toEqual({ value: "a**   b", start: 2, end: 2 });
  });

  it("takes the marks away again", () => {
    const once = wrapSelection("ein Wort hier", 4, 8, "**");
    expect(wrapSelection(once.value, once.start, once.end, "**")).toEqual({ value: "ein Wort hier", start: 4, end: 8 });
    expect(wrapSelection("ein **Wort** hier", 4, 12, "**")).toEqual({ value: "ein Wort hier", start: 4, end: 8 });
  });

  it("prefixes whole lines and takes the prefix away", () => {
    const text = "eins\nzwei\ndrei";
    const q = prefixLines(text, 6, 11, "> ");
    expect(q.value).toBe("eins\n> zwei\n> drei");
    expect(parseMarkdown(q.value)[1].t).toBe("quote");
    expect(prefixLines(q.value, q.start, q.end, "> ").value).toBe(text);
    expect(prefixLines("", 0, 0, "- ")).toEqual({ value: "- ", start: 0, end: 2 });
    // Mixed lines get the prefix on all of them.
    expect(prefixLines("- a\nb", 0, 5, "- ").value).toBe("- - a\n- b");
  });

  it("writes a link with the address ready to be replaced", () => {
    const l = linkSelection("siehe hier bitte", 6, 10);
    expect(l.value).toBe("siehe [hier](https://) bitte");
    expect(l.value.slice(l.start, l.end)).toBe("https://");
    const u = linkSelection("https://a.example/x", 0, 19);
    expect(u.value).toBe("[Text](https://a.example/x)");
    expect(u.value.slice(u.start, u.end)).toBe("Text");
    expect(linkSelection("", 0, 0).value).toBe("[Text](https://)");
  });

  it("maps the shortcuts", () => {
    const k = (key: string, more: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }> = {}) =>
      formatKey({ key, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...more });
    expect(k("b", { ctrlKey: true })).toBe("bold");
    expect(k("I", { metaKey: true })).toBe("italic");
    expect(k("e", { ctrlKey: true })).toBe("code");
    expect(k("b")).toBeNull();
    expect(k("b", { ctrlKey: true, shiftKey: true })).toBeNull();
    expect(k("x", { ctrlKey: true })).toBeNull();
    expect(applyFormat("spoiler", "x", 0, 1).value).toBe("||x||");
  });
});
