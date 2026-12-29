// The member column next to an open channel: who has access to it, grouped
// by highest role, offline members in a group of their own at the end
// (decision D8). Pure; the server is asked only for restricted channels
// (`get_viewers`), for every other channel the answer is the member list.

import { rolesByRank, topRole } from "./moderation";
import type { Channel, Member, Snapshot } from "./singularity";

export const COLUMN_TITLE = "Mitglieder dieses Kanals";
export const COLUMN_RESTRICTED_NOTE = "Nur wer Zugang hat.";
export const COLUMN_KEY = "sa.sg.memberscol";
/** Below this window width the column lies over the text when opened. */
export const COLUMN_NARROW_PX = 1000;

/** Whether the server must say who sees this channel. */
export function needsViewers(channel: Pick<Channel, "restricted">): boolean {
  return channel.restricted;
}

/** Who has access to the channel: every member if it is not restricted,
 *  else those of the server's list that my snapshot knows; never one that
 *  waits for its admission. `null` while that list is not loaded. */
export function columnMembers(snapshot: Pick<Snapshot, "members">, channel: Pick<Channel, "restricted">, viewers: string[] | null): Member[] | null {
  // The very same list while nobody waits.
  const admitted = snapshot.members.some((m) => m.pending) ? snapshot.members.filter((m) => !m.pending) : snapshot.members;
  if (!needsViewers(channel)) return admitted;
  if (viewers === null) return null;
  const set = new Set(viewers);
  return admitted.filter((m) => set.has(m.user_id));
}

export interface ColumnGroup {
  /** A role id, "member" for those without a higher role, or "offline". */
  key: string;
  title: string;
  members: Member[];
}

export const GROUP_MEMBERS = "Mitglieder";
export const GROUP_OFFLINE = "Offline";

function byName(a: Member, b: Member): number {
  return a.name.localeCompare(b.name) || (a.user_id < b.user_id ? -1 : a.user_id > b.user_id ? 1 : 0);
}

/** The groups of the column: who is online under its highest role, the
 *  roles in rank order (highest first), then those without one, then
 *  everyone offline. Inside a group by name, then id. Empty groups are
 *  left out. */
export function columnGroups(snapshot: Pick<Snapshot, "roles" | "members">, members: Member[]): ColumnGroup[] {
  const s = snapshot as Snapshot;
  const online = members.filter((m) => m.online);
  const out: ColumnGroup[] = [];
  for (const role of rolesByRank(snapshot.roles.filter((r) => r.id !== "member"))) {
    const held = online.filter((m) => topRole(s, m)?.id === role.id).sort(byName);
    if (held.length > 0) out.push({ key: role.id, title: role.name, members: held });
  }
  const plain = online.filter((m) => topRole(s, m) === null).sort(byName);
  if (plain.length > 0) out.push({ key: "member", title: GROUP_MEMBERS, members: plain });
  const off = members.filter((m) => !m.online).sort(byName);
  if (off.length > 0) out.push({ key: "offline", title: GROUP_OFFLINE, members: off });
  return out;
}

/** "12 · 5 online". */
export function columnCount(members: Member[]): string {
  return `${members.length} · ${members.filter((m) => m.online).length} online`;
}

/** Whether the column is shown, from the stored choice: open unless the
 *  user closed it ("0"). */
export function columnOpen(raw: string | null): boolean {
  return raw !== "0";
}

/** The newest "who sees this channel changed" per channel, as a counter:
 *  the column asks again when its channel's number moves. */
export type ViewersRev = Record<string, number>;

export function bumpViewers(rev: ViewersRev, channelId: string): ViewersRev {
  return { ...rev, [channelId]: (rev[channelId] ?? 0) + 1 };
}

/** Whether the column is drawn: wide windows follow the stored choice
 *  (beside the text), narrow ones a choice that starts closed with every
 *  channel (the column lies over the text there). */
export function columnShown(narrow: boolean, stored: boolean, narrowOpen: boolean): boolean {
  return narrow ? narrowOpen : stored;
}
