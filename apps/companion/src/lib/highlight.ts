// Syntax colours for fenced code blocks.
//
// The code is a stranger's text like the rest of a message. The highlighter
// (lowlight over highlight.js grammars) returns a tree; this module turns it
// into a smaller one of its own with nothing but text and class names from a
// fixed alphabet, and the view draws that as React elements. No HTML string
// is produced or parsed anywhere.

import { createLowlight } from "lowlight";
import bash from "highlight.js/lib/languages/bash";
import c from "highlight.js/lib/languages/c";
import cpp from "highlight.js/lib/languages/cpp";
import csharp from "highlight.js/lib/languages/csharp";
import css from "highlight.js/lib/languages/css";
import diff from "highlight.js/lib/languages/diff";
import go from "highlight.js/lib/languages/go";
import ini from "highlight.js/lib/languages/ini";
import java from "highlight.js/lib/languages/java";
import javascript from "highlight.js/lib/languages/javascript";
import json from "highlight.js/lib/languages/json";
import lua from "highlight.js/lib/languages/lua";
import markdown from "highlight.js/lib/languages/markdown";
import python from "highlight.js/lib/languages/python";
import rust from "highlight.js/lib/languages/rust";
import sql from "highlight.js/lib/languages/sql";
import typescript from "highlight.js/lib/languages/typescript";
import xml from "highlight.js/lib/languages/xml";
import yaml from "highlight.js/lib/languages/yaml";

const low = createLowlight({ bash, c, cpp, csharp, css, diff, go, ini, java, javascript, json, lua, markdown, python, rust, sql, typescript, xml, yaml });

/** Names people write on a fence that the grammars do not know themselves. */
// A Map: a plain object would answer "constructor" with a function.
const ALIAS = new Map([
  ["c++", "cpp"],
  ["c#", "csharp"],
  ["toml", "ini"],
  ["html", "xml"],
  ["shell", "bash"],
  ["golang", "go"],
]);

/** Longer blocks stay uncoloured: the grammars are regular expressions. */
export const HIGHLIGHT_MAX_CHARS = 20_000;
const DEPTH_MAX = 12;

/** A piece of highlighted code: text, or a span with a class. */
export type HNode = string | { cls: string; children: HNode[] };

interface Hast {
  type: string;
  value?: string;
  properties?: { className?: unknown };
  children?: Hast[];
}

function convert(nodes: Hast[], depth: number): HNode[] {
  const out: HNode[] = [];
  for (const n of nodes) {
    if (n.type === "text") {
      out.push(n.value ?? "");
    } else if (n.type === "element") {
      const names = Array.isArray(n.properties?.className) ? n.properties.className : [];
      const cls = names.filter((x): x is string => typeof x === "string" && /^hljs-[a-z_-]{1,30}$/.test(x)).join(" ");
      const children = depth < DEPTH_MAX ? convert(n.children ?? [], depth + 1) : [plain(n)];
      if (cls === "") out.push(...children);
      else out.push({ cls, children });
    }
  }
  return out;
}

function plain(n: Hast): string {
  return n.type === "text" ? (n.value ?? "") : (n.children ?? []).map(plain).join("");
}

/** The language a fence names, as a grammar knows it; null if none does. */
export function knownLanguage(lang: string | null): string | null {
  if (lang === null) return null;
  const name = ALIAS.get(lang) ?? lang;
  return low.registered(name) ? name : null;
}

/** The coloured tree of `text`, or null when it stays plain: no or an
 *  unknown language, too long, or the grammar failed. */
export function highlightTree(lang: string | null, text: string): HNode[] | null {
  const name = knownLanguage(lang);
  if (name === null || text.length > HIGHLIGHT_MAX_CHARS) return null;
  try {
    return convert(low.highlight(name, text).children as Hast[], 0);
  } catch {
    return null;
  }
}

/** The text of a tree again: what was put in, to the letter. */
export function textOf(nodes: HNode[]): string {
  return nodes.map((n) => (typeof n === "string" ? n : textOf(n.children))).join("");
}
