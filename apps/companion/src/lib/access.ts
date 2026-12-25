// Who sees a category or a channel: the pure part of the "Sichtbarkeit"
// dialog. The server decides who sees what; this only shapes what the
// dialog offers and what it sends. The lists hold ids, never names: a
// display name does not identify anyone.

import { MAX_ACCESS_USERS, MAX_ROLES, PERM, type Access, type Member, type Role, type Snapshot } from "./singularity";

export type AccessMode = "everyone" | "inherit" | "only";

/** What the dialog holds while it is open. The lists are kept when the mode
 *  is switched away from "only", so switching back loses nothing. */
export interface AccessDraft {
  mode: AccessMode;
  roles: string[];
  users: string[];
}

/** The fixed line of the dialog. */
export const ACCESS_NOTE = "Wer Kanäle verwalten darf, sieht jeden Kanal.";
/** What the lock on a category or a channel says. */
export const LOCK_LABEL = "Nicht für alle sichtbar";
export const MODE_LABEL: Record<AccessMode, string> = {
  everyone: "Für alle sichtbar",
  inherit: "Wie die Kategorie",
  only: "Nur für",
};

/** The modes a target offers: only a channel has a category to follow. */
export function modesFor(kind: "category" | "channel"): AccessMode[] {
  return kind === "channel" ? ["inherit", "everyone", "only"] : ["everyone", "only"];
}

/** A new channel is seen like its category until someone says otherwise. */
export function newChannelDraft(): AccessDraft {
  return { mode: "inherit", roles: [], users: [] };
}

export function draftOf(access: Access): AccessDraft {
  return access.kind === "only" ? { mode: "only", roles: [...access.roles], users: [...access.users] } : { mode: access.kind, roles: [], users: [] };
}

/** What to send for `draft`. For "only": every id once, and only roles and
 *  members the server still has (it refuses a list that names one that is
 *  gone). */
export function accessOf(draft: AccessDraft, snapshot: Snapshot): Access {
  if (draft.mode !== "only") return { kind: draft.mode };
  const known = <T>(ids: string[], all: T[], id: (x: T) => string) => [...new Set(ids)].filter((x) => all.some((a) => id(a) === x));
  return {
    kind: "only",
    roles: known(draft.roles, snapshot.roles, (r) => r.id),
    users: known(draft.users, snapshot.members, (m) => m.user_id),
  };
}

/** `id` added to or taken from `list`; the list itself is left alone. */
export function toggled(list: string[], id: string, on: boolean): string[] {
  const rest = list.filter((x) => x !== id);
  return on ? [...rest, id] : rest;
}

/** Why `draft` cannot be sent, or null. */
export function draftProblem(draft: AccessDraft): string | null {
  if (draft.mode !== "only") return null;
  if (draft.roles.length > MAX_ROLES) return `Höchstens ${MAX_ROLES} Rollen.`;
  if (draft.users.length > MAX_ACCESS_USERS) return `Höchstens ${MAX_ACCESS_USERS} einzelne Mitglieder.`;
  return null;
}

/** The roles the checklist shows, highest rank first. "member" is left out
 *  (every member holds it: that is "Für alle sichtbar") unless it is
 *  already chosen, so it can be taken out again. */
export function roleChoices(snapshot: Snapshot, draft: AccessDraft): Role[] {
  return snapshot.roles.filter((r) => r.id !== "member" || draft.roles.includes(r.id)).sort((a, b) => b.rank - a.rank || a.name.localeCompare(b.name));
}

/** A role whose holders see every channel anyway. */
export function seesAll(role: Role): boolean {
  return (role.perms & PERM.MANAGE_CHANNELS) !== 0;
}

/** The members of the draft's list that the server still has, by name. */
export function chosenMembers(snapshot: Snapshot, draft: AccessDraft): Member[] {
  return snapshot.members.filter((m) => draft.users.includes(m.user_id)).sort(byName);
}

/** How many listed members are no longer on the server (they are dropped
 *  when the draft is sent). */
export function goneCount(snapshot: Snapshot, draft: AccessDraft): number {
  return new Set(draft.users.filter((u) => !snapshot.members.some((m) => m.user_id === u))).size;
}

/** How many members the picker shows at most. */
export const PICK_MAX = 30;

/** The members that can still be added and match `query` (any part of the
 *  name, case ignored; an empty query matches everyone), by name. */
export function memberChoices(snapshot: Snapshot, draft: AccessDraft, query: string): Member[] {
  const q = query.trim().toLocaleLowerCase();
  return snapshot.members.filter((m) => !draft.users.includes(m.user_id) && (q === "" || m.name.toLocaleLowerCase().includes(q))).sort(byName);
}

function byName(a: Member, b: Member): number {
  return a.name.localeCompare(b.name) || (a.user_id < b.user_id ? -1 : a.user_id > b.user_id ? 1 : 0);
}

/** The names several members carry: next to those the fingerprint is
 *  shown, because the name alone does not say who is meant. */
export function sharedNames(members: Member[]): Set<string> {
  const seen = new Set<string>();
  const twice = new Set<string>();
  for (const m of members) {
    if (seen.has(m.name)) twice.add(m.name);
    seen.add(m.name);
  }
  return twice;
}

/** One line that says what `draft` means: "Für alle sichtbar", "Wie die
 *  Kategorie", "Nur für: Warcrafter, 2 Mitglieder". */
export function accessSummary(draft: AccessDraft, snapshot: Snapshot): string {
  if (draft.mode !== "only") return MODE_LABEL[draft.mode];
  const access = accessOf(draft, snapshot);
  if (access.kind !== "only") return MODE_LABEL[draft.mode];
  const parts = snapshot.roles.filter((r) => access.roles.includes(r.id)).sort((a, b) => b.rank - a.rank || a.name.localeCompare(b.name)).map((r) => r.name);
  const n = access.users.length;
  if (n === 1) parts.push("1 Mitglied");
  else if (n > 1) parts.push(`${n} Mitglieder`);
  return parts.length === 0 ? "Nur für die, die Kanäle verwalten dürfen" : `Nur für: ${parts.join(", ")}`;
}
