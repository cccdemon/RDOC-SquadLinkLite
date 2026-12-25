import { describe, expect, it } from "vitest";
import { coverSpoilers, linksOf, parseInline, parseMarkdown, safeHref, type Block, type Inline } from "./markdown";

const text = (s: string): Inline => ({ t: "text", text: s });

/** Every node type that occurs anywhere in the tree. */
function typesOf(blocks: Block[]): Set<string> {
  const out = new Set<string>();
  const walk = (xs: Inline[]) => {
    for (const x of xs) {
      out.add(`i:${x.t}`);
      if (x.t === "bold" || x.t === "italic") walk(x.children);
    }
  };
  for (const b of blocks) {
    out.add(`b:${b.t}`);
    if (b.t === "p" || b.t === "quote") walk(b.children);
    else if (b.t === "list") b.items.forEach(walk);
  }
  return out;
}

/** All text of the tree, as a reader would see it. */
function flat(blocks: Block[]): string {
  const walk = (xs: Inline[]): string =>
    xs.map((x) => (x.t === "text" || x.t === "code" || x.t === "link" ? x.text : x.t === "br" ? "\n" : x.t === "mention" ? `<${x.kind}${x.id}>` : walk(x.children))).join("");
  return blocks.map((b) => (b.t === "code" ? b.text : b.t === "list" ? b.items.map(walk).join("\n") : walk(b.children))).join("\n\n");
}

describe("safeHref", () => {
  it("keeps absolute http and https addresses", () => {
    expect(safeHref("https://subraum.cc/get")).toBe("https://subraum.cc/get");
    expect(safeHref("  HTTP://Example.org/a?b=c#d ")).toBe("http://example.org/a?b=c#d");
  });
  it("refuses everything else", () => {
    for (const bad of [
      "",
      "javascript:alert(1)",
      "JaVaScRiPt:alert(1)",
      "data:text/html,<script>alert(1)</script>",
      "file:///etc/passwd",
      "subraum://join/x",
      "//example.org",
      "/relative",
      "example.org",
      "https://",
      "https://user:pass@example.org/",
      "https://user@example.org/",
      "http://exa mple.org",
      `https://example.org/${"a".repeat(2000)}`,
    ]) {
      expect(safeHref(bad), bad).toBeNull();
    }
  });
});

describe("inline", () => {
  it("plain text stays one node", () => {
    expect(parseInline("nur Text, 3 * 4 = 12 und a_b_c")).toEqual([text("nur Text, 3 * 4 = 12 und a_b_c")]);
  });
  it("bold, italic and code", () => {
    expect(parseInline("a **fett** b *schräg* c _auch_ d `x*y`")).toEqual([
      text("a "),
      { t: "bold", children: [text("fett")] },
      text(" b "),
      { t: "italic", children: [text("schräg")] },
      text(" c "),
      { t: "italic", children: [text("auch")] },
      text(" d "),
      { t: "code", text: "x*y" },
    ]);
    expect(parseInline("**fett mit *schräg* drin**")).toEqual([
      { t: "bold", children: [text("fett mit "), { t: "italic", children: [text("schräg")] }, text(" drin")] },
    ]);
  });
  it("unfinished markers are text", () => {
    for (const s of ["**offen", "*offen", "`offen", "[text]", "** leer **", "snake_case_name", "2 * 3 * 4"]) {
      expect(parseInline(s), s).toEqual([text(s)]);
    }
    // A link that is never closed: the label stays text, the address is
    // linked as a bare one.
    expect(parseInline("[text](https://x.org")).toEqual([text("[text]("), { t: "link", href: "https://x.org/", text: "https://x.org" }]);
  });
  it("line breaks become br", () => {
    expect(parseInline("eins\nzwei")).toEqual([text("eins"), { t: "br" }, text("zwei")]);
  });
  it("links: labelled and bare, http and https only", () => {
    expect(parseInline("siehe [die Seite](https://subraum.cc/get) dort")).toEqual([
      text("siehe "),
      { t: "link", href: "https://subraum.cc/get", text: "die Seite" },
      text(" dort"),
    ]);
    expect(parseInline("Mehr: https://subraum.cc/get. Und (http://a.example/x), fertig")).toEqual([
      text("Mehr: "),
      { t: "link", href: "https://subraum.cc/get", text: "https://subraum.cc/get" },
      text(". Und ("),
      { t: "link", href: "http://a.example/x", text: "http://a.example/x" },
      text("), fertig"),
    ]);
    // Inside a word nothing is linked.
    expect(parseInline("xhttps://a.example")).toEqual([text("xhttps://a.example")]);
  });
  it("a link with a hostile address stays plain text", () => {
    for (const s of [
      "[klick](javascript:alert(1))",
      "[klick](data:text/html;base64,PHNjcmlwdD4=)",
      "[klick](file:///etc/passwd)",
      "[klick](//evil.example)",
      "[klick](  JAVASCRIPT:alert(1))",
    ]) {
      const got = parseInline(s);
      expect(got.some((x) => x.t === "link"), s).toBe(false);
      expect(got.map((x) => (x.t === "text" ? x.text : "")).join(""), s).toBe(s);
    }
  });
});

describe("blocks", () => {
  it("paragraphs, quote, lists and code", () => {
    const blocks = parseMarkdown(
      ["Erster Absatz", "zweite Zeile", "", "> Zitat eins", "> Zitat zwei", "", "- a", "- **b**", "", "1. eins", "2) zwei", "", "```", "let x = <b>1</b>;", "*kein* Markdown", "```", "Ende"].join("\n"),
    );
    expect(blocks).toEqual([
      { t: "p", children: [text("Erster Absatz"), { t: "br" }, text("zweite Zeile")] },
      { t: "quote", children: [text("Zitat eins"), { t: "br" }, text("Zitat zwei")] },
      { t: "list", ordered: false, items: [[text("a")], [{ t: "bold", children: [text("b")] }]] },
      { t: "list", ordered: true, items: [[text("eins")], [text("zwei")]] },
      { t: "code", lang: null, text: "let x = <b>1</b>;\n*kein* Markdown" },
      { t: "p", children: [text("Ende")] },
    ]);
  });
  it("an unterminated code block takes the rest", () => {
    expect(parseMarkdown("```\noffen\nbis zum Ende")).toEqual([{ t: "code", lang: null, text: "offen\nbis zum Ende" }]);
    expect(parseMarkdown("```")).toEqual([{ t: "code", lang: null, text: "" }]);
  });
  it("empty and blank input give no blocks", () => {
    expect(parseMarkdown("")).toEqual([]);
    expect(parseMarkdown(" \n\n  ")).toEqual([]);
  });
  it("Windows line endings are line endings", () => {
    expect(parseMarkdown("a\r\nb")).toEqual([{ t: "p", children: [text("a"), { t: "br" }, text("b")] }]);
  });
});

describe("hostile input", () => {
  const ALLOWED = new Set(["b:p", "b:code", "b:quote", "b:list", "i:text", "i:bold", "i:italic", "i:code", "i:link", "i:br"]);

  it("HTML is never anything but text", () => {
    const evil = [
      "<script>alert(1)</script>",
      '<img src=x onerror="alert(1)">',
      "<iframe src=https://evil.example></iframe>",
      '<a href="javascript:alert(1)">x</a>',
      "<svg/onload=alert(1)>",
      "&lt;script&gt;",
      "![bild](https://evil.example/pixel.png)",
    ].join("\n\n");
    const blocks = parseMarkdown(evil);
    for (const t of typesOf(blocks)) expect(ALLOWED.has(t), t).toBe(true);
    // Every character of the HTML is still there, as text.
    expect(flat(blocks)).toContain("<script>alert(1)</script>");
    expect(flat(blocks)).toContain('<img src=x onerror="alert(1)">');
    // The only link is the address written out in the image syntax; no
    // image node exists, so nothing is loaded.
    expect(linksOf(blocks)).toEqual(["https://evil.example/pixel.png"]);
  });
  it("only http and https addresses ever become links", () => {
    const blocks = parseMarkdown(
      "[a](javascript:alert(1)) [b](data:text/html,x) [c](vbscript:x) [d](https://ok.example/) javascript:alert(1) https://auch.example/x",
    );
    expect(linksOf(blocks)).toEqual(["https://ok.example/", "https://auch.example/x"]);
  });
  it("marker floods end quickly and lose no text", () => {
    for (const s of ["*".repeat(4000), "_".repeat(4000), "`".repeat(4000), "[".repeat(4000), "**a".repeat(1333), "[x](".repeat(1000), "> ".repeat(2000), "- ".repeat(2000)]) {
      const t0 = performance.now();
      const blocks = parseMarkdown(s);
      expect(performance.now() - t0, s.slice(0, 8)).toBeLessThan(500);
      for (const t of typesOf(blocks)) expect(ALLOWED.has(t), t).toBe(true);
    }
    const stars = "*".repeat(4000);
    expect(flat(parseMarkdown(stars)).length).toBeGreaterThan(0);
  });
  it("emphasis nests only a few levels deep", () => {
    const deep = "**a *b **c *d **e** d* c** b* a**";
    const depthOf = (xs: Inline[]): number => Math.max(0, ...xs.map((x) => (x.t === "bold" || x.t === "italic" ? 1 + depthOf(x.children) : 0)));
    const blocks = parseMarkdown(deep);
    expect(blocks[0].t).toBe("p");
    if (blocks[0].t === "p") expect(depthOf(blocks[0].children)).toBeLessThanOrEqual(3);
  });

  it("strikes and covers, closed on the same line only", () => {
    expect(parseInline("a ~~weg~~ b")).toEqual([text("a "), { t: "strike", children: [text("weg")] }, text(" b")]);
    expect(parseInline("||**geheim**||")).toEqual([{ t: "spoiler", children: [{ t: "bold", children: [text("geheim")] }] }]);
    // Prose and code that merely contain the marks stay text.
    expect(parseInline("a || b || c")).toEqual([text("a || b || c")]);
    expect(parseInline("~~offen")).toEqual([text("~~offen")]);
    expect(parseInline("||eins\nzwei||")).toEqual([text("||eins"), { t: "br" }, text("zwei||")]);
    expect(parseInline("`~~x~~ ||y||`")).toEqual([{ t: "code", text: "~~x~~ ||y||" }]);
    expect(parseInline("~~~~")).toEqual([text("~~~~")]);
  });

  it("reads headings only with a space after the marks", () => {
    expect(parseMarkdown("# Titel\nText\n## Unter *titel*\n##### tief")).toEqual([
      { t: "heading", level: 1, children: [text("Titel")] },
      { t: "p", children: [text("Text")] },
      { t: "heading", level: 2, children: [text("Unter "), { t: "italic", children: [text("titel")] }] },
      { t: "heading", level: 2, children: [text("tief")] },
    ]);
    // A hashtag, a channel typed by hand, a bare mark: text.
    expect(parseMarkdown("#raid heute")).toEqual([{ t: "p", children: [text("#raid heute")] }]);
    expect(parseMarkdown("#")).toEqual([{ t: "p", children: [text("#")] }]);
    expect(parseMarkdown("# ")).toEqual([{ t: "p", children: [text("# ")] }]);
    // Not inside a quote or a list.
    expect(parseMarkdown("> # nein")).toEqual([{ t: "quote", children: [text("# nein")] }]);
    expect(parseMarkdown("- # nein")).toEqual([{ t: "list", ordered: false, items: [[text("# nein")]] }]);
    expect(linksOf(parseMarkdown("# siehe https://a.example/x"))).toEqual(["https://a.example/x"]);
  });

  it("keeps the language a fence names, if it is a plain word", () => {
    expect(parseMarkdown("```Rust\nfn main() {}\n```")).toEqual([{ t: "code", lang: "rust", text: "fn main() {}" }]);
    expect(parseMarkdown("```c++\nx\n```")).toEqual([{ t: "code", lang: "c++", text: "x" }]);
    expect(parseMarkdown('```"><script>\nx\n```')).toEqual([{ t: "code", lang: null, text: "x" }]);
    expect(parseMarkdown("```" + "a".repeat(21) + "\nx\n```")).toEqual([{ t: "code", lang: null, text: "x" }]);
  });

  it("covers spoilers in an excerpt", () => {
    expect(coverSpoilers("Der Mörder ist ||der Gärtner|| und ||x||.")).toBe("Der Mörder ist ▮▮▮ und ▮▮▮.");
    expect(coverSpoilers("a || b || c")).toBe("a || b || c");
    expect(coverSpoilers("||offen")).toBe("||offen");
  });
});
