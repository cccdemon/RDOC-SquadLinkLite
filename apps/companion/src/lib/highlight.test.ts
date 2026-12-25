import { describe, expect, it } from "vitest";
import { HIGHLIGHT_MAX_CHARS, highlightTree, knownLanguage, textOf, type HNode } from "./highlight";

function classes(nodes: HNode[]): string[] {
  return nodes.flatMap((n) => (typeof n === "string" ? [] : [n.cls, ...classes(n.children)]));
}

describe("highlight", () => {
  it("knows the languages by the names people write", () => {
    expect(knownLanguage("rust")).toBe("rust");
    expect(knownLanguage("rs")).toBe("rs");
    expect(knownLanguage("ts")).toBe("ts");
    expect(knownLanguage("c++")).toBe("cpp");
    expect(knownLanguage("toml")).toBe("ini");
    expect(knownLanguage("klingonisch")).toBeNull();
    expect(knownLanguage(null)).toBeNull();
    expect(knownLanguage("constructor")).toBeNull();
    expect(knownLanguage("__proto__")).toBeNull();
  });

  it("colours code and loses no letter of it", () => {
    const src = 'fn main() {\n    let x = "<b>hi</b>"; // & more\n}\n';
    const tree = highlightTree("rust", src)!;
    expect(textOf(tree)).toBe(src);
    expect(classes(tree)).toContain("hljs-keyword");
    expect(classes(tree)).toContain("hljs-string");
    expect(classes(tree).every((c) => /^hljs-[a-z_-]+( hljs-[a-z_-]+)*$/.test(c))).toBe(true);
  });

  it("leaves unknown languages and long blocks plain", () => {
    expect(highlightTree("klingonisch", "x")).toBeNull();
    expect(highlightTree(null, "x")).toBeNull();
    expect(highlightTree("json", "1".repeat(HIGHLIGHT_MAX_CHARS + 1))).toBeNull();
    expect(textOf(highlightTree("json", '{"a": [1, true, null]}')!)).toBe('{"a": [1, true, null]}');
  });
});
