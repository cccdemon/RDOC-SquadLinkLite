// Mentions that reach me: what is counted, what is shown, and what tells
// me about a new one (the mark in the app, a notification of the operating
// system, a sound). Pure: the view reads the switches from localStorage and
// does what `mentionSignals` says.
//
// The switches (decisions D3 and D4 of the protocol-13 plan):
// - "Benachrichtigung bei Erwähnung" and "Ton bei Erwähnung": per device.
// - "Erwähnungen dieses Servers stumm": per server; turns off notification,
//   sound, the "@ n" mark and the highlight of the message.
// - "Erwähnungen von Rollen und allen stumm": per server; the same for
//   mentions through a role or everyone, mentions by name stay.

import { coverSpoilers } from "./markdown";
import { plainMentions, type Names } from "./mentions";
import { EXCERPT_MAX_CHARS, excerptOf } from "./sgtext";
import type { MentionHead } from "./singularity";

export const NOTIFY_KEY = "sa.sg.mention.notify";
export const SOUND_KEY = "sa.sg.mention.sound";

export function muteKey(serverId: string): string {
  return `sa.sg.mention.mute.${serverId}`;
}

export function broadMuteKey(serverId: string): string {
  return `sa.sg.mention.mutebroad.${serverId}`;
}

export interface MentionPrefs {
  /** Device: show a notification of the operating system. Default on. */
  notify: boolean;
  /** Device: play the sound. Default on. */
  sound: boolean;
  /** This server: every mention is muted. */
  muted: boolean;
  /** This server: mentions through a role or everyone are muted. */
  broadMuted: boolean;
}

/** Reads the switches. `get` is `localStorage.getItem` (or a stand-in);
 *  the device switches are on unless turned off ("0"), the server ones off
 *  unless turned on ("1"). */
export function loadMentionPrefs(get: (key: string) => string | null, serverId: string): MentionPrefs {
  const read = (key: string) => {
    try {
      return get(key);
    } catch {
      return null;
    }
  };
  return {
    notify: read(NOTIFY_KEY) !== "0",
    sound: read(SOUND_KEY) !== "0",
    muted: read(muteKey(serverId)) === "1",
    broadMuted: read(broadMuteKey(serverId)) === "1",
  };
}

type Muting = Pick<MentionPrefs, "muted" | "broadMuted">;

/** Whether a mention of this kind counts for me at all (mark, highlight,
 *  notification): not on a muted server, and a broad one not while roles
 *  and everyone are muted. */
export function mentionShown(kind: "direct" | "broad", prefs: Muting): boolean {
  if (prefs.muted) return false;
  return kind === "direct" || !prefs.broadMuted;
}

/** The number behind "@" for a channel: what is unread and not muted. */
export function shownCount(head: MentionHead | undefined, prefs: Muting): number {
  if (!head || prefs.muted) return 0;
  return Math.max(0, head.direct) + (prefs.broadMuted ? 0 : Math.max(0, head.broad));
}

/** The sum for a server's tab. */
export function tabCount(heads: MentionHead[], prefs: Muting): number {
  return heads.reduce((n, h) => n + shownCount(h, prefs), 0);
}

/** "3", "99+"; "" for none. */
export function countLabel(n: number): string {
  if (n <= 0) return "";
  return n > 99 ? "99+" : String(n);
}

export function countAria(n: number): string {
  return n === 1 ? "1 ungelesene Erwähnung" : `${countLabel(n)} ungelesene Erwähnungen`;
}

export interface Signals {
  /** The window asks for attention (taskbar, dock). */
  attention: boolean;
  /** A notification of the operating system. */
  toast: boolean;
  sound: boolean;
}

const QUIET: Signals = { attention: false, toast: false, sound: false };

/** What tells me about a new mention. Nothing when it is muted, and
 *  nothing for the channel that is open in a focused window (I am reading
 *  it). The window asks for attention and the system notifies only while
 *  the window is not focused; the sound also plays when I am in another
 *  channel or tab. */
export function mentionSignals(ev: { channel_id: string; broad: boolean }, prefs: MentionPrefs, at: { focused: boolean; shownChannel: string | null }): Signals {
  if (!mentionShown(ev.broad ? "broad" : "direct", prefs)) return QUIET;
  if (at.focused && at.shownChannel === ev.channel_id) return QUIET;
  return { attention: !at.focused, toast: prefs.notify && !at.focused, sound: prefs.sound };
}

/** Whether anything at all tells me about this mention. */
export function shouldNotify(ev: { channel_id: string; broad: boolean }, prefs: MentionPrefs, at: { focused: boolean; shownChannel: string | null }): boolean {
  const s = mentionSignals(ev, prefs, at);
  return s.attention || s.toast || s.sound;
}

export const NOTIFY_BODY_MAX = EXCERPT_MAX_CHARS;

/** The notification of the operating system: who and where as the title,
 *  the beginning of the message as the body (D2). Plain text only: every
 *  mention is written out by name from my own snapshot (no token is left),
 *  covered text stays covered, line breaks become spaces, and it is cut at
 *  140 characters. `text` null (the message is not at hand): no body. */
export function notifyText(ev: { broad: boolean }, author: string, channel: string, text: string | null, names: Names): { title: string; body: string } {
  const title = ev.broad ? `${author} hat in ${channel} eine Rolle oder alle erwähnt` : `${author} hat dich in ${channel} erwähnt`;
  const body = text === null ? "" : excerptOf(coverSpoilers(plainMentions(text, names)));
  return { title: oneLine(title), body };
}

/** No control or bidi characters in what is handed to the system. */
function oneLine(s: string): string {
  // eslint-disable-next-line no-control-regex
  return s.replace(/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/g, " ").trim();
}

/** The newest messages seen, so that a `mentioned` event (which names a
 *  message but does not carry it) finds its text. Bounded. */
export const RECENT_KEEP = 40;

export interface RecentText {
  id: string;
  text: string | null;
}

export function recentPut(list: RecentText[], m: RecentText): RecentText[] {
  const next = [...list.filter((x) => x.id !== m.id), m];
  return next.length > RECENT_KEEP ? next.slice(next.length - RECENT_KEEP) : next;
}

export function recentText(list: RecentText[], id: string): string | null {
  return list.find((x) => x.id === id)?.text ?? null;
}
