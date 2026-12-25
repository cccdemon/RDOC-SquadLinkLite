// Mentions of members, roles and everyone (@) and of channels (#) in
// message text.
//
// In the stored text a mention is a token that names an id: `<@user-id>`,
// `<#channel-id>`, `<@&role-id>` or `<@everyone>`. A display name never
// identifies anyone, so a name typed by hand ("@Kira") is plain text; only
// a choice from the suggestion list becomes a mention. While writing, the
// field shows a readable label ("@Kira") and this module remembers which
// id each label stands for.
//
// The server reads the same tokens (`mentions_in` in the protocol crate).
// A role or everyone token counts only if the server honoured it
// (`Message.mentions`): the sender held the right and was within its rate.

/** What this module reads of a snapshot. */
export interface Known {
  members: { user_id: string; name: string; sign_pub: string; kem_pub: string }[];
  channels: { id: string; name: string; kind: "voice" | "text" | "forum" }[];
  roles?: { id: string; name: string }[];
}

const ID = "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";
/** A role id: a UUID or one of the built-in roles (which are no UUIDs). */
const ROLE_ID = `${ID}|owner|admin|moderator|member`;
const TOKEN = `<(?:([@#])(${ID})|@&(${ROLE_ID})|@(everyone))>`;
const TOKEN_AT = new RegExp(`^${TOKEN}`);
const TOKEN_ALL = new RegExp(TOKEN, "g");
const CUT_TOKEN = /<(?:[@#]&?[0-9a-z-]{0,36})?…$/;
const QUERY_MAX = 32;
export const SUGGEST_MAX = 8;

/** "@" a member, "#" a channel, "role" a role, "everyone" all readers. */
export type MentionKind = "@" | "#" | "role" | "everyone";
/** The id an everyone mention carries where one is needed (it names nobody). */
export const EVERYONE_ID = "everyone";
export const EVERYONE_NAME = "alle";

type Hit = { kind: MentionKind; id: string };

function hitOf(m: RegExpExecArray | string[]): Hit {
  if (m[1]) return { kind: m[1] as "@" | "#", id: m[2] };
  if (m[3]) return { kind: "role", id: m[3] };
  return { kind: "everyone", id: EVERYONE_ID };
}

/** The mention token at `i` of `s`, if one starts there. */
export function mentionAt(s: string, i: number): { kind: MentionKind; id: string; len: number } | null {
  if (s[i] !== "<") return null;
  const m = TOKEN_AT.exec(s.slice(i, i + 40));
  return m ? { ...hitOf(m), len: m[0].length } : null;
}

export function mentionToken(kind: MentionKind, id: string): string {
  if (kind === "role") return `<@&${id}>`;
  if (kind === "everyone") return "<@everyone>";
  return `<${kind}${id}>`;
}

/** What a mention is called right now; null if the id is unknown here. */
export interface Names {
  user(id: string): string | null;
  channel(id: string): string | null;
  role?(id: string): string | null;
}

export function namesOf(s: Known): Names {
  return {
    user: (id) => s.members.find((m) => m.user_id === id)?.name ?? null,
    channel: (id) => s.channels.find((c) => c.id === id)?.name ?? null,
    role: (id) => s.roles?.find((r) => r.id === id)?.name ?? null,
  };
}

export const UNKNOWN_USER = "@unbekannt";
export const UNKNOWN_CHANNEL = "#unbekannter-kanal";
export const UNKNOWN_ROLE = "@unbekannte-rolle";

/** The name behind a mention, from my own snapshot; null if unknown here. */
function nameOf(kind: MentionKind, id: string, names: Names): string | null {
  switch (kind) {
    case "@":
      return names.user(id);
    case "#":
      return names.channel(id);
    case "role":
      return names.role?.(id) ?? null;
    case "everyone":
      return EVERYONE_NAME;
  }
}

/** The sign a mention's label starts with. */
function sign(kind: MentionKind): "@" | "#" {
  return kind === "#" ? "#" : "@";
}

/** How a mention reads: "@Name", "#kanal", "@Rolle", "@alle", or the
 *  unknown wording. */
export function mentionLabel(kind: MentionKind, id: string, names: Names): string {
  const n = nameOf(kind, id, names);
  if (n === null) return kind === "@" ? UNKNOWN_USER : kind === "#" ? UNKNOWN_CHANNEL : UNKNOWN_ROLE;
  return sign(kind) + n;
}

/** The text with every mention written out, for one-line excerpts and for
 *  text that leaves the message view (a notification): plain text only,
 *  no token is left in it. */
export function plainMentions(text: string, names: Names): string {
  // An excerpt is cut at a fixed length (`excerpt_of`), possibly inside a
  // token: what is left of that one is dropped, the ellipsis stays.
  return text
    .replace(TOKEN_ALL, (...m: string[]) => {
      const h = hitOf(m);
      return mentionLabel(h.kind, h.id, names);
    })
    .replace(CUT_TOKEN, "…");
}

/** What the server honoured of a message's role and everyone mentions. */
export interface Honoured {
  everyone: boolean;
  roles: string[];
}

/** Whether a mention counts: a member or channel token always, a role or
 *  everyone token only if the server honoured it. One that does not count
 *  is drawn as plain text. */
export function honoured(mentions: Honoured, token: { kind: MentionKind; id: string }): boolean {
  if (token.kind === "role") return mentions.roles.includes(token.id);
  if (token.kind === "everyone") return mentions.everyone;
  return true;
}

/** How a message mentions me: by name ("direct"), through an honoured role
 *  I hold or honoured everyone ("broad"), or not at all (null). My own
 *  message never mentions me through a role or everyone, as on the server.
 *  Tokens are read anywhere in the text, as the server reads them. */
export function mentionsMe(message: { text: string | null; author: string; mentions: Honoured }, me: string, myRoles: string[]): "direct" | "broad" | null {
  if (message.text === null) return null;
  if (mentionsUser(message.text, me)) return "direct";
  if (message.author === me) return null;
  if (message.mentions.everyone || message.mentions.roles.some((r) => myRoles.includes(r))) return "broad";
  return null;
}

/** Whether the text holds a role or everyone token the server did not
 *  honour (no right, or too many in a short time). */
export function broadRefused(text: string, mentions: Honoured): boolean {
  TOKEN_ALL.lastIndex = 0;
  for (const m of text.matchAll(TOKEN_ALL)) {
    if (!honoured(mentions, hitOf(m))) return true;
  }
  return false;
}

export const BROAD_REFUSED_TEXT = "Die Erwähnung von Rollen oder allen wurde nicht zugestellt.";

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
export function mentionQuery(draft: string, caret: number): { kind: "@" | "#"; query: string; from: number } | null {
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
  /** A word behind the name that says what this is ("Rolle", "alle Leser
   *  des Kanals"). */
  tag?: string;
  /** For a channel: its kind, so the list can show the right symbol. */
  channelKind?: "voice" | "text" | "forum";
  /** For a member whose name another member carries too: both keys, so the
   *  list can show the fingerprint. A name alone tells nobody apart. */
  keys?: { sign_pub: string; kem_pub: string };
}

export const ROLE_TAG = "Rolle";
export const EVERYONE_TAG = "alle Leser des Kanals";

/** Members or channels whose name contains the query, those starting with
 *  it first. After "@" the roles and "alle" follow the members, and only
 *  for who may mention them (`canMentionRoles`; the server decides, this
 *  only keeps the list from offering what would stay text). Only what the
 *  snapshot holds: nothing I cannot see. */
export function suggest(kind: "@" | "#", query: string, s: Known, opts: { canMentionRoles?: boolean } = {}): Suggestion[] {
  const q = query.toLocaleLowerCase();
  const broad: Suggestion[] =
    kind === "@" && opts.canMentionRoles
      ? [...(s.roles ?? []).map((r): Suggestion => ({ kind: "role", id: r.id, name: r.name, tag: ROLE_TAG })), { kind: "everyone", id: EVERYONE_ID, name: EVERYONE_NAME, tag: EVERYONE_TAG }]
      : [];
  const all: Suggestion[] =
    kind === "@"
      ? [
          ...s.members.map(
            (m): Suggestion => ({
              kind,
              id: m.user_id,
              name: m.name,
              ...(s.members.some((o) => o.user_id !== m.user_id && o.name === m.name) ? { keys: { sign_pub: m.sign_pub, kem_pub: m.kem_pub } } : {}),
            }),
          ),
          ...broad,
        ]
      : s.channels.map((c) => ({ kind, id: c.id, name: c.name, channelKind: c.kind }));
  const rank = (x: Suggestion) => {
    const n = x.name.toLocaleLowerCase();
    return n.startsWith(q) ? 0 : n.includes(q) ? 1 : 2;
  };
  // Members before roles and "alle", whatever the match.
  const group = (x: Suggestion) => (x.kind === "role" || x.kind === "everyone" ? 1 : 0);
  return all
    .filter((x) => rank(x) < 2)
    .sort((a, b) => group(a) - group(b) || rank(a) - rank(b) || a.name.localeCompare(b.name) || (a.id < b.id ? -1 : 1))
    .slice(0, SUGGEST_MAX);
}

/** A label for `name` that no other id in `picks` already uses. */
function freeLabel(kind: MentionKind, id: string, name: string, picks: MentionPick[]): string {
  const base = sign(kind) + name;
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
  const draft = text.replace(TOKEN_ALL, (...m: string[]) => {
    const all = m[0];
    const { kind, id } = hitOf(m);
    const name = nameOf(kind, id, names);
    if (name === null) return all;
    const label = freeLabel(kind, id, name, picks);
    if (!picks.some((p) => p.label === label)) picks.push({ label, kind, id });
    return label;
  });
  return { draft, picks };
}
