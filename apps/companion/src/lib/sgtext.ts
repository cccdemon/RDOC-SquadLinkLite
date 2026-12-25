// Pure logic of text channels and the chat of voice channels: the loaded
// history per channel, what is unread, the composer's rules and the time
// labels. No React, no IPC. The server is the truth; this is only what the
// view has loaded of it.

import type { GifRef } from "./gifs";

/** One message as the server sends it (`Message` in the protocol crate). */
export interface TextMessage {
  origin: string;
  id: string;
  channel_id: string;
  /** Position in the channel, from 1, without gaps. */
  seq: number;
  author: string;
  /** Server time, unix milliseconds. */
  at: number;
  edited_at: number | null;
  /** null: deleted. */
  text: string | null;
  /** The message this one answers (same channel); null: no reply. */
  reply: ReplyInfo | null;
  /** The files attached to it; empty once it is deleted. */
  files: FileInfo[];
  /** What the server read from the pages the text links to. It arrives a
   *  moment after the message, as a change of it. */
  previews: LinkPreview[];
  /** A GIF from KLIPY's search: a reference to check with `gifOk` before
   *  anything is loaded. null: none, or the message is deleted. */
  gif: GifRef | null;
  /** The reactions to it, in the order of each emoji's first reaction;
   *  empty once it is deleted. */
  reactions: Reaction[];
  /** The role and everyone mentions of the text that the server honoured.
   *  A role or everyone token is drawn as a mention only if it is listed
   *  here; any other is plain text. */
  mentions: BroadMentions;
}

/** One emoji under a message and who reacted with it, in the order they did. */
export interface Reaction {
  emoji: string;
  users: string[];
}

/** The mentions of a message that reach more than the members it names. */
export interface BroadMentions {
  everyone: boolean;
  roles: string[];
}

/** What the server found behind a link. All of it is text from a
 *  stranger's page: shown as plain text, never as markup. */
export interface LinkPreview {
  url: string;
  site: string | null;
  title: string | null;
  description: string | null;
  /** A picture of the page, stored by the server: a file id of the channel. */
  image: string | null;
}

export const QUERY_MIN_CHARS = 2;
export const QUERY_MAX_CHARS = 100;

/** Whether a search query can be sent (the server's `clean_query`). */
export function queryOk(q: string): boolean {
  const n = [...q.trim()].length;
  return n >= QUERY_MIN_CHARS && n <= QUERY_MAX_CHARS;
}

/** A file attached to a message. The server can read it, like the text. */
export interface FileInfo {
  id: string;
  name: string;
  size: number;
  /** "image/png" | "image/jpeg" | "image/gif" | "image/webp" when the
   *  server recognised the content as such an image; null otherwise. */
  image: string | null;
}

export const MESSAGE_FILES_MAX = 10;
/** Images up to this size are shown inside the history. */
export const INLINE_IMAGE_MAX_BYTES = 10 * 1024 * 1024;
const IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/** Whether the view shows this file as a picture: one of the four image
 *  types and small enough. Everything else is a row with a download. */
export function showsInline(f: FileInfo): boolean {
  return f.image !== null && IMAGE_TYPES.includes(f.image) && f.size > 0 && f.size <= INLINE_IMAGE_MAX_BYTES;
}

/** "812 B", "3,4 kB", "12 MB", "1,2 GB" (decimal comma, as in German). */
export function sizeLabel(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "–";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const units = ["kB", "MB", "GB", "TB"];
  let v = bytes / 1024;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u++;
  }
  const text = v >= 10 ? String(Math.round(v)) : v.toFixed(1).replace(".", ",");
  return `${text} ${units[u]}`;
}

/** A file the user picked for the next message (the shell keeps its path
 *  under `handle`), and its file id once it is uploaded. */
export interface PickedFile {
  handle: string;
  name: string;
  size: number;
  id: string | null;
}

// ------------------------------------------------- dropped and pasted files

/** The largest file the webview hands to the shell (`sg_file_take`); the
 *  shell enforces the same number. Larger files go through the file dialog,
 *  where the bytes never pass the webview. */
export const TAKE_MAX_BYTES = 64 * 1024 * 1024;
/** Header of `sg_file_take` that carries the file name. */
export const TAKE_NAME_HEADER = "sg-file-name";

/** The name as it travels in the header: percent-encoded UTF-8 (a header
 *  holds no raw non-ASCII text), cut so that it stays far below the
 *  shell's bound. The shell cleans it again. */
export function takeNameHeader(name: string): string {
  return encodeURIComponent(Array.from(name).slice(0, 200).join(""));
}

/** Whether a drag carries files. The channel tree's own drags carry
 *  `text/plain` only and are none of the text view's business. */
export function isFileDrag(types: ArrayLike<string> | null | undefined): boolean {
  return types ? Array.from(types).includes("Files") : false;
}

/** Whether a paste attaches its files instead of inserting text. Office
 *  programs put a picture of copied cells or text next to the text itself
 *  (plain text together with HTML or RTF): that stays a text paste. */
export function pasteAttaches(types: ArrayLike<string> | null | undefined, files: number): boolean {
  if (files <= 0) return false;
  const t = types ? Array.from(types) : [];
  return !(t.includes("text/plain") && (t.includes("text/html") || t.includes("text/rtf")));
}

/** The image type of content that starts with `head`, by its first bytes;
 *  the same rule as `sniff_image` in singularity-protocol. */
export function sniffImage(head: Uint8Array): string | null {
  const starts = (sig: number[]) => head.length >= sig.length && sig.every((b, i) => head[i] === b);
  const ascii = (from: number, text: string) => head.length >= from + text.length && Array.from(text).every((c, i) => head[from + i] === c.charCodeAt(0));
  if (starts([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])) return "image/png";
  if (starts([0xff, 0xd8, 0xff])) return "image/jpeg";
  if (ascii(0, "GIF87a") || ascii(0, "GIF89a")) return "image/gif";
  if (ascii(0, "RIFF") && ascii(8, "WEBP")) return "image/webp";
  return null;
}

const IMAGE_EXT: Record<string, string> = { "image/png": "png", "image/jpeg": "jpg", "image/gif": "gif", "image/webp": "webp" };
/** What a webview calls clipboard content that has no file behind it. */
const GENERIC_PASTE_NAME = /^image\.(png|jpe?g|gif|webp|tiff?|bmp)$/i;

/** The name of a pasted file: its own, or "Einfügung-<date>-<time>" with
 *  the ending of what its first bytes say it is (never of the type the
 *  webview reports) when it has none or only the webview's stand-in. */
export function pastedName(name: string, head: Uint8Array, now: Date): string {
  const own = name.trim();
  if (own !== "" && !GENERIC_PASTE_NAME.test(own)) return own;
  const stamp = `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}-${two(now.getHours())}${two(now.getMinutes())}${two(now.getSeconds())}`;
  return `Einfügung-${stamp}.${IMAGE_EXT[sniffImage(head) ?? ""] ?? "bin"}`;
}

/** How many of `offered` files still fit into a message that already has
 *  `held` (attached or being read), and how many are left out. */
export function takeRoom(held: number, offered: number): { take: number; left: number } {
  const take = Math.max(0, Math.min(offered, MESSAGE_FILES_MAX - held));
  return { take, left: Math.max(0, offered) - take };
}

/** Why I cannot attach a file here right now, as an error code of
 *  `textErrorText`; null = I can. */
export function attachBlock(canWrite: boolean, canAttach: boolean, online: boolean): string | null {
  if (!canWrite) return "forbidden";
  if (!canAttach) return "attach-forbidden";
  if (!online) return "attach-offline";
  return null;
}

/** Why the webview does not hand a file of this size to the shell. */
export function takeSizeBlock(size: number): string | null {
  if (size <= 0) return "file-empty";
  return size > TAKE_MAX_BYTES ? "take-limit" : null;
}

/** What the composer may send: a valid text, or files with no text or a
 *  valid one. */
export function canSend(text: string, files: number): boolean {
  const c = textCount(text);
  if (files > MESSAGE_FILES_MAX) return false;
  return files > 0 ? c.chars === 0 || c.ok : c.ok;
}

/** What a reply carries of the message it answers. */
export interface ReplyInfo {
  id: string;
  seq: number;
  author: string;
  /** The beginning of the answered text; null: that message was deleted. */
  excerpt: string | null;
}

export const EXCERPT_MAX_CHARS = 140;

/** The beginning of a text as one short line, as the server cuts it
 *  (`excerpt_of` in the protocol crate). */
export function excerptOf(text: string): string {
  const flat = text.split(/\s+/).filter((w) => w !== "").join(" ");
  const chars = [...flat];
  if (chars.length <= EXCERPT_MAX_CHARS) return flat;
  return `${chars.slice(0, EXCERPT_MAX_CHARS - 1).join("")}…`;
}

/** After `changed` was edited or deleted: the loaded answers to it quote
 *  its new text, or nothing. Returns the same array if no answer is loaded. */
function requote(messages: TextMessage[], changed: TextMessage): TextMessage[] {
  const excerpt = changed.text === null ? null : excerptOf(changed.text);
  let touched = false;
  const out = messages.map((m) => {
    if (m.reply === null || m.reply.id !== changed.id || m.reply.excerpt === excerpt) return m;
    touched = true;
    return { ...m, reply: { ...m.reply, excerpt } };
  });
  return touched ? out : messages;
}

export interface TextHead {
  channel_id: string;
  last_seq: number;
}

export const TEXT_MAX_CHARS = 4000;
export const TEXT_PAGE = 50;
/** Messages kept per channel; older ones are dropped and loaded again on
 *  demand. */
export const TEXT_KEEP = 400;

/** What is loaded of one channel. */
export interface ChannelText {
  /** Ascending by `seq`, no duplicates. */
  messages: TextMessage[];
  /** Older messages exist on the server; null before the first page. */
  more: boolean | null;
  loading: boolean;
  /** The last request for a page failed (error code). */
  error: string | null;
}

/** Loaded history by channel id. A channel is in it once it was opened. */
export type TextState = Record<string, ChannelText>;

export type TextAction =
  /** The view opened a channel or asks for more: a request is on its way. */
  | { t: "loading"; channelId: string }
  /** A page arrived. `before`: the request's bound; null = the newest page. */
  | { t: "page"; channelId: string; before: number | null; messages: TextMessage[]; more: boolean }
  | { t: "failed"; channelId: string; code: string }
  /** A new, edited or deleted message (`msg_posted`, `msg_sent`, `msg_changed`). */
  | { t: "message"; message: TextMessage }
  /** Somebody reacted to a message or took a reaction back (`msg_reaction`). */
  | { t: "reaction"; channelId: string; id: string; emoji: string; userId: string; on: boolean }
  | { t: "drop"; channelId: string }
  /** Another server or a reconnect: everything is asked again. */
  | { t: "reset" };

const EMPTY: ChannelText = { messages: [], more: null, loading: false, error: null };

/** Merges two ascending lists; on the same `seq` the one from `b` wins. */
function merge(a: TextMessage[], b: TextMessage[]): TextMessage[] {
  const bySeq = new Map<number, TextMessage>();
  for (const m of a) bySeq.set(m.seq, m);
  for (const m of b) bySeq.set(m.seq, m);
  return [...bySeq.values()].sort((x, y) => x.seq - y.seq);
}

/** The reactions after `userId` reacted with `emoji` (`on`) or took it
 *  back. A new emoji goes to the end, a user to the end of its emoji; an
 *  emoji nobody is left on disappears. The same array if nothing changed.
 *  (The server orders the emoji by the oldest reaction that is left; after
 *  a removal this list can differ from that until the page is loaded again.) */
export function applyReaction(reactions: Reaction[], emoji: string, userId: string, on: boolean): Reaction[] {
  const i = reactions.findIndex((r) => r.emoji === emoji);
  const has = i >= 0 && reactions[i].users.includes(userId);
  if (on === has) return reactions;
  if (on) {
    if (i < 0) return [...reactions, { emoji, users: [userId] }];
    return reactions.map((r, k) => (k === i ? { ...r, users: [...r.users, userId] } : r));
  }
  const users = reactions[i].users.filter((u) => u !== userId);
  return users.length === 0 ? reactions.filter((_r, k) => k !== i) : reactions.map((r, k) => (k === i ? { ...r, users } : r));
}

export function textReducer(state: TextState, a: TextAction): TextState {
  switch (a.t) {
    case "reset":
      return {};
    case "drop": {
      if (!(a.channelId in state)) return state;
      const { [a.channelId]: _gone, ...rest } = state;
      return rest;
    }
    case "loading":
      return { ...state, [a.channelId]: { ...(state[a.channelId] ?? EMPTY), loading: true, error: null } };
    case "failed":
      return { ...state, [a.channelId]: { ...(state[a.channelId] ?? EMPTY), loading: false, error: a.code } };
    case "page": {
      const cur = state[a.channelId] ?? EMPTY;
      const mine = a.messages.filter((m) => m.channel_id === a.channelId);
      if (a.before !== null) {
        // Older messages, put in front; `more` is about what lies before them.
        return { ...state, [a.channelId]: { messages: merge(mine, cur.messages), more: a.more, loading: false, error: null } };
      }
      // The newest page. If it does not touch what is loaded (messages were
      // missed while the connection was away), what is loaded is dropped:
      // a history with a hidden hole would be worse than a shorter one.
      const last = cur.messages[cur.messages.length - 1];
      const touches = !last || mine.length === 0 || mine[0].seq <= last.seq + 1;
      if (!touches) return { ...state, [a.channelId]: { messages: mine, more: a.more, loading: false, error: null } };
      const merged = merge(cur.messages, mine);
      // What was loaded before reaches further back than this page: keep
      // what is known about older messages.
      const more = cur.messages.length > 0 && mine.length > 0 && cur.messages[0].seq < mine[0].seq ? cur.more : a.more;
      return { ...state, [a.channelId]: { messages: merged, more, loading: false, error: null } };
    }
    case "message": {
      const cur = state[a.message.channel_id];
      // A channel that was never opened holds nothing; its unread mark
      // comes from the heads.
      if (!cur) return state;
      const known = cur.messages.some((m) => m.seq === a.message.seq);
      const last = cur.messages[cur.messages.length - 1];
      // Loaded answers to this message follow its text, also when the
      // message itself is not loaded.
      const quoted = requote(cur.messages, a.message);
      const fresh = quoted === cur.messages ? state : { ...state, [a.message.channel_id]: { ...cur, messages: quoted } };
      // A change to a message that is not loaded, or a new one that would
      // leave a hole: not kept.
      if (!known && last && a.message.seq !== last.seq + 1) return fresh;
      if (!known && !last && cur.more === null) return fresh;
      let messages = merge(quoted, [a.message]);
      let more = cur.more;
      if (messages.length > TEXT_KEEP) {
        messages = messages.slice(messages.length - TEXT_KEEP);
        more = true;
      }
      return { ...state, [a.message.channel_id]: { ...cur, messages, more } };
    }
    case "reaction": {
      // A message that is not loaded holds nothing to change: its
      // reactions come with the page it is loaded with.
      const cur = state[a.channelId];
      const i = cur ? cur.messages.findIndex((m) => m.id === a.id) : -1;
      if (!cur || i < 0) return state;
      const m = cur.messages[i];
      if (m.text === null) return state;
      const reactions = applyReaction(m.reactions, a.emoji, a.userId, a.on);
      if (reactions === m.reactions) return state;
      const messages = cur.messages.slice();
      messages[i] = { ...m, reactions };
      return { ...state, [a.channelId]: { ...cur, messages } };
    }
    default: {
      const _never: never = a;
      return _never;
    }
  }
}

/** The bound for the next older page: the oldest loaded sequence, or null
 *  for the newest page. */
export function olderBound(c: ChannelText | undefined): number | null {
  return c && c.messages.length > 0 ? c.messages[0].seq : null;
}

// ------------------------------------------------------------------ unread

/** localStorage key of "read up to" per channel, per server, on this device. */
export function lastReadKey(serverId: string): string {
  return `sa.sg.read.${serverId}`;
}

/** Parses the stored map; anything malformed is dropped. */
export function loadLastRead(raw: string | null): Record<string, number> {
  if (!raw) return {};
  try {
    const v: unknown = JSON.parse(raw);
    if (typeof v !== "object" || v === null || Array.isArray(v)) return {};
    const out: Record<string, number> = {};
    for (const [k, n] of Object.entries(v)) {
      if (k.length > 0 && k.length <= 128 && typeof n === "number" && Number.isSafeInteger(n) && n >= 0) out[k] = n;
    }
    return out;
  } catch {
    return {};
  }
}

/** Marks `channelId` read up to `seq`; never moves backwards. Returns the
 *  same object if nothing changed. Entries of channels that no longer exist
 *  are dropped when `channels` is given. */
export function markRead(read: Record<string, number>, channelId: string, seq: number, channels?: string[]): Record<string, number> {
  const cur = read[channelId] ?? 0;
  const stale = channels ? Object.keys(read).some((k) => !channels.includes(k)) : false;
  if (seq <= cur && !stale) return read;
  const out: Record<string, number> = {};
  for (const [k, n] of Object.entries(read)) {
    if (!channels || channels.includes(k)) out[k] = n;
  }
  out[channelId] = Math.max(cur, seq);
  return out;
}

/** The channels whose newest message is beyond what was read here. */
export function unreadChannels(heads: TextHead[], read: Record<string, number>): Set<string> {
  const out = new Set<string>();
  for (const h of heads) {
    if (h.last_seq > (read[h.channel_id] ?? 0)) out.add(h.channel_id);
  }
  return out;
}

/** Where the divider "new since your last visit" belongs when a channel
 *  is opened: the read mark, if the member has been here before and
 *  something newer waits; null otherwise (a first visit gets no divider). */
export function unreadMark(heads: TextHead[], read: Record<string, number>, channelId: string): number | null {
  const mark = read[channelId] ?? 0;
  const head = heads.find((h) => h.channel_id === channelId)?.last_seq ?? 0;
  return mark > 0 && head > mark ? mark : null;
}

/** The first shown message beyond the mark: the divider stands above it.
 *  null when the mark is none or nothing newer is loaded. */
export function firstNewSeq(messages: { seq: number }[], mark: number | null): number | null {
  if (mark === null) return null;
  return messages.find((m) => m.seq > mark)?.seq ?? null;
}

// ---------------------------------------------------------------- composer

/** What a key press in the composer does. Enter sends, Shift+Enter breaks
 *  the line; while an input method is composing, Enter belongs to it. */
export function composerKey(e: { key: string; shiftKey: boolean; isComposing?: boolean }): "send" | "newline" | null {
  if (e.key !== "Enter" || e.isComposing) return null;
  return e.shiftKey ? "newline" : "send";
}

/** Characters of `text` as the server counts them (after trimming, line
 *  endings as one character), and whether it can be sent. */
export function textCount(text: string): { chars: number; ok: boolean } {
  const t = text.replace(/\r\n?/g, "\n").trim();
  const chars = [...t].length;
  // Control characters other than line break and tab, and bidi overrides,
  // are refused by the server; say so before sending.
  const clean = !/[\u0000-\u0008\u000B-\u001F\u007F-\u009F‪-‮⁦-⁩]/.test(t);
  return { chars, ok: chars > 0 && chars <= TEXT_MAX_CHARS && clean };
}

/** A message the user sent that the server has not confirmed yet. The
 *  nonce stays with it: a retry sends the same one, so it cannot double. */
export interface PendingText {
  nonce: string;
  channelId: string;
  text: string;
  /** The id of the message it answers. */
  replyTo: string | null;
  /** Its files; each is uploaded once, then only named. */
  files: PickedFile[];
  state: "sending" | "failed";
  /** Error code of the last attempt. */
  code: string | null;
}

/** Whether a failed send may be tried again with the same nonce (the
 *  server may or may not have stored it) or is refused for good. */
export function retryable(code: string): boolean {
  return code === "offline" || code === "timeout" || code === "limit" || code === "transfer";
}

export function textErrorText(code: string): string {
  switch (code) {
    case "forbidden":
      return "Du darfst hier nicht schreiben.";
    case "limit":
      return "Zu viel in kurzer Zeit, die Datei ist zu groß oder der Speicher des Servers ist voll.";
    case "offline":
    case "timeout":
      return "Der Server ist nicht erreichbar. Die Nachricht wurde nicht bestätigt.";
    case "not-found":
      return "Diesen Kanal oder diese Nachricht gibt es nicht mehr.";
    case "invalid":
      return "Diese Nachricht nimmt der Server nicht an (leer, zu lang oder mit unzulässigen Zeichen).";
    case "transfer":
      return "Die Datei konnte nicht übertragen werden.";
    case "file-read":
      return "Die Datei lässt sich nicht mehr lesen.";
    case "file-write":
      return "Die Datei konnte nicht gespeichert werden.";
    case "attach-forbidden":
      return "Du darfst in diesem Kanal keine Dateien anhängen.";
    case "attach-offline":
      return "Der Server ist nicht erreichbar.";
    case "file-empty":
      return "Leere Dateien und Ordner lassen sich nicht anhängen.";
    case "take-limit":
      return "Zu groß zum Ablegen oder Einfügen (höchstens 64 MB je Datei). Größere Dateien nimmt „Datei anhängen“.";
    case "take-many":
      return "Höchstens zehn Dateien pro Nachricht. Die übrigen wurden nicht angehängt.";
    default:
      return "Das hat nicht geklappt.";
  }
}

/** Shown above every history. */
export const TEXT_OPERATOR_NOTICE = "Text und Dateien kann der Betreiber dieses Servers lesen.";
/** Shown in the chat of a voice channel that runs end-to-end. */
export const TEXT_E2E_FUNK_NOTICE = "Der Funk in diesem Kanal ist Ende-zu-Ende verschlüsselt, dieser Chat nicht.";

// -------------------------------------------------------------------- time

const two = (n: number) => String(n).padStart(2, "0");

/** Local calendar day of a time, for the separators between days. */
export function dayKey(at: number): string {
  const d = new Date(at);
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
}

/** "14:05" today, "23.12. 14:05" this year, "23.12.2025 14:05" otherwise. */
export function timeLabel(at: number, now: number): string {
  const d = new Date(at);
  const n = new Date(now);
  const time = `${two(d.getHours())}:${two(d.getMinutes())}`;
  if (dayKey(at) === dayKey(now)) return time;
  const day = `${two(d.getDate())}.${two(d.getMonth() + 1)}.`;
  return d.getFullYear() === n.getFullYear() ? `${day} ${time}` : `${day}${d.getFullYear()} ${time}`;
}

/** "Heute", "Gestern", or the date, for a day separator. */
export function dayLabel(at: number, now: number): string {
  const key = dayKey(at);
  if (key === dayKey(now)) return "Heute";
  if (key === dayKey(now - 24 * 3600 * 1000)) return "Gestern";
  const d = new Date(at);
  return `${two(d.getDate())}.${two(d.getMonth() + 1)}.${d.getFullYear()}`;
}
