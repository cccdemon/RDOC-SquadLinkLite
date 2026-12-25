// The formatting bar's edits on a text field, as pure functions: they take
// the text and the selection and return both anew. The text stays Markdown;
// these only write its marks.

export interface Edit {
  value: string;
  /** The selection after the edit. */
  start: number;
  end: number;
}

/** Puts `mark` on both sides of the selection, or takes it away again if
 *  the selection already carries it (inside or just outside). With nothing
 *  selected the marks are written and the caret stands between them. */
export function wrapSelection(value: string, start: number, end: number, mark: string): Edit {
  const [a, b] = start <= end ? [start, end] : [end, start];
  const n = mark.length;
  const sel = value.slice(a, b);
  // "**text**" selected whole.
  if (sel.length >= 2 * n + 1 && sel.startsWith(mark) && sel.endsWith(mark)) {
    const inner = sel.slice(n, sel.length - n);
    return { value: value.slice(0, a) + inner + value.slice(b), start: a, end: a + inner.length };
  }
  // "text" selected, the marks right around it.
  if (a >= n && value.slice(a - n, a) === mark && value.slice(b, b + n) === mark) {
    return { value: value.slice(0, a - n) + sel + value.slice(b + n), start: a - n, end: b - n };
  }
  // Marks do not hug spaces: "** text **" is no bold. Keep them outside.
  const lead = sel.length - sel.trimStart().length;
  const trail = sel.length - sel.trimEnd().length;
  const core = sel.slice(lead, sel.length - trail);
  if (core === "") {
    return { value: value.slice(0, a) + mark + mark + value.slice(a), start: a + n, end: a + n };
  }
  const out = value.slice(0, a + lead) + mark + core + mark + value.slice(b - trail);
  return { value: out, start: a + lead + n, end: a + lead + n + core.length };
}

/** Puts `prefix` in front of every line the selection touches, or takes
 *  it away if every one of them has it already. */
export function prefixLines(value: string, start: number, end: number, prefix: string): Edit {
  const [a, b] = start <= end ? [start, end] : [end, start];
  const from = value.lastIndexOf("\n", a - 1) + 1;
  const nl = value.indexOf("\n", b);
  const to = nl === -1 ? value.length : nl;
  const lines = value.slice(from, to).split("\n");
  const all = lines.every((l) => l.startsWith(prefix));
  const next = lines.map((l) => (all ? l.slice(prefix.length) : prefix + l)).join("\n");
  return { value: value.slice(0, from) + next + value.slice(to), start: from, end: from + next.length };
}

/** A link around the selection: "[text](https://)" with the address part
 *  selected, ready to be typed or pasted over. A selected address becomes
 *  the address instead. */
export function linkSelection(value: string, start: number, end: number): Edit {
  const [a, b] = start <= end ? [start, end] : [end, start];
  const sel = value.slice(a, b);
  if (/^https?:\/\/\S+$/i.test(sel)) {
    const out = value.slice(0, a) + "[Text](" + sel + ")" + value.slice(b);
    return { value: out, start: a + 1, end: a + 5 };
  }
  const text = sel === "" ? "Text" : sel;
  const out = value.slice(0, a) + "[" + text + "](https://)" + value.slice(b);
  const at = a + 1 + text.length + 2;
  return { value: out, start: at, end: at + 8 };
}

export type FormatKind = "bold" | "italic" | "strike" | "code" | "spoiler" | "quote" | "list" | "link";

export function applyFormat(kind: FormatKind, value: string, start: number, end: number): Edit {
  switch (kind) {
    case "bold":
      return wrapSelection(value, start, end, "**");
    case "italic":
      return wrapSelection(value, start, end, "*");
    case "strike":
      return wrapSelection(value, start, end, "~~");
    case "code":
      return wrapSelection(value, start, end, "`");
    case "spoiler":
      return wrapSelection(value, start, end, "||");
    case "quote":
      return prefixLines(value, start, end, "> ");
    case "list":
      return prefixLines(value, start, end, "- ");
    case "link":
      return linkSelection(value, start, end);
  }
}

/** The format a key press asks for: Ctrl or Cmd with B, I or E. */
export function formatKey(e: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }): FormatKind | null {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return null;
  switch (e.key.toLowerCase()) {
    case "b":
      return "bold";
    case "i":
      return "italic";
    case "e":
      return "code";
    default:
      return null;
  }
}
