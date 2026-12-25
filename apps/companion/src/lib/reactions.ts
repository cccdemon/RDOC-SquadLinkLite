// Reactions to messages, the pure part: the shape check of an emoji (the
// mirror of `reaction_ok` in the protocol crate), what is drawn under a
// message and what is offered. The server decides; an emoji that does not
// pass `reactionOk` here is not drawn and not sent.

import { PERM, type Channel } from "./singularity";
import { textErrorText, type Reaction } from "./sgtext";

/** Different emoji one message can carry. */
export const REACTIONS_MAX = 20;
export const REACTION_MAX_BYTES = 64;

const ZWJ = 0x200d;
const VS16 = 0xfe0f;
const KEYCAP = 0x20e3;
const TAG_END = 0xe007f;
const BLACK_FLAG = 0x1f3f4;

const isRegional = (c: number) => c >= 0x1f1e6 && c <= 0x1f1ff;
const isSkinTone = (c: number) => c >= 0x1f3fb && c <= 0x1f3ff;
/** A code point of the blocks the pictographs live in. */
const isPictograph = (c: number) =>
  (c >= 0x1f000 && c <= 0x1faff && !isRegional(c) && !isSkinTone(c)) ||
  (c >= 0x2190 && c <= 0x21ff) ||
  (c >= 0x2300 && c <= 0x23ff) ||
  (c >= 0x25a0 && c <= 0x27bf) ||
  (c >= 0x2b00 && c <= 0x2bff) ||
  [0x203c, 0x2049, 0x2934, 0x2935, 0x3030, 0x303d, 0x3297, 0x3299].includes(c);
/** Signs that are text unless a variation selector makes them an emoji. */
const isTextSign = (c: number) => [0xa9, 0xae, 0x2122, 0x2139, 0x24c2].includes(c);

/** Whether `emoji` has the shape of exactly one Unicode emoji: a flag, a
 *  keycap, or pictographs joined by zero-width joiners, each with at most
 *  one variation selector and one skin tone. A check of the shape, not
 *  against a list; letters, digits alone, spaces, control and bidi
 *  characters and two emoji in a row are refused. */
export function reactionOk(emoji: string): boolean {
  if (emoji === "" || new TextEncoder().encode(emoji).length > REACTION_MAX_BYTES) return false;
  const c = Array.from(emoji, (ch) => ch.codePointAt(0) ?? 0);
  if (c.length === 2 && isRegional(c[0]) && isRegional(c[1])) return true;
  if (c[0] === 0x23 || c[0] === 0x2a || (c[0] >= 0x30 && c[0] <= 0x39)) {
    return (c.length === 2 && c[1] === KEYCAP) || (c.length === 3 && c[1] === VS16 && c[2] === KEYCAP);
  }
  if (c[0] === BLACK_FLAG && c.length > 2 && c[c.length - 1] === TAG_END) {
    return c.slice(1, -1).every((t) => t >= 0xe0020 && t <= 0xe007e);
  }
  let i = 0;
  for (;;) {
    if (i >= c.length) return false;
    const base = c[i++];
    let selector = false;
    let tone = false;
    while (i < c.length) {
      if (c[i] === VS16 && !selector) selector = true;
      else if (isSkinTone(c[i]) && !tone) tone = true;
      else break;
      i++;
    }
    if (!(isPictograph(base) || (isTextSign(base) && selector))) return false;
    if (i >= c.length) return true;
    if (c[i] !== ZWJ) return false;
    i++;
  }
}

export interface Chip {
  emoji: string;
  count: number;
  /** I reacted with it: a click takes it back. */
  mine: boolean;
  users: string[];
}

/** What is drawn under a message: one chip per emoji, in the server's
 *  order. An emoji that fails the shape check is left out. */
export function chips(message: { reactions: Reaction[] }, me: string): Chip[] {
  return message.reactions
    .filter((r) => r.users.length > 0 && reactionOk(r.emoji))
    .map((r) => ({ emoji: r.emoji, count: r.users.length, mine: r.users.includes(me), users: r.users }));
}

/** Who may write in a channel may react (the server's `text_rights`):
 *  see and write, for a voice channel's chat also join; and only online. */
export function canReact(perms: number, channel: Pick<Channel, "kind">, online: boolean): boolean {
  const need = PERM.SEE_CHANNEL | PERM.WRITE | (channel.kind === "voice" ? PERM.JOIN : 0);
  return online && (perms & need) === need;
}

/** Whether `emoji` can still be added to the message: a valid emoji, the
 *  message not deleted, and either an emoji it carries already or room for
 *  one more kind. */
export function mayAdd(message: { text: string | null; reactions: Reaction[] }, emoji: string): boolean {
  if (message.text === null || !reactionOk(emoji)) return false;
  return message.reactions.some((r) => r.emoji === emoji) || message.reactions.length < REACTIONS_MAX;
}

/** Whether the "+" is offered at all: the message can take one more kind. */
export function hasRoom(message: { text: string | null; reactions: Reaction[] }): boolean {
  return message.text !== null && message.reactions.length < REACTIONS_MAX;
}

export const GONE_MEMBER = "früheres Mitglied";

/** "Kira", "Kira und Tom", "Kira, Tom und Ada", "Kira, Tom und 3 weitere".
 *  The names come from my own snapshot (`names`); a member that left reads
 *  "früheres Mitglied". */
export function whoText(users: string[], names: (userId: string) => string | null): string {
  const n = users.map((u) => names(u) ?? GONE_MEMBER);
  if (n.length <= 1) return n[0] ?? "";
  if (n.length <= 3) return `${n.slice(0, -1).join(", ")} und ${n[n.length - 1]}`;
  return `${n[0]}, ${n[1]} und ${n.length - 2} weitere`;
}

/** What a chip says to a screen reader and in its tooltip. */
export function chipLabel(chip: Chip, names: (userId: string) => string | null): string {
  return `${chip.emoji} ${chip.count}: ${whoText(chip.users, names)}`;
}

/** Why a reaction did not work, as text. */
export function reactionErrorText(code: string): string {
  if (code === "limit") return "Mehr Reaktionen passen nicht an diese Nachricht.";
  if (code === "forbidden") return "Du darfst in diesem Kanal nicht reagieren, oder keine dieser Reaktionen entfernen.";
  return textErrorText(code);
}
