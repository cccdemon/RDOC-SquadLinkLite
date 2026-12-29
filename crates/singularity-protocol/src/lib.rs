//! Wire types and pure rules shared by the Singularity server and client.
//!
//! Versions are matched exactly via `Hello { proto }`; there are no
//! compatibility shims and no `#[serde(default)]` on wire types.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub mod voice;

pub const SINGULARITY_PROTOCOL_VERSION: u32 = 14;
pub const MAX_CATEGORIES: usize = 64;
pub const MAX_CHANNELS: usize = 500;
pub const NAME_MAX: usize = 64;
pub const SIGN_PUB_LEN: usize = 32;
/// X25519 || ML-KEM-768 encapsulation key.
pub const KEM_PUB_LEN: usize = 32 + 1184;
pub const NONCE_LEN: usize = 32;
/// Whisper lists one voice session may announce (slots 1..=8).
pub const MAX_WHISPER_LISTS: usize = 8;
pub const MAX_LIST_CHANNELS: usize = 32;
pub const MAX_LIST_USERS: usize = 64;
/// Recipients of one target, and of all targets of one sender together.
pub const MAX_TARGET_RECIPIENTS: usize = 250;
pub const MAX_SENDER_RECIPIENTS: usize = 500;
/// Characters of one text message after trimming.
pub const MAX_TEXT_CHARS: usize = 4000;
/// Messages in one history page; a page is also cut at `MAX_PAGE_BYTES`.
pub const MAX_PAGE_MESSAGES: usize = 50;
/// Serialized size a history page stays below (a WebSocket frame holds 64 KiB).
pub const MAX_PAGE_BYTES: usize = 48 * 1024;
/// Links of one message the server makes a preview for.
pub const MAX_MESSAGE_PREVIEWS: usize = 3;
/// Characters of a search query, and messages one search returns.
pub const MAX_QUERY_CHARS: usize = 100;
pub const MAX_SEARCH_RESULTS: usize = 50;
/// Files one message may carry.
pub const MAX_MESSAGE_FILES: usize = 10;
/// Characters of a file name as it is stored and shown.
pub const MAX_FILE_NAME_CHARS: usize = 120;
/// An image the client shows inside the history is at most this large;
/// anything bigger is offered for download like any other file.
pub const MAX_INLINE_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
/// Characters of the excerpt a reply carries of the message it answers.
pub const MAX_EXCERPT_CHARS: usize = 140;
/// Hex characters of the nonce a client sends with a message (16 bytes).
pub const TEXT_NONCE_HEX: usize = 32;
/// Different emoji one message may carry as reactions.
pub const MAX_MESSAGE_REACTIONS: usize = 20;
/// Reactions of one message in all (members times emoji).
pub const MAX_REACTION_ROWS: usize = 500;
/// Bytes of the emoji of a reaction (the longest sequences of today stay
/// below half of it).
pub const REACTION_MAX_BYTES: usize = 64;
/// Different members one message mentions by name; further tokens are text.
pub const MAX_MESSAGE_MENTIONS: usize = 50;
/// Different roles one message mentions; further tokens are text.
pub const MAX_ROLE_MENTIONS: usize = 5;
/// Unread mentions the server keeps per member and channel.
pub const MAX_UNREAD_MENTIONS: usize = 100;
pub const ROLE_OWNER: &str = "owner";
pub const ROLE_MEMBER: &str = "member";

// Error codes. The first six are terminal: the client must not reconnect.
pub const ERR_PROTOCOL_MISMATCH: &str = "protocol-mismatch";
pub const ERR_BAD_SIGNATURE: &str = "bad-signature";
pub const ERR_UNKNOWN_USER: &str = "unknown-user";
pub const ERR_SUPERSEDED: &str = "superseded";
pub const ERR_LEFT: &str = "left";
/// Terminal, to a member a moderator removed. It may register again with an invite.
pub const ERR_KICKED: &str = "kicked";
/// Terminal, to a member that was banned, and to a registration with a banned key.
pub const ERR_BANNED: &str = "banned";
pub const ERR_TOO_MANY_ATTEMPTS: &str = "too-many-attempts";
pub const ERR_BAD_INVITE: &str = "bad-invite";
pub const ERR_BAD_PASSWORD: &str = "bad-password";
pub const ERR_BAD_OWNER_CODE: &str = "bad-owner-code";
pub const ERR_FORBIDDEN: &str = "forbidden";
pub const ERR_INVALID: &str = "invalid";
pub const ERR_LIMIT: &str = "limit";
pub const ERR_NOT_FOUND: &str = "not-found";
pub const ERR_NOT_EMPTY: &str = "not-empty";
pub const ERR_LAST_OWNER: &str = "last-owner";
pub const ERR_CHANNEL_FULL: &str = "channel-full";
pub const ERR_NOT_IN_VOICE: &str = "not-in-voice";
/// A `VoiceJoin` whose session KEM key signature does not verify. Unlike
/// `bad-signature` (login/register) it is an ordinary request error.
pub const ERR_BAD_KEM_SIGNATURE: &str = "bad-kem-signature";
/// Taking the commander status of a channel that already has a commander.
pub const ERR_COMMANDER_TAKEN: &str = "commander-taken";
/// A draft was made from an older state than the stored one.
pub const ERR_STALE: &str = "stale";
/// To a member that waits for its admission: it may send only what the
/// admission needs (rules, questions, its name, leaving). Not terminal.
pub const ERR_PENDING: &str = "pending";

/// True for error codes after which the server closes the socket (after
/// sending the error). It does not by itself mean "stop for good": the client
/// treats `too-many-attempts` as "retry later" (the server's throttle is
/// temporary) and stops reconnecting only for the others.
pub fn is_terminal(code: &str) -> bool {
    matches!(
        code,
        ERR_PROTOCOL_MISMATCH | ERR_BAD_SIGNATURE | ERR_UNKNOWN_USER | ERR_SUPERSEDED | ERR_LEFT | ERR_KICKED | ERR_BANNED | ERR_TOO_MANY_ATTEMPTS
    )
}

/// Permission bitfield. Persisted — never renumber.
pub mod perm {
    pub const SEE_CHANNEL: u64 = 1 << 0;
    pub const JOIN: u64 = 1 << 1;
    pub const SPEAK: u64 = 1 << 2;
    pub const WRITE: u64 = 1 << 3;
    pub const ATTACH: u64 = 1 << 4;
    pub const OPEN_THREAD: u64 = 1 << 5;
    pub const MANAGE_CHANNELS: u64 = 1 << 6;
    pub const MUTE_MEMBERS: u64 = 1 << 7;
    pub const KICK_MEMBERS: u64 = 1 << 8;
    pub const BAN_MEMBERS: u64 = 1 << 9;
    pub const MANAGE_ROLES: u64 = 1 << 10;
    pub const WHISPER_CHANNEL: u64 = 1 << 11;
    pub const CHANNEL_COMMANDER: u64 = 1 << 12;
    pub const MANAGE_INVITES: u64 = 1 << 13;
    pub const MANAGE_SERVER: u64 = 1 << 14;
    pub const MANAGE_VOICE_ENCRYPTION: u64 = 1 << 15;
    pub const MANAGE_COMMANDERS: u64 = 1 << 16;
    /// Delete other members' messages.
    pub const MANAGE_MESSAGES: u64 = 1 << 17;
    /// Move a member from one voice channel into another.
    pub const MOVE_MEMBERS: u64 = 1 << 18;
    /// Read the moderation log.
    pub const VIEW_AUDIT: u64 = 1 << 19;
    /// Mention a role or everyone so that they are notified. Every member
    /// holds it until an admin takes it away; the guard against mass
    /// mentions is the server's rate limit on them.
    pub const MENTION_ROLES: u64 = 1 << 20;
    /// Set up what a newcomer meets: mark roles as self-assignable and
    /// edit the questions.
    pub const MANAGE_ONBOARDING: u64 = 1 << 21;
    pub const ALL: u64 = (1 << 22) - 1;
    /// The only rights a self-assignable role may carry
    /// ([`may_self_assign`](super::may_self_assign)). A new right is not in
    /// here until someone decides so.
    pub const SELF_ASSIGN_ALLOWED: u64 = SEE_CHANNEL | JOIN | SPEAK | WRITE | ATTACH | OPEN_THREAD;
    /// What the built-in moderator role holds.
    pub const MODERATOR_DEFAULT: u64 =
        MEMBER_DEFAULT | MUTE_MEMBERS | KICK_MEMBERS | BAN_MEMBERS | MANAGE_INVITES | MANAGE_MESSAGES | MOVE_MEMBERS | VIEW_AUDIT;
    pub const MEMBER_DEFAULT: u64 = SEE_CHANNEL | JOIN | SPEAK | WRITE | ATTACH | MENTION_ROLES;
}

/// UUID v4 text, or "owner"/"member" for the built-in roles.
pub type Id = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelKind {
    Voice,
    Text,
    Forum,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub id: Id,
    pub name: String,
    pub position: u32,
    /// The category's own access is [`Access::Only`]: not every member
    /// sees it. Who does is told only to those that manage channels.
    pub restricted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub id: Id,
    pub category_id: Id,
    pub kind: ChannelKind,
    pub name: String,
    pub position: u32,
    pub e2e: bool,
    /// The access in force for the channel (its own, else its category's)
    /// is [`Access::Only`]: not every member sees it.
    pub restricted: bool,
}

/// Members one category or channel may name one by one.
pub const MAX_ACCESS_USERS: usize = 200;

/// Who sees a category or a channel. There are allow lists only: what is
/// not allowed is hidden.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Access {
    /// Every member.
    Everyone,
    /// A channel only: whatever its category says.
    Inherit,
    /// The members that hold one of `roles` or are named in `users`
    /// (at most [`MAX_ROLES`] and [`MAX_ACCESS_USERS`]).
    Only { roles: Vec<Id>, users: Vec<Id> },
}

/// What a `SetAccess` or `GetAccess` names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AccessTarget {
    Category { id: Id },
    Channel { id: Id },
}

/// Whether `access` on its own lets the member in: the member holds one of
/// the named roles or is named itself. `Inherit` admits nobody here; it is
/// resolved by [`sees`].
pub fn admits(member_roles: &[Id], user_id: &str, access: &Access) -> bool {
    match access {
        Access::Everyone => true,
        Access::Inherit => false,
        Access::Only { roles, users } => users.iter().any(|u| u == user_id) || roles.iter().any(|r| member_roles.contains(r)),
    }
}

/// The access in force for a channel: its own, or its category's when it
/// has none. `None`: the channel inherits and there is no category to
/// inherit from.
pub fn access_in_force<'a>(channel: &'a Access, category: Option<&'a Access>) -> Option<&'a Access> {
    match channel {
        Access::Inherit => category.filter(|c| !matches!(c, Access::Inherit)),
        own => Some(own),
    }
}

/// THE visibility rule. A member sees a channel if it may manage channels
/// (`manage`: it holds `MANAGE_CHANNELS`), or if the access in force for
/// the channel admits it. Several roles add up: one named role is enough.
/// `category`: the access of the channel's category, `None` if it has none.
pub fn sees(member_roles: &[Id], user_id: &str, manage: bool, channel: &Access, category: Option<&Access>) -> bool {
    manage || access_in_force(channel, category).is_some_and(|a| admits(member_roles, user_id, a))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceStateInfo {
    pub user_id: Id,
    pub channel_id: Id,
    pub muted: bool,
    pub deafened: bool,
    /// Channel commander of `channel_id` (at most one per channel).
    pub commander: bool,
    /// Muted by a moderator: the server drops every voice frame of this
    /// member, whatever its client sends.
    pub server_muted: bool,
}

/// How a whisper reaches its recipient. `Announce`: the recipient's channel
/// is in the sender's list (it wins over a person entry); `Direct`: only the
/// person is; `Command`: the command circle (slot 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WhisperKind {
    Direct,
    Announce,
    Command,
}

/// The heavy part of a voice session outside the receiver's channel. The
/// server sends it at most once per pair of voice sessions; later messages
/// name the session by its `sid` only. `kem_sig` covers `channel_id` and the
/// session's sid, as for channel peers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceRemote {
    pub index: u16,
    pub channel_id: Id,
    /// base64
    pub kem_pub: String,
    /// base64
    pub kem_sig: String,
}

/// A recipient of one of my targets, or the sender of a target I am in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceTargetMember {
    pub user_id: Id,
    /// 16 hex chars.
    pub sid: String,
    pub kind: WhisperKind,
    pub remote: Option<VoiceRemote>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoicePeerInfo {
    pub user_id: Id,
    pub index: u16,
    /// 16 hex chars.
    pub sid: String,
    /// base64
    pub kem_pub: String,
    /// base64
    pub kem_sig: String,
}

/// base64 32-byte keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceSession {
    pub sid: String,
    pub key_c2s: String,
    pub key_s2c: String,
    pub udp_port: u16,
    pub index: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceSecretInfo {
    pub epoch: u32,
    /// base64, 32 bytes
    pub secret: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceKeyOut {
    pub to: Id,
    /// The sender's target this key belongs to: 0 = its channel, 1..=9 a whisper target.
    pub slot: u8,
    pub epoch: u32,
    pub kem: Option<String>,
    pub wrapped: String,
    pub sig: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Role {
    pub id: Id,
    pub name: String,
    pub perms: u64,
    pub builtin: bool,
    /// Who stands above whom: a member acts only on members and roles of a
    /// lower rank than its own highest. The owner role has
    /// [`RANK_OWNER`], every other role at most [`RANK_MAX`].
    pub rank: u32,
    /// Members give it to themselves by answering a question, and drop it
    /// themselves. Only a role that passes [`may_self_assign`] is marked.
    pub self_assign: bool,
}

pub const RANK_OWNER: u32 = 1000;
/// The highest rank a role other than the owner role can have.
pub const RANK_MAX: u32 = 999;
pub const RANK_ADMIN: u32 = 900;
pub const RANK_MODERATOR: u32 = 500;
pub const ROLE_ADMIN: &str = "admin";
pub const ROLE_MODERATOR: &str = "moderator";
/// Roles a server may have, the built-in ones included.
pub const MAX_ROLES: usize = 50;
pub const REASON_MAX: usize = 200;
/// How many entries of the moderation log `ListAudit` returns.
pub const MAX_AUDIT_ENTRIES: usize = 200;

/// The highest rank among `roles` that the member with `member_roles` holds.
pub fn rank_of(roles: &[Role], member_roles: &[Id]) -> u32 {
    roles.iter().filter(|r| member_roles.contains(&r.id)).map(|r| r.rank).max().unwrap_or(0)
}

/// Whether a member of `actor_rank` holding `actor_perms` may create a
/// role, or change one into, `rank` and `perms`: strictly below itself and
/// nothing it does not hold itself.
pub fn may_shape_role(actor_rank: u32, actor_perms: u64, rank: u32, perms: u64) -> bool {
    rank < actor_rank && rank <= RANK_MAX && perms & !actor_perms == 0 && perms & !perm::ALL == 0
}

/// Whether members may give `role` to themselves: not built in, rank 0 and
/// no right outside [`perm::SELF_ASSIGN_ALLOWED`].
pub fn may_self_assign(role: &Role) -> bool {
    !role.builtin && role.rank == 0 && role.perms & !perm::SELF_ASSIGN_ALLOWED == 0
}

/// Questions a server may have.
pub const MAX_QUESTIONS: usize = 10;
/// Answers one question may have.
pub const MAX_ANSWERS: usize = 12;
/// Roles one answer may give.
pub const MAX_ANSWER_ROLES: usize = 5;
/// Characters of the hint of a question or an answer.
pub const HINT_MAX: usize = 140;
/// Serialized size all questions together stay below (a WebSocket frame
/// holds 64 KiB).
pub const MAX_QUESTIONS_BYTES: usize = 48 * 1024;

/// A question a member answers to pick roles. Titles are names
/// ([`clean_name`]); a hint may be empty ([`clean_hint`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub id: Id,
    pub title: String,
    pub hint: String,
    /// More than one answer may be chosen.
    pub multi: bool,
    /// Asked when a member joins.
    pub at_join: bool,
    /// Asked when a member joins and must be answered before it is
    /// admitted (counts only with `at_join`).
    pub required: bool,
    pub answers: Vec<Answer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub id: Id,
    pub title: String,
    pub hint: String,
    /// The self-assignable roles choosing it gives.
    pub roles: Vec<Id>,
}

/// A question as an editor sends it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionDraft {
    /// `None`: a new question.
    pub id: Option<Id>,
    pub title: String,
    pub hint: String,
    pub multi: bool,
    pub at_join: bool,
    pub required: bool,
    pub answers: Vec<AnswerDraft>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerDraft {
    /// `None`: a new answer. A kept id keeps the members' choice.
    pub id: Option<Id>,
    pub title: String,
    pub hint: String,
    pub roles: Vec<Id>,
}

/// What every member knows about the questions without asking for them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnboardingInfo {
    /// Counts the changes of the questions; `SetQuestions` names the one
    /// its draft was made from.
    pub questions_rev: u64,
    pub has_questions: bool,
    /// The version of the rules in force; `None`: the server has no rules.
    pub rules_version: Option<u32>,
    /// The text channel a member is shown first after its admission.
    pub start_channel: Option<Id>,
}

/// Characters of the rules of a server.
pub const MAX_RULES_CHARS: usize = 8000;
/// Characters of the welcome text shown above the rules and questions.
pub const MAX_WELCOME_CHARS: usize = 1000;
/// The most days a member may wait for its admission before the server
/// removes it (0: never).
pub const MAX_PENDING_DAYS: u32 = 365;
/// The most days a member may be given to consent to a new version of
/// the rules (the app offers 14).
pub const MAX_CONSENT_DAYS: u32 = 90;

/// Whom a new version of the rules asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RulesAsk {
    /// Only who joins from now on; who is a member stays one.
    NewMembers,
    /// Every member too: who has not consented within `days` days
    /// (0: at once, at most [`MAX_CONSENT_DAYS`]) waits for its admission
    /// again. An owner never waits.
    Everyone { days: u32 },
}

/// One version of the rules, as a member reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulesText {
    pub version: u32,
    pub text: String,
    pub at: i64,
}

/// A consent to version `version` of the rules, given at `at`. It belongs
/// to a key, not to a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consent {
    pub version: u32,
    pub at: i64,
}

/// A published version of the rules, as the admins list it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulesVersion {
    pub version: u32,
    pub at: i64,
    pub by_name: String,
    /// Until when every member must consent to it; `None`: it asks new
    /// members only.
    pub due_at: Option<i64>,
}

pub const PASSWORD_MIN: usize = 4;
pub const PASSWORD_MAX: usize = 128;

/// A server password as it may be set: [`PASSWORD_MIN`] to
/// [`PASSWORD_MAX`] characters, none of them a control character, no
/// space at either end (nobody sees those when typing it in). It is
/// taken as it is, never trimmed or changed.
pub fn password_ok(raw: &str) -> bool {
    let n = raw.chars().count();
    (PASSWORD_MIN..=PASSWORD_MAX).contains(&n) && raw.trim() == raw && !raw.chars().any(char::is_control)
}

/// A reason for a kick or a ban: one line, at most [`REASON_MAX`]
/// characters, may be empty. `None` if it cannot be cleaned.
pub fn clean_reason(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return Some(String::new());
    }
    clean_name_max(t, REASON_MAX)
}

/// A ban: the key is what is banned, the name is what it was called.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ban {
    pub id: Id,
    pub name: String,
    /// `member_fingerprint` of the banned keys.
    pub fingerprint: String,
    pub by_name: String,
    pub at: i64,
    pub reason: String,
    /// The address this ban blocks as well: an IPv4 address, or the /64 of
    /// an IPv6 address. `None`: the ban names the key only.
    pub address: Option<String>,
}

/// One line of the moderation log. Names are those of the moment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: u64,
    pub at: i64,
    pub actor_name: String,
    /// "kick", "ban", "unban", "role-create", "role-update", "role-delete",
    /// "member-roles", "voice-move", "message-delete", "voice-mute",
    /// "voice-unmute", "owner-transfer", "access", "reaction-remove",
    /// "role-self-assign", "role-self-assign-off", "questions",
    /// "rules-publish", "rules-off", "onboarding", "pending-removed" and
    /// "rules-enforced" (both by "Server").
    pub action: String,
    pub target: String,
    pub detail: String,
}

/// Keys are standard base64.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub user_id: Id,
    pub name: String,
    pub sign_pub: String,
    pub kem_pub: String,
    pub online: bool,
    pub roles: Vec<Id>,
    /// Muted by a moderator (`VoiceServerMute`), in voice or not. It lasts
    /// until a moderator lifts it.
    pub server_muted: bool,
    /// Waits for its admission (rules, required questions): none of its
    /// roles counts, it has no rights and rank 0 and sees nothing.
    pub pending: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Invite {
    pub id: Id,
    pub created_by: Option<Id>,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub max_uses: Option<u32>,
    pub uses: u32,
    pub revoked: bool,
}

/// One text message of a text channel or of a voice channel's chat. The
/// server can read it: text is protected on the wire and on disk, not from
/// the operator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// The server that created the message (its `server_id`). With `id` it
    /// names the message for good, also on another server one day.
    pub origin: String,
    /// UUID v4, unique per origin.
    pub id: Id,
    pub channel_id: Id,
    /// Position in the channel: from 1, without gaps, assigned by the server.
    pub seq: u64,
    pub author: Id,
    /// Server time, unix milliseconds.
    pub at: i64,
    pub edited_at: Option<i64>,
    /// `None`: deleted. The entry stays so the sequence has no hole.
    pub text: Option<String>,
    /// The message this one answers, in the same channel; `None`: no reply.
    pub reply: Option<ReplyInfo>,
    /// The files attached to it, in the order they were named. Empty once
    /// the message is deleted (the server deletes them).
    pub files: Vec<FileInfo>,
    /// What the server found behind the first links of the text. Empty at
    /// first: the server fetches after the message is out and announces
    /// the result with `MsgChanged`. Empty again once it is deleted.
    pub previews: Vec<LinkPreview>,
    /// A GIF from the provider's search: a reference, not a file. `None`
    /// once the message is deleted.
    pub gif: Option<GifRef>,
    /// The reactions to it, in the order of each emoji's first reaction.
    /// Empty once the message is deleted.
    pub reactions: Vec<Reaction>,
    /// The role and everyone mentions of the text that the server
    /// honoured: the sender held the right and was within its rate. A
    /// client draws a role or everyone token as a mention only if it is
    /// listed here; any other is plain text. Empty once deleted.
    pub mentions: BroadMentions,
}

/// The mentions of a message that reach more than the members it names.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BroadMentions {
    /// `<@everyone>`: everyone that may read the channel.
    pub everyone: bool,
    /// `<@&role-id>`: the holders of these roles that may read the channel.
    pub roles: Vec<Id>,
}

impl BroadMentions {
    pub fn is_empty(&self) -> bool {
        !self.everyone && self.roles.is_empty()
    }
}

/// The mention tokens of a text, each id once, in the order they appear.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MentionTokens {
    /// `<@user-id>`, at most `MAX_MESSAGE_MENTIONS`.
    pub users: Vec<Id>,
    /// `<@&role-id>`, at most `MAX_ROLE_MENTIONS`.
    pub roles: Vec<Id>,
    /// `<@everyone>`.
    pub everyone: bool,
}

/// The token for "everyone that may read the channel".
pub const MENTION_EVERYONE: &str = "<@everyone>";

/// Whether `s` starts with a UUID as the server writes them: 36
/// characters, lower-case hex in groups of 8-4-4-4-12.
fn uuid_prefix(s: &[u8]) -> bool {
    s.len() >= 36 && s[..36].iter().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { *b == b'-' } else { b.is_ascii_digit() || (b'a'..=b'f').contains(b) })
}

/// The mention tokens in `text`, read in one pass: `<@user-id>` (the id a
/// UUID), `<@&role-id>` (a UUID or the id of a built-in role) and
/// `<@everyone>`. Each id counts once; member tokens beyond
/// `MAX_MESSAGE_MENTIONS` and role tokens beyond `MAX_ROLE_MENTIONS` are
/// text. A channel token (`<#channel-id>`) notifies nobody and is skipped.
///
/// Tokens are read wherever they stand, also inside a code span: the
/// server does not parse Markdown. Whether an id names anyone is the
/// caller's to check.
pub fn mentions_in(text: &str) -> MentionTokens {
    let mut out = MentionTokens::default();
    let bytes = text.as_bytes();
    let mut i = 0;
    while let Some(at) = text[i..].find("<@") {
        // The token's body starts behind "<@"; every byte looked at below
        // is ASCII or ends the match, so no slice cuts a character.
        let body = &bytes[i + at + 2..];
        i += at + 2;
        if body.starts_with(b"everyone>") {
            out.everyone = true;
        } else if let Some(role) = body.strip_prefix(b"&") {
            let len = if uuid_prefix(role) { Some(36) } else { [ROLE_OWNER, ROLE_ADMIN, ROLE_MODERATOR, ROLE_MEMBER].iter().find(|b| role.starts_with(b.as_bytes())).map(|b| b.len()) };
            if let Some(len) = len.filter(|len| role.get(*len) == Some(&b'>')) {
                // ASCII by the checks above.
                let id = String::from_utf8_lossy(&role[..len]).into_owned();
                if out.roles.len() < MAX_ROLE_MENTIONS && !out.roles.contains(&id) {
                    out.roles.push(id);
                }
            }
        } else if uuid_prefix(body) && body.get(36) == Some(&b'>') {
            let id = String::from_utf8_lossy(&body[..36]).into_owned();
            if out.users.len() < MAX_MESSAGE_MENTIONS && !out.users.contains(&id) {
                out.users.push(id);
            }
        }
    }
    out
}

/// My unread mentions in one channel: by name (`direct`), and through a
/// role or everyone (`broad`). A message that does both counts as direct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MentionHead {
    pub channel_id: Id,
    pub direct: u32,
    pub broad: u32,
}

/// One emoji under a message and who reacted with it, in the order they
/// did. Everyone that reads the channel sees who reacted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    /// As `reaction_ok` accepts it.
    pub emoji: String,
    pub users: Vec<Id>,
}

const ZWJ: u32 = 0x200D;
const VS16: u32 = 0xFE0F;
const KEYCAP: u32 = 0x20E3;
const TAG_END: u32 = 0xE007F;
const BLACK_FLAG: u32 = 0x1F3F4;

fn is_regional(c: u32) -> bool {
    (0x1F1E6..=0x1F1FF).contains(&c)
}

fn is_skin_tone(c: u32) -> bool {
    (0x1F3FB..=0x1F3FF).contains(&c)
}

/// A code point of the blocks the pictographs live in.
fn is_pictograph(c: u32) -> bool {
    ((0x1F000..=0x1FAFF).contains(&c) && !is_regional(c) && !is_skin_tone(c))
        || (0x2190..=0x21FF).contains(&c)
        || (0x2300..=0x23FF).contains(&c)
        || (0x25A0..=0x27BF).contains(&c)
        || (0x2B00..=0x2BFF).contains(&c)
        || matches!(c, 0x203C | 0x2049 | 0x2934 | 0x2935 | 0x3030 | 0x303D | 0x3297 | 0x3299)
}

/// Signs that are text unless a variation selector makes them an emoji:
/// copyright, registered, trade mark, information, circled M.
fn is_text_sign(c: u32) -> bool {
    matches!(c, 0xA9 | 0xAE | 0x2122 | 0x2139 | 0x24C2)
}

/// Whether `emoji` has the shape of exactly one Unicode emoji, as a
/// reaction may carry it: at most `REACTION_MAX_BYTES` bytes and one of
///
/// - a flag: two regional indicators, or the black flag with a tag sequence;
/// - a keycap: a digit, `#` or `*`, an optional variation selector, U+20E3;
/// - pictographs joined by zero-width joiners, each with at most one
///   variation selector (U+FE0F) and one skin tone behind it.
///
/// It is a check of the shape, not against a list of the emoji that exist:
/// that list changes with every Unicode version. So a letter, a digit
/// alone, a space, a control or bidi character, text of any kind and two
/// emoji in a row are refused; a sequence no font knows may pass.
pub fn reaction_ok(emoji: &str) -> bool {
    if emoji.is_empty() || emoji.len() > REACTION_MAX_BYTES {
        return false;
    }
    let c: Vec<u32> = emoji.chars().map(u32::from).collect();
    if c.len() == 2 && is_regional(c[0]) && is_regional(c[1]) {
        return true;
    }
    if matches!(c[0], 0x23 | 0x2A | 0x30..=0x39) {
        return matches!(c[1..], [KEYCAP] | [VS16, KEYCAP]);
    }
    if c[0] == BLACK_FLAG && c.len() > 2 && c[c.len() - 1] == TAG_END {
        return c[1..c.len() - 1].iter().all(|t| (0xE0020..=0xE007E).contains(t));
    }
    let mut i = 0;
    loop {
        let Some(&base) = c.get(i) else { return false };
        i += 1;
        let (mut selector, mut tone) = (false, false);
        while let Some(&next) = c.get(i) {
            if next == VS16 && !selector {
                selector = true;
            } else if is_skin_tone(next) && !tone {
                tone = true;
            } else {
                break;
            }
            i += 1;
        }
        if !(is_pictograph(base) || (is_text_sign(base) && selector)) {
            return false;
        }
        match c.get(i) {
            None => return true,
            Some(&ZWJ) => i += 1,
            Some(_) => return false,
        }
    }
}

/// A GIF picked from KLIPY's search. The message carries only this
/// reference; every reader's client loads the picture from KLIPY itself
/// (KLIPY's terms forbid passing it on through a server). Whoever shows
/// it checks it with `gif_ok` first: the address must be KLIPY's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GifRef {
    /// `GIF_PROVIDER`.
    pub provider: String,
    /// The provider's id of the item.
    pub id: String,
    pub title: String,
    /// `https://static[1|2].klipy.com/….gif|.webp`.
    pub url: String,
    pub width: u32,
    pub height: u32,
}

pub const GIF_PROVIDER: &str = "klipy";
/// The hosts KLIPY serves media from (its network requirements page).
pub const GIF_MEDIA_HOSTS: [&str; 3] = ["static.klipy.com", "static1.klipy.com", "static2.klipy.com"];

/// Whether `url` is a picture address at KLIPY: https, one of its media
/// hosts, a plain path that ends in `.gif` or `.webp`, no query, no
/// fragment, nothing that could mean another host.
pub fn gif_url_ok(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let Some((host, path)) = rest.split_once('/') else { return false };
    GIF_MEDIA_HOSTS.contains(&host)
        && !path.is_empty()
        && !path.starts_with('/')
        && path.len() <= 300
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'.'))
        && !path.contains("..")
        && !path.contains("//")
        && (path.ends_with(".gif") || path.ends_with(".webp"))
}

/// Whether a GIF reference may be stored and shown.
pub fn gif_ok(g: &GifRef) -> bool {
    g.provider == GIF_PROVIDER
        && !g.id.is_empty()
        && g.id.len() <= 64
        && g.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && g.title.chars().count() <= 200
        && !g.title.chars().any(|c| c.is_control() || ('\u{202A}'..='\u{202E}').contains(&c) || ('\u{2066}'..='\u{2069}').contains(&c))
        && gif_url_ok(&g.url)
        && (1..=4096).contains(&g.width)
        && (1..=4096).contains(&g.height)
}

/// What the server read from a linked page. Everything in it comes from a
/// stranger's web page: plain text to show as text, never markup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPreview {
    /// The link as it stands in the message.
    pub url: String,
    pub site: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    /// A picture the page names, fetched and stored by the server: the id
    /// of a file of the message's channel (`FileGet`).
    pub image: Option<Id>,
}

/// A file attached to a message. The server can read it, like the text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInfo {
    pub id: Id,
    /// As cleaned by `clean_file_name`.
    pub name: String,
    pub size: u64,
    /// `Some("image/png" | "image/jpeg" | "image/gif" | "image/webp")` when
    /// the server recognised the content as such an image by its first
    /// bytes (never by the name or by what the uploader claimed).
    pub image: Option<String>,
}

/// What a reply carries of the message it answers, as that message was
/// when this one was sent or read from the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplyInfo {
    pub id: Id,
    pub seq: u64,
    pub author: Id,
    /// The beginning of the answered text (`excerpt_of`); `None`: that
    /// message was deleted.
    pub excerpt: Option<String>,
}

/// The newest sequence number of a channel that has messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextHead {
    pub channel_id: Id,
    pub last_seq: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub server_id: String,
    pub server_name: String,
    pub me: Id,
    pub categories: Vec<Category>,
    pub channels: Vec<Channel>,
    pub roles: Vec<Role>,
    pub members: Vec<Member>,
    pub voice: Vec<VoiceStateInfo>,
    /// Whose direct whisper `me` blocks. Nobody else sees this list.
    pub whisper_blocks: Vec<Id>,
    /// Only channels that have messages; kept current by `apply`.
    pub text_heads: Vec<TextHead>,
    /// My unread mentions, only for channels that have any; kept current
    /// by `apply`. Nobody else sees them.
    pub mentions: Vec<MentionHead>,
    /// The operator's key for KLIPY's GIF search, if this server offers
    /// it: the member's client searches at KLIPY itself with it.
    pub gif_key: Option<String>,
    /// Joining needs the server password beside an invite.
    pub password_set: bool,
    /// The state of the questions; kept current by `apply`.
    pub onboarding: OnboardingInfo,
    /// Until when I must consent to the rules in force; `None` when they
    /// set no deadline, I consented already or I wait for my admission.
    /// Kept current by `apply` (`ConsentDue`, `OnboardingChanged`).
    pub consent_due: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello { proto: u32 },
    Register { invite: String, password: Option<String>, name: String, sign_pub: String, kem_pub: String, sig: String },
    Login { user_id: Id, sig: String },
    ClaimOwner { code: String },
    SetName { name: String },
    SetServerName { name: String },
    /// Sets the password a newcomer must give beside its invite, or
    /// (`None`) removes it. Needs `MANAGE_SERVER`. Members stay members.
    SetServerPassword { password: Option<String> },
    CreateCategory { name: String },
    RenameCategory { id: Id, name: String },
    MoveCategory { id: Id, position: u32 },
    DeleteCategory { id: Id },
    /// `access`: who sees the new channel, from its first moment on.
    CreateChannel { category_id: Id, kind: ChannelKind, name: String, access: Access },
    RenameChannel { id: Id, name: String },
    MoveChannel { id: Id, category_id: Id, position: u32 },
    DeleteChannel { id: Id },
    /// Sets who sees a category or a channel (`MANAGE_CHANNELS`).
    /// `Inherit` is for a channel only. Answered with `Ok`.
    SetAccess { target: AccessTarget, access: Access },
    /// Asks who sees a category or a channel (`MANAGE_CHANNELS`): the lists
    /// are told to nobody else. Answered with `Access`.
    GetAccess { target: AccessTarget },
    CreateInvite { expires_in_secs: Option<u64>, max_uses: Option<u32> },
    ListInvites,
    RevokeInvite { id: Id },
    Leave,
    /// Needs `MANAGE_ROLES`; rank and perms within `may_shape_role`.
    CreateRole { name: String, perms: u64, rank: u32 },
    /// The same rule for the role as it is and as it shall be. The owner
    /// role cannot be changed; a built-in role keeps its rank.
    UpdateRole { id: Id, name: String, perms: u64, rank: u32 },
    DeleteRole { id: Id },
    /// The roles `user_id` shall hold beside "member". Needs
    /// `MANAGE_ROLES`, a higher rank than the member, and a higher rank
    /// than every role given or taken. The owner role is never set here.
    SetMemberRoles { user_id: Id, roles: Vec<Id> },
    /// Removes a member of lower rank (`KICK_MEMBERS`). It may come back
    /// with an invite.
    Kick { user_id: Id, reason: String },
    /// Removes a member of lower rank and bans its key (`BAN_MEMBERS`).
    /// `ip`: also ban the address the member is connected from right now
    /// (for IPv6 its /64). Without a connection there is no address and
    /// the ban names the key only; loopback and the operator's proxies
    /// are never banned.
    Ban { user_id: Id, reason: String, ip: bool },
    Unban { id: Id },
    /// Needs `BAN_MEMBERS`. Answered with `Bans`.
    ListBans,
    /// Needs `VIEW_AUDIT`. Answered with `Audit`, newest first.
    ListAudit,
    /// Takes a member of lower rank out of its voice channel and tells its
    /// client to join `channel_id` (`MOVE_MEMBERS`).
    VoiceMove { user_id: Id, channel_id: Id },
    /// Mutes a member of lower rank on the server, or lifts that
    /// (`MUTE_MEMBERS`). While muted the server drops every voice frame of
    /// the member, channel talk and whispers. It lasts until it is lifted.
    VoiceServerMute { user_id: Id, on: bool },
    /// Hands the owner role to `user_id`. Only an owner may; it becomes an
    /// admin and cannot take the role back by itself.
    TransferOwner { user_id: Id },
    Ping,
    /// `sid` is 8 random bytes as hex, picked by the client so it can sign its
    /// session KEM key before the reply.
    VoiceJoin { channel_id: Id, sid: String, kem_pub: String, kem_sig: String },
    VoiceLeave,
    VoiceSetState { muted: bool, deafened: bool },
    SetVoiceEncryption { channel_id: Id, on: bool },
    VoiceKeys { keys: Vec<VoiceKeyOut> },
    VoiceKeyRequest { from: Id, slot: u8 },
    /// Announces or replaces whisper list `slot` (1..=8) of my voice session;
    /// both lists empty deletes it. Answered with `VoiceTarget`.
    VoiceTargetSet { slot: u8, channels: Vec<Id>, users: Vec<Id> },
    /// My own id: take or give up the commander status of my channel.
    /// Another id: appoint or remove (needs `MANAGE_COMMANDERS`).
    VoiceCommander { user_id: Id, on: bool },
    /// Block or allow `user_id`'s direct whisper. Answered with `WhisperBlock`.
    SetWhisperBlock { user_id: Id, on: bool },
    /// Writes into a text channel or a voice channel's chat. `nonce`: 16
    /// random bytes as hex; the same nonce of the same author again returns
    /// the stored message instead of a second one. Answered with `MsgSent`.
    /// `reply_to`: the id of a message of the same channel this one answers.
    /// `files`: ids of files I uploaded into this channel and attached to
    /// nothing yet; with at least one the text may be empty.
    /// `gif`: a GIF from the provider's search (`gif_ok`); with one the
    /// text may be empty too.
    MsgSend { channel_id: Id, nonce: String, text: String, reply_to: Option<Id>, files: Vec<Id>, gif: Option<GifRef> },
    /// Searches the text of the messages I may read, in `channel_id` or
    /// (`None`) in all channels. Answered with `MsgFound`.
    MsgSearch { query: String, channel_id: Option<Id> },
    /// Announces an upload into `channel_id` (needs `ATTACH`). Answered
    /// with `FileTicket`: the bytes go by `PUT /files/up/<token>` within a
    /// few minutes, exactly `size` of them.
    FileBegin { channel_id: Id, name: String, size: u64 },
    /// Asks to read a file of a message of `channel_id`. Answered with
    /// `FileTicket`: `GET /files/dl/<token>`, once, within a few minutes.
    FileGet { channel_id: Id, file_id: Id },
    /// Replaces the text of my own message. Answered with `Ok`.
    MsgEdit { channel_id: Id, id: Id, text: String },
    /// Deletes my own message, or anyone's with `MANAGE_MESSAGES`.
    MsgDelete { channel_id: Id, id: Id },
    /// The messages before sequence `before` (`None`: the newest), at most
    /// `limit` and `MAX_PAGE_MESSAGES`. Answered with `MsgPage`.
    MsgHistory { channel_id: Id, before: Option<u64>, limit: u32 },
    /// Adds (`on`) or takes back my reaction `emoji` (`reaction_ok`) to a
    /// message. Who may write in the channel may react. Answered with
    /// `Ok`, also when nothing changed.
    MsgReact { channel_id: Id, id: Id, emoji: String, on: bool },
    /// Removes the reactions `emoji` of other members from a message:
    /// those of members of a lower rank than mine (`MANAGE_MESSAGES`).
    /// Answered with `Ok`; one `MsgReaction` per removed reaction.
    MsgReactionRemove { channel_id: Id, id: Id, emoji: String },
    /// I have read `channel_id` up to sequence `upto`: the server forgets
    /// my unread mentions up to there. Answered with `Ok`, then
    /// `MentionsChanged`.
    MentionsRead { channel_id: Id, upto: u64 },
    /// Asks who sees `channel_id`. Whoever sees a channel may know who
    /// else does; a channel I do not see is `not-found`. Answered with
    /// `Viewers`.
    GetViewers { channel_id: Id },
    /// Marks a role as self-assignable or takes the mark away
    /// (`MANAGE_ONBOARDING`, a higher rank; `may_self_assign`).
    SetRoleSelfAssign { id: Id, on: bool },
    /// Asks which categories and channels name role `id` in their access
    /// (`MANAGE_ONBOARDING`). Answered with `RoleOpens`.
    RoleOpens { id: Id },
    /// Asks for the questions and my choice. Answered with `Questions`.
    GetQuestions,
    /// Replaces all questions (`MANAGE_ONBOARDING`). `rev`: the
    /// `questions_rev` the draft was made from, else `stale`.
    SetQuestions { rev: u64, questions: Vec<QuestionDraft> },
    /// My whole choice: the ids of every answer I choose.
    SetAnswers { answers: Vec<Id> },
    /// Takes a self-assignable role from myself.
    DropSelfRole { role_id: Id },
    /// Asks for the welcome, the rules in force and my consents. Answered
    /// with `Rules`.
    GetRules,
    /// I consent to version `version` of the rules; it must be the one in
    /// force (`stale` otherwise). Answered with `Ok`.
    AcceptRules { version: u32 },
    /// Publishes a new version of the rules (`MANAGE_ONBOARDING`); `ask`
    /// says whether it asks the members too, and by when. Answered with
    /// `Ok`.
    PublishRules { text: String, ask: RulesAsk },
    /// Switches the rules off (`MANAGE_ONBOARDING`); the consents stay.
    RetireRules,
    /// Asks for the settings of the admission (`MANAGE_ONBOARDING`).
    /// Answered with `Onboarding`.
    GetOnboarding,
    /// Sets the welcome, the start channel (a text channel) and the days a
    /// member may wait (0: never removed) (`MANAGE_ONBOARDING`).
    SetOnboarding { welcome: String, start_channel: Option<Id>, pending_days: u32 },
    /// Asks for the consents of a member: my own, or anyone's with
    /// `VIEW_AUDIT`. Answered with `Consents`.
    GetConsents { user_id: Id },
    /// Asks for the consents a key gave, by its `member_fingerprint`, also
    /// of a former member (`VIEW_AUDIT`). Answered with `Consents`.
    FindConsents { fingerprint: String },
}

/// Every client frame: `{"req":7,"t":"create_category","name":"Einsatz"}`.
///
/// Unknown extra fields are ignored on purpose: versions are matched exactly
/// by `Hello { proto }`, and serde's `deny_unknown_fields` is unsupported
/// together with `#[serde(flatten)]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientFrame {
    pub req: u32,
    #[serde(flatten)]
    pub msg: ClientMsg,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerMsg {
    Challenge { nonce: String, server_id: String, server_pub: String, server_name: String, has_owner: bool, password_required: bool },
    Welcome { user_id: Id, snapshot: Snapshot },
    Ok { req: u32 },
    Error { req: Option<u32>, code: String, text: String },
    InviteCreated { req: u32, invite: Invite, code: String },
    Invites { req: u32, invites: Vec<Invite> },
    Pong { req: u32 },
    // Events (no req).
    ServerRenamed { name: String },
    /// The server password was set or changed (`set`) or removed.
    ServerPasswordChanged { set: bool },
    CategoryUpserted { category: Category },
    CategoryDeleted { id: Id },
    ChannelUpserted { channel: Channel },
    ChannelDeleted { id: Id },
    MemberUpserted { member: Member },
    MemberLeft { user_id: Id },
    RoleUpserted { role: Role },
    RoleDeleted { id: Id },
    Bans { req: u32, bans: Vec<Ban> },
    Audit { req: u32, entries: Vec<AuditEntry> },
    /// Answer to `GetAccess`.
    Access { req: u32, target: AccessTarget, access: Access },
    /// To a member a moderator moved: its voice session was ended, the
    /// client joins `channel_id` now.
    VoiceMoved { channel_id: Id, by: Id },
    Presence { user_id: Id, online: bool },
    VoiceJoined { req: u32, channel_id: Id, session: VoiceSession, peers: Vec<VoicePeerInfo>, secret: Option<VoiceSecretInfo> },
    /// To the members that see the channel; `None` = left voice, or went
    /// where the receiver does not see it.
    VoiceState { user_id: Id, state: Option<VoiceStateInfo> },
    VoicePeerJoined { peer: VoicePeerInfo },
    VoicePeerLeft { user_id: Id },
    VoiceSecret { secret: VoiceSecretInfo },
    VoiceKey { from: Id, slot: u8, epoch: u32, kem: Option<String>, wrapped: String, sig: String },
    VoiceKeyRequested { by: Id, slot: u8 },
    VoiceModeChanged { channel_id: Id, e2e: bool, by: Id },
    /// To the user whose voice session the server ended: "channel-deleted", "superseded",
    /// "reset" (the room's secret generation is exhausted), "moved" or
    /// "no-access" (the member no longer sees the channel) or "rules"
    /// (the member waits until it consents to the rules).
    VoiceEnded { reason: String },
    /// The current recipients of my target `slot`. `req: Some` answers a
    /// `VoiceTargetSet`; `None` is the server setting or replacing the
    /// command circle (slot 9). `dropped`: listed channels left out whole
    /// because they would exceed a recipient limit.
    VoiceTarget { req: Option<u32>, slot: u8, members: Vec<VoiceTargetMember>, dropped: Vec<Id> },
    /// To the sender: a recipient of `slot` came (`on`, also for a changed
    /// kind) or went.
    VoiceTargetPeer { slot: u8, member: VoiceTargetMember, on: bool },
    /// To the sender: the dropped channels of `slot` changed.
    VoiceTargetDropped { slot: u8, dropped: Vec<Id> },
    /// To a recipient: `from` has (`on`) or no longer has me in its target `slot`.
    VoiceSource { slot: u8, from: VoiceTargetMember, on: bool },
    /// Answer to `SetWhisperBlock`, only to the blocking member.
    WhisperBlock { req: u32, user_id: Id, on: bool },
    /// Answer to `MsgSend`, only to the sender.
    MsgSent { req: u32, message: Message },
    /// A new message, to every other member that may see the channel.
    MsgPosted { message: Message },
    /// A message was edited or deleted (`text: None`).
    MsgChanged { message: Message },
    /// `user_id` reacted to a message with `emoji` (`on`), or that
    /// reaction is gone. To everyone that may read the channel, the actor
    /// included.
    MsgReaction { channel_id: Id, id: Id, emoji: String, user_id: Id, on: bool },
    /// To the mentioned member only: message `id` (sequence `seq`) of
    /// `channel_id` mentions me, by name or (`broad`) through a role or
    /// everyone. `head`: my unread mentions in that channel now. The
    /// message itself came before, as `MsgPosted`.
    Mentioned { channel_id: Id, id: Id, seq: u64, author: Id, broad: bool, head: MentionHead },
    /// To the member whose unread mentions of a channel changed without a
    /// new one: it read them, or a message was edited or deleted.
    MentionsChanged { head: MentionHead },
    /// Answer to `GetViewers`: every member that sees the channel, those
    /// that manage channels included, sorted by id.
    Viewers { req: u32, channel_id: Id, users: Vec<Id> },
    /// To a member that sees the restricted channel `channel_id` and saw
    /// it before: who else sees it changed. A client that shows the list
    /// asks again (`GetViewers`).
    ViewersChanged { channel_id: Id },
    /// Answer to `MsgSearch`: at most `MAX_SEARCH_RESULTS` messages, newest
    /// first. `more`: there are further matches, or the server stopped
    /// looking before the oldest message.
    MsgFound { req: u32, messages: Vec<Message>, more: bool },
    /// Answer to `FileBegin` and `FileGet`: a one-time token for the HTTP
    /// path of the same server. It names one file and one direction.
    FileTicket { req: u32, file_id: Id, token: String },
    /// Answer to `MsgHistory`: ascending by `seq`; `more`: older ones exist.
    MsgPage { req: u32, channel_id: Id, messages: Vec<Message>, more: bool },
    /// Answer to `GetQuestions`. `chosen`: the ids of my answers.
    Questions { req: u32, rev: u64, questions: Vec<Question>, chosen: Vec<Id> },
    /// Answer to `RoleOpens`: what names the role in its access, as far as
    /// I see it. `more`: it is also named somewhere I do not see.
    RoleOpens { req: u32, categories: Vec<Id>, channels: Vec<Id>, more: bool },
    /// The state of the admission changed: the questions, the rules, the
    /// welcome or the start channel. To every member, waiting ones too,
    /// each with its own start channel (none while it waits).
    OnboardingChanged { info: OnboardingInfo },
    /// Answer to `GetRules`. `rules`: `None` when the server has none.
    /// `mine`: my consents as this member, oldest first.
    Rules { req: u32, welcome: String, rules: Option<RulesText>, mine: Vec<Consent> },
    /// Answer to `GetOnboarding`. `versions`: every published version,
    /// newest first. `accepted`: members that consented to the version in
    /// force; `waiting`: members waiting for admission; `members`: all.
    Onboarding { req: u32, welcome: String, start_channel: Option<Id>, pending_days: u32, versions: Vec<RulesVersion>, accepted: u32, waiting: u32, members: u32 },
    /// Answer to `GetConsents` and `FindConsents`: the consents of the key
    /// with `fingerprint`, oldest first.
    Consents { req: u32, fingerprint: String, consents: Vec<Consent> },
    /// To one member: it must consent to version `version` of the rules by
    /// `due_at`, or it waits for its admission again. `None`: nothing is
    /// due any more (it consented in time). A new version or rules switched
    /// off clear the deadline without it (`OnboardingChanged`).
    ConsentDue { version: u32, due_at: Option<i64> },
    /// My whole state is replaced: sent when I am admitted (and when I
    /// start to wait again).
    Snapshot { snapshot: Snapshot },
}

impl Snapshot {
    /// Applies an event; returns false for non-event messages (state untouched).
    /// Order is whatever arrives; sorting is the consumer's job.
    pub fn apply(&mut self, ev: &ServerMsg) -> bool {
        match ev {
            ServerMsg::ServerRenamed { name } => self.server_name = name.clone(),
            ServerMsg::ServerPasswordChanged { set } => self.password_set = *set,
            ServerMsg::OnboardingChanged { info } => {
                // Another version of the rules (or none): a deadline of the
                // old one is over. A new one follows as `ConsentDue`.
                if info.rules_version != self.onboarding.rules_version {
                    self.consent_due = None;
                }
                self.onboarding = info.clone();
            }
            ServerMsg::ConsentDue { due_at, .. } => self.consent_due = *due_at,
            ServerMsg::CategoryUpserted { category } => upsert(&mut self.categories, category, |c| &c.id),
            ServerMsg::CategoryDeleted { id } => self.categories.retain(|c| &c.id != id),
            ServerMsg::ChannelUpserted { channel } => upsert(&mut self.channels, channel, |c| &c.id),
            ServerMsg::ChannelDeleted { id } => {
                self.channels.retain(|c| &c.id != id);
                self.voice.retain(|v| &v.channel_id != id);
                self.text_heads.retain(|h| &h.channel_id != id);
                self.mentions.retain(|h| &h.channel_id != id);
            }
            ServerMsg::Mentioned { head, .. } | ServerMsg::MentionsChanged { head } => {
                self.mentions.retain(|h| h.channel_id != head.channel_id);
                if head.direct > 0 || head.broad > 0 {
                    self.mentions.push(head.clone());
                }
            }
            ServerMsg::MsgPosted { message } | ServerMsg::MsgSent { message, .. } => {
                match self.text_heads.iter_mut().find(|h| h.channel_id == message.channel_id) {
                    Some(h) => h.last_seq = h.last_seq.max(message.seq),
                    None => self.text_heads.push(TextHead { channel_id: message.channel_id.clone(), last_seq: message.seq }),
                }
            }
            ServerMsg::MemberUpserted { member } => upsert(&mut self.members, member, |m| &m.user_id),
            ServerMsg::MemberLeft { user_id } => {
                self.members.retain(|m| &m.user_id != user_id);
                self.voice.retain(|v| &v.user_id != user_id);
                self.whisper_blocks.retain(|b| b != user_id);
            }
            ServerMsg::RoleUpserted { role } => upsert(&mut self.roles, role, |r| &r.id),
            ServerMsg::RoleDeleted { id } => {
                self.roles.retain(|r| &r.id != id);
                for m in &mut self.members {
                    m.roles.retain(|r| r != id);
                }
            }
            ServerMsg::WhisperBlock { user_id, on, .. } => {
                self.whisper_blocks.retain(|b| b != user_id);
                if *on {
                    self.whisper_blocks.push(user_id.clone());
                }
            }
            ServerMsg::VoiceState { user_id, state } => match state {
                Some(st) => upsert(&mut self.voice, st, |v| &v.user_id),
                None => self.voice.retain(|v| &v.user_id != user_id),
            },
            ServerMsg::Presence { user_id, online } => {
                if let Some(m) = self.members.iter_mut().find(|m| &m.user_id == user_id) {
                    m.online = *online;
                }
            }
            _ => return false,
        }
        true
    }

    /// OR of the perms of `user`'s roles; 0 for an unknown user and for one
    /// that waits for its admission.
    pub fn perms_of(&self, user: &str) -> u64 {
        let Some(m) = self.members.iter().find(|m| m.user_id == user && !m.pending) else {
            return 0;
        };
        self.roles.iter().filter(|r| m.roles.contains(&r.id)).fold(0, |acc, r| acc | r.perms)
    }

    /// The highest rank of `user`'s roles; 0 for an unknown user and for one
    /// that waits for its admission.
    pub fn rank_of(&self, user: &str) -> u32 {
        self.members.iter().find(|m| m.user_id == user && !m.pending).map_or(0, |m| rank_of(&self.roles, &m.roles))
    }

    /// Any member holding `ROLE_OWNER`.
    pub fn has_owner(&self) -> bool {
        self.members.iter().any(|m| m.roles.iter().any(|r| r == ROLE_OWNER))
    }
}

fn upsert<T: Clone>(list: &mut Vec<T>, item: &T, id: impl Fn(&T) -> &String) {
    match list.iter().position(|x| id(x) == id(item)) {
        Some(i) => list[i] = item.clone(),
        None => list.push(item.clone()),
    }
}

/// The hint of a question or an answer: trimmed, at most [`HINT_MAX`]
/// characters, under the rules of [`clean_name`], but it may be empty (a
/// hint is optional). `None` if it cannot be cleaned.
pub fn clean_hint(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return Some(String::new());
    }
    clean_name_max(t, HINT_MAX)
}

/// Text over several lines as it is stored: line endings as `\n`, trimmed,
/// at most `max` characters, no control characters but `\n` and `\t`, no
/// bidi override or isolate characters. May be empty.
fn clean_long(raw: &str, max: usize) -> Option<String> {
    let t = raw.replace("\r\n", "\n").replace('\r', "\n");
    let t = t.trim();
    if t.chars().count() > max {
        return None;
    }
    let bad = |c: char| (c.is_control() && c != '\n' && c != '\t') || ('\u{202A}'..='\u{202E}').contains(&c) || ('\u{2066}'..='\u{2069}').contains(&c);
    if t.chars().any(bad) {
        return None;
    }
    Some(t.to_string())
}

/// The rules of a server as they are stored: 1..=[`MAX_RULES_CHARS`]
/// characters under the rules of [`clean_text`]. `None` otherwise.
pub fn clean_rules(raw: &str) -> Option<String> {
    clean_long(raw, MAX_RULES_CHARS).filter(|t| !t.is_empty())
}

/// The welcome text as it is stored: like [`clean_rules`], at most
/// [`MAX_WELCOME_CHARS`] characters, and it may be empty.
pub fn clean_welcome(raw: &str) -> Option<String> {
    clean_long(raw, MAX_WELCOME_CHARS)
}

/// Trimmed name if it is 1..=NAME_MAX chars and has no control characters
/// and no bidi override/isolate characters (U+202A..=U+202E, U+2066..=U+2069).
pub fn clean_name(raw: &str) -> Option<String> {
    clean_name_max(raw, NAME_MAX)
}

fn clean_name_max(raw: &str, max: usize) -> Option<String> {
    let t = raw.trim();
    let n = t.chars().count();
    if n == 0 || n > max {
        return None;
    }
    if t.chars().any(|c| c.is_control() || ('\u{202A}'..='\u{202E}').contains(&c) || ('\u{2066}'..='\u{2069}').contains(&c)) {
        return None;
    }
    Some(t.to_string())
}

/// The text of a message as it is stored: trimmed, line endings as `\n`,
/// 1..=`MAX_TEXT_CHARS` characters, no control characters but `\n` and
/// `\t`, no bidi override or isolate characters. `None` otherwise.
pub fn clean_text(raw: &str) -> Option<String> {
    let t = raw.replace("\r\n", "\n").replace('\r', "\n");
    let t = t.trim();
    let n = t.chars().count();
    if n == 0 || n > MAX_TEXT_CHARS {
        return None;
    }
    let bad = |c: char| (c.is_control() && c != '\n' && c != '\t') || ('\u{202A}'..='\u{202E}').contains(&c) || ('\u{2066}'..='\u{2069}').contains(&c);
    if t.chars().any(bad) {
        return None;
    }
    Some(t.to_string())
}

/// A search query as it is used: trimmed, 2..=`MAX_QUERY_CHARS`
/// characters, no control characters. `None` otherwise.
pub fn clean_query(raw: &str) -> Option<String> {
    let t = raw.trim();
    let n = t.chars().count();
    if !(2..=MAX_QUERY_CHARS).contains(&n) || t.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(t.to_string())
}

/// The first `MAX_MESSAGE_PREVIEWS` different `http://` or `https://`
/// addresses in `text`, as they stand there: each runs to the next
/// whitespace, angle bracket, quote or closing bracket of a Markdown link,
/// minus trailing sentence punctuation. Nothing inside a code span or a
/// code block (backticks) is taken.
pub fn extract_links(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut in_code = false;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() && out.len() < MAX_MESSAGE_PREVIEWS {
        if bytes[i] == b'`' {
            in_code = !in_code;
            i += 1;
            continue;
        }
        let rest = &text[i..];
        let starts = !in_code && (rest.starts_with("http://") || rest.starts_with("https://"));
        // Only at the start, after whitespace or after an opening bracket.
        let boundary = i == 0 || matches!(bytes[i - 1], b' ' | b'\n' | b'\t' | b'(' | b'<' | b'[');
        if !(starts && boundary) {
            i += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`' | ')')).unwrap_or(rest.len());
        let url = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', ']']);
        if url.len() > "https://".len() && url.len() <= 2000 && !out.iter().any(|u| u == url) {
            out.push(url.to_string());
        }
        i += end.max(1);
    }
    out
}

/// The text of a message that carries files: like `clean_text`, but it may
/// be empty.
pub fn clean_text_with_files(raw: &str) -> Option<String> {
    if raw.trim().is_empty() {
        return Some(String::new());
    }
    clean_text(raw)
}

/// A file name as it is stored and shown: the last path component (both
/// separators), without control and bidi-override characters, trimmed,
/// without leading dots, at most `MAX_FILE_NAME_CHARS` characters (the
/// extension survives the cut). `None` if nothing is left.
pub fn clean_file_name(raw: &str) -> Option<String> {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let kept: String = last
        .chars()
        .filter(|c| !c.is_control() && !('\u{202A}'..='\u{202E}').contains(c) && !('\u{2066}'..='\u{2069}').contains(c))
        .collect();
    let name = kept.trim().trim_start_matches('.').trim();
    if name.is_empty() {
        return None;
    }
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= MAX_FILE_NAME_CHARS {
        return Some(name.to_string());
    }
    // Keep a short extension when the name is cut.
    let ext: Vec<char> = match name.rfind('.') {
        Some(i) if name[i..].chars().count() <= 12 => name[i..].chars().collect(),
        _ => Vec::new(),
    };
    let mut out: String = chars[..MAX_FILE_NAME_CHARS - ext.len()].iter().collect();
    out.extend(ext);
    Some(out)
}

/// The image type of content that starts with `head`, by its magic bytes:
/// PNG, JPEG, GIF or WebP. Everything else, SVG included, is no image here.
pub fn sniff_image(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// The beginning of `text` for a reply's quote line: whitespace runs
/// (line breaks included) as one space, at most `MAX_EXCERPT_CHARS`
/// characters, with `…` when something was cut.
pub fn excerpt_of(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= MAX_EXCERPT_CHARS {
        return flat;
    }
    let mut cut: String = flat.chars().take(MAX_EXCERPT_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// A message nonce: exactly `TEXT_NONCE_HEX` lower-case hex characters.
pub fn valid_text_nonce(s: &str) -> bool {
    s.len() == TEXT_NONCE_HEX && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// How many messages a history request for `limit` gets: at least one, at
/// most `MAX_PAGE_MESSAGES`.
pub fn page_limit(limit: u32) -> usize {
    (limit as usize).clamp(1, MAX_PAGE_MESSAGES)
}

/// `b"subraum-singularity-login-v1" || nonce || server_id || user_id`
pub fn login_payload(nonce: &[u8], server_id: &str, user_id: &str) -> Vec<u8> {
    let mut v = b"subraum-singularity-login-v1".to_vec();
    v.extend_from_slice(nonce);
    v.extend_from_slice(server_id.as_bytes());
    v.extend_from_slice(user_id.as_bytes());
    v
}

/// `b"subraum-singularity-register-v1" || nonce || server_id || sign_pub || kem_pub`
pub fn register_payload(nonce: &[u8], server_id: &str, sign_pub: &[u8], kem_pub: &[u8]) -> Vec<u8> {
    let mut v = b"subraum-singularity-register-v1".to_vec();
    v.extend_from_slice(nonce);
    v.extend_from_slice(server_id.as_bytes());
    v.extend_from_slice(sign_pub);
    v.extend_from_slice(kem_pub);
    v
}

fn hex(bytes: &[u8], upper: bool) -> String {
    bytes.iter().map(|b| if upper { format!("{b:02X}") } else { format!("{b:02x}") }).collect()
}

/// SHA-256(sign_pub || kem_pub), first 10 bytes, upper hex, groups of 4:
/// "4F2A 91C0 77DE B318 0A5C".
pub fn member_fingerprint(sign_pub: &[u8], kem_pub: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(sign_pub);
    h.update(kem_pub);
    let digest = h.finalize();
    let s = hex(&digest[..10], true);
    s.as_bytes().chunks(4).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(" ")
}

/// Lower hex of SHA-256(server_pub), 64 chars.
pub fn server_id_of(server_pub: &[u8]) -> String {
    hex(&Sha256::digest(server_pub), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat(id: &str, pos: u32) -> Category {
        Category { id: id.into(), name: format!("cat-{id}"), position: pos, restricted: false }
    }
    fn chan(id: &str, cat_id: &str) -> Channel {
        Channel { id: id.into(), category_id: cat_id.into(), kind: ChannelKind::Voice, name: format!("ch-{id}"), position: 0, e2e: false, restricted: false }
    }
    fn member(id: &str, roles: &[&str], online: bool) -> Member {
        Member { user_id: id.into(), name: id.into(), sign_pub: "c2ln".into(), kem_pub: "a2Vt".into(), online, roles: roles.iter().map(|r| r.to_string()).collect(), server_muted: false, pending: false }
    }
    fn snap() -> Snapshot {
        Snapshot {
            server_id: "sid".into(),
            server_name: "Srv".into(),
            me: "a".into(),
            categories: vec![cat("c1", 0)],
            channels: vec![chan("h1", "c1")],
            roles: vec![
                Role { id: ROLE_OWNER.into(), name: "Owner".into(), perms: perm::ALL, builtin: true, rank: RANK_OWNER, self_assign: false },
                Role { id: ROLE_MEMBER.into(), name: "Member".into(), perms: perm::MEMBER_DEFAULT, builtin: true, rank: 0, self_assign: false },
            ],
            members: vec![member("a", &[ROLE_OWNER], true), member("b", &[ROLE_MEMBER], false)],
            voice: vec![],
            whisper_blocks: vec![],
            text_heads: vec![],
            mentions: vec![],
            gif_key: None,
            password_set: false,
            onboarding: OnboardingInfo { questions_rev: 0, has_questions: false, rules_version: None, start_channel: None },
            consent_due: None,
        }
    }
    fn voice_state(user: &str, ch: &str) -> VoiceStateInfo {
        VoiceStateInfo { user_id: user.into(), channel_id: ch.into(), muted: false, deafened: false, commander: false, server_muted: false }
    }
    fn voice_peer() -> VoicePeerInfo {
        VoicePeerInfo { user_id: "a".into(), index: 4, sid: "00112233aabbccdd".into(), kem_pub: "k".into(), kem_sig: "s".into() }
    }
    fn voice_session() -> VoiceSession {
        VoiceSession { sid: "00112233aabbccdd".into(), key_c2s: "a".into(), key_s2c: "b".into(), udp_port: 9000, index: 1 }
    }
    fn voice_key_out() -> VoiceKeyOut {
        VoiceKeyOut { to: "u".into(), slot: 0, epoch: 1, kem: None, wrapped: "w".into(), sig: "s".into() }
    }
    fn target_member(remote: bool) -> VoiceTargetMember {
        VoiceTargetMember {
            user_id: "b".into(),
            sid: "00112233aabbccdd".into(),
            kind: WhisperKind::Announce,
            remote: remote.then(|| VoiceRemote { index: 9, channel_id: "c".into(), kem_pub: "k".into(), kem_sig: "s".into() }),
        }
    }
    fn invite() -> Invite {
        Invite { id: "i1".into(), created_by: Some("a".into()), created_at: 100, expires_at: None, max_uses: Some(3), uses: 1, revoked: false }
    }

    fn question() -> Question {
        Question {
            id: "q1".into(),
            title: "Spiel".into(),
            hint: String::new(),
            multi: true,
            at_join: false,
            required: false,
            answers: vec![Answer { id: "a1".into(), title: "WoW".into(), hint: "h".into(), roles: vec!["r".into()] }],
        }
    }
    fn question_draft() -> QuestionDraft {
        QuestionDraft {
            id: None,
            title: "Spiel".into(),
            hint: String::new(),
            multi: false,
            at_join: true,
            required: true,
            answers: vec![AnswerDraft { id: Some("a1".into()), title: "WoW".into(), hint: String::new(), roles: vec!["r".into()] }],
        }
    }

    #[test]
    fn client_frame_wire_shape() {
        let f = ClientFrame { req: 7, msg: ClientMsg::CreateCategory { name: "Einsatz".into() } };
        assert_eq!(serde_json::to_string(&f).unwrap(), r#"{"req":7,"t":"create_category","name":"Einsatz"}"#);
        assert_eq!(serde_json::from_str::<ClientFrame>(r#"{"req":7,"t":"create_category","name":"Einsatz"}"#).unwrap(), f);
    }

    #[test]
    fn every_message_round_trips() {
        let client = vec![
            ClientMsg::Hello { proto: 1 },
            ClientMsg::Register { invite: "inv".into(), password: Some("pw".into()), name: "n".into(), sign_pub: "s".into(), kem_pub: "k".into(), sig: "g".into() },
            ClientMsg::Login { user_id: "u".into(), sig: "g".into() },
            ClientMsg::ClaimOwner { code: "c".into() },
            ClientMsg::SetName { name: "n".into() },
            ClientMsg::SetServerName { name: "n".into() },
            ClientMsg::SetServerPassword { password: Some("geheim".into()) },
            ClientMsg::SetServerPassword { password: None },
            ClientMsg::CreateCategory { name: "n".into() },
            ClientMsg::RenameCategory { id: "i".into(), name: "n".into() },
            ClientMsg::MoveCategory { id: "i".into(), position: 2 },
            ClientMsg::DeleteCategory { id: "i".into() },
            ClientMsg::CreateChannel { category_id: "c".into(), kind: ChannelKind::Text, name: "n".into(), access: Access::Inherit },
            ClientMsg::CreateChannel { category_id: "c".into(), kind: ChannelKind::Voice, name: "n".into(), access: Access::Only { roles: vec!["r".into()], users: vec!["u".into()] } },
            ClientMsg::SetAccess { target: AccessTarget::Category { id: "k".into() }, access: Access::Everyone },
            ClientMsg::SetAccess { target: AccessTarget::Channel { id: "c".into() }, access: Access::Only { roles: vec![], users: vec![] } },
            ClientMsg::GetAccess { target: AccessTarget::Channel { id: "c".into() } },
            ClientMsg::RenameChannel { id: "i".into(), name: "n".into() },
            ClientMsg::MoveChannel { id: "i".into(), category_id: "c".into(), position: 1 },
            ClientMsg::DeleteChannel { id: "i".into() },
            ClientMsg::CreateInvite { expires_in_secs: Some(60), max_uses: None },
            ClientMsg::ListInvites,
            ClientMsg::RevokeInvite { id: "i".into() },
            ClientMsg::Leave,
            ClientMsg::CreateRole { name: "r".into(), perms: 3, rank: 10 },
            ClientMsg::UpdateRole { id: "r".into(), name: "r".into(), perms: 3, rank: 10 },
            ClientMsg::DeleteRole { id: "r".into() },
            ClientMsg::SetMemberRoles { user_id: "u".into(), roles: vec!["moderator".into()] },
            ClientMsg::Kick { user_id: "u".into(), reason: "".into() },
            ClientMsg::Ban { user_id: "u".into(), reason: "x".into(), ip: true },
            ClientMsg::Unban { id: "b".into() },
            ClientMsg::ListBans,
            ClientMsg::ListAudit,
            ClientMsg::VoiceMove { user_id: "u".into(), channel_id: "c".into() },
            ClientMsg::VoiceServerMute { user_id: "u".into(), on: true },
            ClientMsg::TransferOwner { user_id: "u".into() },
            ClientMsg::Ping,
            ClientMsg::VoiceJoin { channel_id: "c".into(), sid: "00112233aabbccdd".into(), kem_pub: "k".into(), kem_sig: "s".into() },
            ClientMsg::VoiceLeave,
            ClientMsg::VoiceSetState { muted: true, deafened: false },
            ClientMsg::SetVoiceEncryption { channel_id: "c".into(), on: true },
            ClientMsg::VoiceKeys { keys: vec![voice_key_out()] },
            ClientMsg::VoiceKeyRequest { from: "u".into(), slot: 3 },
            ClientMsg::VoiceTargetSet { slot: 1, channels: vec!["c".into()], users: vec!["u".into()] },
            ClientMsg::VoiceTargetSet { slot: 8, channels: vec![], users: vec![] },
            ClientMsg::VoiceCommander { user_id: "u".into(), on: true },
            ClientMsg::SetWhisperBlock { user_id: "u".into(), on: false },
            ClientMsg::MsgSend { channel_id: "c".into(), nonce: "00".repeat(16), text: "hallo".into(), reply_to: None, files: vec![], gif: None },
            ClientMsg::MsgSend { channel_id: "c".into(), nonce: "00".repeat(16), text: "hallo".into(), reply_to: Some("m1".into()), files: vec!["f1".into()], gif: None },
            ClientMsg::MsgEdit { channel_id: "c".into(), id: "m".into(), text: "neu".into() },
            ClientMsg::MsgDelete { channel_id: "c".into(), id: "m".into() },
            ClientMsg::MsgHistory { channel_id: "c".into(), before: Some(7), limit: 50 },
            ClientMsg::MsgHistory { channel_id: "c".into(), before: None, limit: 1 },
            ClientMsg::SetRoleSelfAssign { id: "r".into(), on: true },
            ClientMsg::RoleOpens { id: "r".into() },
            ClientMsg::GetQuestions,
            ClientMsg::SetQuestions { rev: 3, questions: vec![question_draft()] },
            ClientMsg::SetAnswers { answers: vec!["a1".into()] },
            ClientMsg::DropSelfRole { role_id: "r".into() },
            ClientMsg::GetRules,
            ClientMsg::AcceptRules { version: 1 },
            ClientMsg::PublishRules { text: "R".into(), ask: RulesAsk::NewMembers },
            ClientMsg::PublishRules { text: "R".into(), ask: RulesAsk::Everyone { days: 14 } },
            ClientMsg::RetireRules,
            ClientMsg::GetOnboarding,
            ClientMsg::SetOnboarding { welcome: String::new(), start_channel: None, pending_days: 0 },
            ClientMsg::GetConsents { user_id: "u".into() },
            ClientMsg::FindConsents { fingerprint: "AAAA".into() },
        ];
        for (i, msg) in client.into_iter().enumerate() {
            let f = ClientFrame { req: i as u32, msg };
            let s = serde_json::to_string(&f).unwrap();
            assert_eq!(serde_json::from_str::<ClientFrame>(&s).unwrap(), f, "{s}");
        }
        let server = vec![
            ServerMsg::Challenge { nonce: "n".into(), server_id: "s".into(), server_pub: "p".into(), server_name: "N".into(), has_owner: true, password_required: false },
            ServerMsg::Welcome { user_id: "a".into(), snapshot: snap() },
            ServerMsg::Ok { req: 1 },
            ServerMsg::Error { req: Some(2), code: ERR_FORBIDDEN.into(), text: "no".into() },
            ServerMsg::Error { req: None, code: ERR_LEFT.into(), text: "bye".into() },
            ServerMsg::InviteCreated { req: 3, invite: invite(), code: "cd".into() },
            ServerMsg::Invites { req: 4, invites: vec![invite()] },
            ServerMsg::Pong { req: 5 },
            ServerMsg::ServerRenamed { name: "x".into() },
            ServerMsg::ServerPasswordChanged { set: true },
            ServerMsg::CategoryUpserted { category: cat("c", 1) },
            ServerMsg::CategoryDeleted { id: "c".into() },
            ServerMsg::ChannelUpserted { channel: chan("h", "c") },
            ServerMsg::ChannelDeleted { id: "h".into() },
            ServerMsg::MemberUpserted { member: member("m", &[], true) },
            ServerMsg::MemberLeft { user_id: "m".into() },
            ServerMsg::RoleUpserted { role: Role { id: "r".into(), name: "R".into(), perms: 3, builtin: false, rank: 10, self_assign: true } },
            ServerMsg::RoleDeleted { id: "r".into() },
            ServerMsg::Bans { req: 1, bans: vec![Ban { id: "b".into(), name: "n".into(), fingerprint: "AAAA".into(), by_name: "o".into(), at: 1, reason: "".into(), address: Some("2001:db8:1:2::/64".into()) }] },
            ServerMsg::Audit { req: 1, entries: vec![AuditEntry { id: 1, at: 1, actor_name: "o".into(), action: "kick".into(), target: "n".into(), detail: "".into() }] },
            ServerMsg::VoiceMoved { channel_id: "c".into(), by: "o".into() },
            ServerMsg::Access { req: 3, target: AccessTarget::Category { id: "k".into() }, access: Access::Only { roles: vec!["r".into()], users: vec![] } },
            ServerMsg::Presence { user_id: "m".into(), online: false },
            ServerMsg::VoiceJoined { req: 6, channel_id: "c".into(), session: voice_session(), peers: vec![voice_peer()], secret: Some(VoiceSecretInfo { epoch: 2, secret: "sec".into() }) },
            ServerMsg::VoiceJoined { req: 7, channel_id: "c".into(), session: voice_session(), peers: vec![], secret: None },
            ServerMsg::VoiceState { user_id: "a".into(), state: Some(voice_state("a", "c")) },
            ServerMsg::VoiceState { user_id: "a".into(), state: None },
            ServerMsg::VoicePeerJoined { peer: voice_peer() },
            ServerMsg::VoicePeerLeft { user_id: "a".into() },
            ServerMsg::VoiceSecret { secret: VoiceSecretInfo { epoch: 3, secret: "sec".into() } },
            ServerMsg::VoiceKey { from: "a".into(), slot: 0, epoch: 1, kem: Some("k".into()), wrapped: "w".into(), sig: "s".into() },
            ServerMsg::VoiceKey { from: "a".into(), slot: 9, epoch: 1, kem: None, wrapped: "w".into(), sig: "s".into() },
            ServerMsg::VoiceKeyRequested { by: "a".into(), slot: 2 },
            ServerMsg::VoiceTarget { req: Some(8), slot: 1, members: vec![target_member(true), target_member(false)], dropped: vec!["h".into()] },
            ServerMsg::VoiceTarget { req: None, slot: 9, members: vec![], dropped: vec![] },
            ServerMsg::VoiceTargetPeer { slot: 1, member: target_member(true), on: true },
            ServerMsg::VoiceTargetDropped { slot: 2, dropped: vec!["h".into()] },
            ServerMsg::VoiceSource { slot: 1, from: target_member(false), on: false },
            ServerMsg::WhisperBlock { req: 9, user_id: "b".into(), on: true },
            ServerMsg::VoiceModeChanged { channel_id: "c".into(), e2e: true, by: "a".into() },
            ServerMsg::VoiceEnded { reason: "superseded".into() },
            ServerMsg::Questions { req: 10, rev: 3, questions: vec![question()], chosen: vec!["a1".into()] },
            ServerMsg::RoleOpens { req: 11, categories: vec!["k".into()], channels: vec![], more: true },
            ServerMsg::OnboardingChanged { info: OnboardingInfo { questions_rev: 4, has_questions: true, rules_version: None, start_channel: None } },
            ServerMsg::Rules { req: 12, welcome: String::new(), rules: None, mine: vec![] },
            ServerMsg::Onboarding { req: 13, welcome: "W".into(), start_channel: Some("c".into()), pending_days: 7, versions: vec![], accepted: 0, waiting: 0, members: 1 },
            ServerMsg::Consents { req: 14, fingerprint: "AAAA".into(), consents: vec![Consent { version: 1, at: 2 }] },
            ServerMsg::Snapshot { snapshot: snap() },
            ServerMsg::ConsentDue { version: 2, due_at: Some(99) },
            ServerMsg::ConsentDue { version: 2, due_at: None },
        ];
        for msg in server {
            let s = serde_json::to_string(&msg).unwrap();
            assert_eq!(serde_json::from_str::<ServerMsg>(&s).unwrap(), msg, "{s}");
        }
    }

    #[test]
    fn channel_kind_is_lowercase() {
        assert_eq!(serde_json::to_string(&ChannelKind::Forum).unwrap(), r#""forum""#);
    }

    #[test]
    fn missing_field_is_an_error() {
        assert!(serde_json::from_str::<ClientFrame>(r#"{"req":1,"t":"login","user_id":"x"}"#).is_err());
        assert!(serde_json::from_str::<ClientFrame>(r#"{"t":"ping"}"#).is_err());
    }

    #[test]
    fn terminal_codes() {
        for c in [ERR_PROTOCOL_MISMATCH, ERR_BAD_SIGNATURE, ERR_UNKNOWN_USER, ERR_SUPERSEDED, ERR_LEFT, ERR_TOO_MANY_ATTEMPTS] {
            assert!(is_terminal(c));
        }
        for c in [
            ERR_BAD_INVITE,
            ERR_BAD_PASSWORD,
            ERR_BAD_OWNER_CODE,
            ERR_FORBIDDEN,
            ERR_INVALID,
            ERR_LIMIT,
            ERR_NOT_FOUND,
            ERR_NOT_EMPTY,
            ERR_LAST_OWNER,
            ERR_CHANNEL_FULL,
            ERR_NOT_IN_VOICE,
            ERR_BAD_KEM_SIGNATURE,
            ERR_COMMANDER_TAKEN,
        ] {
            assert!(!is_terminal(c));
        }
    }

    #[test]
    fn clean_name_rules() {
        assert_eq!(clean_name("  Brücke "), Some("Brücke".into()));
        assert_eq!(clean_name("   "), None);
        assert_eq!(clean_name(&"x".repeat(64)).unwrap().chars().count(), 64);
        assert_eq!(clean_name(&"x".repeat(65)), None);
        assert_eq!(clean_name(&"ü".repeat(64)).unwrap().chars().count(), 64);
        assert_eq!(clean_name("a\nb"), None);
        assert_eq!(clean_name("a\u{202E}b"), None);
        assert_eq!(clean_name("a\u{2066}b"), None);
        assert_eq!(clean_name("<b>x</b>"), Some("<b>x</b>".into()));
    }

    #[test]
    fn fingerprint_format() {
        let fp = member_fingerprint(&[1u8; 32], &[2u8; KEM_PUB_LEN]);
        assert_eq!(fp.len(), 24);
        assert!(fp.split(' ').all(|g| g.len() == 4 && g.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())));
        assert_ne!(fp, member_fingerprint(&[1u8; 32], &[3u8; KEM_PUB_LEN]));
    }

    #[test]
    fn server_id_is_64_lower_hex() {
        let id = server_id_of(&[9u8; 32]);
        assert_eq!(id.len(), 64);
        assert_eq!(id, id.to_lowercase());
    }

    #[test]
    fn payloads_are_domain_separated() {
        assert!(login_payload(&[0; 32], "s", "u").starts_with(b"subraum-singularity-login-v1"));
        assert!(register_payload(&[0; 32], "s", b"u", b"").starts_with(b"subraum-singularity-register-v1"));
        assert_ne!(login_payload(&[0; 32], "s", "u"), register_payload(&[0; 32], "s", b"u", b""));
    }

    #[test]
    fn perm_bits_are_frozen() {
        assert_eq!(perm::MANAGE_CHANNELS, 64);
        assert_eq!(perm::MANAGE_SERVER, 16384);
        // Part 1 values are unchanged.
        assert_eq!(perm::SEE_CHANNEL, 1);
        assert_eq!(perm::MANAGE_INVITES, 8192);
    }

    fn message(seq: u64, text: Option<&str>) -> Message {
        Message { origin: "srv".into(), id: format!("m{seq}"), channel_id: "ch1".into(), seq, author: "a".into(), at: 1_700_000_000_000, edited_at: None, text: text.map(String::from), reply: None, files: vec![], previews: vec![], gif: None, reactions: vec![], mentions: BroadMentions::default() }
    }

    #[test]
    fn text_messages_round_trip_and_have_a_fixed_shape() {
        let server = vec![
            ServerMsg::MsgSent { req: 4, message: message(1, Some("hallo")) },
            ServerMsg::MsgPosted { message: message(2, Some("zwei\nZeilen")) },
            ServerMsg::MsgChanged { message: Message { edited_at: Some(5), ..message(2, None) } },
            ServerMsg::MsgPage { req: 9, channel_id: "ch1".into(), messages: vec![message(1, Some("a")), message(2, None)], more: true },
        ];
        for msg in server {
            let s = serde_json::to_string(&msg).unwrap();
            assert_eq!(serde_json::from_str::<ServerMsg>(&s).unwrap(), msg, "{s}");
        }
        assert_eq!(
            serde_json::to_string(&ServerMsg::MsgPosted { message: message(3, Some("x")) }).unwrap(),
            r#"{"t":"msg_posted","message":{"origin":"srv","id":"m3","channel_id":"ch1","seq":3,"author":"a","at":1700000000000,"edited_at":null,"text":"x","reply":null,"files":[],"previews":[],"gif":null,"reactions":[],"mentions":{"everyone":false,"roles":[]}}}"#
        );
        let answer = Message { reply: Some(ReplyInfo { id: "m3".into(), seq: 3, author: "a".into(), excerpt: Some("x".into()) }), ..message(4, Some("y")) };
        let s = serde_json::to_string(&ServerMsg::MsgPosted { message: answer.clone() }).unwrap();
        assert!(s.ends_with(r#""reply":{"id":"m3","seq":3,"author":"a","excerpt":"x"},"files":[],"previews":[],"gif":null,"reactions":[],"mentions":{"everyone":false,"roles":[]}}}"#), "{s}");
        assert_eq!(serde_json::from_str::<ServerMsg>(&s).unwrap(), ServerMsg::MsgPosted { message: answer });
        let f = ClientFrame { req: 3, msg: ClientMsg::MsgSend { channel_id: "c".into(), nonce: "00".into(), text: "x".into(), reply_to: Some("m3".into()), files: vec!["f1".into()], gif: None } };
        assert_eq!(serde_json::to_string(&f).unwrap(), r#"{"req":3,"t":"msg_send","channel_id":"c","nonce":"00","text":"x","reply_to":"m3","files":["f1"],"gif":null}"#);
        // A send without its file list does not parse (no shims).
        assert!(serde_json::from_str::<ClientFrame>(r#"{"req":1,"t":"msg_send","channel_id":"c","nonce":"00","text":"x","reply_to":null}"#).is_err());
        for msg in [
            ClientMsg::FileBegin { channel_id: "c".into(), name: "bild.png".into(), size: 1234 },
            ClientMsg::FileGet { channel_id: "c".into(), file_id: "f1".into() },
        ] {
            let f = ClientFrame { req: 1, msg };
            let s = serde_json::to_string(&f).unwrap();
            assert_eq!(serde_json::from_str::<ClientFrame>(&s).unwrap(), f, "{s}");
        }
        let t = ServerMsg::FileTicket { req: 2, file_id: "f1".into(), token: "tok".into() };
        assert_eq!(serde_json::to_string(&t).unwrap(), r#"{"t":"file_ticket","req":2,"file_id":"f1","token":"tok"}"#);
        let with_file = Message { files: vec![FileInfo { id: "f1".into(), name: "bild.png".into(), size: 9, image: Some("image/png".into()) }], ..message(5, Some("")) };
        let s = serde_json::to_string(&with_file).unwrap();
        assert!(s.ends_with(r#""files":[{"id":"f1","name":"bild.png","size":9,"image":"image/png"}],"previews":[],"gif":null,"reactions":[],"mentions":{"everyone":false,"roles":[]}}"#), "{s}");
assert_eq!(serde_json::from_str::<Message>(&s).unwrap(), with_file);
        let p = LinkPreview { url: "https://subraum.cc/".into(), site: Some("subraum".into()), title: Some("Titel".into()), description: None, image: Some("f9".into()) };
        let with_preview = Message { previews: vec![p], ..message(6, Some("https://subraum.cc/")) };
        let s = serde_json::to_string(&with_preview).unwrap();
        assert!(s.ends_with(r#""previews":[{"url":"https://subraum.cc/","site":"subraum","title":"Titel","description":null,"image":"f9"}],"gif":null,"reactions":[],"mentions":{"everyone":false,"roles":[]}}"#), "{s}");
        assert_eq!(serde_json::from_str::<Message>(&s).unwrap(), with_preview);
        let f = ClientFrame { req: 8, msg: ClientMsg::MsgSearch { query: "wache".into(), channel_id: None } };
        assert_eq!(serde_json::to_string(&f).unwrap(), r#"{"req":8,"t":"msg_search","query":"wache","channel_id":null}"#);
        let found = ServerMsg::MsgFound { req: 8, messages: vec![message(1, Some("Wache"))], more: false };
        let s = serde_json::to_string(&found).unwrap();
        assert_eq!(serde_json::from_str::<ServerMsg>(&s).unwrap(), found);
        let f = ClientFrame { req: 2, msg: ClientMsg::MsgHistory { channel_id: "c".into(), before: None, limit: 50 } };
        assert_eq!(serde_json::to_string(&f).unwrap(), r#"{"req":2,"t":"msg_history","channel_id":"c","before":null,"limit":50}"#);
        // No shims: a message without its nonce does not parse.
        assert!(serde_json::from_str::<ClientFrame>(r#"{"req":1,"t":"msg_send","channel_id":"c","text":"x"}"#).is_err());
    }

    #[test]
    fn reactions_have_a_fixed_wire_shape() {
        let f = ClientFrame { req: 3, msg: ClientMsg::MsgReact { channel_id: "c".into(), id: "m".into(), emoji: "👍".into(), on: true } };
        let text = r#"{"req":3,"t":"msg_react","channel_id":"c","id":"m","emoji":"👍","on":true}"#;
        assert_eq!(serde_json::to_string(&f).unwrap(), text);
        assert_eq!(serde_json::from_str::<ClientFrame>(text).unwrap(), f);
        let f = ClientFrame { req: 4, msg: ClientMsg::MsgReactionRemove { channel_id: "c".into(), id: "m".into(), emoji: "👍".into() } };
        let text = r#"{"req":4,"t":"msg_reaction_remove","channel_id":"c","id":"m","emoji":"👍"}"#;
        assert_eq!(serde_json::to_string(&f).unwrap(), text);
        assert_eq!(serde_json::from_str::<ClientFrame>(text).unwrap(), f);
        let e = ServerMsg::MsgReaction { channel_id: "c".into(), id: "m".into(), emoji: "👍".into(), user_id: "u".into(), on: false };
        let text = r#"{"t":"msg_reaction","channel_id":"c","id":"m","emoji":"👍","user_id":"u","on":false}"#;
        assert_eq!(serde_json::to_string(&e).unwrap(), text);
        assert_eq!(serde_json::from_str::<ServerMsg>(text).unwrap(), e);
        let m = Message { reactions: vec![Reaction { emoji: "👍".into(), users: vec!["a".into(), "b".into()] }, Reaction { emoji: "🎉".into(), users: vec!["b".into()] }], ..message(8, Some("x")) };
        let s = serde_json::to_string(&m).unwrap();
        assert!(s.ends_with(r#""gif":null,"reactions":[{"emoji":"👍","users":["a","b"]},{"emoji":"🎉","users":["b"]}],"mentions":{"everyone":false,"roles":[]}}"#), "{s}");
        assert_eq!(serde_json::from_str::<Message>(&s).unwrap(), m);
        // No shims: a message of protocol 12 (without its reactions) and a
        // reaction without its switch do not parse.
        assert!(serde_json::from_str::<Message>(r#"{"origin":"srv","id":"m3","channel_id":"ch1","seq":3,"author":"a","at":1,"edited_at":null,"text":"x","reply":null,"files":[],"previews":[],"gif":null}"#).is_err());
        assert!(serde_json::from_str::<ClientFrame>(r#"{"req":3,"t":"msg_react","channel_id":"c","id":"m","emoji":"👍"}"#).is_err());
        // A reaction is no snapshot event.
        let mut s = snap();
        let before = s.clone();
        assert!(!s.apply(&e));
        assert_eq!(s, before);
    }

    #[test]
    fn a_reaction_is_one_emoji_by_its_shape() {
        for good in [
            "👍",
            "😀",
            "🎉",
            // With a skin tone.
            "👍🏽",
            "👋🏻",
            // With a variation selector, and text signs that need one.
            "❤️",
            "❤",
            "☀️",
            "⭐",
            "↔️",
            "⌚",
            "▶️",
            "©️",
            "ℹ️",
            "Ⓜ️",
            "‼️",
            "㊗️",
            // Joined: a family, a profession with a skin tone, a flag made of two pictographs.
            "👨‍👩‍👧‍👦",
            "🧑🏽‍🚀",
            "🕵🏽‍♂️",
            "🏋️‍♀️",
            "🏳️‍🌈",
            "🏴‍☠️",
            "❤️‍🔥",
            // Flags: two regional indicators, and a tag sequence.
            "🇩🇪",
            "🇺🇳",
            "🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
            // Keycaps, with and without the selector.
            "1️⃣",
            "#️⃣",
            "*\u{20E3}",
        ] {
            assert!(reaction_ok(good), "{good:?}");
        }
        for bad in [
            "",
            "a",
            "ä",
            "ok",
            "1",
            "#",
            "1\u{FE0F}",
            " ",
            "👍 ",
            " 👍",
            "\n",
            "\u{0}",
            "👍\u{0}",
            // Bidi marks and overrides.
            "\u{202E}",
            "👍\u{202E}",
            "\u{2066}👍",
            "\u{200E}",
            // Two emoji, in every way of putting them together.
            "👍👍",
            "👍🎉",
            "🇩🇪🇫🇷",
            "🇩",
            "🇩🇪👍",
            "1️⃣2️⃣",
            // Joiners, selectors and tones that join or follow nothing.
            "\u{200D}",
            "👍\u{200D}",
            "\u{200D}👍",
            "👍\u{200D}\u{200D}👍",
            "\u{FE0F}",
            "🏽",
            "👍🏽🏽",
            "👍\u{FE0F}\u{FE0F}",
            // Text signs without the selector are letters.
            "©",
            "™",
            "ℹ",
            "Ⓜ",
            // Markup and text that only looks like a picture.
            "<b>",
            ":)",
            "👍a",
            "a👍",
            "\u{20E3}",
            "a\u{20E3}",
            "🏴\u{E0067}",
            "\u{E0067}\u{E007F}",
        ] {
            assert!(!reaction_ok(bad), "{bad:?}");
        }
        // The length is counted in bytes: 64 pass, 65 do not.
        let family = "👨\u{200D}👩\u{200D}👧\u{200D}👦"; // 25 bytes
        assert_eq!(family.len(), 25);
        let long = format!("{family}\u{200D}{family}\u{200D}👦\u{200D}👦"); // 25 + 3 + 25 + 3 + 4 + 3 + 4 = 67
        assert!(long.len() > REACTION_MAX_BYTES && !reaction_ok(&long));
        let fits = format!("{family}\u{200D}{family}\u{200D}👦\u{FE0F}"); // 25 + 3 + 25 + 3 + 4 + 3 = 63
        assert_eq!(fits.len(), 63);
        assert!(reaction_ok(&fits));
        let exact = format!("{family}\u{200D}{family}\u{200D}👦🏽"); // 56 + 4 + 4 = 64
        assert_eq!(exact.len(), REACTION_MAX_BYTES);
        assert!(reaction_ok(&exact));
        let over = format!("{exact}\u{FE0F}");
        assert_eq!(over.len(), 67);
        assert!(!reaction_ok(&over));
        assert_eq!((MAX_MESSAGE_REACTIONS, MAX_REACTION_ROWS), (20, 500));
    }

    /// The emoji the app offers (its picker's list) all have the shape the
    /// server accepts. The list changes with Unicode, the rule must not
    /// have to.
    #[test]
    fn every_emoji_the_app_ships_is_a_valid_reaction() {
        let list: serde_json::Value = serde_json::from_str(include_str!("../../../apps/companion/src/lib/emoji-data.json")).unwrap();
        let mut seen = 0;
        for group in list["groups"].as_array().unwrap() {
            for item in group["items"].as_array().unwrap() {
                let emoji = item[0].as_str().unwrap();
                assert!(reaction_ok(emoji), "{emoji:?} {:x?}", emoji.chars().map(u32::from).collect::<Vec<_>>());
                seen += 1;
            }
        }
        assert!(seen > 1000, "{seen}");
    }

    const U1: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    const U2: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";

    #[test]
    fn mention_tokens_are_read_from_the_text() {
        let tokens = |users: &[&str], roles: &[&str], everyone: bool| MentionTokens { users: ids(users), roles: ids(roles), everyone };
        assert_eq!(mentions_in(""), MentionTokens::default());
        assert_eq!(mentions_in("kein Token, auch nicht @Kira oder @alle"), MentionTokens::default());
        // Each kind, anywhere in the text, each id once, in order.
        assert_eq!(mentions_in(&format!("<@{U1}>")), tokens(&[U1], &[], false));
        assert_eq!(mentions_in(&format!("hallo <@{U2}>, <@{U1}> und nochmal<@{U2}>!")), tokens(&[U2, U1], &[], false));
        assert_eq!(mentions_in(&format!("<@&{U1}> ä <@&{U1}>")), tokens(&[], &[U1], false));
        assert_eq!(mentions_in("ü<@everyone>ü <@everyone>"), tokens(&[], &[], true));
        assert_eq!(mentions_in(&format!("<@{U1}><@&{U2}><@everyone>")), tokens(&[U1], &[U2], true));
        // The ids of the built-in roles are no UUIDs.
        assert_eq!(mentions_in("<@&owner> <@&admin> <@&moderator> <@&member>"), tokens(&[], &["owner", "admin", "moderator", "member"], false));
        for no in ["<@&Owner>", "<@&owners>", "<@&own>", "<@&>", "<@& owner>", "<@&everyone>", "<@&member", "<@owner>", "<@member>"] {
            assert_eq!(mentions_in(no), MentionTokens::default(), "{no:?}");
        }
        // Inside a code span and a code block too: the server reads no Markdown.
        assert_eq!(mentions_in(&format!("`<@{U1}>` ```\n<@everyone>\n```")), tokens(&[U1], &[], true));
        // A channel mention notifies nobody.
        assert_eq!(mentions_in(&format!("<#{U1}> <@#{U1}>")), MentionTokens::default());
        // What is not exactly a token is text: cut, upper case, wrong length, spaces, another bracket.
        let upper = U1.to_uppercase();
        for no in [
            "<@>".to_string(),
            "<@".to_string(),
            "<".to_string(),
            format!("<@{}", U1),
            format!("<@{}>", &U1[..35]),
            format!("<@{}0>", U1),
            format!("<@{upper}>"),
            format!("<@ {U1}>"),
            format!("<@{U1} >"),
            format!("@{U1}>"),
            format!("<@{}>", U1.replace('-', "_")),
            format!("<@{}>", U1.replace('-', "")),
            format!("<@&{upper}>"),
            format!("<@&{}>", &U1[..35]),
            "<@everyone".to_string(),
            "<@Everyone>".to_string(),
            "<@every one>".to_string(),
            "<@here>".to_string(),
            format!("<@{}…", &U1[..20]),
            "<@äöü>".to_string(),
            "<@&ä>".to_string(),
        ] {
            assert_eq!(mentions_in(&no), MentionTokens::default(), "{no:?}");
        }
        // A broken token does not hide the one behind it.
        assert_eq!(mentions_in(&format!("<@<@{U1}> <@&<@everyone>")), tokens(&[U1], &[], true));
        // The limits: fifty members, five roles; the rest is text.
        let uuid = |n: usize| format!("00000000-0000-4000-8000-{n:012x}");
        let many: String = (0..MAX_MESSAGE_MENTIONS + 5).map(|n| format!("<@{}> ", uuid(n))).collect();
        let got = mentions_in(&many);
        assert_eq!(got.users.len(), MAX_MESSAGE_MENTIONS);
        assert_eq!((got.users[0].clone(), got.users[MAX_MESSAGE_MENTIONS - 1].clone()), (uuid(0), uuid(MAX_MESSAGE_MENTIONS - 1)));
        let many: String = (0..MAX_ROLE_MENTIONS + 3).map(|n| format!("<@&{}>", uuid(n))).collect();
        assert_eq!(mentions_in(&format!("{many}<@&owner>")).roles, (0..MAX_ROLE_MENTIONS).map(uuid).collect::<Vec<_>>());
        assert_eq!((MAX_MESSAGE_MENTIONS, MAX_ROLE_MENTIONS, MAX_UNREAD_MENTIONS), (50, 5, 100));
        // The shapes of stage 1 are what they were.
        assert_eq!(MENTION_EVERYONE, "<@everyone>");
        assert!(mentions_in(MENTION_EVERYONE).everyone);
    }

    #[test]
    fn an_excerpt_may_cut_a_mention_token() {
        // 130 characters, then a role token that the cut at 140 goes through.
        let text = format!("{} <@&{U1}> <@everyone>", "ä".repeat(130));
        let cut = excerpt_of(&text);
        assert_eq!(cut.chars().count(), MAX_EXCERPT_CHARS);
        assert!(cut.ends_with('…'));
        assert_eq!(mentions_in(&cut), MentionTokens::default(), "a cut token mentions nobody");
        // And cut exactly behind a whole token it still reads.
        let text = format!("{} <@everyone> und mehr {}", "x".repeat(MAX_EXCERPT_CHARS - 13), "y".repeat(50));
        assert!(mentions_in(&excerpt_of(&text)).everyone);
    }

    #[test]
    fn mentions_have_a_fixed_wire_shape() {
        let f = ClientFrame { req: 5, msg: ClientMsg::MentionsRead { channel_id: "c".into(), upto: 7 } };
        let text = r#"{"req":5,"t":"mentions_read","channel_id":"c","upto":7}"#;
        assert_eq!(serde_json::to_string(&f).unwrap(), text);
        assert_eq!(serde_json::from_str::<ClientFrame>(text).unwrap(), f);
        let head = MentionHead { channel_id: "c".into(), direct: 2, broad: 1 };
        let e = ServerMsg::Mentioned { channel_id: "c".into(), id: "m".into(), seq: 7, author: "a".into(), broad: false, head: head.clone() };
        let text = r#"{"t":"mentioned","channel_id":"c","id":"m","seq":7,"author":"a","broad":false,"head":{"channel_id":"c","direct":2,"broad":1}}"#;
        assert_eq!(serde_json::to_string(&e).unwrap(), text);
        assert_eq!(serde_json::from_str::<ServerMsg>(text).unwrap(), e);
        let e = ServerMsg::MentionsChanged { head };
        let text = r#"{"t":"mentions_changed","head":{"channel_id":"c","direct":2,"broad":1}}"#;
        assert_eq!(serde_json::to_string(&e).unwrap(), text);
        assert_eq!(serde_json::from_str::<ServerMsg>(text).unwrap(), e);
        let m = Message { mentions: BroadMentions { everyone: true, roles: vec!["moderator".into(), U1.into()] }, ..message(9, Some("x")) };
        let s = serde_json::to_string(&m).unwrap();
        assert!(s.ends_with(&format!(r#""reactions":[],"mentions":{{"everyone":true,"roles":["moderator","{U1}"]}}}}"#)), "{s}");
        assert_eq!(serde_json::from_str::<Message>(&s).unwrap(), m);
        assert!(BroadMentions::default().is_empty() && !m.mentions.is_empty());
        // No shims: a message without what was honoured, a snapshot without its heads.
        assert!(serde_json::from_str::<Message>(r#"{"origin":"srv","id":"m3","channel_id":"ch1","seq":3,"author":"a","at":1,"edited_at":null,"text":"x","reply":null,"files":[],"previews":[],"gif":null,"reactions":[]}"#).is_err());
        let mut snapshot = serde_json::to_value(snap()).unwrap();
        assert_eq!(snapshot["mentions"], serde_json::json!([]));
        snapshot.as_object_mut().unwrap().remove("mentions");
        assert!(serde_json::from_value::<Snapshot>(snapshot).is_err());
        assert!(serde_json::from_str::<ClientFrame>(r#"{"req":5,"t":"mentions_read","channel_id":"c"}"#).is_err());
    }

    #[test]
    fn viewers_have_a_fixed_wire_shape() {
        let f = ClientFrame { req: 6, msg: ClientMsg::GetViewers { channel_id: "c".into() } };
        let text = r#"{"req":6,"t":"get_viewers","channel_id":"c"}"#;
        assert_eq!(serde_json::to_string(&f).unwrap(), text);
        assert_eq!(serde_json::from_str::<ClientFrame>(text).unwrap(), f);
        let r = ServerMsg::Viewers { req: 6, channel_id: "c".into(), users: vec!["a".into(), "b".into()] };
        let text = r#"{"t":"viewers","req":6,"channel_id":"c","users":["a","b"]}"#;
        assert_eq!(serde_json::to_string(&r).unwrap(), text);
        assert_eq!(serde_json::from_str::<ServerMsg>(text).unwrap(), r);
        let e = ServerMsg::ViewersChanged { channel_id: "c".into() };
        let text = r#"{"t":"viewers_changed","channel_id":"c"}"#;
        assert_eq!(serde_json::to_string(&e).unwrap(), text);
        assert_eq!(serde_json::from_str::<ServerMsg>(text).unwrap(), e);
        // Neither changes the snapshot: the list is asked for when it is shown.
        let mut s = snap();
        let before = s.clone();
        assert!(!s.apply(&r) && !s.apply(&e));
        assert_eq!(s, before);
    }

    #[test]
    fn mention_heads_follow_the_events() {
        let mut s = snap();
        let head = |channel: &str, direct: u32, broad: u32| MentionHead { channel_id: channel.into(), direct, broad };
        let mentioned = |h: MentionHead| ServerMsg::Mentioned { channel_id: h.channel_id.clone(), id: "m".into(), seq: 1, author: "b".into(), broad: false, head: h };
        // A mention sets the head of its channel, the next one replaces it.
        assert!(s.apply(&mentioned(head("h1", 1, 0))));
        assert!(s.apply(&mentioned(head("h2", 0, 1))));
        assert!(s.apply(&mentioned(head("h1", 2, 3))));
        assert_eq!(s.mentions, vec![head("h2", 0, 1), head("h1", 2, 3)]);
        // Read in part, then all of it: a head without a count is gone.
        assert!(s.apply(&ServerMsg::MentionsChanged { head: head("h1", 0, 3) }));
        assert_eq!(s.mentions, vec![head("h2", 0, 1), head("h1", 0, 3)]);
        assert!(s.apply(&ServerMsg::MentionsChanged { head: head("h1", 0, 0) }));
        assert_eq!(s.mentions, vec![head("h2", 0, 1)]);
        assert!(s.apply(&ServerMsg::MentionsChanged { head: head("nope", 0, 0) }));
        assert_eq!(s.mentions.len(), 1);
        // A channel that is deleted, or hidden from now on, takes its head along.
        assert!(s.apply(&ServerMsg::ChannelDeleted { id: "h2".into() }));
        assert!(s.mentions.is_empty());
    }

    #[test]
    fn text_is_cleaned_and_bounded() {
        assert_eq!(clean_text("  hallo \n").as_deref(), Some("hallo"));
        assert_eq!(clean_text("a\r\nb\rc\td").as_deref(), Some("a\nb\nc\td"), "line endings become \\n, tabs stay");
        assert_eq!(clean_text("ä€😀").as_deref(), Some("ä€😀"));
        for bad in ["", "   ", "\n\n", "a\u{0}b", "a\u{1b}[31m", "a\u{202E}b", "a\u{2066}b", "\u{7f}"] {
            assert_eq!(clean_text(bad), None, "{bad:?}");
        }
        // Counted in characters, not bytes, after trimming.
        assert!(clean_text(&"ä".repeat(MAX_TEXT_CHARS)).is_some());
        assert!(clean_text(&"ä".repeat(MAX_TEXT_CHARS + 1)).is_none());
        assert!(clean_text(&format!("  {}  ", "x".repeat(MAX_TEXT_CHARS))).is_some());
    }

    #[test]
    fn file_names_are_reduced_to_a_plain_name() {
        for (raw, want) in [
            ("bild.png", "bild.png"),
            ("  Bericht 2026.pdf  ", "Bericht 2026.pdf"),
            ("/etc/passwd", "passwd"),
            ("C:\\Users\\x\\geheim.txt", "geheim.txt"),
            ("../../../boot.ini", "boot.ini"),
            ("..hidden", "hidden"),
            (".bashrc", "bashrc"),
            ("a\u{0}b\u{202E}gnp.exe", "abgnp.exe"),
            ("ordner/", ""),
        ] {
            assert_eq!(clean_file_name(raw).unwrap_or_default(), want, "{raw:?}");
        }
        for bad in ["", "   ", "...", "/", "\\", "\u{0}"] {
            assert_eq!(clean_file_name(bad), None, "{bad:?}");
        }
        let long = format!("{}.tar.gz", "ä".repeat(300));
        let cut = clean_file_name(&long).unwrap();
        assert_eq!(cut.chars().count(), MAX_FILE_NAME_CHARS);
        assert!(cut.ends_with(".gz"));
        assert_eq!(clean_file_name(&"x".repeat(MAX_FILE_NAME_CHARS)).unwrap().len(), MAX_FILE_NAME_CHARS);
    }

    #[test]
    fn images_are_recognised_by_their_first_bytes_only() {
        assert_eq!(sniff_image(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"), Some("image/png"));
        assert_eq!(sniff_image(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10]), Some("image/jpeg"));
        assert_eq!(sniff_image(b"GIF89a\x01\0"), Some("image/gif"));
        assert_eq!(sniff_image(b"GIF87a"), Some("image/gif"));
        assert_eq!(sniff_image(b"RIFF\x10\0\0\0WEBPVP8 "), Some("image/webp"));
        for no in [&b""[..], b"GIF", b"RIFF\x10\0\0\0WAVE", b"<svg xmlns=", b"<html>", b"%PDF-1.7", b"MZ\x90\0", b"\x89PN"] {
            assert_eq!(sniff_image(no), None, "{no:?}");
        }
    }

    #[test]
    fn text_with_files_may_be_empty() {
        assert_eq!(clean_text_with_files("").as_deref(), Some(""));
        assert_eq!(clean_text_with_files("  \n ").as_deref(), Some(""));
        assert_eq!(clean_text_with_files(" hier ").as_deref(), Some("hier"));
        assert_eq!(clean_text_with_files("a\u{0}b"), None);
        assert_eq!(clean_text_with_files(&"x".repeat(MAX_TEXT_CHARS + 1)), None);
    }

    fn gif() -> GifRef {
        GifRef { provider: "klipy".into(), id: "4551195970372378".into(), title: "Greetings: Man Waving Hello".into(), url: "https://static.klipy.com/ii/d7aec6f6/ec/f3/0fbcxcN4.webp".into(), width: 640, height: 640 }
    }

    #[test]
    fn a_gif_reference_must_point_at_the_provider() {
        assert!(gif_ok(&gif()));
        for host in GIF_MEDIA_HOSTS {
            assert!(gif_url_ok(&format!("https://{host}/a/b_c-d.gif")), "{host}");
        }
        for bad in [
            "",
            "http://static.klipy.com/a.gif",
            "https://static.klipy.com",
            "https://static.klipy.com/",
            "https://static.klipy.com/a.png",
            "https://static.klipy.com/a.gif?x=1",
            "https://static.klipy.com/a.gif#x",
            "https://static.klipy.com/../a.gif",
            "https://static.klipy.com//evil.example/a.gif",
            "https://static.klipy.com/a b.gif",
            "https://static.klipy.com/%2e%2e/a.gif",
            "https://static.klipy.com.evil.example/a.gif",
            "https://evil.example/static.klipy.com/a.gif",
            "https://static.klipy.com@evil.example/a.gif",
            "https://static.klipy.com:8443/a.gif",
            "https://STATIC.klipy.com/a.gif",
            "https://static3.klipy.com/a.gif",
            "https://api.klipy.com/a.gif",
            "javascript:alert(1)//static.klipy.com/a.gif",
            "data:image/gif;base64,AAAA",
        ] {
            assert!(!gif_url_ok(bad), "{bad:?}");
        }
        assert!(!gif_url_ok(&format!("https://static.klipy.com/{}.gif", "a".repeat(300))));
        let bad = |f: &dyn Fn(&mut GifRef)| {
            let mut g = gif();
            f(&mut g);
            !gif_ok(&g)
        };
        assert!(bad(&|g| g.provider = "giphy".into()));
        assert!(bad(&|g| g.id = String::new()));
        assert!(bad(&|g| g.id = "a b".into()));
        assert!(bad(&|g| g.id = "x".repeat(65)));
        assert!(bad(&|g| g.title = "x".repeat(201)));
        assert!(bad(&|g| g.title = "a\u{202E}b".into()));
        assert!(bad(&|g| g.url = "https://evil.example/a.gif".into()));
        assert!(bad(&|g| g.width = 0));
        assert!(bad(&|g| g.height = 5000));
        // An empty title is fine.
        assert!(!bad(&|g| g.title = String::new()));
        let m = Message { gif: Some(gif()), ..message(7, Some("")) };
        let s = serde_json::to_string(&m).unwrap();
        assert!(s.contains(r#""gif":{"provider":"klipy","id":"4551195970372378","title":"Greetings: Man Waving Hello","url":"https://static.klipy.com/ii/d7aec6f6/ec/f3/0fbcxcN4.webp","width":640,"height":640}"#), "{s}");
        assert_eq!(serde_json::from_str::<Message>(&s).unwrap(), m);
    }

    #[test]
    fn links_are_taken_from_the_text_as_they_stand() {
        assert_eq!(extract_links("siehe https://subraum.cc/get. Und (http://a.example/x), fertig"), ["https://subraum.cc/get", "http://a.example/x"]);
        assert_eq!(extract_links("[die Seite](https://subraum.cc/a?b=c#d) und <https://b.example>"), ["https://subraum.cc/a?b=c#d", "https://b.example"]);
        // The first three different ones, in order.
        assert_eq!(
            extract_links("https://1.example https://2.example https://1.example https://3.example https://4.example"),
            ["https://1.example", "https://2.example", "https://3.example"]
        );
        // Not inside a word, not in code, not other schemes, not a bare scheme.
        for none in ["xhttps://a.example", "`https://a.example`", "```\nhttps://a.example\n```", "ftp://a.example javascript:alert(1)", "https://", "kein Link", ""] {
            assert!(extract_links(none).is_empty(), "{none:?}");
        }
        assert_eq!(extract_links("ä https://ä.example/ö ü"), ["https://ä.example/ö"]);
        assert!(extract_links(&format!("https://a.example/{}", "x".repeat(2000))).is_empty());
    }

    #[test]
    fn search_queries_are_bounded() {
        assert_eq!(clean_query("  Wache Nord ").as_deref(), Some("Wache Nord"));
        assert_eq!(clean_query("äö").as_deref(), Some("äö"));
        for bad in ["", " ", "a", " a ", "a\u{0}b", &"x".repeat(MAX_QUERY_CHARS + 1)] {
            assert_eq!(clean_query(bad), None, "{bad:?}");
        }
        assert!(clean_query(&"x".repeat(MAX_QUERY_CHARS)).is_some());
    }

    #[test]
    fn excerpts_are_one_short_line() {
        assert_eq!(excerpt_of("  Lage\n\n ruhig\t hier "), "Lage ruhig hier");
        assert_eq!(excerpt_of(""), "");
        let exact = "ä".repeat(MAX_EXCERPT_CHARS);
        assert_eq!(excerpt_of(&exact), exact);
        let long = excerpt_of(&"ä".repeat(MAX_EXCERPT_CHARS + 1));
        assert_eq!(long.chars().count(), MAX_EXCERPT_CHARS);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn nonces_and_page_limits() {
        assert!(valid_text_nonce(&"0a".repeat(16)));
        for bad in ["", &"0a".repeat(15), &"0a".repeat(17), &"0A".repeat(16), &"zz".repeat(16), &" a".repeat(16)] {
            assert!(!valid_text_nonce(bad), "{bad:?}");
        }
        assert_eq!((page_limit(0), page_limit(1), page_limit(50), page_limit(51), page_limit(u32::MAX)), (1, 1, 50, 50, 50));
    }

    #[test]
    fn text_heads_follow_the_messages() {
        let mut s = snap();
        assert!(s.apply(&ServerMsg::MsgPosted { message: message(1, Some("a")) }));
        assert!(s.apply(&ServerMsg::MsgSent { req: 1, message: message(2, Some("b")) }));
        assert_eq!(s.text_heads, vec![TextHead { channel_id: "ch1".into(), last_seq: 2 }]);
        // An older message arriving late never moves the head back.
        assert!(s.apply(&ServerMsg::MsgPosted { message: message(1, Some("a")) }));
        assert_eq!(s.text_heads[0].last_seq, 2);
        // Edits, deletions and pages are no snapshot events.
        assert!(!s.apply(&ServerMsg::MsgChanged { message: message(2, None) }));
        assert!(!s.apply(&ServerMsg::MsgPage { req: 1, channel_id: "ch1".into(), messages: vec![], more: false }));
        assert!(s.apply(&ServerMsg::ChannelDeleted { id: "ch1".into() }));
        assert!(s.text_heads.is_empty());
    }

    #[test]
    fn rank_rules() {
        let roles = vec![
            Role { id: ROLE_OWNER.into(), name: "O".into(), perms: perm::ALL, builtin: true, rank: RANK_OWNER, self_assign: false },
            Role { id: ROLE_MODERATOR.into(), name: "M".into(), perms: perm::MODERATOR_DEFAULT, builtin: true, rank: RANK_MODERATOR, self_assign: false },
            Role { id: ROLE_MEMBER.into(), name: "m".into(), perms: perm::MEMBER_DEFAULT, builtin: true, rank: 0, self_assign: false },
        ];
        assert_eq!(rank_of(&roles, &[ROLE_MEMBER.into()]), 0);
        assert_eq!(rank_of(&roles, &[ROLE_MEMBER.into(), ROLE_MODERATOR.into()]), RANK_MODERATOR);
        assert_eq!(rank_of(&roles, &["gone".into()]), 0);
        // Strictly below the actor, nothing the actor lacks, no unknown bit.
        let p = perm::MODERATOR_DEFAULT;
        assert!(may_shape_role(RANK_MODERATOR, p, RANK_MODERATOR - 1, perm::KICK_MEMBERS));
        assert!(!may_shape_role(RANK_MODERATOR, p, RANK_MODERATOR, perm::KICK_MEMBERS));
        assert!(!may_shape_role(RANK_MODERATOR, p, 1, perm::MANAGE_ROLES));
        assert!(!may_shape_role(RANK_OWNER, perm::ALL, RANK_OWNER, 0));
        assert!(may_shape_role(RANK_OWNER, perm::ALL, RANK_MAX, perm::ALL));
        assert!(!may_shape_role(RANK_OWNER, u64::MAX, 1, 1 << 40));
        // Bit 20 is a right since protocol 13, bit 21 since 14, bit 22 is none.
        assert!(may_shape_role(RANK_OWNER, perm::ALL, 1, perm::MENTION_ROLES));
        assert!(may_shape_role(RANK_OWNER, perm::ALL, 1, perm::MANAGE_ONBOARDING));
        assert!(!may_shape_role(RANK_OWNER, u64::MAX, 1, 1 << 22));
    }

    #[test]
    fn password_rule() {
        assert!(password_ok("Raid 2026!"));
        assert!(password_ok("äöüß"));
        assert!(!password_ok("abc"));
        assert!(!password_ok(" abcd"));
        assert!(!password_ok("abcd "));
        assert!(!password_ok("ab\tcd"));
        assert!(!password_ok(&"x".repeat(PASSWORD_MAX + 1)));
        let mut s = snap();
        assert!(s.apply(&ServerMsg::ServerPasswordChanged { set: true }));
        assert!(s.password_set);
    }

    #[test]
    fn reasons_are_cleaned() {
        assert_eq!(clean_reason("  "), Some(String::new()));
        assert_eq!(clean_reason(" Spam "), Some("Spam".into()));
        assert_eq!(clean_reason("a\nb"), None);
        assert_eq!(clean_reason(&"x".repeat(REASON_MAX + 1)), None);
    }

    #[test]
    fn role_events_apply() {
        let mut s = snap();
        let r = Role { id: "r1".into(), name: "R".into(), perms: perm::KICK_MEMBERS, builtin: false, rank: 5, self_assign: false };
        assert!(s.apply(&ServerMsg::RoleUpserted { role: r.clone() }));
        s.members[0].roles.push("r1".into());
        let uid = s.members[0].user_id.clone();
        assert_eq!(s.rank_of(&uid).max(5), s.rank_of(&uid));
        assert!(s.apply(&ServerMsg::RoleDeleted { id: "r1".into() }));
        assert!(s.roles.iter().all(|x| x.id != "r1"));
        assert!(s.members.iter().all(|m| !m.roles.contains(&"r1".to_string())));
        assert!(is_terminal(ERR_KICKED) && is_terminal(ERR_BANNED));
    }

    #[test]
    fn version_and_perm_bits_part_4() {
        assert_eq!(SINGULARITY_PROTOCOL_VERSION, 14);
        assert_eq!(perm::MANAGE_VOICE_ENCRYPTION, 32768);
        assert_eq!(perm::MANAGE_COMMANDERS, 65536);
        assert_eq!(perm::MANAGE_MESSAGES, 131072);
        assert_eq!(perm::MOVE_MEMBERS, 262144);
        assert_eq!(perm::VIEW_AUDIT, 524288);
        assert_eq!(perm::MENTION_ROLES, 1048576);
        assert_eq!(perm::MANAGE_ONBOARDING, 2097152);
        assert_eq!(perm::ALL, 4194303);
        assert_eq!(perm::ALL & perm::MENTION_ROLES, perm::MENTION_ROLES, "ALL covers bit 20");
        // Every member may write and attach from the start (part 4), and
        // mention roles and everyone until an admin takes that away
        // (protocol 13).
        assert_eq!(perm::MEMBER_DEFAULT, 7 | perm::WRITE | perm::ATTACH | perm::MENTION_ROLES);
        assert_eq!(perm::MODERATOR_DEFAULT & perm::MENTION_ROLES, perm::MENTION_ROLES);
        assert_eq!(perm::MEMBER_DEFAULT & perm::MANAGE_MESSAGES, 0);
        // Until roles can be edited, only the owner whispers into channels or commands.
        assert_eq!(perm::MEMBER_DEFAULT & (perm::WHISPER_CHANNEL | perm::CHANNEL_COMMANDER | perm::MANAGE_COMMANDERS), 0);
    }

    #[test]
    fn whisper_wire_shapes() {
        let f = ClientFrame { req: 4, msg: ClientMsg::VoiceTargetSet { slot: 2, channels: vec!["c".into()], users: vec![] } };
        assert_eq!(serde_json::to_string(&f).unwrap(), r#"{"req":4,"t":"voice_target_set","slot":2,"channels":["c"],"users":[]}"#);
        let f = ClientFrame { req: 5, msg: ClientMsg::VoiceCommander { user_id: "u".into(), on: true } };
        assert_eq!(serde_json::to_string(&f).unwrap(), r#"{"req":5,"t":"voice_commander","user_id":"u","on":true}"#);
        let f = ClientFrame { req: 6, msg: ClientMsg::SetWhisperBlock { user_id: "u".into(), on: true } };
        assert_eq!(serde_json::to_string(&f).unwrap(), r#"{"req":6,"t":"set_whisper_block","user_id":"u","on":true}"#);
        assert_eq!(
            serde_json::to_string(&ServerMsg::VoiceSource { slot: 9, from: target_member(false), on: true }).unwrap(),
            r#"{"t":"voice_source","slot":9,"from":{"user_id":"b","sid":"00112233aabbccdd","kind":"announce","remote":null},"on":true}"#
        );
        for (kind, text) in [(WhisperKind::Direct, r#""direct""#), (WhisperKind::Announce, r#""announce""#), (WhisperKind::Command, r#""command""#)] {
            assert_eq!(serde_json::to_string(&kind).unwrap(), text);
        }
        for (msg, tag) in [
            (ServerMsg::VoiceTarget { req: None, slot: 9, members: vec![], dropped: vec![] }, "voice_target"),
            (ServerMsg::VoiceTargetPeer { slot: 1, member: target_member(false), on: false }, "voice_target_peer"),
            (ServerMsg::VoiceTargetDropped { slot: 1, dropped: vec![] }, "voice_target_dropped"),
            (ServerMsg::WhisperBlock { req: 1, user_id: "b".into(), on: true }, "whisper_block"),
        ] {
            assert!(serde_json::to_string(&msg).unwrap().starts_with(&format!(r#"{{"t":"{tag}","#)), "{tag}");
        }
    }

    #[test]
    fn a_part_2_voice_key_without_slot_does_not_parse() {
        assert!(serde_json::from_str::<ServerMsg>(r#"{"t":"voice_key","from":"a","epoch":1,"kem":null,"wrapped":"w","sig":"s"}"#).is_err());
        assert!(serde_json::from_str::<ClientFrame>(r#"{"req":1,"t":"voice_key_request","from":"a"}"#).is_err());
        assert!(serde_json::from_str::<ClientFrame>(
            r#"{"req":1,"t":"voice_keys","keys":[{"to":"u","epoch":1,"kem":null,"wrapped":"w","sig":"s"}]}"#
        )
        .is_err());
        assert!(serde_json::from_str::<VoiceStateInfo>(r#"{"user_id":"a","channel_id":"c","muted":false,"deafened":false}"#).is_err());
    }

    #[test]
    fn protocol_11_fields_are_mandatory() {
        // No defaults: a frame of protocol 10 does not parse.
        assert!(serde_json::from_str::<VoiceStateInfo>(r#"{"user_id":"a","channel_id":"c","muted":false,"deafened":false,"commander":false}"#).is_err());
        assert!(serde_json::from_str::<ClientFrame>(r#"{"req":1,"t":"ban","user_id":"u","reason":""}"#).is_err());
        assert!(serde_json::from_str::<Member>(r#"{"user_id":"u","name":"n","sign_pub":"","kem_pub":"","online":true,"roles":[]}"#).is_err());
        let f: ClientFrame = serde_json::from_str(r#"{"req":1,"t":"voice_server_mute","user_id":"u","on":true}"#).unwrap();
        assert_eq!(f.msg, ClientMsg::VoiceServerMute { user_id: "u".into(), on: true });
        let f: ClientFrame = serde_json::from_str(r#"{"req":1,"t":"transfer_owner","user_id":"u"}"#).unwrap();
        assert_eq!(f.msg, ClientMsg::TransferOwner { user_id: "u".into() });
    }

    #[test]
    fn apply_sets_my_consent_deadline() {
        let mut s = snap();
        assert!(s.apply(&ServerMsg::ConsentDue { version: 2, due_at: Some(99) }));
        assert_eq!(s.consent_due, Some(99));
        // My consent in time: nothing is due any more.
        assert!(s.apply(&ServerMsg::ConsentDue { version: 2, due_at: None }));
        assert_eq!(s.consent_due, None);
    }

    #[test]
    fn another_version_of_the_rules_clears_my_deadline() {
        let mut s = snap();
        let info = |v| OnboardingInfo { questions_rev: 1, has_questions: false, rules_version: v, start_channel: None };
        s.apply(&ServerMsg::OnboardingChanged { info: info(Some(2)) });
        s.apply(&ServerMsg::ConsentDue { version: 2, due_at: Some(99) });
        // Questions or the start channel changed: the deadline stays.
        let mut same = info(Some(2));
        same.questions_rev = 5;
        s.apply(&ServerMsg::OnboardingChanged { info: same });
        assert_eq!(s.consent_due, Some(99));
        // A newer version (its own deadline, if any, follows as `ConsentDue`).
        s.apply(&ServerMsg::OnboardingChanged { info: info(Some(3)) });
        assert_eq!(s.consent_due, None);
        s.apply(&ServerMsg::ConsentDue { version: 3, due_at: Some(120) });
        // The rules switched off.
        s.apply(&ServerMsg::OnboardingChanged { info: info(None) });
        assert_eq!(s.consent_due, None);
    }

    #[test]
    fn apply_tracks_whisper_blocks_and_commander() {
        let mut s = snap();
        assert!(s.apply(&ServerMsg::WhisperBlock { req: 1, user_id: "b".into(), on: true }));
        assert!(s.apply(&ServerMsg::WhisperBlock { req: 2, user_id: "b".into(), on: true }));
        assert_eq!(s.whisper_blocks, vec!["b".to_string()]);
        assert!(s.apply(&ServerMsg::WhisperBlock { req: 3, user_id: "b".into(), on: false }));
        assert!(s.whisper_blocks.is_empty());
        s.apply(&ServerMsg::WhisperBlock { req: 4, user_id: "b".into(), on: true });
        assert!(s.apply(&ServerMsg::MemberLeft { user_id: "b".into() }));
        assert!(s.whisper_blocks.is_empty());

        let mut st = voice_state("a", "h1");
        st.commander = true;
        s.apply(&ServerMsg::VoiceState { user_id: "a".into(), state: Some(st.clone()) });
        assert!(s.voice[0].commander);
        st.commander = false;
        s.apply(&ServerMsg::VoiceState { user_id: "a".into(), state: Some(st) });
        assert!(!s.voice[0].commander);
    }

    #[test]
    fn voice_join_wire_shape() {
        let f = ClientFrame { req: 3, msg: ClientMsg::VoiceJoin { channel_id: "c".into(), sid: "00112233aabbccdd".into(), kem_pub: "k".into(), kem_sig: "s".into() } };
        assert_eq!(
            serde_json::to_string(&f).unwrap(),
            r#"{"req":3,"t":"voice_join","channel_id":"c","sid":"00112233aabbccdd","kem_pub":"k","kem_sig":"s"}"#
        );
    }

    #[test]
    fn snapshot_tracks_voice_state() {
        let mut s = snap();
        let st = voice_state("a", "ch1");
        assert!(s.apply(&ServerMsg::VoiceState { user_id: "a".into(), state: Some(st.clone()) }));
        assert_eq!(s.voice, vec![st]);
        assert!(s.apply(&ServerMsg::ChannelDeleted { id: "ch1".into() }));
        assert!(s.voice.is_empty());
        // upsert replaces, None removes, MemberLeft removes.
        let mut m = voice_state("a", "ch2");
        s.apply(&ServerMsg::VoiceState { user_id: "a".into(), state: Some(m.clone()) });
        m.muted = true;
        s.apply(&ServerMsg::VoiceState { user_id: "a".into(), state: Some(m.clone()) });
        assert_eq!(s.voice, vec![m]);
        s.apply(&ServerMsg::VoiceState { user_id: "a".into(), state: None });
        assert!(s.voice.is_empty());
        s.apply(&ServerMsg::VoiceState { user_id: "b".into(), state: Some(voice_state("b", "ch2")) });
        assert!(s.apply(&ServerMsg::MemberLeft { user_id: "b".into() }));
        assert!(s.voice.is_empty());
    }

    #[test]
    fn snapshot_apply_events() {
        let mut s = snap();
        assert!(s.apply(&ServerMsg::CategoryUpserted { category: cat("c2", 1) }));
        assert_eq!(s.categories.len(), 2);
        let mut renamed = cat("c1", 5);
        renamed.name = "new".into();
        assert!(s.apply(&ServerMsg::CategoryUpserted { category: renamed.clone() }));
        assert_eq!(s.categories.len(), 2);
        assert_eq!(s.categories[0], renamed);
        assert!(s.apply(&ServerMsg::CategoryDeleted { id: "c2".into() }));
        assert_eq!(s.categories.len(), 1);

        let mut c = chan("h1", "c1");
        c.kind = ChannelKind::Forum;
        assert!(s.apply(&ServerMsg::ChannelUpserted { channel: c.clone() }));
        assert_eq!(s.channels, vec![c]);
        assert!(s.apply(&ServerMsg::ChannelUpserted { channel: chan("h2", "c1") }));
        assert_eq!(s.channels.len(), 2);
        assert!(s.apply(&ServerMsg::ChannelDeleted { id: "h1".into() }));
        assert_eq!(s.channels.len(), 1);
        assert_eq!(s.channels[0].id, "h2");

        let mut b = member("b", &[ROLE_MEMBER], true);
        b.name = "Bee".into();
        assert!(s.apply(&ServerMsg::MemberUpserted { member: b.clone() }));
        assert_eq!(s.members.len(), 2);
        assert_eq!(s.members[1], b);
        assert!(s.apply(&ServerMsg::MemberUpserted { member: member("c", &[], false) }));
        assert_eq!(s.members.len(), 3);
        assert!(s.apply(&ServerMsg::MemberLeft { user_id: "c".into() }));
        assert_eq!(s.members.len(), 2);

        assert!(s.apply(&ServerMsg::Presence { user_id: "b".into(), online: false }));
        assert!(!s.members[1].online);
        assert!(s.apply(&ServerMsg::ServerRenamed { name: "Neu".into() }));
        assert_eq!(s.server_name, "Neu");

        let before = s.clone();
        assert!(!s.apply(&ServerMsg::Ok { req: 1 }));
        assert_eq!(s, before);
    }

    fn ids(v: &[&str]) -> Vec<Id> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn only(roles: &[&str], users: &[&str]) -> Access {
        Access::Only { roles: ids(roles), users: ids(users) }
    }

    #[test]
    fn visibility_rule() {
        let member = ids(&["member"]);
        let cat_all = Access::Everyone;
        // Everyone: the channel's own, and inherited.
        assert!(sees(&member, "u", false, &Access::Everyone, Some(&cat_all)));
        assert!(sees(&member, "u", false, &Access::Inherit, Some(&cat_all)));
        // Only roles.
        let by_role = only(&["r1"], &[]);
        assert!(!sees(&member, "u", false, &by_role, Some(&cat_all)));
        assert!(sees(&ids(&["member", "r1"]), "u", false, &by_role, Some(&cat_all)));
        // Only users.
        let by_user = only(&[], &["u"]);
        assert!(sees(&member, "u", false, &by_user, Some(&cat_all)));
        assert!(!sees(&member, "v", false, &by_user, Some(&cat_all)));
        // Both: either is enough.
        let both = only(&["r1"], &["u"]);
        assert!(sees(&member, "u", false, &both, Some(&cat_all)));
        assert!(sees(&ids(&["r1"]), "v", false, &both, Some(&cat_all)));
        assert!(!sees(&member, "v", false, &both, Some(&cat_all)));
        // An empty list admits nobody but a manager.
        assert!(!sees(&member, "u", false, &only(&[], &[]), Some(&cat_all)));
        assert!(sees(&member, "u", true, &only(&[], &[]), Some(&cat_all)));
    }

    #[test]
    fn the_channel_beats_its_category() {
        let member = ids(&["member"]);
        let closed = only(&["r1"], &[]);
        // A restricted category, an open channel in it: seen.
        assert!(sees(&member, "u", false, &Access::Everyone, Some(&closed)));
        // An open category, a restricted channel in it: not seen.
        assert!(!sees(&member, "u", false, &closed, Some(&Access::Everyone)));
        // The channel's own list counts, not the category's.
        assert!(!sees(&ids(&["r1"]), "u", false, &only(&["r2"], &[]), Some(&closed)));
        assert!(sees(&ids(&["r2"]), "u", false, &only(&["r2"], &[]), Some(&closed)));
        // Without an own access the category's list counts.
        assert!(sees(&ids(&["r1"]), "u", false, &Access::Inherit, Some(&closed)));
        assert!(!sees(&member, "u", false, &Access::Inherit, Some(&closed)));
        // Nothing to inherit from: closed for everyone but a manager.
        assert!(!sees(&member, "u", false, &Access::Inherit, None));
        assert!(!sees(&member, "u", false, &Access::Inherit, Some(&Access::Inherit)));
        assert!(sees(&member, "u", true, &Access::Inherit, None));
        // A manager sees everything.
        assert!(sees(&[], "m", true, &closed, Some(&closed)));
        assert_eq!(access_in_force(&Access::Inherit, Some(&closed)), Some(&closed));
        assert_eq!(access_in_force(&Access::Everyone, Some(&closed)), Some(&Access::Everyone));
        assert_eq!(access_in_force(&Access::Inherit, None), None);
    }

    #[test]
    fn two_roles_add_up() {
        // Categories "World of Warcraft" and "Star Citizen", each for one role.
        let wow = only(&["warcrafter"], &[]);
        let sc = only(&["citizen"], &[]);
        let warcrafter = ids(&["member", "warcrafter"]);
        let citizen = ids(&["member", "citizen"]);
        let both = ids(&["member", "warcrafter", "citizen"]);
        let channel = Access::Inherit;
        assert!(sees(&warcrafter, "w", false, &channel, Some(&wow)));
        assert!(!sees(&warcrafter, "w", false, &channel, Some(&sc)));
        assert!(!sees(&citizen, "c", false, &channel, Some(&wow)));
        assert!(sees(&citizen, "c", false, &channel, Some(&sc)));
        assert!(sees(&both, "b", false, &channel, Some(&wow)));
        assert!(sees(&both, "b", false, &channel, Some(&sc)));
        // Someone with neither role sees neither.
        assert!(!sees(&ids(&["member"]), "n", false, &channel, Some(&wow)));
        assert!(!sees(&ids(&["member"]), "n", false, &channel, Some(&sc)));
    }

    #[test]
    fn access_wire_shapes() {
        assert_eq!(serde_json::to_string(&Access::Everyone).unwrap(), r#"{"kind":"everyone"}"#);
        assert_eq!(serde_json::to_string(&Access::Inherit).unwrap(), r#"{"kind":"inherit"}"#);
        assert_eq!(serde_json::to_string(&only(&["r"], &["u"])).unwrap(), r#"{"kind":"only","roles":["r"],"users":["u"]}"#);
        let f = ClientFrame { req: 3, msg: ClientMsg::SetAccess { target: AccessTarget::Channel { id: "c".into() }, access: only(&["r"], &[]) } };
        let text = r#"{"req":3,"t":"set_access","target":{"kind":"channel","id":"c"},"access":{"kind":"only","roles":["r"],"users":[]}}"#;
        assert_eq!(serde_json::to_string(&f).unwrap(), text);
        assert_eq!(serde_json::from_str::<ClientFrame>(text).unwrap(), f);
        let f = ClientFrame { req: 4, msg: ClientMsg::GetAccess { target: AccessTarget::Category { id: "k".into() } } };
        assert_eq!(serde_json::to_string(&f).unwrap(), r#"{"req":4,"t":"get_access","target":{"kind":"category","id":"k"}}"#);
        let f = ClientFrame { req: 5, msg: ClientMsg::CreateChannel { category_id: "k".into(), kind: ChannelKind::Text, name: "n".into(), access: Access::Inherit } };
        assert_eq!(serde_json::to_string(&f).unwrap(), r#"{"req":5,"t":"create_channel","category_id":"k","kind":"text","name":"n","access":{"kind":"inherit"}}"#);
        assert_eq!(
            serde_json::to_string(&ServerMsg::Access { req: 4, target: AccessTarget::Category { id: "k".into() }, access: Access::Everyone }).unwrap(),
            r#"{"t":"access","req":4,"target":{"kind":"category","id":"k"},"access":{"kind":"everyone"}}"#
        );
        assert_eq!(
            serde_json::to_string(&Category { id: "k".into(), name: "n".into(), position: 1, restricted: true }).unwrap(),
            r#"{"id":"k","name":"n","position":1,"restricted":true}"#
        );
        assert_eq!(
            serde_json::to_string(&Channel { id: "c".into(), category_id: "k".into(), kind: ChannelKind::Text, name: "n".into(), position: 0, e2e: false, restricted: true }).unwrap(),
            r#"{"id":"c","category_id":"k","kind":"text","name":"n","position":0,"e2e":false,"restricted":true}"#
        );
    }

    #[test]
    fn protocol_12_fields_are_mandatory() {
        // No defaults: a frame of protocol 11 does not parse.
        assert!(serde_json::from_str::<Category>(r#"{"id":"k","name":"n","position":1}"#).is_err());
        assert!(serde_json::from_str::<Channel>(r#"{"id":"c","category_id":"k","kind":"text","name":"n","position":0,"e2e":false}"#).is_err());
        assert!(serde_json::from_str::<ClientFrame>(r#"{"req":1,"t":"create_channel","category_id":"k","kind":"text","name":"n"}"#).is_err());
        assert!(serde_json::from_str::<Access>(r#"{"kind":"only","roles":[]}"#).is_err());
        assert!(serde_json::from_str::<Access>(r#"{"kind":"deny","roles":[],"users":[]}"#).is_err());
        assert!(serde_json::from_str::<AccessTarget>(r#"{"kind":"server","id":"x"}"#).is_err());
    }

    #[test]
    fn hidden_and_shown_things_apply_as_deletes_and_upserts() {
        let mut s = snap();
        let n = s.channels.len();
        // Becoming visible: an upsert, `restricted` and all.
        let mut c = chan("priv", "k1");
        c.restricted = true;
        assert!(s.apply(&ServerMsg::ChannelUpserted { channel: c.clone() }));
        assert_eq!(s.channels.len(), n + 1);
        assert!(s.channels.iter().find(|x| x.id == "priv").unwrap().restricted);
        assert!(s.apply(&ServerMsg::VoiceState { user_id: "b".into(), state: Some(voice_state("b", "priv")) }));
        s.apply(&ServerMsg::MsgPosted { message: Message { channel_id: "priv".into(), ..message(1, Some("x")) } });
        // The lock comes off: the same upsert with the flag cleared.
        c.restricted = false;
        s.apply(&ServerMsg::ChannelUpserted { channel: c });
        assert!(!s.channels.iter().find(|x| x.id == "priv").unwrap().restricted);
        // Hidden again: exactly like a deletion, with its voice states and head.
        assert!(s.apply(&ServerMsg::ChannelDeleted { id: "priv".into() }));
        assert_eq!(s.channels.len(), n);
        assert!(s.voice.iter().all(|v| v.channel_id != "priv"));
        assert!(s.text_heads.iter().all(|h| h.channel_id != "priv"));
        let mut k = cat("kp", 9);
        k.restricted = true;
        s.apply(&ServerMsg::CategoryUpserted { category: k });
        assert!(s.categories.iter().find(|x| x.id == "kp").unwrap().restricted);
        s.apply(&ServerMsg::CategoryDeleted { id: "kp".into() });
        assert!(s.categories.iter().all(|x| x.id != "kp"));
    }

    #[test]
    fn perms_and_owner() {
        let mut s = snap();
        assert_eq!(s.perms_of("a"), perm::ALL);
        assert_eq!(s.perms_of("b"), perm::MEMBER_DEFAULT);
        assert_eq!(s.perms_of("nobody"), 0);
        assert!(s.has_owner());
        s.apply(&ServerMsg::MemberLeft { user_id: "a".into() });
        assert!(!s.has_owner());
    }

    fn role_with(perms: u64, rank: u32, builtin: bool) -> Role {
        Role { id: "r".into(), name: "R".into(), perms, builtin, rank, self_assign: false }
    }

    /// Every right a self-assignable role must never carry.
    const NEVER_SELF_ASSIGNED: [u64; 16] = [
        perm::MANAGE_CHANNELS,
        perm::MUTE_MEMBERS,
        perm::KICK_MEMBERS,
        perm::BAN_MEMBERS,
        perm::MANAGE_ROLES,
        perm::WHISPER_CHANNEL,
        perm::CHANNEL_COMMANDER,
        perm::MANAGE_INVITES,
        perm::MANAGE_SERVER,
        perm::MANAGE_VOICE_ENCRYPTION,
        perm::MANAGE_COMMANDERS,
        perm::MANAGE_MESSAGES,
        perm::MOVE_MEMBERS,
        perm::VIEW_AUDIT,
        perm::MENTION_ROLES,
        perm::MANAGE_ONBOARDING,
    ];

    #[test]
    fn a_self_assignable_role_is_harmless() {
        assert!(may_self_assign(&role_with(0, 0, false)));
        assert!(may_self_assign(&role_with(perm::SELF_ASSIGN_ALLOWED, 0, false)));
        assert!(!may_self_assign(&role_with(0, 0, true)), "built-in");
        assert!(!may_self_assign(&role_with(0, 1, false)), "rank 1");
        for bit in NEVER_SELF_ASSIGNED {
            assert!(!may_self_assign(&role_with(bit, 0, false)), "right {bit}");
            assert!(!may_self_assign(&role_with(perm::SELF_ASSIGN_ALLOWED | bit, 0, false)), "right {bit}");
        }
        assert!(!may_self_assign(&role_with(1 << 40, 0, false)), "unknown bit");
    }

    /// A new right breaks this test until someone has sorted it.
    #[test]
    fn every_right_is_sorted_into_allowed_or_forbidden() {
        for i in 0..64 {
            let bit = 1u64 << i;
            if perm::ALL & bit == 0 {
                continue;
            }
            let allowed = perm::SELF_ASSIGN_ALLOWED & bit != 0;
            let forbidden = NEVER_SELF_ASSIGNED.contains(&bit);
            assert!(allowed != forbidden, "right 1 << {i} must be in exactly one list");
        }
        assert!(NEVER_SELF_ASSIGNED.contains(&perm::MANAGE_ONBOARDING));
    }

    #[test]
    fn onboarding_limits_and_hints() {
        assert_eq!((MAX_QUESTIONS, MAX_ANSWERS, MAX_ANSWER_ROLES, HINT_MAX, MAX_QUESTIONS_BYTES), (10, 12, 5, 140, 49152));
        assert_eq!(clean_hint(" Kurz "), Some("Kurz".into()));
        assert_eq!(clean_hint("  "), Some(String::new()), "a hint is optional");
        assert_eq!(clean_hint(&"ä".repeat(HINT_MAX)), Some("ä".repeat(HINT_MAX)));
        assert_eq!(clean_hint(&"x".repeat(HINT_MAX + 1)), None);
        assert_eq!(clean_hint("a\nb"), None);
        assert_eq!(clean_hint("a\u{202E}b"), None);
        assert_eq!(ERR_STALE, "stale");
        assert!(!is_terminal(ERR_STALE));
    }

    #[test]
    fn onboarding_wire_shapes() {
        fn frame(msg: ClientMsg) -> String {
            serde_json::to_string(&ClientFrame { req: 1, msg }).unwrap()
        }
        assert_eq!(frame(ClientMsg::SetRoleSelfAssign { id: "r".into(), on: true }), r#"{"req":1,"t":"set_role_self_assign","id":"r","on":true}"#);
        assert_eq!(frame(ClientMsg::RoleOpens { id: "r".into() }), r#"{"req":1,"t":"role_opens","id":"r"}"#);
        assert_eq!(frame(ClientMsg::GetQuestions), r#"{"req":1,"t":"get_questions"}"#);
        assert_eq!(
            serde_json::to_string(&Role { id: "r".into(), name: "R".into(), perms: 3, builtin: false, rank: 0, self_assign: true }).unwrap(),
            r#"{"id":"r","name":"R","perms":3,"builtin":false,"rank":0,"self_assign":true}"#
        );
        assert_eq!(
            frame(ClientMsg::SetQuestions { rev: 3, questions: vec![question_draft()] }),
            r#"{"req":1,"t":"set_questions","rev":3,"questions":[{"id":null,"title":"Spiel","hint":"","multi":false,"at_join":true,"required":true,"answers":[{"id":"a1","title":"WoW","hint":"","roles":["r"]}]}]}"#
        );
        assert_eq!(frame(ClientMsg::SetAnswers { answers: vec!["a1".into()] }), r#"{"req":1,"t":"set_answers","answers":["a1"]}"#);
        assert_eq!(frame(ClientMsg::DropSelfRole { role_id: "r".into() }), r#"{"req":1,"t":"drop_self_role","role_id":"r"}"#);
        assert_eq!(
            serde_json::to_string(&ServerMsg::Questions { req: 2, rev: 3, questions: vec![question()], chosen: vec![] }).unwrap(),
            r#"{"t":"questions","req":2,"rev":3,"questions":[{"id":"q1","title":"Spiel","hint":"","multi":true,"at_join":false,"required":false,"answers":[{"id":"a1","title":"WoW","hint":"h","roles":["r"]}]}],"chosen":[]}"#
        );
        assert_eq!(
            serde_json::to_string(&ServerMsg::RoleOpens { req: 2, categories: vec!["k".into()], channels: vec!["c".into()], more: false }).unwrap(),
            r#"{"t":"role_opens","req":2,"categories":["k"],"channels":["c"],"more":false}"#
        );
        assert_eq!(
            serde_json::to_string(&ServerMsg::OnboardingChanged { info: OnboardingInfo { questions_rev: 4, has_questions: true, rules_version: None, start_channel: None } }).unwrap(),
            r#"{"t":"onboarding_changed","info":{"questions_rev":4,"has_questions":true,"rules_version":null,"start_channel":null}}"#
        );
    }

    #[test]
    fn onboarding_fields_are_mandatory() {
        // No defaults: a role or a snapshot of protocol 13 does not parse.
        assert!(serde_json::from_str::<Role>(r#"{"id":"r","name":"R","perms":0,"builtin":false,"rank":0}"#).is_err());
        let mut snapshot = serde_json::to_value(snap()).unwrap();
        snapshot.as_object_mut().unwrap().remove("onboarding").unwrap();
        assert!(serde_json::from_value::<Snapshot>(snapshot).is_err());
    }

    #[test]
    fn onboarding_changes_apply() {
        let mut s = snap();
        let info = OnboardingInfo { questions_rev: 7, has_questions: true, rules_version: Some(1), start_channel: None };
        assert!(s.apply(&ServerMsg::OnboardingChanged { info: info.clone() }));
        assert_eq!(s.onboarding, info);
        assert!(!s.apply(&ServerMsg::RoleOpens { req: 1, categories: vec![], channels: vec![], more: false }));
    }

    #[test]
    fn rules_limits_and_cleaning() {
        assert_eq!((MAX_RULES_CHARS, MAX_WELCOME_CHARS, MAX_PENDING_DAYS), (8000, 1000, 365));
        assert_eq!(clean_rules("  # Regeln\r\n\r\n1. Nett sein  "), Some("# Regeln\n\n1. Nett sein".into()));
        assert_eq!(clean_rules("   "), None, "rules are never empty");
        assert_eq!(clean_rules(&"ä".repeat(MAX_RULES_CHARS)), Some("ä".repeat(MAX_RULES_CHARS)));
        assert_eq!(clean_rules(&"x".repeat(MAX_RULES_CHARS + 1)), None);
        assert_eq!(clean_rules("a\u{202E}b"), None);
        assert_eq!(clean_rules("a\u{7}b"), None);
        assert_eq!(clean_rules("a\tb"), Some("a\tb".into()));
        assert_eq!(clean_welcome("  "), Some(String::new()), "a welcome is optional");
        assert_eq!(clean_welcome(" Hallo\r\nda "), Some("Hallo\nda".into()));
        assert_eq!(clean_welcome(&"x".repeat(MAX_WELCOME_CHARS)), Some("x".repeat(MAX_WELCOME_CHARS)));
        assert_eq!(clean_welcome(&"x".repeat(MAX_WELCOME_CHARS + 1)), None);
        assert_eq!(clean_welcome("a\u{2066}b"), None);
        assert_eq!(ERR_PENDING, "pending");
        assert!(!is_terminal(ERR_PENDING));
    }

    #[test]
    fn a_pending_member_has_no_rights_and_no_rank() {
        let mut s = snap();
        let admin = Role { id: ROLE_ADMIN.into(), name: "Admin".into(), perms: perm::ALL, builtin: true, rank: RANK_ADMIN, self_assign: false };
        s.roles.push(admin);
        let mut m = member("w", &[ROLE_MEMBER, ROLE_ADMIN], true);
        s.members.push(m.clone());
        assert_eq!((s.perms_of("w"), s.rank_of("w")), (perm::ALL, RANK_ADMIN));
        m.pending = true;
        s.members.retain(|x| x.user_id != "w");
        s.members.push(m);
        assert_eq!((s.perms_of("w"), s.rank_of("w")), (0, 0));
    }

    #[test]
    fn rules_wire_shapes() {
        fn frame(msg: ClientMsg) -> String {
            serde_json::to_string(&ClientFrame { req: 1, msg }).unwrap()
        }
        assert_eq!(frame(ClientMsg::GetRules), r#"{"req":1,"t":"get_rules"}"#);
        assert_eq!(frame(ClientMsg::AcceptRules { version: 2 }), r#"{"req":1,"t":"accept_rules","version":2}"#);
        assert_eq!(
            frame(ClientMsg::PublishRules { text: "R".into(), ask: RulesAsk::NewMembers }),
            r#"{"req":1,"t":"publish_rules","text":"R","ask":{"kind":"new_members"}}"#
        );
        assert_eq!(
            frame(ClientMsg::PublishRules { text: "R".into(), ask: RulesAsk::Everyone { days: 14 } }),
            r#"{"req":1,"t":"publish_rules","text":"R","ask":{"kind":"everyone","days":14}}"#
        );
        // No default: a publication without `ask` does not parse.
        assert!(serde_json::from_str::<ClientFrame>(r#"{"req":1,"t":"publish_rules","text":"R"}"#).is_err());
        assert_eq!(serde_json::to_string(&ServerMsg::ConsentDue { version: 2, due_at: Some(99) }).unwrap(), r#"{"t":"consent_due","version":2,"due_at":99}"#);
        assert_eq!(serde_json::to_string(&ServerMsg::ConsentDue { version: 2, due_at: None }).unwrap(), r#"{"t":"consent_due","version":2,"due_at":null}"#);
        // `version` is required; a missing `due_at` reads as `None`, as for
        // every optional field here.
        assert!(serde_json::from_str::<ServerMsg>(r#"{"t":"consent_due","due_at":9}"#).is_err());
        assert_eq!(frame(ClientMsg::RetireRules), r#"{"req":1,"t":"retire_rules"}"#);
        assert_eq!(frame(ClientMsg::GetOnboarding), r#"{"req":1,"t":"get_onboarding"}"#);
        assert_eq!(
            frame(ClientMsg::SetOnboarding { welcome: "Hi".into(), start_channel: Some("c".into()), pending_days: 7 }),
            r#"{"req":1,"t":"set_onboarding","welcome":"Hi","start_channel":"c","pending_days":7}"#
        );
        assert_eq!(frame(ClientMsg::GetConsents { user_id: "u".into() }), r#"{"req":1,"t":"get_consents","user_id":"u"}"#);
        assert_eq!(frame(ClientMsg::FindConsents { fingerprint: "AAAA".into() }), r#"{"req":1,"t":"find_consents","fingerprint":"AAAA"}"#);
        assert_eq!(
            serde_json::to_string(&ServerMsg::Rules { req: 2, welcome: "W".into(), rules: Some(RulesText { version: 3, text: "T".into(), at: 9 }), mine: vec![Consent { version: 3, at: 10 }] }).unwrap(),
            r#"{"t":"rules","req":2,"welcome":"W","rules":{"version":3,"text":"T","at":9},"mine":[{"version":3,"at":10}]}"#
        );
        assert_eq!(
            serde_json::to_string(&ServerMsg::Onboarding {
                req: 2,
                welcome: "W".into(),
                start_channel: None,
                pending_days: 7,
                versions: vec![RulesVersion { version: 1, at: 5, by_name: "O".into(), due_at: Some(9) }],
                accepted: 1,
                waiting: 2,
                members: 3,
            })
            .unwrap(),
            r#"{"t":"onboarding","req":2,"welcome":"W","start_channel":null,"pending_days":7,"versions":[{"version":1,"at":5,"by_name":"O","due_at":9}],"accepted":1,"waiting":2,"members":3}"#
        );
        assert_eq!(
            serde_json::to_string(&ServerMsg::Consents { req: 2, fingerprint: "AAAA".into(), consents: vec![] }).unwrap(),
            r#"{"t":"consents","req":2,"fingerprint":"AAAA","consents":[]}"#
        );
        assert!(serde_json::to_string(&ServerMsg::Snapshot { snapshot: snap() }).unwrap().starts_with(r#"{"t":"snapshot","snapshot":{"#));
        assert_eq!(
            serde_json::to_string(&OnboardingInfo { questions_rev: 1, has_questions: false, rules_version: Some(2), start_channel: Some("c".into()) }).unwrap(),
            r#"{"questions_rev":1,"has_questions":false,"rules_version":2,"start_channel":"c"}"#
        );
        // No defaults: a member, a question or the info of before does not parse.
        let mut m = serde_json::to_value(member("a", &[], true)).unwrap();
        assert_eq!(m["pending"], false);
        m.as_object_mut().unwrap().remove("pending").unwrap();
        assert!(serde_json::from_value::<Member>(m).is_err());
        let mut q = serde_json::to_value(question()).unwrap();
        q.as_object_mut().unwrap().remove("required").unwrap();
        assert!(serde_json::from_value::<Question>(q).is_err());
        let mut d = serde_json::to_value(question_draft()).unwrap();
        d.as_object_mut().unwrap().remove("required").unwrap();
        assert!(serde_json::from_value::<QuestionDraft>(d).is_err());
        // (serde reads a missing `Option` as `None`, as for every optional field here.)
    }
}
