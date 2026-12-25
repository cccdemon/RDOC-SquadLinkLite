// Markdown for message text, parsed into a small tree. The text comes from
// other people on servers nobody vetted, so the tree has no node that could
// carry HTML, a script or an image: what is not one of the node types below
// stays plain text. Links are kept only with an absolute http or https
// address. Rendering (React elements from this tree) lives in the view.
//
// Supported: paragraphs with line breaks, **bold**, *italic* / _italic_,
// ~~struck~~, ||spoiler||, `code`, fenced code blocks (with the language
// the fence names), headings (# and ##), quotes (> ), lists (-, *, 1.),
// [text](url), bare http(s) addresses and mention tokens
// (`lib/mentions.ts`). No tables, images, HTML or nesting of blocks. Every scan moves forward, so the cost is bounded by the length of
// the text times a small constant.

import { mentionAt, type MentionKind } from "./mentions";

export type Inline =
  | { t: "text"; text: string }
  | { t: "bold"; children: Inline[] }
  | { t: "italic"; children: Inline[] }
  | { t: "strike"; children: Inline[] }
  /** Hidden until the reader asks for it. */
  | { t: "spoiler"; children: Inline[] }
  | { t: "code"; text: string }
  | { t: "link"; href: string; text: string }
  /** A member (@), a channel (#), a role or everyone, named by its id; the
   *  view looks the name up. This parser does not know what the server
   *  honoured: a role or everyone mention is a node here in any case, and
   *  the view draws it as a mention only if `honoured` (`lib/mentions.ts`)
   *  says so for the message, else as plain text. */
  | { t: "mention"; kind: MentionKind; id: string }
  | { t: "br" };

export type Block =
  | { t: "p"; children: Inline[] }
  /** `lang`: what the opening fence named, cleaned; null if nothing usable. */
  | { t: "code"; lang: string | null; text: string }
  | { t: "heading"; level: 1 | 2; children: Inline[] }
  | { t: "quote"; children: Inline[] }
  | { t: "list"; ordered: boolean; items: Inline[][] };

const URL_MAX = 2000;

/** The address if it is an absolute http or https URL of sane length,
 *  normalised by the URL parser; null otherwise (`javascript:`, `data:`,
 *  `file:`, relative, malformed). */
export function safeHref(raw: string): string | null {
  const s = raw.trim();
  if (s.length === 0 || s.length > URL_MAX || !/^https?:\/\//i.test(s)) return null;
  try {
    const u = new URL(s);
    if (u.protocol !== "http:" && u.protocol !== "https:") return null;
    if (u.hostname === "" || u.username !== "" || u.password !== "") return null;
    return u.href;
  } catch {
    return null;
  }
}

function pushText(out: Inline[], text: string): void {
  if (text === "") return;
  const last = out[out.length - 1];
  if (last && last.t === "text") last.text += text;
  else out.push({ t: "text", text });
}

/** Where a bare address ends: at whitespace or an angle bracket, minus
 *  trailing punctuation that belongs to the sentence. */
function bareUrlEnd(s: string, from: number): number {
  let end = from;
  while (end < s.length && !/[\s<>]/.test(s[end])) end++;
  while (end > from && /[.,;:!?)\]'"]/.test(s[end - 1])) end--;
  return end;
}

/** Inline parsing. `depth` bounds how deep emphasis nests (bold in italic
 *  in bold …): deeper markers stay plain text. */
export function parseInline(s: string, depth = 0): Inline[] {
  const out: Inline[] = [];
  let i = 0;
  let plain = "";
  const flush = () => {
    pushText(out, plain);
    plain = "";
  };
  while (i < s.length) {
    const c = s[i];
    if (c === "\n") {
      flush();
      out.push({ t: "br" });
      i++;
      continue;
    }
    if (c === "`") {
      const end = s.indexOf("`", i + 1);
      if (end > i + 1 && !s.slice(i + 1, end).includes("\n")) {
        flush();
        out.push({ t: "code", text: s.slice(i + 1, end) });
        i = end + 1;
        continue;
      }
    }
    if (depth < 3 && c === "*" && s[i + 1] === "*") {
      const end = s.indexOf("**", i + 2);
      if (end > i + 2 && s[i + 2] !== " " && s[end - 1] !== " ") {
        flush();
        out.push({ t: "bold", children: parseInline(s.slice(i + 2, end), depth + 1) });
        i = end + 2;
        continue;
      }
    }
    if (depth < 3 && (c === "~" || c === "|") && s[i + 1] === c) {
      // ~~struck~~ and ||spoiler||, closed on the same line.
      const end = s.indexOf(c + c, i + 2);
      if (end > i + 2 && s[i + 2] !== " " && s[end - 1] !== " " && !s.slice(i + 2, end).includes("\n")) {
        flush();
        out.push({ t: c === "~" ? "strike" : "spoiler", children: parseInline(s.slice(i + 2, end), depth + 1) });
        i = end + 2;
        continue;
      }
    }
    if (depth < 3 && (c === "*" || c === "_") && s[i + 1] !== c) {
      // `_` inside a word (snake_case) is no emphasis.
      const inWord = c === "_" && i > 0 && /[\p{L}\p{N}]/u.test(s[i - 1]);
      const end = inWord ? -1 : s.indexOf(c, i + 1);
      if (end > i + 1 && s[i + 1] !== " " && s[end - 1] !== " " && !s.slice(i + 1, end).includes("\n")) {
        flush();
        out.push({ t: "italic", children: parseInline(s.slice(i + 1, end), depth + 1) });
        i = end + 1;
        continue;
      }
    }
    if (c === "<") {
      const m = mentionAt(s, i);
      if (m) {
        flush();
        out.push({ t: "mention", kind: m.kind, id: m.id });
        i += m.len;
        continue;
      }
    }
    if (c === "[") {
      const close = s.indexOf("](", i + 1);
      const end = close > i ? s.indexOf(")", close + 2) : -1;
      if (close > i + 1 && end > close + 2) {
        const label = s.slice(i + 1, close);
        const href = safeHref(s.slice(close + 2, end));
        if (href !== null && !label.includes("\n") && !label.includes("[")) {
          flush();
          out.push({ t: "link", href, text: label });
          i = end + 1;
          continue;
        }
      }
    }
    if ((c === "h" || c === "H") && /^https?:\/\//i.test(s.slice(i, i + 8)) && (i === 0 || /[\s(]/.test(s[i - 1]))) {
      const end = bareUrlEnd(s, i);
      const raw = s.slice(i, end);
      const href = safeHref(raw);
      if (href !== null) {
        flush();
        out.push({ t: "link", href, text: raw });
        i = end;
        continue;
      }
    }
    plain += c;
    i++;
  }
  flush();
  return out;
}

/** `# Title` or `## Title`: the space is what tells a heading from a
 *  channel mention or a hashtag. More than two marks count as two. */
const HEADING = /^(#{1,6})\s+(\S.*)$/;
const LANG = /^[a-z0-9+#-]{1,20}$/;

const LIST_ITEM = /^\s{0,3}(?:([-*])|(\d{1,3})[.)])\s+(.*)$/;

/** Parses a whole message into blocks. */
export function parseMarkdown(text: string): Block[] {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  const blocks: Block[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.trim() === "") {
      i++;
      continue;
    }
    if (line.startsWith("```")) {
      const body: string[] = [];
      i++;
      while (i < lines.length && !lines[i].startsWith("```")) body.push(lines[i++]);
      i++; // the closing fence, or past the end if it is missing
      const named = line.slice(3).trim().toLowerCase();
      blocks.push({ t: "code", lang: LANG.test(named) ? named : null, text: body.join("\n") });
      continue;
    }
    const h = HEADING.exec(line);
    if (h) {
      blocks.push({ t: "heading", level: h[1].length === 1 ? 1 : 2, children: parseInline(h[2].trim()) });
      i++;
      continue;
    }
    if (line.startsWith(">")) {
      const body: string[] = [];
      while (i < lines.length && lines[i].startsWith(">")) body.push(lines[i++].replace(/^> ?/, ""));
      blocks.push({ t: "quote", children: parseInline(body.join("\n")) });
      continue;
    }
    const first = LIST_ITEM.exec(line);
    if (first) {
      const ordered = first[2] !== undefined;
      const items: Inline[][] = [];
      while (i < lines.length) {
        const m = LIST_ITEM.exec(lines[i]);
        if (!m || (m[2] !== undefined) !== ordered) break;
        items.push(parseInline(m[3]));
        i++;
      }
      blocks.push({ t: "list", ordered, items });
      continue;
    }
    const body: string[] = [];
    while (i < lines.length && lines[i].trim() !== "" && !lines[i].startsWith("```") && !lines[i].startsWith(">") && !LIST_ITEM.test(lines[i]) && !HEADING.test(lines[i])) {
      body.push(lines[i++]);
    }
    blocks.push({ t: "p", children: parseInline(body.join("\n")) });
  }
  return blocks;
}

/** Every link address in the tree, in order (for tests and for the view's
 *  "what does this message link to"). */
export function linksOf(blocks: Block[]): string[] {
  const out: string[] = [];
  const walk = (xs: Inline[]) => {
    for (const x of xs) {
      if (x.t === "link") out.push(x.href);
      else if (x.t === "bold" || x.t === "italic" || x.t === "strike" || x.t === "spoiler") walk(x.children);
    }
  };
  for (const b of blocks) {
    if (b.t === "p" || b.t === "quote" || b.t === "heading") walk(b.children);
    else if (b.t === "list") b.items.forEach(walk);
  }
  return out;
}

const SPOILER_MARK = "▮▮▮";

/** The text of one line as an excerpt shows it: a spoiler stays covered.
 *  Everything else is left as written (an excerpt shows the marks). */
export function coverSpoilers(text: string): string {
  return text.replace(/\|\|(?! )[^\n|](?:[^\n]*?[^ \n])?\|\|/g, SPOILER_MARK);
}
