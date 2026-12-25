// Mentions of members (@) and channels (#) in message text.
//
// In the stored text a mention is a token that names an id: `<@user-id>` or
// `<#channel-id>`. A display name never identifies anyone, so a name typed
// by hand ("@Kira") is plain text; only a choice from the suggestion list
// becomes a mention. While writing, the field shows a readable label
// ("@Kira") and this module remembers which id each label stands for.

/** What this module reads of a snapshot. */
export interface Known {
  members: { user_id: string; name: string; sign_pub: string; kem_pub: string }[];
  channels: { id: string; name: string; kind: "voice" | "text" | "forum" }[];
}

const ID = "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";
const TOKEN_AT = new RegExp(`^<([@#])(${ID})>`);
const TOKEN_ALL = new RegExp(`<([@#])(${ID})>`, "g");
const CUT_TOKEN = /<[@#]?[0-9a-f-]{0,36}…$/;
const QUERY_MAX = 32;
export const SUGGEST_MAX = 8;

export type MentionKind = "@" | "#";

/** The mention token at `i` of `s`, if one starts there. */
export function mentionAt(s: string, i: number): { kind: MentionKind; id: string; len: number } | null {
  if (s[i] !== "<") return null;
  const m = TOKEN_AT.exec(s.slice(i, i + 40));
  return m ? { kind: m[1] as MentionKind, id: m[2], len: m[0].length } : null;
}

export function mentionToken(kind: MentionKind, id: string): string {
  return `<${kind}${id}>`;
}

/** What a mention is called right now; null if the id is unknown here. */
export interface Names {
  user(id: string): string | null;
  channel(id: string): string | null;
}

export function namesOf(s: Known): Names {
  return {
    user: (id) => s.members.find((m) => m.user_id === id)?.name ?? null,
    channel: (id) => s.channels.find((c) => c.id === id)?.name ?? null,
  };
}

export const UNKNOWN_USER = "@unbekannt";
export const UNKNOWN_CHANNEL = "#unbekannter-kanal";

/** How a mention reads: "@Name", "#kanal", or the unknown wording. */
export function mentionLabel(kind: MentionKind, id: string, names: Names): string {
  const n = kind === "@" ? names.user(id) : names.channel(id);
  if (n === null) return kind === "@" ? UNKNOWN_USER : UNKNOWN_CHANNEL;
  return kind + n;
}

/** The text with every mention written out, for one-line excerpts. */
export function plainMentions(text: string, names: Names): string {
  // An excerpt is cut at a fixed length (`excerpt_of`), possibly inside a
  // token: what is left of that one is dropped, the ellipsis stays.
  return text.replace(TOKEN_ALL, (_all, kind: MentionKind, id: string) => mentionLabel(kind, id, names)).replace(CUT_TOKEN, "…");
}

/** Whether the text mentions `userId`. */
export function mentionsUser(text: string, userId: string): boolean {
  return text.includes(mentionToken("@", userId));
}

/** A label in the field and the id it stands for. */
export interface MentionPick {
  label: string;
  kind: MentionKind;
  id: string;
}

/** The mention being typed at the caret: "@" or "#" at the start or after
 *  a space or bracket, then up to QUERY_MAX characters without a space. */
export function mentionQuery(draft: string, caret: number): { kind: MentionKind; query: string; from: number } | null {
  for (let i = caret - 1; i >= 0 && caret - i <= QUERY_MAX + 1; i--) {
    const c = draft[i];
    if (/\s/.test(c)) return null;
    if (c === "@" || c === "#") {
      if (i > 0 && !/[\s(]/.test(draft[i - 1])) return null;
      return { kind: c, query: draft.slice(i + 1, caret), from: i };
    }
  }
  return null;
}

export interface Suggestion {
  kind: MentionKind;
  id: string;
  name: string;
  /** For a channel: its kind, so the list can show the right symbol. */
  channelKind?: "voice" | "text" | "forum";
  /** For a member whose name another member carries too: both keys, so the
   *  list can show the fingerprint. A name alone tells nobody apart. */
  keys?: { sign_pub: string; kem_pub: string };
}

/** Members or channels whose name contains the query, those starting with
 *  it first. Only what the snapshot holds: nothing I cannot see. */
export function suggest(kind: MentionKind, query: string, s: Known): Suggestion[] {
  const q = query.toLocaleLowerCase();
  const all: Suggestion[] =
    kind === "@"
      ? s.members.map((m) => ({
          kind,
          id: m.user_id,
          name: m.name,
          ...(s.members.some((o) => o.user_id !== m.user_id && o.name === m.name) ? { keys: { sign_pub: m.sign_pub, kem_pub: m.kem_pub } } : {}),
        }))
      : s.channels.map((c) => ({ kind, id: c.id, name: c.name, channelKind: c.kind }));
  const rank = (x: Suggestion) => {
    const n = x.name.toLocaleLowerCase();
    return n.startsWith(q) ? 0 : n.includes(q) ? 1 : 2;
  };
  return all
    .filter((x) => rank(x) < 2)
    .sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name) || (a.id < b.id ? -1 : 1))
    .slice(0, SUGGEST_MAX);
}

/** A label for `name` that no other id in `picks` already uses. */
function freeLabel(kind: MentionKind, id: string, name: string, picks: MentionPick[]): string {
  const base = kind + name;
  for (let n = 1; ; n++) {
    const label = n === 1 ? base : `${base} (${n})`;
    if (!picks.some((p) => p.label === label && (p.id !== id || p.kind !== kind))) return label;
  }
}

/** Replaces the typed query with the chosen mention's label and a space. */
export function insertMention(
  draft: string,
  at: { from: number },
  caret: number,
  choice: Suggestion,
  picks: MentionPick[],
): { draft: string; caret: number; picks: MentionPick[] } {
  const label = freeLabel(choice.kind, choice.id, choice.name, picks);
  const next = draft.slice(0, at.from) + label + " " + draft.slice(caret);
  const known = picks.some((p) => p.label === label);
  return { draft: next, caret: at.from + label.length + 1, picks: known ? picks : [...picks, { label, kind: choice.kind, id: choice.id }] };
}

/** The text to send: every label that still stands in the field as a whole
 *  word becomes its token. One pass from left to right, longest label
 *  first, so a label is never found inside a token or inside a longer one. */
export function encodeMentions(draft: string, picks: MentionPick[]): string {
  if (picks.length === 0) return draft;
  const byLength = [...picks].sort((a, b) => b.label.length - a.label.length);
  let out = "";
  let i = 0;
  while (i < draft.length) {
    const tok = mentionAt(draft, i);
    if (tok) {
      out += draft.slice(i, i + tok.len);
      i += tok.len;
      continue;
    }
    const startOk = i === 0 || /[\s(]/.test(draft[i - 1]);
    const hit =
      startOk && (draft[i] === "@" || draft[i] === "#")
        ? byLength.find((p) => draft.startsWith(p.label, i) && !/[\p{L}\p{N}]/u.test(draft[i + p.label.length] ?? ""))
        : undefined;
    if (hit) {
      out += mentionToken(hit.kind, hit.id);
      i += hit.label.length;
    } else {
      out += draft[i];
      i++;
    }
  }
  return out;
}

/** The other way, to put a sent text back into a field: tokens of known
 *  ids become labels again; unknown ones stay as they are. */
export function decodeMentions(text: string, names: Names): { draft: string; picks: MentionPick[] } {
  const picks: MentionPick[] = [];
  const draft = text.replace(TOKEN_ALL, (all, kind: MentionKind, id: string) => {
    const name = kind === "@" ? names.user(id) : names.channel(id);
    if (name === null) return all;
    const label = freeLabel(kind, id, name, picks);
    if (!picks.some((p) => p.label === label)) picks.push({ label, kind, id });
    return label;
  });
  return { draft, picks };
}
