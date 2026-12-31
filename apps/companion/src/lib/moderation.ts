// Moderation, the pure part: who may do what to whom. The server decides
// (store.rs, by right and rank inside the transaction); this only keeps the
// UI from offering what the server would refuse.

import { PERM, isServerMuted, permsOf, type AuditEntry, type Ban, type Member, type Role, type Snapshot } from "./singularity";

export const RANK_OWNER = 1000;
/** The highest rank a role other than the owner role can have. */
export const RANK_MAX = 999;
export const REASON_MAX = 200;
const ALL_PERMS = 2 ** 22 - 1;

/** The highest rank of the member's roles; 0 for an unknown member and for
 *  one that waits for its admission. */
export function rankOf(s: Snapshot, userId: string): number {
  const m = s.members.find((x) => x.user_id === userId);
  if (!m || m.pending) return 0;
  return s.roles.filter((r) => m.roles.includes(r.id)).reduce((acc, r) => Math.max(acc, r.rank), 0);
}

/** A role or rank a member of `myRank` holding `myPerms` may create or set:
 *  strictly below itself, and nothing it does not hold itself. */
export function mayShapeRole(myRank: number, myPerms: number, rank: number, perms: number): boolean {
  return Number.isInteger(rank) && rank >= 0 && rank < myRank && rank <= RANK_MAX && (perms & ~myPerms) === 0 && (perms & ~ALL_PERMS) === 0;
}

export interface MemberActions {
  roles: boolean;
  kick: boolean;
  ban: boolean;
  /** Only while the member stands in a voice channel. */
  move: boolean;
  /** Mute the member on the server, or lift that (`muted` says which). */
  mute: boolean;
  /** A moderator muted the member: the entry offered is the unmute. */
  muted: boolean;
  /** Hand my owner role to the member. Only an owner is offered this. */
  transferOwner: boolean;
}

/** Whether I may delete a message of `author`: my own always; another
 *  member's with the right and a rank above the author's. An author that
 *  is no longer a member stands at rank 0, as on the server. */
export function mayDeleteMessage(s: Snapshot, me: string, author: string): boolean {
  if (me === author) return true;
  return (permsOf(s, me) & PERM.MANAGE_MESSAGES) !== 0 && rankOf(s, me) > rankOf(s, author);
}

/** Whether "remove this reaction (moderation)" is offered for an emoji
 *  that `users` reacted with: the right, and at least one of them other
 *  than me below my rank (a departed member stands at rank 0). The server
 *  removes exactly those and leaves the others. */
export function mayRemoveReaction(s: Snapshot, me: string, users: string[]): boolean {
  if ((permsOf(s, me) & PERM.MANAGE_MESSAGES) === 0) return false;
  const mine = rankOf(s, me);
  return users.some((u) => u !== me && rankOf(s, u) < mine);
}

/** What I may do to `target`: nothing to myself and nothing to anyone of my
 *  rank or above. */
export function memberActions(s: Snapshot, me: string, target: string): MemberActions {
  const muted = isServerMuted(s, target);
  const none = { roles: false, kick: false, ban: false, move: false, mute: false, muted, transferOwner: false };
  if (me === target || rankOf(s, me) <= rankOf(s, target)) return none;
  const p = permsOf(s, me);
  return {
    mute: (p & PERM.MUTE_MEMBERS) !== 0,
    muted,
    // Below my rank, so not an owner itself.
    transferOwner: s.members.some((m) => m.user_id === me && m.roles.includes("owner")),
    roles: (p & PERM.MANAGE_ROLES) !== 0 && assignableRoles(s, me).length > 0,
    kick: (p & PERM.KICK_MEMBERS) !== 0,
    ban: (p & PERM.BAN_MEMBERS) !== 0,
    move: (p & PERM.MOVE_MEMBERS) !== 0 && s.voice.some((v) => v.user_id === target),
  };
}

/** The roles I may give and take: below my rank, never "owner" (the owner
 *  code makes owners) and never "member" (everyone has it). Highest first. */
export function assignableRoles(s: Snapshot, me: string): Role[] {
  const mine = rankOf(s, me);
  return s.roles.filter((r) => r.id !== "owner" && r.id !== "member" && r.rank < mine).sort(byRank);
}

/** The roles I may edit: below my rank; the owner role never. */
export function editableRoles(s: Snapshot, me: string): Role[] {
  const mine = rankOf(s, me);
  return s.roles.filter((r) => r.id !== "owner" && r.rank < mine).sort(byRank);
}

function byRank(a: Role, b: Role): number {
  return b.rank - a.rank || a.name.localeCompare(b.name) || (a.id < b.id ? -1 : 1);
}

export function rolesByRank(roles: Role[]): Role[] {
  return [...roles].sort(byRank);
}

/** What `SetMemberRoles` gets: the roles I cannot touch stay as they are,
 *  those I can are exactly `chosen`. "member" is never sent. */
export function rolesToSet(s: Snapshot, me: string, target: Member, chosen: string[]): string[] {
  const mine = new Set(assignableRoles(s, me).map((r) => r.id));
  const kept = target.roles.filter((r) => r !== "member" && !mine.has(r));
  return [...kept, ...chosen.filter((r) => mine.has(r))];
}

/** The role shown next to a member's name: its highest one above "member". */
export function topRole(s: Snapshot, m: Member): Role | null {
  const held = s.roles.filter((r) => r.id !== "member" && m.roles.includes(r.id)).sort(byRank);
  return held[0] ?? null;
}

/** Voice channels `target` can be moved into: all but the one it is in. */
export function moveTargets(s: Snapshot, target: string): { id: string; name: string }[] {
  const now = s.voice.find((v) => v.user_id === target);
  if (!now) return [];
  return s.channels
    .filter((c) => c.kind === "voice" && c.id !== now.channel_id)
    .sort((a, b) => a.position - b.position || a.name.localeCompare(b.name))
    .map((c) => ({ id: c.id, name: c.name }));
}

/** One line, at most REASON_MAX characters, may be empty; null if the
 *  server would refuse it. */
export function cleanReason(raw: string): string | null {
  const t = raw.trim();
  if ([...t].length > REASON_MAX) return null;
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u001f\u007f-\u009f‪-‮⁦-⁩]/.test(t)) return null;
  return t;
}

/** What the ban list says about the address of a ban; null without one. */
export function banAddressText(b: Ban): string | null {
  if (!b.address) return null;
  return b.address.includes("/") ? `sperrt auch das Netz ${b.address}` : `sperrt auch die Adresse ${b.address}`;
}

export const BAN_ADDRESS_LABEL = "Auch die Adresse sperren, von der das Mitglied gerade verbunden ist";
export const BAN_ADDRESS_HINT =
  "Von dieser Adresse (bei IPv6: dem ganzen /64-Netz) kann sich dann niemand mehr anmelden oder beitreten, auch andere Mitglieder im selben Haushalt oder Netz nicht. Ist das Mitglied gerade nicht verbunden, gibt es keine Adresse und es wird nur der Schlüssel gesperrt. Der Server selbst und sein Proxy werden nie gesperrt.";
export const TRANSFER_OWNER_TEXT =
  "Dieses Mitglied wird Besitzer des Servers. Du verlierst die Besitzer-Rolle und wirst Admin. Du kannst das nicht selbst rückgängig machen: Nur der neue Besitzer kann den Besitz zurückgeben.";

export const PASSWORD_MIN = 4;
export const PASSWORD_MAX = 128;

/** Why the server would refuse this password, or null if it takes it. It
 *  is sent exactly as typed. */
export function passwordProblem(raw: string): string | null {
  const n = [...raw].length;
  if (n < PASSWORD_MIN) return `Das Passwort braucht mindestens ${PASSWORD_MIN} Zeichen.`;
  if (n > PASSWORD_MAX) return `Das Passwort darf höchstens ${PASSWORD_MAX} Zeichen haben.`;
  if (raw.trim() !== raw) return "Das Passwort darf nicht mit einem Leerzeichen beginnen oder enden.";
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u001f\u007f-\u009f]/.test(raw)) return "Das Passwort enthält ein Steuerzeichen.";
  return null;
}

export interface PermInfo {
  bit: number;
  label: string;
}

/** Every right, in the order the role editor shows them. */
export const PERM_LIST: PermInfo[] = [
  { bit: PERM.SEE_CHANNEL, label: "Kanäle sehen" },
  { bit: PERM.JOIN, label: "Funkkanäle betreten" },
  { bit: PERM.SPEAK, label: "Sprechen" },
  { bit: PERM.WRITE, label: "Schreiben" },
  { bit: PERM.MENTION_ROLES, label: "Rollen und alle erwähnen" },
  { bit: PERM.ATTACH, label: "Dateien anhängen" },
  { bit: PERM.OPEN_THREAD, label: "Themen eröffnen (Forum)" },
  { bit: PERM.WHISPER_CHANNEL, label: "Durchsagen in Kanäle machen" },
  { bit: PERM.CHANNEL_COMMANDER, label: "Commander sein" },
  { bit: PERM.MANAGE_COMMANDERS, label: "Commander ernennen" },
  { bit: PERM.MOVE_MEMBERS, label: "Mitglieder verschieben" },
  { bit: PERM.MUTE_MEMBERS, label: "Mitglieder stummschalten" },
  { bit: PERM.MANAGE_MESSAGES, label: "Nachrichten anderer löschen" },
  { bit: PERM.KICK_MEMBERS, label: "Mitglieder entfernen (Kick)" },
  { bit: PERM.BAN_MEMBERS, label: "Mitglieder bannen" },
  { bit: PERM.VIEW_AUDIT, label: "Moderationsprotokoll lesen" },
  { bit: PERM.MANAGE_INVITES, label: "Einladungen verwalten" },
  { bit: PERM.MANAGE_CHANNELS, label: "Kanäle anlegen, ändern, löschen" },
  { bit: PERM.MANAGE_VOICE_ENCRYPTION, label: "Verschlüsselung der Funkkanäle schalten" },
  { bit: PERM.MANAGE_ONBOARDING, label: "Einstieg verwalten" },
  { bit: PERM.MANAGE_ROLES, label: "Rollen verwalten" },
  { bit: PERM.MANAGE_SERVER, label: "Server verwalten" },
];

/** The role editor's groups of rights (B25). Every bit of `PERM_LIST` sits
 *  in exactly one group; a test holds that, so a new right cannot vanish
 *  from the editor. */
export const PERM_GROUPS: { name: string; bits: number[] }[] = [
  {
    name: "Grundlagen",
    bits: [PERM.SEE_CHANNEL, PERM.JOIN, PERM.SPEAK, PERM.WRITE, PERM.MENTION_ROLES, PERM.ATTACH, PERM.OPEN_THREAD],
  },
  {
    name: "Moderation",
    bits: [PERM.MOVE_MEMBERS, PERM.MUTE_MEMBERS, PERM.MANAGE_MESSAGES, PERM.KICK_MEMBERS, PERM.BAN_MEMBERS, PERM.VIEW_AUDIT],
  },
  {
    name: "Funk",
    bits: [PERM.WHISPER_CHANNEL, PERM.CHANNEL_COMMANDER, PERM.MANAGE_COMMANDERS, PERM.MANAGE_VOICE_ENCRYPTION],
  },
  {
    name: "Verwaltung",
    bits: [PERM.MANAGE_INVITES, PERM.MANAGE_CHANNELS, PERM.MANAGE_ONBOARDING, PERM.MANAGE_ROLES, PERM.MANAGE_SERVER],
  },
];

/** The groups with their rights, each group in `PERM_LIST` order. */
export function groupedPerms(): { name: string; perms: PermInfo[] }[] {
  return PERM_GROUPS.map((g) => ({ name: g.name, perms: PERM_LIST.filter((p) => g.bits.includes(p.bit)) }));
}

const ACTIONS: Record<string, (e: AuditEntry) => string> = {
  kick: (e) => `hat ${e.target} entfernt${e.detail ? ` (${e.detail})` : ""}`,
  ban: (e) => `hat ${e.target} gebannt${e.detail ? ` (${e.detail})` : ""}`,
  "ban-address": (e) => `hat ${e.target} gebannt und dessen Adresse gesperrt${e.detail ? ` (${e.detail})` : ""}`,
  "voice-mute": (e) => `hat ${e.target} stummgeschaltet`,
  "voice-unmute": (e) => `hat die Stummschaltung von ${e.target} aufgehoben`,
  "owner-transfer": (e) => `hat den Besitz des Servers an ${e.target} übertragen`,
  unban: (e) => `hat den Bann von ${e.target} aufgehoben`,
  "role-create": (e) => `hat die Rolle ${e.target} angelegt`,
  "role-update": (e) => `hat die Rolle ${e.target} geändert`,
  "role-delete": (e) => `hat die Rolle ${e.target} gelöscht`,
  "role-self-assign": (e) => `hat die Rolle ${e.target} als frei wählbar markiert`,
  "role-self-assign-off": (e) => `hat der Rolle ${e.target} die Marke „frei wählbar“ genommen`,
  questions: (e) => `hat die Fragen geändert${e.detail ? ` (${e.detail})` : ""}`,
  "rules-publish": (e) => `hat Fassung ${e.detail} der Regeln veröffentlicht`,
  "rules-off": () => "hat die Regeln ausgeschaltet",
  "rules-enforced": (e) => `hat die Frist der Regeln durchgesetzt (${e.detail === "1" ? "ein Mitglied wartet" : `${e.detail} Mitglieder warten`} auf die Zustimmung)`,
  onboarding: (e) => `hat Willkommen und Aufräumen geändert (Wartende ${e.detail === "0" ? "nie" : `nach ${e.detail} Tagen`} entfernen)`,
  "pending-removed": (e) => `hat ${e.target} entfernt (nie aufgenommen)`,
  "member-roles": (e) => `hat die Rollen von ${e.target} geändert: ${e.detail}`,
  "voice-move": (e) => `hat ${e.target} nach ${e.detail} verschoben`,
  "server-password": (e) => `hat das Serverpasswort ${e.target === "entfernt" ? "entfernt" : "gesetzt"}`,
  "message-delete": (e) => `hat eine Nachricht von ${e.target || "einem früheren Mitglied"} in ${e.detail} gelöscht`,
  "reaction-remove": (e) => `hat eine Reaktion ${e.detail} in ${e.target} entfernt`,
};

/** What happened, without the actor's name. An action this app does not
 *  know is shown as it came. */
export function auditText(e: AuditEntry): string {
  const f = Object.prototype.hasOwnProperty.call(ACTIONS, e.action) ? ACTIONS[e.action] : null;
  return f ? f(e) : `${e.action}: ${e.target} ${e.detail}`.trim();
}

/** The log entries whose actor or text contain every word of `query`, case
 *  ignored; an empty query keeps all. Filters what is loaded, nothing more. */
export function filterAudit(entries: readonly AuditEntry[], query: string): AuditEntry[] {
  const words = query.toLocaleLowerCase("de-DE").split(/\s+/).filter((w) => w !== "");
  if (words.length === 0) return [...entries];
  return entries.filter((e) => {
    const hay = `${e.actor_name} ${auditText(e)}`.toLocaleLowerCase("de-DE");
    return words.every((w) => hay.includes(w));
  });
}
