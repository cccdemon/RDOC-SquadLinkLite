// Singularity (persistent server) — pure frontend logic: wire/view types that
// mirror the Rust JSON, the state reducer, tree builder, link parser, name
// rules, error texts and the member fingerprint. No React, no Tauri here.
//
// Sources of truth: crates/singularity-protocol/src/lib.rs (wire types,
// Snapshot::apply, clean_name, member_fingerprint) and
// apps/singularity-client/src/manager.rs (ServerView, ConnState, ClientEvent).

import type { BroadMentions, Reaction, TextHead, TextMessage } from "./sgtext";

export type { BroadMentions, Reaction };

// ---------------------------------------------------------------- wire types

export type ChannelKind = "voice" | "text" | "forum";

export interface Category {
  id: string;
  name: string;
  position: number;
  /** Not every member sees this category. Who does is told only to those
   *  that manage channels (`get_access`). */
  restricted: boolean;
}

export interface Channel {
  id: string;
  category_id: string;
  kind: ChannelKind;
  name: string;
  position: number;
  e2e: boolean;
  /** Not every member sees this channel (by its own access or by its
   *  category's). */
  restricted: boolean;
}

/** Who sees a category or a channel. There are allow lists only. `inherit`
 *  is for a channel: whatever its category says. */
export type Access = { kind: "everyone" } | { kind: "inherit" } | { kind: "only"; roles: string[]; users: string[] };

/** What `set_access` and `get_access` name. */
export type AccessTarget = { kind: "category"; id: string } | { kind: "channel"; id: string };

/** Members one category or channel may name one by one. */
export const MAX_ACCESS_USERS = 200;
/** Roles a server may have, so also the most an access may name. */
export const MAX_ROLES = 50;

export interface VoiceStateInfo {
  user_id: string;
  channel_id: string;
  muted: boolean;
  deafened: boolean;
  /** Commander of its channel (at most one per channel). */
  commander: boolean;
  /** Muted by a moderator: the server drops everything this member sends. */
  server_muted: boolean;
}

/** How a whisper reaches its recipient: only the person is listed, its
 *  channel is listed (wins over a person entry), or the command circle. */
export type WhisperKind = "direct" | "announce" | "command";

export interface VoiceRemote {
  index: number;
  channel_id: string;
  kem_pub: string;
  kem_sig: string;
}

export interface VoiceTargetMember {
  user_id: string;
  sid: string;
  kind: WhisperKind;
  remote: VoiceRemote | null;
}

export interface VoicePeerInfo {
  user_id: string;
  index: number;
  sid: string;
  kem_pub: string;
  kem_sig: string;
}

export interface VoiceSession {
  sid: string;
  key_c2s: string;
  key_s2c: string;
  udp_port: number;
  index: number;
}

export interface VoiceSecretInfo {
  epoch: number;
  secret: string;
}

export interface VoiceKeyOut {
  to: string;
  /** 0 = the channel, 1..=8 a whisper list, 9 the command circle. */
  slot: number;
  epoch: number;
  kem: string | null;
  wrapped: string;
  sig: string;
}

export interface Role {
  id: string;
  name: string;
  perms: number;
  builtin: boolean;
  /** Who stands above whom; the owner role has 1000. */
  rank: number;
  /** Members give it to themselves by answering a question, and drop it
   *  themselves. */
  self_assign: boolean;
}

/** A question a member answers to pick roles. */
export interface Question {
  id: string;
  title: string;
  hint: string;
  /** More than one answer may be chosen. */
  multi: boolean;
  /** Asked when a member joins. */
  at_join: boolean;
  /** Must be answered before a new member is admitted (only with `at_join`). */
  required: boolean;
  answers: Answer[];
}

export interface Answer {
  id: string;
  title: string;
  hint: string;
  /** The self-assignable roles choosing it gives. */
  roles: string[];
}

/** A question as the editor sends it; `id: null` = new. */
export interface QuestionDraft {
  id: string | null;
  title: string;
  hint: string;
  multi: boolean;
  at_join: boolean;
  required: boolean;
  answers: AnswerDraft[];
}

export interface AnswerDraft {
  id: string | null;
  title: string;
  hint: string;
  roles: string[];
}

export interface OnboardingInfo {
  /** Counts the changes of the questions; `set_questions` names the one its
   *  draft was made from. */
  questions_rev: number;
  has_questions: boolean;
  /** The version of the rules in force; null: the server has none. */
  rules_version: number | null;
  /** The text channel I am shown first after my admission. */
  start_channel: string | null;
}

/** One version of the rules, as a member reads it. */
export interface RulesText {
  version: number;
  text: string;
  at: number;
}

/** A consent to a version of the rules. */
export interface Consent {
  version: number;
  at: number;
}

/** A published version of the rules, as the admins list it. */
export interface RulesVersion {
  version: number;
  at: number;
  by_name: string;
  /** Until when every member must consent to it; null: new members only. */
  due_at: number | null;
}

/** Whom a new version of the rules asks: new members only, or every member
 *  too, who waits again unless it consents within `days` (0: at once). */
export type RulesAsk = { kind: "new_members" } | { kind: "everyone"; days: number };

/** A banned key; the name is what the member was called. */
export interface Ban {
  id: string;
  name: string;
  fingerprint: string;
  by_name: string;
  at: number;
  reason: string;
  /** The address this ban blocks as well (an IPv4 address or the /64 of
   *  an IPv6 address); null: the key only. */
  address: string | null;
}

/** One line of the moderation log; names are those of the moment. */
export interface AuditEntry {
  id: number;
  at: number;
  actor_name: string;
  action: string;
  target: string;
  detail: string;
}

/** Keys are standard base64. */
export interface Member {
  user_id: string;
  name: string;
  sign_pub: string;
  kem_pub: string;
  online: boolean;
  roles: string[];
  /** Muted by a moderator, in voice or not, until a moderator lifts it. */
  server_muted: boolean;
  /** Waits for its admission: none of its roles counts. */
  pending: boolean;
}

export interface Invite {
  id: string;
  created_by: string | null;
  created_at: number;
  expires_at: number | null;
  max_uses: number | null;
  uses: number;
  revoked: boolean;
}

export interface Snapshot {
  server_id: string;
  server_name: string;
  me: string;
  categories: Category[];
  channels: Channel[];
  roles: Role[];
  members: Member[];
  voice: VoiceStateInfo[];
  /** The members whose direct whisper I have blocked (mine only). */
  whisper_blocks: string[];
  /** The newest sequence number of every channel that has messages. */
  text_heads: TextHead[];
  /** The operator's key for KLIPY's GIF search; null: this server offers
   *  none. */
  gif_key: string | null;
  /** Joining needs the server password beside an invite. */
  password_set: boolean;
  /** My unread mentions, only for channels that have any. */
  mentions: MentionHead[];
  onboarding: OnboardingInfo;
  /** Until when I must consent to the rules in force (seconds); null when
   *  they set no deadline, I consented already or I wait. */
  consent_due: number | null;
}

/** My unread mentions in one channel: by name (`direct`), and through a
 *  role or everyone (`broad`). A message that does both counts as direct. */
export interface MentionHead {
  channel_id: string;
  direct: number;
  broad: number;
}

/** Server -> client, tagged by "t". */
export type ServerMsg =
  | { t: "challenge"; nonce: string; server_id: string; server_pub: string; server_name: string; has_owner: boolean; password_required: boolean }
  | { t: "welcome"; user_id: string; snapshot: Snapshot }
  | { t: "ok"; req: number }
  | { t: "error"; req: number | null; code: string; text: string }
  | { t: "invite_created"; req: number; invite: Invite; code: string }
  | { t: "invites"; req: number; invites: Invite[] }
  | { t: "pong"; req: number }
  | { t: "server_renamed"; name: string }
  | { t: "server_password_changed"; set: boolean }
  | { t: "category_upserted"; category: Category }
  | { t: "category_deleted"; id: string }
  | { t: "channel_upserted"; channel: Channel }
  | { t: "channel_deleted"; id: string }
  | { t: "member_upserted"; member: Member }
  | { t: "member_left"; user_id: string }
  | { t: "role_upserted"; role: Role }
  | { t: "role_deleted"; id: string }
  | { t: "bans"; req: number; bans: Ban[] }
  | { t: "audit"; req: number; entries: AuditEntry[] }
  /** Answer to `get_access`. */
  | { t: "access"; req: number; target: AccessTarget; access: Access }
  | { t: "voice_moved"; channel_id: string; by: string }
  | { t: "presence"; user_id: string; online: boolean }
  | { t: "voice_joined"; req: number; channel_id: string; session: VoiceSession; peers: VoicePeerInfo[]; secret: VoiceSecretInfo | null }
  /** `state: null` = left voice, or went where I do not see it. */
  | { t: "voice_state"; user_id: string; state: VoiceStateInfo | null }
  | { t: "voice_peer_joined"; peer: VoicePeerInfo }
  | { t: "voice_peer_left"; user_id: string }
  | { t: "voice_secret"; secret: VoiceSecretInfo }
  | { t: "voice_key"; from: string; slot: number; epoch: number; kem: string | null; wrapped: string; sig: string }
  | { t: "voice_key_requested"; by: string; slot: number }
  | { t: "voice_mode_changed"; channel_id: string; e2e: boolean; by: string }
  | { t: "voice_ended"; reason: string }
  | { t: "voice_target"; req: number | null; slot: number; members: VoiceTargetMember[]; dropped: string[] }
  | { t: "voice_target_peer"; slot: number; member: VoiceTargetMember; on: boolean }
  | { t: "voice_target_dropped"; slot: number; dropped: string[] }
  | { t: "voice_source"; slot: number; from: VoiceTargetMember; on: boolean }
  /** Answer to `set_whisper_block`, only to the blocking member. */
  | { t: "whisper_block"; req: number; user_id: string; on: boolean }
  /** Text: the answer to my own message, a new one of somebody else, an
   *  edited or deleted one, a page of history. */
  | { t: "msg_sent"; req: number; message: TextMessage }
  | { t: "msg_posted"; message: TextMessage }
  | { t: "msg_changed"; message: TextMessage }
  | { t: "msg_page"; req: number; channel_id: string; messages: TextMessage[]; more: boolean }
  | { t: "msg_found"; req: number; messages: TextMessage[]; more: boolean }
  /** Somebody reacted to a message or took a reaction back; to everyone
   *  that may read the channel, the actor included. */
  | { t: "msg_reaction"; channel_id: string; id: string; emoji: string; user_id: string; on: boolean }
  /** I was mentioned (only to me); `head` is my new count for the channel. */
  | { t: "mentioned"; channel_id: string; id: string; seq: number; author: string; broad: boolean; head: MentionHead }
  /** My count changed without a new mention: read, edited, deleted. */
  | { t: "mentions_changed"; head: MentionHead }
  /** Answer to `get_viewers`: everyone that sees the channel, sorted. */
  | { t: "viewers"; req: number; channel_id: string; users: string[] }
  /** Who sees a restricted channel changed; ask again if the list is shown. */
  | { t: "viewers_changed"; channel_id: string }
  | { t: "file_ticket"; req: number; file_id: string; token: string }
  /** Answer to `get_questions`; `chosen`: the ids of my answers. */
  | { t: "questions"; req: number; rev: number; questions: Question[]; chosen: string[] }
  /** Answer to `role_opens`: what names the role in its access, as far as I
   *  see it; `more`: it is also named somewhere I do not see. */
  | { t: "role_opens"; req: number; categories: string[]; channels: string[]; more: boolean }
  /** The state of the admission changed: the questions, the rules, the
   *  welcome or the start channel. To every member, waiting ones too,
   *  each with its own start channel (none while it waits). */
  | { t: "onboarding_changed"; info: OnboardingInfo }
  /** Answer to `get_rules`; `mine`: my consents as this member. */
  | { t: "rules"; req: number; welcome: string; rules: RulesText | null; mine: Consent[] }
  /** Answer to `get_onboarding`; `versions` newest first. */
  | { t: "onboarding"; req: number; welcome: string; start_channel: string | null; pending_days: number; versions: RulesVersion[]; accepted: number; waiting: number; members: number }
  /** Answer to `get_consents` and `find_consents`, oldest first. */
  | { t: "consents"; req: number; fingerprint: string; consents: Consent[] }
  /** To me: consent to `version` by `due_at`, or I wait again; null:
   *  nothing is due any more (I consented). */
  | { t: "consent_due"; version: number; due_at: number | null }
  /** My whole state is replaced (I was admitted, or wait again). The shell
   *  turns it into a `view` event. */
  | { t: "snapshot"; snapshot: Snapshot };

/** Client -> server, tagged by "t" (the shell adds `req`). */
export type ClientMsg =
  | { t: "hello"; proto: number }
  | { t: "register"; invite: string; password: string | null; name: string; sign_pub: string; kem_pub: string; sig: string }
  | { t: "login"; user_id: string; sig: string }
  | { t: "claim_owner"; code: string }
  | { t: "set_name"; name: string }
  | { t: "set_server_name"; name: string }
  | { t: "create_category"; name: string }
  | { t: "rename_category"; id: string; name: string }
  | { t: "move_category"; id: string; position: number }
  | { t: "delete_category"; id: string }
  | { t: "create_channel"; category_id: string; kind: ChannelKind; name: string; access: Access }
  | { t: "rename_channel"; id: string; name: string }
  | { t: "move_channel"; id: string; category_id: string; position: number }
  | { t: "delete_channel"; id: string }
  | { t: "set_access"; target: AccessTarget; access: Access }
  | { t: "get_access"; target: AccessTarget }
  | { t: "create_invite"; expires_in_secs: number | null; max_uses: number | null }
  | { t: "list_invites" }
  | { t: "revoke_invite"; id: string }
  | { t: "leave" }
  | { t: "set_server_password"; password: string | null }
  | { t: "create_role"; name: string; perms: number; rank: number }
  | { t: "update_role"; id: string; name: string; perms: number; rank: number }
  | { t: "delete_role"; id: string }
  | { t: "set_member_roles"; user_id: string; roles: string[] }
  | { t: "kick"; user_id: string; reason: string }
  | { t: "ban"; user_id: string; reason: string; ip: boolean }
  | { t: "voice_server_mute"; user_id: string; on: boolean }
  | { t: "transfer_owner"; user_id: string }
  | { t: "unban"; id: string }
  | { t: "list_bans" }
  | { t: "list_audit" }
  | { t: "voice_move"; user_id: string; channel_id: string }
  | { t: "ping" }
  | { t: "voice_join"; channel_id: string; sid: string; kem_pub: string; kem_sig: string }
  | { t: "voice_leave" }
  | { t: "voice_set_state"; muted: boolean; deafened: boolean }
  | { t: "set_voice_encryption"; channel_id: string; on: boolean }
  | { t: "voice_keys"; keys: VoiceKeyOut[] }
  | { t: "voice_key_request"; from: string; slot: number }
  | { t: "voice_target_set"; slot: number; channels: string[]; users: string[] }
  | { t: "voice_commander"; user_id: string; on: boolean }
  | { t: "set_whisper_block"; user_id: string; on: boolean }
  /** Reactions go through `sg_text_react` / `sg_text_reaction_remove`,
   *  never through `sg_request`. */
  | { t: "msg_react"; channel_id: string; id: string; emoji: string; on: boolean }
  | { t: "msg_reaction_remove"; channel_id: string; id: string; emoji: string }
  | { t: "mentions_read"; channel_id: string; upto: number }
  | { t: "get_viewers"; channel_id: string }
  | { t: "set_role_self_assign"; id: string; on: boolean }
  | { t: "role_opens"; id: string }
  | { t: "get_questions" }
  | { t: "set_questions"; rev: number; questions: QuestionDraft[] }
  /** My whole choice. */
  | { t: "set_answers"; answers: string[] }
  | { t: "drop_self_role"; role_id: string }
  | { t: "get_rules" }
  | { t: "accept_rules"; version: number }
  | { t: "publish_rules"; text: string; ask: RulesAsk }
  | { t: "retire_rules" }
  | { t: "get_onboarding" }
  | { t: "set_onboarding"; welcome: string; start_channel: string | null; pending_days: number }
  | { t: "get_consents"; user_id: string }
  | { t: "find_consents"; fingerprint: string };

// --------------------------------------------------------------- client types

export type ConnState =
  | { state: "connecting" }
  | { state: "online" }
  | { state: "offline" }
  | { state: "stopped"; code: string }
  /** `expected` is "" when the entry relied on WebPKI. */
  | { state: "cert_changed"; expected: string; presented: string };

export interface ServerView {
  server_id: string;
  url: string;
  /** The pin stored in the vault; null = WebPKI (or plain loopback). */
  cert_sha256: string | null;
  server_name: string;
  user_id: string;
  conn: ConnState;
  snapshot: Snapshot | null;
  /** false = identity only in memory because the vault write failed. */
  saved: boolean;
}

export interface VaultStatus {
  exists: boolean;
  unlocked: boolean;
  remember_available: boolean;
  remembered: boolean;
}

export interface Prepared {
  pending: number;
  fingerprint: string;
  server_id: string;
  server_name: string;
  cert_sha256: string | null;
  has_owner: boolean;
  password_required: boolean;
}

export interface ImportReport {
  added: string[];
  conflicts: string[];
}

/** Events of my own voice session (mirrors the engine's voice event enum). */
export type VoiceEvent =
  | { t: "joined"; channel_id: string; e2e: boolean }
  | { t: "left"; reason: string }
  | { t: "transport"; udp: boolean }
  | { t: "speaking"; user_id: string; on: boolean }
  | { t: "key_missing"; user_id: string; missing: boolean }
  | { t: "loss"; bad: boolean }
  | { t: "mode_changed"; channel_id: string; e2e: boolean; by: string }
  | { t: "interrupted" }
  /** My client's own peer set for this session changed: `user_id` is (`on`)
   *  or is no longer treated as in my channel; in the encrypted mode these
   *  are the people my sender key goes to. */
  | { t: "peer"; user_id: string; on: boolean }
  /** One of my whisper targets (slot 1..=8 a list, 9 the command circle)
   *  after every change. Everyone the server names is listed; only those
   *  with `held: null` get my keys and hear me. */
  | { t: "target"; slot: number; recipients: { user_id: string; kind: WhisperKind; held: string | null }[]; dropped: string[] }
  /** `user_id` is (not) whispering to me right now. */
  | { t: "whisper"; user_id: string; kind: WhisperKind; on: boolean }
  | { t: "whisper_key_missing"; user_id: string; kind: WhisperKind; missing: boolean }
  /** I was commander when the connection dropped and could not take the
   *  status again; `taken`: the channel has another commander. */
  | { t: "commander_lost"; taken: boolean }
  /** "Nur E2E senden" locks (or no longer locks) sending into my channel:
   *  while locked the voice core itself drops every channel frame. */
  | { t: "channel_lock"; locked: boolean }
  /** The whisper setup of revision `rev` is in force; `distrusted` do not
   *  show the fingerprint I expect and get no whisper key. Sent when the
   *  member list changes that set. */
  | { t: "trust"; rev: number; distrusted: string[] };

export type ClientEvent =
  | { t: "vault"; status: VaultStatus }
  | { t: "view"; view: ServerView }
  | { t: "delta"; server_id: string; msg: ServerMsg }
  | { t: "removed"; server_id: string }
  | { t: "voice"; server_id: string; ev: VoiceEvent };

// ------------------------------------------------------------------- constants

/** Permission bitfield. Persisted on the server — never renumber.
 *  Note: Rust holds these in a u64; JS `|` works on 32-bit ints, so combining
 *  with `|` is only safe below bit 31 (today the highest bit is 21). */
export const PERM = {
  SEE_CHANNEL: 1,
  JOIN: 2,
  SPEAK: 4,
  WRITE: 8,
  ATTACH: 16,
  OPEN_THREAD: 32,
  MANAGE_CHANNELS: 64,
  MUTE_MEMBERS: 128,
  KICK_MEMBERS: 256,
  BAN_MEMBERS: 512,
  MANAGE_ROLES: 1024,
  WHISPER_CHANNEL: 2048,
  CHANNEL_COMMANDER: 4096,
  MANAGE_INVITES: 8192,
  MANAGE_SERVER: 16384,
  MANAGE_VOICE_ENCRYPTION: 32768,
  MANAGE_COMMANDERS: 65536,
  MANAGE_MESSAGES: 131072,
  MOVE_MEMBERS: 262144,
  VIEW_AUDIT: 524288,
  MENTION_ROLES: 1048576,
  MANAGE_ONBOARDING: 2097152,
} as const;

export const NAME_MAX = 64;

// --------------------------------------------------------------------- reducer

export type Views = Record<string, ServerView>; // keyed by server_id

function upsert<T>(list: readonly T[], item: T, id: (x: T) => string): T[] {
  const i = list.findIndex((x) => id(x) === id(item));
  if (i < 0) return [...list, item];
  const out = list.slice();
  out[i] = item;
  return out;
}

/** Same rules as Snapshot::apply in Rust, but pure. Non-event messages return
 *  the very same snapshot object. */
export function applyDelta(s: Snapshot, msg: ServerMsg): Snapshot {
  switch (msg.t) {
    case "server_renamed":
      return { ...s, server_name: msg.name };
    case "server_password_changed":
      return { ...s, password_set: msg.set };
    case "onboarding_changed":
      // Another version of the rules (or none): a deadline of the old one
      // is over; a new one follows as `consent_due`.
      return msg.info.rules_version === s.onboarding.rules_version ? { ...s, onboarding: msg.info } : { ...s, onboarding: msg.info, consent_due: null };
    case "consent_due":
      return { ...s, consent_due: msg.due_at };
    case "category_upserted":
      return { ...s, categories: upsert(s.categories, msg.category, (c) => c.id) };
    case "category_deleted":
      return { ...s, categories: s.categories.filter((c) => c.id !== msg.id) };
    case "channel_upserted":
      return { ...s, channels: upsert(s.channels, msg.channel, (c) => c.id) };
    case "channel_deleted":
      return {
        ...s,
        channels: s.channels.filter((c) => c.id !== msg.id),
        voice: s.voice.filter((v) => v.channel_id !== msg.id),
        text_heads: s.text_heads.filter((h) => h.channel_id !== msg.id),
        mentions: s.mentions.filter((h) => h.channel_id !== msg.id),
      };
    case "mentioned":
    case "mentions_changed": {
      // The head replaces what was known; one without a count is removed.
      const rest = s.mentions.filter((h) => h.channel_id !== msg.head.channel_id);
      const empty = msg.head.direct === 0 && msg.head.broad === 0;
      if (empty && rest.length === s.mentions.length) return s;
      return { ...s, mentions: empty ? rest : [...rest, msg.head] };
    }
    case "msg_posted":
    case "msg_sent": {
      // The head only ever moves forward.
      const { channel_id, seq } = msg.message;
      const cur = s.text_heads.find((h) => h.channel_id === channel_id);
      if (cur && cur.last_seq >= seq) return s;
      return { ...s, text_heads: [...s.text_heads.filter((h) => h.channel_id !== channel_id), { channel_id, last_seq: seq }] };
    }
    case "member_upserted":
      return { ...s, members: upsert(s.members, msg.member, (m) => m.user_id) };
    case "member_left":
      return {
        ...s,
        members: s.members.filter((m) => m.user_id !== msg.user_id),
        voice: s.voice.filter((v) => v.user_id !== msg.user_id),
        whisper_blocks: s.whisper_blocks.filter((b) => b !== msg.user_id),
      };
    case "role_upserted":
      return { ...s, roles: upsert(s.roles, msg.role, (r) => r.id) };
    case "role_deleted":
      return {
        ...s,
        roles: s.roles.filter((r) => r.id !== msg.id),
        members: s.members.map((m) => (m.roles.includes(msg.id) ? { ...m, roles: m.roles.filter((r) => r !== msg.id) } : m)),
      };
    case "whisper_block": {
      const rest = s.whisper_blocks.filter((b) => b !== msg.user_id);
      return { ...s, whisper_blocks: msg.on ? [...rest, msg.user_id] : rest };
    }
    case "voice_state":
      return {
        ...s,
        voice: msg.state ? upsert(s.voice, msg.state, (v) => v.user_id) : s.voice.filter((v) => v.user_id !== msg.user_id),
      };
    case "presence":
      if (!s.members.some((m) => m.user_id === msg.user_id)) return s;
      return { ...s, members: s.members.map((m) => (m.user_id === msg.user_id ? { ...m, online: msg.online } : m)) };
    case "challenge":
    case "welcome":
    case "ok":
    case "error":
    case "invite_created":
    case "invites":
    case "bans":
    case "audit":
    case "access":
    // The shell joins the named channel; the list of who is where follows
    // from the voice states.
    case "voice_moved":
    case "pong":
    case "voice_joined":
    case "voice_peer_joined":
    case "voice_peer_left":
    case "voice_secret":
    case "voice_key":
    case "voice_key_requested":
    case "voice_mode_changed":
    case "voice_ended":
    case "voice_target":
    case "voice_target_peer":
    case "voice_target_dropped":
    case "voice_source":
    case "msg_changed":
    case "msg_page":
    case "msg_found":
    case "file_ticket":
    // A reaction changes a loaded message (`textReducer`), not the snapshot;
    // the viewers of a channel are asked for by the member column.
    case "msg_reaction":
    case "viewers":
    case "viewers_changed":
    case "questions":
    case "role_opens":
    case "rules":
    case "onboarding":
    case "consents":
      return s;
    case "snapshot":
      return msg.snapshot;
    default: {
      const _never: never = msg;
      return _never;
    }
  }
}

/** Fold one engine event into the per-server views. "vault" events leave the
 *  views unchanged (same object); so does a delta for an unknown server or one
 *  without a snapshot. */
export function reduce(views: Views, ev: ClientEvent): Views {
  switch (ev.t) {
    case "vault":
      return views;
    case "view":
      return { ...views, [ev.view.server_id]: ev.view };
    case "delta": {
      const v = views[ev.server_id];
      if (!v) return views;
      // Rust updates the view's own server_name on a rename, snapshot or not.
      const server_name = ev.msg.t === "server_renamed" ? ev.msg.name : v.server_name;
      const snapshot = v.snapshot ? applyDelta(v.snapshot, ev.msg) : v.snapshot;
      if (snapshot === v.snapshot && server_name === v.server_name) return views;
      return { ...views, [ev.server_id]: { ...v, snapshot, server_name } };
    }
    case "voice":
      return views;
    case "removed": {
      if (!(ev.server_id in views)) return views;
      const { [ev.server_id]: _gone, ...rest } = views;
      return rest;
    }
    default: {
      const _never: never = ev;
      return _never;
    }
  }
}

// ----------------------------------------------------------------------- perms

/** OR of the perms of the user's roles; 0 for an unknown user and for one
 *  that waits for its admission. */
export function permsOf(s: Snapshot, userId: string): number {
  const m = s.members.find((x) => x.user_id === userId);
  if (!m || m.pending) return 0;
  return s.roles.filter((r) => m.roles.includes(r.id)).reduce((acc, r) => acc | r.perms, 0);
}

/** Any member holding the built-in owner role. */
export function hasOwner(s: Snapshot): boolean {
  return s.members.some((m) => m.roles.includes("owner"));
}

// ------------------------------------------------------------------------ tree

export interface TreeCategory {
  category: Category;
  channels: Channel[];
}

/** Categories by position, channels by position inside them. Channels of an
 *  unknown category are dropped. Sorting is stable, so equal positions keep
 *  arrival order. */
export function buildTree(s: Pick<Snapshot, "categories" | "channels">): TreeCategory[] {
  const cats = [...s.categories].sort((a, b) => a.position - b.position);
  return cats.map((category) => ({
    category,
    channels: s.channels.filter((c) => c.category_id === category.id).sort((a, b) => a.position - b.position),
  }));
}

export function kindLabel(k: ChannelKind): "FUNK" | "TEXT" | "FORUM" {
  switch (k) {
    case "voice":
      return "FUNK";
    case "text":
      return "TEXT";
    case "forum":
      return "FORUM";
  }
}

/** Short mark for a server tab; "" while everything is fine. */
export function tabMark(v: ServerView): "" | "…" | "OFFLINE" | "GESTOPPT" | "ZERT" {
  switch (v.conn.state) {
    case "online":
      return "";
    case "connecting":
      return "…";
    case "offline":
      return "OFFLINE";
    case "stopped":
      return "GESTOPPT";
    case "cert_changed":
      return "ZERT";
  }
}

// ----------------------------------------------------------------------- names

/** Same rules as clean_name in Rust: trimmed, 1..=NAME_MAX code points, no
 *  control characters, no bidi override/isolate characters.
 *  JS and Rust `trim` differ on two characters: JS strips U+FEFF (Rust keeps
 *  it) and Rust strips U+0085 (JS keeps it, but `\p{Cc}` then rejects it, so
 *  TS is stricter there). The server re-validates every name anyway. */
export function cleanName(raw: string): string | null {
  const t = raw.trim();
  const n = [...t].length;
  if (n === 0 || n > NAME_MAX) return null;
  if (/[\p{Cc}\u202A-\u202E\u2066-\u2069]/u.test(t)) return null;
  return t;
}

// ----------------------------------------------------------------------- links

export interface ServerLink {
  url: string;
  invite: string;
  certSha256: string | null;
}

// Dot-separated non-empty labels (no trailing dot), or a bracketed IPv6 literal.
const HOST_RE = /^(?:\[[0-9a-f:]+\]|[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]*[a-z0-9])?)*)(?::(\d{1,5}))?$/;
/** The shell refuses URLs longer than this, so the parser never accepts one. */
const LINK_MAX = 300;
const LINK_RE = /^subraum:\/\/s\/([^/?#\s]+)\/([^/?#\s]+)(?:\?fp=([^\s]*))?$/i;

/** `subraum://s/<host[:port]>/<invite>[?fp=<64 hex>]` -> ws(s) url + invite.
 *  Only `subraum:` (not `squadlink:`). Loopback hosts get `ws://`, everything
 *  else `wss://`. Any deviation yields null for the whole link. */
export function parseServerLink(raw: string): ServerLink | null {
  const t = raw.trim();
  if (t.length > LINK_MAX) return null;
  const m = LINK_RE.exec(t);
  if (!m) return null;
  const host = m[1].toLowerCase();
  const invite = m[2];
  const hm = HOST_RE.exec(host);
  if (!hm || !/^[A-Za-z0-9-]{1,64}$/.test(invite)) return null;
  if (hm[1] !== undefined && (Number(hm[1]) < 1 || Number(hm[1]) > 65535)) return null;
  let certSha256: string | null = null;
  if (m[3] !== undefined) {
    if (!/^[0-9a-f]{64}$/i.test(m[3])) return null;
    certSha256 = m[3].toLowerCase();
  }
  const hostOnly = host.replace(/:\d+$/, "");
  const loopback = hostOnly === "localhost" || hostOnly === "127.0.0.1" || hostOnly === "[::1]";
  return { url: `${loopback ? "ws" : "wss"}://${host}/ws`, invite, certSha256 };
}

// ---------------------------------------------------------------------- errors

const ERROR_TEXTS: Record<string, string> = {
  // terminal server codes
  "protocol-mismatch": "Server und App sprechen verschiedene Versionen. Aktualisiere die App oder den Server.",
  "bad-signature": "Die Anmeldung wurde vom Server abgelehnt (ungültige Signatur).",
  "unknown-user": "Der Server kennt dich nicht mehr. Du wurdest entfernt oder der Server wurde neu aufgesetzt.",
  superseded: "Du bist von einem anderen Gerät mit derselben Identität angemeldet worden.",
  left: "Du hast diesen Server verlassen.",
  kicked: "Du wurdest von diesem Server entfernt. Mit einer neuen Einladung kannst du wieder beitreten.",
  banned: "Du wurdest von diesem Server gebannt.",
  "too-many-attempts": "Zu viele Fehlversuche. Bitte warte ein paar Minuten und versuche es dann erneut.",
  // request errors
  "bad-invite": "Die Einladung ist ungültig, abgelaufen oder aufgebraucht.",
  "bad-password": "Das Server-Passwort ist falsch.",
  "bad-owner-code": "Der Besitzer-Code ist falsch.",
  forbidden: "Dafür fehlt dir die Berechtigung.",
  invalid: "Die Eingabe ist ungültig.",
  limit: "Das Limit des Servers ist erreicht.",
  "not-found": "Das Element gibt es nicht mehr.",
  "not-empty": "Das lässt sich nicht löschen, solange noch etwas darin ist.",
  "last-owner": "Das geht nicht: Du bist der letzte Besitzer des Servers.",
  pending: "Bitte stimme zuerst den Regeln zu.",
  stale: "Jemand anderes hat inzwischen gespeichert. Die Seite wurde neu geladen.",
  // vault
  locked: "Der Schlüsselbund ist gesperrt. Entsperre ihn zuerst.",
  "wrong-passphrase": "Die Passphrase ist falsch.",
  "vault-corrupt": "Der Schlüsselbund ist beschädigt und kann nicht gelesen werden.",
  "vault-newer": "Der Schlüsselbund stammt von einer neueren App-Version.",
  "vault-io": "Der Schlüsselbund konnte nicht gelesen oder gespeichert werden. Prüfe Speicherplatz und Rechte.",
  // connection / shell
  "already-member": "Du bist auf diesem Server schon Mitglied.",
  offline: "Keine Verbindung zum Server.",
  timeout: "Der Server antwortet nicht.",
  "server-id-changed": "Unter dieser Adresse läuft jetzt ein anderer Server. Aus Sicherheitsgründen wird nicht verbunden.",
  "join-expired": "Der Beitritt ist abgelaufen. Starte ihn bitte neu.",
  unavailable: "Singularity ist nicht verfügbar: Es konnte beim Start nicht eingerichtet werden.",
  busy: "Es läuft gerade noch ein anderer Vorgang. Versuche es gleich noch einmal.",
  "invalid-fingerprint": "Dieser Zertifikat-Fingerabdruck ist ungültig oder gehört nicht zum aktuellen Zertifikat des Servers.",
  "invalid-passphrase": "Die Passphrase ist ungültig (mindestens 8 Zeichen).",
  "invalid-url": "Die Serveradresse ist ungültig.",
  "invalid-invite": "Der Einladungscode ist ungültig.",
  "invalid-password": "Das Passwort ist ungültig.",
  "invalid-name": "Der Name ist ungültig (1 bis 64 Zeichen, keine Steuerzeichen).",
  "invalid-server-id": "Die Server-ID ist ungültig.",
  "invalid-request": "Die Anfrage ist ungültig.",
  // voice
  "channel-full": "Der Kanal ist voll.",
  "not-in-voice": "Du bist in keinem Funk-Kanal.",
  "commander-taken": "Dieser Kanal hat schon einen Commander.",
  "mesh-active": "Du bist noch in einem Mesh-Raum.",
  "funk-active": "Du bist noch in einem Funk-Kanal auf einem Server.",
  audio: "Mikrofon oder Lautsprecher konnten nicht geöffnet werden.",
  "voice-busy": "Funk ist gerade beschäftigt. Versuche es gleich noch einmal.",
  "bad-identity": "Die Identität für diesen Server konnte nicht geladen werden.",
  "invalid-device": "Das gewählte Audiogerät ist ungültig.",
  "invalid-channel-id": "Ungültiger Kanal.",
  "bad-kem-signature": "Der Server hat den Funk-Schlüssel dieses Geräts abgelehnt.",
  "mode-changed": "Der Modus des Kanals hat sich geändert. Bitte erneut betreten.",
  reset: "Der Kanal wurde neu gestartet. Bitte erneut betreten.",
  // prefixed forms: matched by the part before the first ":"
  "cert-untrusted": "Das Zertifikat des Servers ist nicht vertrauenswürdig. Du kannst den Fingerabdruck prüfen und ihm vertrauen.",
  "cert-changed": "Das Zertifikat des Servers hat sich geändert. Prüfe den Fingerabdruck, bevor du ihm vertraust.",
  error: "Es ist ein Fehler aufgetreten.",
};

const PREFIXED = new Set(["cert-untrusted", "cert-changed", "error"]);

/** Part after the first ":" of `cert-untrusted:<sha256>`, `cert-changed:<sha256>`
 *  and `error:<text>`; null for any other code. */
export function errorPayload(code: string): string | null {
  const i = code.indexOf(":");
  if (i < 0 || !PREFIXED.has(code.slice(0, i))) return null;
  return code.slice(i + 1);
}

/** German sentence for an error string of the shell (Task 9 table) or a server
 *  code. The prefixed forms map by their prefix; read the payload with
 *  `errorPayload`. Unknown codes are shown as such. */
export function errorText(code: string): string {
  const key = errorPayload(code) !== null ? code.slice(0, code.indexOf(":")) : code;
  return Object.prototype.hasOwnProperty.call(ERROR_TEXTS, key) ? ERROR_TEXTS[key] : `Unbekannter Fehler (${code})`;
}

/** What the vault codes mean when they come from an identity FILE being
 *  imported or exported, not from the user's own keychain. */
const FILE_ERROR_TEXTS: Record<string, string> = {
  "vault-corrupt": "Diese Datei ist beschädigt oder keine subraum-Identitätsdatei.",
  "vault-newer": "Diese Datei stammt aus einer neueren subraum-Version.",
  "wrong-passphrase": "Die Passphrase passt nicht zu dieser Datei.",
};

/** `errorText` for the import/export flows: the three vault codes speak of
 *  the file; everything else reads as usual. */
export function fileErrorText(code: string): string {
  return Object.prototype.hasOwnProperty.call(FILE_ERROR_TEXTS, code) ? FILE_ERROR_TEXTS[code] : errorText(code);
}

// ----------------------------------------------------------------- fingerprint

function b64bytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** SHA-256(sign_pub || kem_pub), first 10 bytes, upper hex, groups of 4
 *  ("4F2A 91C0 77DE B318 0A5C") — same as member_fingerprint in Rust. */
export async function fingerprintOf(signPubB64: string, kemPubB64: string): Promise<string> {
  const a = b64bytes(signPubB64);
  const b = b64bytes(kemPubB64);
  const buf = new Uint8Array(a.length + b.length);
  buf.set(a, 0);
  buf.set(b, a.length);
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", buf));
  const hex = Array.from(digest.slice(0, 10), (x) => x.toString(16).padStart(2, "0")).join("").toUpperCase();
  return hex.match(/.{4}/g)!.join(" ");
}

// ----------------------------------------------------------------- reordering

export interface DragItem {
  kind: "category" | "channel";
  id: string;
}

/** Target of a drop: the new parent and index, or null if the drop changes
 *  nothing. `categoryId` is null for a category move. `position` is the index
 *  in the target list with the dragged item already taken out — the same
 *  meaning as `position` in MoveCategory / MoveChannel on the server.
 *  A category dropped on a channel counts as dropped on that channel's
 *  category; a channel dropped on a category heading goes to its start
 *  (`after` false) or its end (`after` true). */
export function dropTarget(
  tree: TreeCategory[],
  dragged: DragItem,
  over: DragItem,
  after: boolean,
): { categoryId: string | null; position: number } | null {
  const catOf = (channelId: string) => tree.find((t) => t.channels.some((c) => c.id === channelId));

  if (dragged.kind === "category") {
    const overCat = over.kind === "category" ? tree.find((t) => t.category.id === over.id) : catOf(over.id);
    const from = tree.findIndex((t) => t.category.id === dragged.id);
    if (!overCat || from < 0) return null;
    const rest = tree.filter((t) => t.category.id !== dragged.id);
    const at = rest.indexOf(overCat);
    if (at < 0) return null; // dropped on itself or one of its own channels
    const position = at + (after ? 1 : 0);
    return position === from ? null : { categoryId: null, position };
  }

  const src = catOf(dragged.id);
  if (!src) return null;
  const from = src.channels.findIndex((c) => c.id === dragged.id);
  let dst: TreeCategory | undefined;
  let position: number;
  if (over.kind === "category") {
    dst = tree.find((t) => t.category.id === over.id);
    if (!dst) return null;
    position = after ? dst.channels.filter((c) => c.id !== dragged.id).length : 0;
  } else {
    if (over.id === dragged.id) return null;
    dst = catOf(over.id);
    if (!dst) return null;
    const rest = dst.channels.filter((c) => c.id !== dragged.id);
    position = rest.findIndex((c) => c.id === over.id) + (after ? 1 : 0);
  }
  if (dst === src && position === from) return null;
  return { categoryId: dst.category.id, position };
}

// --------------------------------------------------------------------- invites

/** `subraum://s/<host[:port]>/<code>[?fp=<cert_sha256>]` for a server view's
 *  url and pin. The result is checked by reading it back with
 *  `parseServerLink`: anything that would not give the same url, code and pin
 *  (an odd url, a code outside the link charset, a malformed pin) yields null
 *  rather than a link that joins somewhere else. */
export function inviteLink(url: string, code: string, certSha256: string | null): string | null {
  const m = /^wss?:\/\/([^/?#@\s]+)\/ws$/.exec(url);
  if (!m) return null;
  const fp = certSha256 === null ? null : certSha256.toLowerCase();
  const link = `subraum://s/${m[1]}/${code}${fp !== null ? `?fp=${fp}` : ""}`;
  const back = parseServerLink(link);
  if (!back || back.url !== url || back.invite !== code || back.certSha256 !== fp) return null;
  return link;
}

// ------------------------------------------------------------------------ funk

/** Members in a voice channel as the server lists them, sorted by name. */
export function occupantsOf(s: Snapshot, channelId: string): { member: Member; state: VoiceStateInfo }[] {
  const out: { member: Member; state: VoiceStateInfo }[] = [];
  for (const state of s.voice) {
    if (state.channel_id !== channelId) continue;
    const member = s.members.find((m) => m.user_id === state.user_id);
    if (member) out.push({ member, state });
  }
  return out.sort((a, b) => a.member.name.localeCompare(b.member.name));
}

/** What the encrypted mode promises, and what it does not: the keys go to
 *  the people this client shows; who that is, the server decides. */
export const E2E_SCOPE = "E2E für die angezeigten Teilnehmer. Der Server verwaltet die Teilnehmerliste und sieht Verbindungsdaten.";

export function modeNotice(e2e: boolean, byName: string): string {
  if (byName === "") {
    return e2e
      ? `Der verschlüsselte Modus wurde eingeschaltet. ${E2E_SCOPE}`
      : "Der verschlüsselte Modus wurde ausgeschaltet. Der Server kann diesen Kanal jetzt mithören.";
  }
  return e2e
    ? `${byName} hat den verschlüsselten Modus eingeschaltet. ${E2E_SCOPE}`
    : `${byName} hat den verschlüsselten Modus ausgeschaltet. Der Server kann diesen Kanal jetzt mithören.`;
}

/** Why my voice session ended; null for "left" (my own action). */
export function voiceLeftText(reason: string): string | null {
  switch (reason) {
    case "left":
      return null;
    case "channel-deleted":
      return "Der Kanal wurde gelöscht.";
    case "superseded":
      return "Du hast dich an einem anderen Gerät angemeldet.";
    case "reset":
      return "Der Kanal wurde neu gestartet. Bitte erneut betreten.";
    case "mode-changed":
      return "Der Modus des Kanals hat sich geändert. Bitte erneut betreten.";
    case "moved":
      return "Du wurdest in einen anderen Kanal verschoben.";
    case "no-access":
      return "Du hast keinen Zugang mehr zu diesem Kanal.";
    case "rules":
      return "Bitte stimme zuerst den Regeln zu.";
    default:
      return errorText(reason);
  }
}

/** UI state of my own voice session. */
export interface Funk {
  serverId: string;
  channelId: string;
  state: "joining" | "in" | "interrupted";
  udp: boolean | null;
  speaking: Record<string, true>;
  keyMissing: Record<string, true>;
  lossBad: boolean;
  /** The mode the voice core really uses; null = not known yet. */
  e2e: boolean | null;
  /** Newest last, at most NOTICES_MAX. */
  notices: string[];
  /** Who my client treats as in my channel (`peer` events); in the
   *  encrypted mode the recipients of my sender key. Never myself. */
  peers: Record<string, true>;
  /** My whisper targets by slot (1..=8 lists, 9 the command circle), as
   *  the voice core reports them. `held: null` = gets my keys; otherwise
   *  the server named it but it is held back, with the reason code. */
  targets: Record<number, FunkTarget>;
  /** Who whispers to me right now, or would if I had the key. */
  whispers: FunkWhisper[];
  /** The commander status could not be taken again after a reconnect. */
  commanderLost: "taken" | "refused" | null;
  /** What the voice core last reported about its send lock ("Nur E2E
   *  senden"); null: nothing yet for this session. */
  locked: boolean | null;
  /** Members the voice core holds back because they do not show the
   *  fingerprint I expect, as it last reported them. */
  distrusted: string[];
}

export interface FunkRecipient {
  userId: string;
  kind: WhisperKind;
  held: string | null;
}

export interface FunkTarget {
  recipients: FunkRecipient[];
  /** Listed channels left out whole because of a recipient limit. */
  dropped: string[];
}

export interface FunkWhisper {
  userId: string;
  kind: WhisperKind;
  /** A frame of it opened recently. */
  active: boolean;
  keyMissing: boolean;
}

export type FunkAction =
  | { t: "join"; serverId: string; channelId: string }
  | { t: "join_failed" }
  /** `sg_voice_join` for this channel resolved: I am in, whatever the state
   *  was meanwhile. */
  | { t: "commit"; serverId: string; channelId: string }
  /** A reloaded webview found the shell still in this session
   *  (`sg_voice_current`). */
  | { t: "restore"; serverId: string; channelId: string; e2e: boolean | null; udp: boolean | null }
  | { t: "voice"; serverId: string; ev: VoiceEvent }
  | { t: "removed"; serverId: string }
  /** The user closed the notice at `index` of `notices`. */
  | { t: "dismiss_notice"; index: number }
  | { t: "dismiss_commander_lost" }
  /** `sg_voice_allow_standard` succeeded: the core sends into the channel. */
  | { t: "standard_allowed" }
  /** `sg_voice_set_trust` was answered: who the core holds back. */
  | { t: "trust_ack"; distrusted: string[] };

const NOTICES_MAX = 5;

function withFlag(rec: Record<string, true>, id: string, on: boolean): Record<string, true> {
  if (on === (id in rec)) return rec;
  if (on) return { ...rec, [id]: true };
  const { [id]: _gone, ...rest } = rec;
  return rest;
}

export function funkReducer(f: Funk | null, a: FunkAction, names: (userId: string) => string): Funk | null {
  switch (a.t) {
    case "join":
      return {
        serverId: a.serverId, channelId: a.channelId, state: "joining", udp: null,
        speaking: {}, keyMissing: {}, lossBad: false, e2e: null, notices: [], peers: {},
        ...NO_WHISPER,
      };
    case "join_failed":
      return null;
    case "commit": {
      // The `joined` event may beat the join call's resolution; it was kept on
      // the joining state (same server and channel only).
      const kept = f && f.state === "joining" && f.serverId === a.serverId && f.channelId === a.channelId ? f : null;
      return {
        serverId: a.serverId, channelId: a.channelId, state: "in", udp: null,
        speaking: {}, keyMissing: {}, lossBad: false, e2e: kept ? kept.e2e : null, notices: kept ? kept.notices : [],
        peers: kept ? kept.peers : {},
        targets: kept ? kept.targets : {}, whispers: kept ? kept.whispers : [], commanderLost: kept ? kept.commanderLost : null,
        locked: kept ? kept.locked : null, distrusted: kept ? kept.distrusted : [],
      };
    }
    case "restore":
      return {
        serverId: a.serverId, channelId: a.channelId, state: "in", udp: a.udp,
        speaking: {}, keyMissing: {}, lossBad: false, e2e: a.e2e, notices: [], peers: {},
        ...NO_WHISPER,
      };
    case "removed":
      return f && f.serverId === a.serverId ? null : f;
    case "dismiss_notice":
      if (!f || a.index < 0 || a.index >= f.notices.length) return f;
      return { ...f, notices: f.notices.filter((_, i) => i !== a.index) };
    case "dismiss_commander_lost":
      return f && f.commanderLost !== null ? { ...f, commanderLost: null } : f;
    case "standard_allowed":
      return f && f.locked !== false ? { ...f, locked: false } : f;
    case "trust_ack":
      return f ? { ...f, distrusted: a.distrusted } : f;
    case "voice": {
      if (!f || f.serverId !== a.serverId) return f;
      // Events carry no session identity: while a join is on its way they may
      // still belong to the session being left, so all are dropped; "commit"
      // starts the new session from a clean state.
      if (f.state === "joining") {
        // Kept: the target channel's `joined` (its mode) and, once that was
        // kept (e2e known), its `mode_changed` and `peer` events (a core
        // emits them only after `joined`; earlier ones belong to an older
        // session). All else drops.
        const e = a.ev;
        if (e.t === "joined" && e.channel_id === f.channelId) return { ...f, e2e: e.e2e, peers: {}, ...NO_WHISPER };
        if (e.t === "peer" && f.e2e !== null) return { ...f, peers: withFlag(f.peers, e.user_id, e.on) };
        // The new session's whisper events come after its `joined` too.
        if ((e.t === "target" || e.t === "whisper" || e.t === "whisper_key_missing" || e.t === "commander_lost") && f.e2e !== null) {
          return whisperEvent(f, e);
        }
        // So do its lock and its trust report.
        if (e.t === "channel_lock" && f.e2e !== null) return { ...f, locked: e.locked };
        if (e.t === "trust" && f.e2e !== null) return { ...f, distrusted: e.distrusted };
        if (e.t === "mode_changed" && e.channel_id === f.channelId && f.e2e !== null) {
          return {
            ...f,
            e2e: e.e2e,
            notices: [...f.notices, modeNotice(e.e2e, e.by === "" ? "" : names(e.by).trim())].slice(-NOTICES_MAX),
          };
        }
        return f;
      }
      const ev = a.ev;
      switch (ev.t) {
        case "joined":
          // A new core: its `peer` events follow and rebuild the set.
          // The lists are announced again by the new session; its `target`
          // events rebuild what they reach. A `commander_lost` belongs to
          // the rejoin and arrives after this.
          // A new core reports its lock itself, right after this.
          return { ...f, state: "in", channelId: ev.channel_id, speaking: {}, keyMissing: {}, e2e: ev.e2e, peers: {}, targets: {}, whispers: [], locked: null };
        case "left":
          return null;
        case "interrupted":
          return { ...f, state: "interrupted", speaking: {}, e2e: null, udp: null, lossBad: false, peers: {}, targets: {}, whispers: [], locked: null };
        case "target":
        case "whisper":
        case "whisper_key_missing":
        case "commander_lost":
          return whisperEvent(f, ev);
        case "channel_lock":
          return { ...f, locked: ev.locked };
        case "trust":
          return { ...f, distrusted: ev.distrusted };
        case "transport":
          return { ...f, udp: ev.udp };
        case "speaking":
          return { ...f, speaking: withFlag(f.speaking, ev.user_id, ev.on) };
        case "key_missing":
          return { ...f, keyMissing: withFlag(f.keyMissing, ev.user_id, ev.missing) };
        case "loss":
          return { ...f, lossBad: ev.bad };
        case "peer":
          return { ...f, peers: withFlag(f.peers, ev.user_id, ev.on) };
        case "mode_changed":
          if (ev.channel_id !== f.channelId) return f;
          return {
            ...f,
            e2e: ev.e2e,
            notices: [...f.notices, modeNotice(ev.e2e, ev.by === "" ? "" : names(ev.by).trim())].slice(-NOTICES_MAX),
          };
        default: {
          const _never: never = ev;
          return _never;
        }
      }
    }
    default: {
      const _never: never = a;
      return _never;
    }
  }
}

const NO_WHISPER: Pick<Funk, "targets" | "whispers" | "commanderLost" | "locked" | "distrusted"> = {
  targets: {}, whispers: [], commanderLost: null, locked: null, distrusted: [],
};

type WhisperEvent = Extract<VoiceEvent, { t: "target" | "whisper" | "whisper_key_missing" | "commander_lost" }>;

function whisperEvent(f: Funk, ev: WhisperEvent): Funk {
  switch (ev.t) {
    case "target": {
      const recipients = ev.recipients.map((r) => ({ userId: r.user_id, kind: r.kind, held: r.held }));
      return { ...f, targets: { ...f.targets, [ev.slot]: { recipients, dropped: ev.dropped } } };
    }
    case "whisper":
    case "whisper_key_missing": {
      const old = f.whispers.find((w) => w.userId === ev.user_id && w.kind === ev.kind);
      const next: FunkWhisper = {
        userId: ev.user_id,
        kind: ev.kind,
        active: ev.t === "whisper" ? ev.on : (old?.active ?? false),
        keyMissing: ev.t === "whisper_key_missing" ? ev.missing : (old?.keyMissing ?? false),
      };
      // A frame that opens means the key is there.
      if (ev.t === "whisper" && ev.on) next.keyMissing = false;
      const rest = f.whispers.filter((w) => w !== old);
      return { ...f, whispers: next.active || next.keyMissing ? [...rest, next] : rest };
    }
    case "commander_lost":
      return { ...f, commanderLost: ev.taken ? "taken" : "refused" };
  }
}

// ------------------------------------------------------------ whisper lists

export const WHISPER_LISTS_MAX = 8;
export const LIST_CHANNELS_MAX = 32;
export const LIST_USERS_MAX = 64;
export const WHISPER_NAME_MAX = 32;
/** Slot of the command circle (lists are 1..=8). */
export const COMMAND_SLOT = 9;
/** localStorage key of the commander key code (one for all servers). */
export const CMD_KEY_STORAGE = "sa.sg.cmdkey";

/** localStorage key of a server's whisper lists. */
export function whisperListsKey(serverId: string): string {
  return `sa.sg.whisper.${serverId}`;
}

/** A whisper list as the user made it. Stored locally; the server only ever
 *  sees slot, channels and persons. */
export interface WhisperList {
  /** 1..=8, unique. */
  slot: number;
  name: string;
  channels: string[];
  users: string[];
  /** user id -> the member's fingerprint when it was chosen for this list.
   *  The display name only helps choosing; who a list means is fixed by
   *  this fingerprint. A list from before the pins has none for a user. */
  pins: Record<string, string>;
  /** Key code of its talk key, or null. */
  key: string | null;
}

function cleanIds(raw: unknown, max: number): string[] | null {
  if (!Array.isArray(raw)) return null;
  const out: string[] = [];
  for (const x of raw) {
    if (typeof x !== "string" || x === "" || x.length > 64) return null;
    if (!out.includes(x)) out.push(x);
  }
  return out.length <= max ? out : null;
}

/** A well-formed list from stored or edited data, or null. The name is
 *  trimmed and capped; ids are deduplicated. */
export function cleanWhisperList(raw: unknown): WhisperList | null {
  if (typeof raw !== "object" || raw === null) return null;
  const r = raw as Record<string, unknown>;
  const slot = r.slot;
  if (typeof slot !== "number" || !Number.isInteger(slot) || slot < 1 || slot > WHISPER_LISTS_MAX) return null;
  if (typeof r.name !== "string") return null;
  const name = r.name.trim().slice(0, WHISPER_NAME_MAX).trim();
  if (name === "") return null;
  const channels = cleanIds(r.channels, LIST_CHANNELS_MAX);
  const users = cleanIds(r.users, LIST_USERS_MAX);
  if (!channels || !users) return null;
  const key = typeof r.key === "string" && r.key !== "" && r.key.length <= 64 ? r.key : null;
  const pins: Record<string, string> = {};
  if (typeof r.pins === "object" && r.pins !== null && !Array.isArray(r.pins)) {
    for (const id of users) {
      const fp = (r.pins as Record<string, unknown>)[id];
      if (typeof fp === "string" && fp !== "" && fp.length <= 64) pins[id] = fp;
    }
  }
  return { slot, name, channels, users, pins, key };
}

/** The lists stored under `whisperListsKey`: malformed entries are dropped,
 *  the first list of a slot wins, sorted by slot. */
export function loadWhisperLists(raw: string | null): WhisperList[] {
  if (raw === null) return [];
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  const out: WhisperList[] = [];
  for (const x of parsed) {
    const l = cleanWhisperList(x);
    if (l && !out.some((o) => o.slot === l.slot)) out.push(l);
  }
  return out.sort((a, b) => a.slot - b.slot).slice(0, WHISPER_LISTS_MAX);
}

/** The lowest free slot, or null when all eight are taken. */
export function freeSlot(lists: WhisperList[]): number | null {
  for (let s = 1; s <= WHISPER_LISTS_MAX; s++) {
    if (!lists.some((l) => l.slot === s)) return s;
  }
  return null;
}

/** The lists as the shell takes them: without the local parts. */
export function listsForShell(lists: WhisperList[]): { slot: number; channels: string[]; users: string[] }[] {
  return lists.map((l) => ({ slot: l.slot, channels: l.channels, users: l.users }));
}

/** What `sg_voice_set_trust` takes besides the server and a revision: the
 *  lists and, in one piece with them, every fingerprint I expect: the one
 *  each person of a list was chosen with and the one I confirmed a contact
 *  with. The voice core compares them with the member list it holds itself;
 *  nothing here says who is trusted. Sorted, so equal setups are equal. */
export function trustForShell(
  lists: WhisperList[],
  confirmed: Confirmed,
): { lists: ReturnType<typeof listsForShell>; expected: { user: string; fingerprint: string }[] } {
  const seen = new Set<string>();
  const expected: { user: string; fingerprint: string }[] = [];
  const add = (user: string, stored: string) => {
    // A stored value that is no fingerprint must not make the member
    // trusted, and must not make the shell refuse the whole setup: it is
    // sent as one that matches nobody.
    const fingerprint = /^[0-9A-Fa-f ]{1,64}$/.test(stored) && /[0-9A-Fa-f]/.test(stored) ? stored : "00";
    const k = `${user}\n${fingerprint}`;
    if (seen.has(k)) return;
    seen.add(k);
    expected.push({ user, fingerprint });
  };
  for (const l of lists) {
    for (const id of l.users) {
      const pin = l.pins[id];
      if (pin !== undefined) add(id, pin);
    }
  }
  for (const id of Object.keys(confirmed)) add(id, confirmed[id]);
  expected.sort((a, b) => (a.user === b.user ? a.fingerprint.localeCompare(b.fingerprint) : a.user < b.user ? -1 : 1));
  return { lists: listsForShell(lists), expected };
}

/** A revision for the next hand-over of the whisper setup: always above
 *  `last`, and above every earlier run of the app (the shell outlives a
 *  reloaded webview and refuses what is not newer). */
export function nextTrustRev(last: number, now: number): number {
  return Math.max(last + 1, Math.floor(now));
}

/** Whisper keys and buttons work only while the core has confirmed the
 *  setup the UI shows. */
export const TRUST_PENDING_TEXT = "Deine Flüsterlisten werden übergeben. Flüstern ist so lange gesperrt.";
export const TRUST_FAILED_TEXT =
  "Deine Flüsterlisten konnten nicht an den Funk übergeben werden. Flüstern ist gesperrt, bis das gelingt.";

export interface ListEntry {
  id: string;
  name: string;
  /** The channel or member no longer exists on this server. */
  gone: boolean;
}

export const GONE_TAG = "gibt es nicht mehr";

/** A list's entries with their current names; what no longer exists is
 *  kept and marked, so the user sees why it reaches nobody. */
export function listEntries(s: Pick<Snapshot, "channels" | "members">, list: WhisperList): { channels: ListEntry[]; users: ListEntry[] } {
  const channels = list.channels.map((id) => {
    const c = s.channels.find((x) => x.id === id && x.kind === "voice");
    return { id, name: c ? c.name : shortId(id), gone: !c };
  });
  const users = list.users.map((id) => {
    const m = s.members.find((x) => x.user_id === id);
    return { id, name: m ? m.name : shortId(id), gone: !m };
  });
  return { channels, users };
}

/** The label of what already uses key `code`, or null if it is free:
 *  another list, the commander key, or one of the app's other bindings.
 *  `exceptSlot` is the list being edited; pass `COMMAND_SLOT` while
 *  choosing the commander key. */
export function whisperKeyClash(
  lists: WhisperList[],
  cmdKey: string | null,
  bindings: { label: string; code: string | null }[],
  code: string,
  exceptSlot: number | null,
): string | null {
  const other = lists.find((l) => l.key === code && l.slot !== exceptSlot);
  if (other) return `Flüsterliste „${other.name}“`;
  if (cmdKey === code && exceptSlot !== COMMAND_SLOT) return "Führungskreis";
  const b = bindings.find((x) => x.code === code);
  return b ? b.label : null;
}

/** The talk keys the shell watches for server voice: one per list with a
 *  key, and the commander key while I am commander. */
export function funkTalkKeys(lists: WhisperList[], cmdKey: string | null, isCommander: boolean): { id: string; code: string }[] {
  const out: { id: string; code: string }[] = [];
  for (const l of lists) {
    if (l.key !== null) out.push({ id: `w:${l.slot}`, code: l.key });
  }
  if (isCommander && cmdKey !== null && cmdKey !== "") out.push({ id: "cmd", code: cmdKey });
  return out;
}

/** The slot a server-voice talk id names (`w:3` → 3, `cmd` → 9), or null. */
export function talkIdSlot(id: string): number | null {
  if (id === "cmd") return COMMAND_SLOT;
  const m = /^w:([1-8])$/.exec(id);
  return m ? Number(m[1]) : null;
}

// ------------------------------------------------- whisper targets and texts

/** How many people a target reaches right now (held-back ones do not count). */
export function targetCount(f: Funk | null, slot: number): number {
  return f?.targets[slot]?.recipients.filter((r) => r.held === null).length ?? 0;
}

/** Whether the channel list shows `userId` as a commander. */
export function isCommander(s: Pick<Snapshot, "voice">, userId: string): boolean {
  return s.voice.some((v) => v.user_id === userId && v.commander);
}

/** Recipients the server named that my own list does not explain: neither
 *  a listed person nor, per the channel list, in a listed channel. They are
 *  shown with `UNLISTED_TAG`. (The voice core holds them back as well.) */
export function unexpectedRecipients(s: Pick<Snapshot, "voice">, list: Pick<WhisperList, "channels" | "users">, recipients: FunkRecipient[]): string[] {
  return recipients
    .filter((r) => {
      if (list.users.includes(r.userId)) return false;
      const st = s.voice.find((v) => v.user_id === r.userId);
      return !(st && list.channels.includes(st.channel_id));
    })
    .map((r) => r.userId);
}

/** Why a recipient is held back, for the editor's recipient list. */
export function heldText(code: string): string {
  switch (code) {
    case "unusable":
      return "nicht freigegeben: Schlüssel nicht prüfbar";
    case "no-view":
      return "nicht freigegeben: Kanalliste noch nicht geladen";
    case "not-commander":
      return "nicht freigegeben: laut Kanalliste kein Commander deiner Kategorie";
    case "changed":
      return "nicht freigegeben: Fingerabdruck hat sich seit deiner Bestätigung geändert";
    case "no-trust":
      return "nicht freigegeben: deine Flüsterlisten sind noch nicht bestätigt";
    default:
      return "nicht freigegeben: vom Server genannt, aber nicht in deiner Liste";
  }
}

/** Shown where a list has channels, and for the command circle. */
export const SERVER_DECIDES = "Wer in einem Kanal ist und wer Commander ist, bestimmt der Server.";

export const WHISPER_FOOTER = "Flüstern kann der Server nicht mithören. Er sieht, wer wem flüstert.";

export const NOBODY_REACHABLE = "niemand erreichbar";

export const COMMAND_CIRCLE = "Führungskreis";

/** How a whisper reaches me, in the line about who whispers to me. */
function kindWord(kind: WhisperKind): string {
  return kind === "direct" ? "an dich" : kind === "announce" ? "Durchsage" : COMMAND_CIRCLE;
}

/** How one of my own targets reaches a recipient, in the editor's list. */
export function recipientKindWord(kind: WhisperKind): string {
  return kind === "direct" ? "als Person" : kind === "announce" ? "Durchsage" : COMMAND_CIRCLE;
}

export const HOLD_TIP = "Halten zum Flüstern. Dein eigener Kanal hört dich dabei nicht.";

/** The tooltip of a whisper button: who hears it right now, by name, the
 *  first few and how many more. Names are for reading only: who gets a key
 *  is decided by id and pinned fingerprint in the voice core. */
export function holdTip(names: string[], max = 6): string {
  if (names.length === 0) return HOLD_TIP;
  const shown = names.slice(0, max).join(", ");
  const more = names.length > max ? ` und ${names.length - max} weitere` : "";
  return `${HOLD_TIP} Es hört dich: ${shown}${more}.`;
}

/** The members a target reaches right now (held-back ones do not count). */
export function targetUsers(f: Funk | null, slot: number): string[] {
  return f?.targets[slot]?.recipients.filter((r) => r.held === null).map((r) => r.userId) ?? [];
}

/** One line per person whispering to me: `◂ Anna · direkt`. */
export function whisperLine(name: string, kind: WhisperKind, keyMissing: boolean): string {
  return `◂ ${name} · ${keyMissing ? "Schlüssel fehlt" : kindWord(kind)}`;
}

/** What the bar says while I send. `target` 0 = my own channel. */
export function sendingLabel(target: number, lists: Pick<WhisperList, "slot" | "name">[]): string {
  if (target === 0) return "SENDET";
  if (target === COMMAND_SLOT) return `SENDET an ${COMMAND_CIRCLE}`;
  const l = lists.find((x) => x.slot === target);
  return l ? `SENDET an ${l.name}` : "SENDET";
}

/** Tooltips of the mode marks of a voice channel. They speak of this
 *  channel's voice only; whispering and text have their own sentences. */
export const E2E_MARK_TIP = "Verschlüsselter Modus: Der Server kann die Sprache in diesem Kanal nicht mithören. Er sieht, wer im Kanal ist und wer wann sendet.";
export const STANDARD_MARK_TIP = "Standard-Modus: Der Server kann die Sprache in diesem Kanal mithören.";

export const TALK_MUTED_BY_MOD = "Stumm (Moderation)";

/** What the talk button of the Funk bar says. A member a moderator muted
 *  is heard by nobody, whatever its key does: the button says so and never
 *  claims to send. */
export function talkLabel(s: { serverMuted: boolean; latched: boolean; live: boolean }): string {
  if (s.serverMuted) return TALK_MUTED_BY_MOD;
  return s.latched ? "DAUERSENDEN" : s.live ? "SENDET" : "Sprechen";
}

export function droppedNotice(channelName: string): string {
  return `Kanal ${channelName} zu groß, nicht erreicht`;
}

/** What the bar says once when the commander status could not be restored. */
export function commanderLostText(why: "taken" | "refused"): string {
  return why === "taken"
    ? "Du bist nicht mehr Commander: Der Kanal hat inzwischen einen anderen."
    : "Du bist nicht mehr Commander: Nach der Unterbrechung ließ sich der Status nicht wieder übernehmen.";
}

export interface CommanderItem {
  label: "Commander werden" | "Commander abgeben" | "Zum Commander machen" | "Commander entziehen";
  userId: string;
  on: boolean;
}

/** The commander entries of `target`'s context menu that apply to me:
 *  for myself take (with `CHANNEL_COMMANDER`, in voice) or give up (always,
 *  while I hold it); for others appoint or remove (with
 *  `MANAGE_COMMANDERS`, while they are in voice). */
export function commanderItems(perms: number, me: string, target: string, s: Pick<Snapshot, "voice">): CommanderItem[] {
  const st = s.voice.find((v) => v.user_id === target);
  if (!st) return [];
  if (target === me) {
    if (st.commander) return [{ label: "Commander abgeben", userId: me, on: false }];
    return perms & PERM.CHANNEL_COMMANDER ? [{ label: "Commander werden", userId: me, on: true }] : [];
  }
  if (!(perms & PERM.MANAGE_COMMANDERS)) return [];
  return st.commander
    ? [{ label: "Commander entziehen", userId: target, on: false }]
    : [{ label: "Zum Commander machen", userId: target, on: true }];
}

/** The block entry of a person's context menu; null for myself. */
export function blockItem(blocks: string[], me: string, userId: string): { label: string; on: boolean } | null {
  if (userId === me) return null;
  return blocks.includes(userId) ? { label: "Flüstern wieder erlauben", on: false } : { label: "Flüstern blockieren", on: true };
}

// ------------------------------------------------------- confirmed contacts

/** localStorage key of the fingerprints I confirmed on a server. */
export function confirmedKey(serverId: string): string {
  return `sa.sg.confirmed.${serverId}`;
}

/** user id -> the fingerprint I confirmed for that member (compared out of
 *  band). Kept on this device only. */
export type Confirmed = Record<string, string>;

export function loadConfirmed(raw: string | null): Confirmed {
  if (raw === null) return {};
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return {};
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) return {};
  const out: Confirmed = {};
  for (const [k, v] of Object.entries(parsed as Record<string, unknown>)) {
    if (k !== "" && k.length <= 64 && typeof v === "string" && v !== "" && v.length <= 128) out[k] = v;
  }
  return out;
}

/** `unknown`: never confirmed. `confirmed`: the member shows the
 *  fingerprint I confirmed. `changed`: it shows another one. `checking`:
 *  confirmed once, and the current fingerprint is not computed yet. */
export type Trust = "unknown" | "confirmed" | "changed" | "checking";

/** `current`: the member's fingerprint as computed from the keys the server
 *  shows now; null while that is not known. */
export function trustOf(confirmed: Confirmed, userId: string, current: string | null): Trust {
  const was = Object.prototype.hasOwnProperty.call(confirmed, userId) ? confirmed[userId] : undefined;
  if (was === undefined) return "unknown";
  if (current === null) return "checking";
  return was === current ? "confirmed" : "changed";
}

/** The members that get no whisper key: confirmed once and not (yet) shown
 *  with that fingerprint. Never confirmed members are not in it. */
export function distrustedUsers(confirmed: Confirmed, current: (userId: string) => string | null): string[] {
  return Object.keys(confirmed)
    .filter((id) => {
      const t = trustOf(confirmed, id, current(id));
      return t === "changed" || t === "checking";
    })
    .sort();
}

export const TRUST_BADGE: Record<Trust, string | null> = {
  unknown: null,
  confirmed: "BESTÄTIGT",
  changed: "GEÄNDERT",
  checking: null,
};

/** The fingerprint entry of a member's menu; `confirm: false` forgets it. */
export function trustItem(t: Trust): { label: string; confirm: boolean }[] {
  switch (t) {
    case "unknown":
      return [{ label: "Fingerabdruck bestätigen", confirm: true }];
    case "confirmed":
      return [{ label: "Bestätigung aufheben", confirm: false }];
    case "changed":
      return [
        { label: "Neuen Fingerabdruck bestätigen", confirm: true },
        { label: "Bestätigung aufheben", confirm: false },
      ];
    case "checking":
      return [];
  }
}

export const TRUST_CHANGED_TEXT =
  "Der Fingerabdruck dieses Mitglieds ist nicht mehr der, den du bestätigt hast. Es bekommt keine Flüster-Schlüssel, bis du den neuen bestätigst.";

// ------------------------------------------------------------- "Nur E2E senden"

/** localStorage key of the per-server switch "Nur E2E senden". */
export function e2eOnlyKey(serverId: string): string {
  return `sa.sg.e2eonly.${serverId}`;
}

/** Whether "Nur E2E senden" is on for `serverId` (stored per server). */
export function readE2eOnly(serverId: string): boolean {
  try {
    return localStorage.getItem(e2eOnlyKey(serverId)) === "1";
  } catch {
    return false;
  }
}

/** With "Nur E2E senden" on: whether sending into my channel is blocked.
 *  The voice core decides and enforces that (`f.locked`, from its
 *  `channel_lock` events); this is what the bar shows. Before the core's
 *  first report for a session (while joining, after an interruption, after
 *  a reloaded webview) the channel counts as blocked unless it is known to
 *  run in the encrypted mode. An agreement lives in the core, for one
 *  session and one mode. */
export function standardBlocked(f: Funk | null, e2eOnly: boolean): boolean {
  if (!f || !e2eOnly) return false;
  if (f.e2e === true) return false;
  return f.locked !== false;
}

export const STANDARD_BLOCKED_TEXT =
  "Dieser Kanal läuft im Standard-Modus: Der Server kann mithören. „Nur E2E senden“ ist an, deshalb sendest du hier nicht.";

/** Transport word for the "Im Funk" bar. */
export function funkStatusLabel(f: Funk): "UDP" | "Rückfall" | "Verbinde…" | "Unterbrochen" {
  if (f.state === "interrupted") return "Unterbrochen";
  if (f.state === "joining" || f.udp === null) return "Verbinde…";
  return f.udp ? "UDP" : "Rückfall";
}

/** The mode toggle in a voice channel's menu; null without
 *  MANAGE_VOICE_ENCRYPTION or for a text/forum channel. `on` is what the
 *  request sends, `checked` the current mode. */
export function encryptionItem(perms: number, ch: Channel): { label: string; on: boolean; checked: boolean } | null {
  if (ch.kind !== "voice" || (perms & PERM.MANAGE_VOICE_ENCRYPTION) === 0) return null;
  return ch.e2e
    ? { label: "Verschlüsselten Modus ausschalten", on: false, checked: true }
    : { label: "Verschlüsselten Modus einschalten", on: true, checked: false };
}

/** Tag of a key recipient the server does not list in my channel. */
export const UNLISTED_TAG = "nicht in der Kanalliste";

/** The mark of a member a moderator muted, in the channel tree. */
export const SERVER_MUTED_TAG = "vom Moderator stumm";
/** The line in the Funk bar of a member a moderator muted. */
export const SERVER_MUTED_TEXT = "Du wurdest von einem Moderator stummgeschaltet. Niemand hört dich, bis ein Moderator das aufhebt.";

/** Whether a moderator muted `userId` (the member list knows it also for
 *  someone who is not in voice). */
export function isServerMuted(s: Snapshot, userId: string): boolean {
  return s.members.some((m) => m.user_id === userId && m.server_muted) || s.voice.some((v) => v.user_id === userId && v.server_muted);
}

/** State words after an occupant's name (the speaking mark is separate).
 *  `state` is null for someone only my client has in the channel;
 *  `unlisted` = the server does not list them in my channel (`unlistedPeers`),
 *  shown at once: only the bar notice waits for the grace (`longHidden`). */
export function occupantTags(state: VoiceStateInfo | null, keyMissing: boolean, unlisted = false): string[] {
  const out: string[] = [];
  if (state?.server_muted) out.push(SERVER_MUTED_TAG);
  if (state?.muted) out.push("Mikro aus");
  if (state?.deafened) out.push("Ton aus");
  if (keyMissing) out.push("Schlüssel fehlt");
  if (unlisted) out.push(UNLISTED_TAG);
  return out;
}

/** One line under a voice channel. `member` is null for a user the snapshot
 *  does not know; `state` is null for someone only in my client's peer set. */
export interface Occupant {
  userId: string;
  member: Member | null;
  state: VoiceStateInfo | null;
}

/** Occupants of a voice channel: the server's list (`occupantsOf`), plus,
 *  for my own channel (`peers` = my session's peer set, else null), everyone
 *  my client treats as in it that the list does not show. A server can hide
 *  someone from the list; it cannot hide them from this. Listed members by
 *  name first, then the others by name (unknown users by id). */
export function channelOccupants(s: Snapshot, channelId: string, peers: Record<string, true> | null): Occupant[] {
  const out: Occupant[] = occupantsOf(s, channelId).map(({ member, state }) => ({ userId: member.user_id, member, state }));
  const extra: Occupant[] = [];
  for (const userId of unlistedPeers(s, channelId, peers ?? {})) {
    if (out.some((o) => o.userId === userId)) continue;
    extra.push({ userId, member: s.members.find((m) => m.user_id === userId) ?? null, state: null });
  }
  const key = (o: Occupant) => o.member?.name ?? o.userId;
  extra.sort((a, b) => (a.member === null ? 1 : 0) - (b.member === null ? 1 : 0) || key(a).localeCompare(key(b)));
  return [...out, ...extra];
}

/** My peers the server does not list in `channelId`, sorted by id. */
export function unlistedPeers(s: Snapshot, channelId: string, peers: Record<string, true>): string[] {
  const listed = new Set(s.voice.filter((v) => v.channel_id === channelId).map((v) => v.user_id));
  return Object.keys(peers)
    .filter((id) => !listed.has(id))
    .sort();
}

/** First 8 characters of an id, for a user the snapshot does not name. */
export function shortId(id: string): string {
  return id.slice(0, 8);
}

/** How long a peer may be missing from the server's list before it is
 *  flagged: at a normal join the peer announcement arrives a moment before
 *  the channel-state broadcast. */
export const UNLISTED_GRACE_MS = 2000;

/** When each currently unlisted peer (`ids`) was first seen unlisted: the
 *  earlier time is kept for those still unlisted, `now` for new ones,
 *  everyone else is forgotten. */
export function trackSince(prev: Record<string, number>, ids: string[], now: number): Record<string, number> {
  const out: Record<string, number> = {};
  for (const id of ids) out[id] = prev[id] ?? now;
  return out;
}

/** Those of `ids` that have been unlisted for more than UNLISTED_GRACE_MS. */
export function longHidden(since: Record<string, number>, ids: string[], now: number): string[] {
  return ids.filter((id) => id in since && now - since[id] > UNLISTED_GRACE_MS);
}

/** Milliseconds until the next of `ids` passes the grace, null if none waits. */
export function nextHiddenDue(since: Record<string, number>, ids: string[], now: number): number | null {
  let next: number | null = null;
  for (const id of ids) {
    if (!(id in since)) continue;
    const wait = since[id] + UNLISTED_GRACE_MS + 1 - now;
    if (wait > 0 && (next === null || wait < next)) next = wait;
  }
  return next;
}

/** Bar warning for `n` peers the server does not show in my channel; null
 *  for none. `e2e` = my session really runs encrypted (`funk.e2e`). */
export function unlistedNotice(n: number, e2e: boolean | null): string | null {
  if (n <= 0) return null;
  if (e2e === true) {
    return n === 1
      ? "Dein Client sendet Schlüssel an einen Teilnehmer, den der Server nicht im Kanal anzeigt."
      : `Dein Client sendet Schlüssel an ${n} Teilnehmer, die der Server nicht im Kanal anzeigt.`;
  }
  return n === 1
    ? "Dein Client führt einen Teilnehmer im Kanal, den der Server nicht anzeigt."
    : `Dein Client führt ${n} Teilnehmer im Kanal, die der Server nicht anzeigt.`;
}

/** What `sg_voice_current` returns: the shell's running Funk session. */
export interface VoiceCurrent {
  server_id: string;
  channel_id: string;
  e2e: boolean | null;
  udp: boolean | null;
}

/** The shell does not (or no longer) run the session `serverId`/`channelId`. */
export function voiceCurrentGone(cur: VoiceCurrent | null, serverId: string, channelId: string): boolean {
  return cur === null || cur.server_id !== serverId || cur.channel_id !== channelId;
}

/** Log line for a failed mesh connect: the shell's `funk-active` refusal is
 *  explained, every other failure reads as before (`String(e)`). */
export function meshConnectErrorText(e: unknown): string {
  return e === "funk-active" ? errorText("funk-active") : String(e);
}

/** Whether a change of my voice session must stop transmitting: it ended,
 *  moved to another channel or server, or was interrupted. */
export function funkEndsTransmit(prev: Funk | null, next: Funk | null): boolean {
  if (!prev) return false;
  if (!next) return true;
  if (next.serverId !== prev.serverId || next.channelId !== prev.channelId) return true;
  return next.state === "interrupted" && prev.state !== "interrupted";
}

/** Mismatch hint between the mode my voice core reports and the snapshot's
 *  channel flag; null when unknown or equal. */
export function modeMismatchText(funkE2e: boolean | null, channelE2e: boolean | undefined): string | null {
  if (funkE2e === null || channelE2e === undefined || funkE2e === channelE2e) return null;
  return `Anzeige und tatsächlicher Modus weichen ab. Maßgeblich ist: ${funkE2e ? "verschlüsselter Modus" : "Standard, Server kann mithören"}`;
}

/** Footer of a server view; `inE2e` = my voice session on this server really
 *  runs in the encrypted mode (`funk.e2e === true`). */
export function encFooterText(inE2e: boolean): string {
  return inE2e
    ? `Funk in diesem Kanal: ${E2E_SCOPE} · Text für Serverbetreiber lesbar`
    : "Funk Standard: Server kann mithören · E2E-Kanäle: Server kann nicht mithören · Text für Serverbetreiber lesbar";
}

/** My voice session on `serverId` really runs in the encrypted mode, as
 *  reported by the voice core (never the snapshot flag). */
export function funkInE2e(f: Funk | null, serverId: string): boolean {
  return f !== null && f.serverId === serverId && f.e2e === true;
}

/** localStorage key of one person's Funk volume on one server. */
export function peerVolKey(serverId: string, userId: string): string {
  return `sa.sgvol.${serverId}.${userId}`;
}

/** Percent, 0..=200 like the mesh roster slider; 100 for garbage. */
export function clampPeerVol(v: number): number {
  if (!Number.isFinite(v)) return 100;
  return Math.min(200, Math.max(0, Math.round(v)));
}

/** A stored volume, or null when none (or nothing readable) is stored. */
export function parsePeerVol(raw: string | null): number | null {
  if (raw === null) return null;
  const n = Number(raw);
  return raw.trim() === "" || !Number.isFinite(n) ? null : clampPeerVol(n);
}

// ---------------------------------------------------------- whisper modes

/** A whisper list has one of two modes: to persons ("group") or into
 *  channels ("room"). */
export type WhisperMode = "group" | "room";

// The words for whispering, the same everywhere (user decision 2026-12-25):
//   a list of persons  -> "An Personen"; who is whispered to reads "an dich"
//   a list of channels -> "Durchsage (in Kanäle)"; the listener reads
//                         "Durchsage"; the right is "Durchsagen in Kanäle machen"
//   the commanders' round -> "Führungskreis"; the role is "Commander"
// In the code the two list modes are still `group` and `room`.
export const WHISPER_MODE_LABEL: Record<WhisperMode, string> = { group: "An Personen", room: "Durchsage (in Kanäle)" };
export const WHISPER_MODE_HINT: Record<WhisperMode, string> = {
  group: "Von dir an einzelne Personen, egal in welchem Kanal sie sind.",
  room: "Von dir in einen oder mehrere Kanäle: Alle dort hören dich.",
};
/** True for every whisper, whatever its target. */
export const WHISPER_OWN_CHANNEL_NOTE = "Solange du flüsterst, hört dich dein eigener Kanal nicht. Hältst du mehrere Flüstertasten, gilt die zuletzt gedrückte.";

/** The mode a stored list is in. A list from before the modes may hold
 *  both; it counts as "room" only when it names no person. */
export function whisperMode(l: Pick<WhisperList, "channels" | "users">): WhisperMode {
  return l.channels.length > 0 && l.users.length === 0 ? "room" : "group";
}

/** What a list of `mode` keeps: persons or channels, never both. */
export function modeEntries(mode: WhisperMode, channels: string[], users: string[]): { channels: string[]; users: string[] } {
  return mode === "room" ? { channels, users: [] } : { channels: [], users };
}

// ------------------------------------------------------ whisper list pins

/** The pins a saved list carries: a person keeps the fingerprint it was
 *  chosen with; a newly chosen one gets its current fingerprint (`current`
 *  yields null while that is not known, then the person stays unpinned). */
export function pinUsers(users: string[], old: Record<string, string>, current: (userId: string) => string | null): Record<string, string> {
  const out: Record<string, string> = {};
  for (const id of users) {
    const fp = old[id] ?? current(id);
    if (fp) out[id] = fp;
  }
  return out;
}

/** Persons of my lists that do not show the fingerprint they were chosen
 *  with (or none at all right now): they get no whisper key. */
export function pinMismatches(lists: Pick<WhisperList, "users" | "pins">[], current: (userId: string) => string | null): string[] {
  const out = new Set<string>();
  for (const l of lists) {
    for (const id of l.users) {
      const pin = l.pins[id];
      if (pin !== undefined && current(id) !== pin) out.add(id);
    }
  }
  return [...out].sort();
}
