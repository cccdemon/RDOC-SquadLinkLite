//! Synchronous store functions over the keyed connection. Each multi-statement
//! operation runs in one transaction; the WebSocket layer calls them through
//! `Db::call`.

use std::fmt;

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use singularity_protocol::{
    clean_file_name, clean_name, clean_query, clean_text, clean_text_with_files, excerpt_of, extract_links, gif_ok, perm, reaction_ok, valid_text_nonce, Reaction, MAX_MESSAGE_REACTIONS, MAX_REACTION_ROWS,
    mentions_in, BroadMentions, MentionHead, MentionTokens, MAX_UNREAD_MENTIONS,
    clean_hint, may_self_assign, Answer, Question, QuestionDraft, MAX_ANSWERS, MAX_ANSWER_ROLES, MAX_QUESTIONS, MAX_QUESTIONS_BYTES, ERR_STALE,
    clean_rules, clean_welcome, Consent, RulesAsk, RulesText, RulesVersion, MAX_CONSENT_DAYS, MAX_PENDING_DAYS,
    clean_reason, may_shape_role, member_fingerprint, rank_of, Access, AccessTarget, AuditEntry, Ban, MAX_ACCESS_USERS, FileInfo, GifRef, LinkPreview, ReplyInfo, Category, Channel, ChannelKind, Invite, Member, Message, OnboardingInfo, Role, Snapshot, TextHead,
    ERR_BAD_INVITE, ERR_BAD_OWNER_CODE, ERR_FORBIDDEN, ERR_INVALID, ERR_LAST_OWNER, ERR_LEFT, ERR_LIMIT, ERR_NOT_EMPTY, ERR_NOT_FOUND,
    KEM_PUB_LEN, MAX_CATEGORIES, MAX_CHANNELS, MAX_AUDIT_ENTRIES, MAX_MESSAGE_FILES, MAX_PAGE_BYTES, MAX_ROLES, ROLE_ADMIN, ROLE_MEMBER, ROLE_OWNER, SIGN_PUB_LEN, ERR_BANNED,
};

use crate::codes::{hash_code, new_invite_code, password_matches};
use crate::view::{Seer, Visibility};

pub const INVITE_MAX_LIFETIME_SECS: u64 = 365 * 24 * 3600;
/// Most members one member may block from whispering directly.
pub const MAX_WHISPER_BLOCKS: i64 = 500;
const OWNER_CODE_KEY: &str = "owner_code_hash";

#[derive(Debug)]
pub enum StoreError {
    NotFound,
    Limit,
    Invalid,
    NotEmpty,
    LastOwner,
    /// The user named as actor has left the server: every write in its
    /// name is refused, and the socket is closed (`left` is terminal).
    Left,
    BadInvite,
    BadOwnerCode,
    /// The actor exists but may not do this to that object (another
    /// member's message).
    Forbidden,
    Banned,
    /// The command was made from an older state than the stored one
    /// (`SetQuestions` names an old `questions_rev`).
    Stale,
    Db(rusqlite::Error),
}

impl StoreError {
    /// The matching protocol error code. `Db` maps to `invalid`; the caller
    /// logs the cause and sends the text "internal error".
    pub fn code(&self) -> &'static str {
        match self {
            StoreError::NotFound => ERR_NOT_FOUND,
            StoreError::Limit => ERR_LIMIT,
            StoreError::Invalid => ERR_INVALID,
            StoreError::NotEmpty => ERR_NOT_EMPTY,
            StoreError::LastOwner => ERR_LAST_OWNER,
            StoreError::Left => ERR_LEFT,
            StoreError::BadInvite => ERR_BAD_INVITE,
            StoreError::BadOwnerCode => ERR_BAD_OWNER_CODE,
            StoreError::Forbidden => ERR_FORBIDDEN,
            StoreError::Banned => ERR_BANNED,
            StoreError::Stale => ERR_STALE,
            StoreError::Db(_) => ERR_INVALID,
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Db(e) => write!(f, "database error: {e}"),
            other => f.write_str(other.code()),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Db(e)
    }
}

type R<T> = Result<T, StoreError>;

/// Every transaction here reads before it writes, so it takes the write lock
/// up front (`BEGIN IMMEDIATE`): a deferred one would try to upgrade its read
/// snapshot later and fail at once with "database is locked" if another
/// connection (the CLI) committed in between, which `busy_timeout` cannot
/// retry. Now it simply waits for the other writer.
fn begin(c: &mut Connection) -> R<Transaction<'_>> {
    Ok(c.transaction_with_behavior(TransactionBehavior::Immediate)?)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ServerMeta {
    pub server_id: String,
    pub server_pub: Vec<u8>,
    pub server_name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoginUser {
    pub sign_pub: Vec<u8>,
    pub left: bool,
}

/// Ok if `user_id` exists and has not left; `NotFound` / `Left` otherwise.
/// Every write that names a user as actor or subject calls this inside its
/// transaction, so a departure committed concurrently cannot be overtaken.
fn require_live(c: &Connection, user_id: &str) -> R<()> {
    let left_at: Option<Option<i64>> =
        c.query_row("SELECT left_at FROM users WHERE id = ?1", params![user_id], |r| r.get(0)).optional()?;
    match left_at {
        None => Err(StoreError::NotFound),
        Some(Some(_)) => Err(StoreError::Left),
        Some(None) => Ok(()),
    }
}

fn name_of(raw: &str) -> R<String> {
    clean_name(raw).ok_or(StoreError::Invalid)
}

pub(crate) fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn meta_get(c: &Connection, key: &str) -> R<Option<String>> {
    Ok(c.query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| r.get(0)).optional()?)
}

fn bad_value(msg: &str) -> StoreError {
    StoreError::Db(rusqlite::Error::FromSqlConversionFailure(
        0,
        rusqlite::types::Type::Text,
        msg.to_string().into(),
    ))
}

pub fn server_meta(c: &Connection) -> R<ServerMeta> {
    let get = |k: &str| meta_get(c, k)?.ok_or(StoreError::Db(rusqlite::Error::QueryReturnedNoRows));
    let server_pub = B64.decode(get("server_pub")?).map_err(|_| bad_value("server_pub is not base64"))?;
    Ok(ServerMeta { server_id: get("server_id")?, server_pub, server_name: get("server_name")? })
}

/// Returns the stored (cleaned) name.
pub fn set_server_name(c: &mut Connection, name: &str) -> R<String> {
    let name = name_of(name)?;
    c.execute(
        "INSERT INTO meta (key, value) VALUES ('server_name', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![name],
    )?;
    Ok(name)
}

// ---------------------------------------------------------------- members

const MEMBER_COLS: &str = "id, name, sign_pub, kem_pub, server_muted, pending";

/// (id, name, sign_pub, kem_pub, server_muted, pending)
type MemberRow = (String, String, Vec<u8>, Vec<u8>, bool, bool);

fn member_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MemberRow> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
}

fn member_from(c: &Connection, (id, name, sign, kem, server_muted, pending): MemberRow) -> R<Member> {
    let mut s = c.prepare("SELECT role_id FROM user_roles WHERE user_id = ?1 ORDER BY role_id")?;
    let roles = s.query_map(params![id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(Member { user_id: id, name, sign_pub: B64.encode(sign), kem_pub: B64.encode(kem), online: false, roles, server_muted, pending })
}

/// Whether `user_id` waits for its admission; false for an unknown user.
pub fn is_pending(c: &Connection, user_id: &str) -> R<bool> {
    Ok(c.query_row("SELECT pending FROM users WHERE id = ?1", params![user_id], |r| r.get(0)).optional()?.unwrap_or(false))
}

pub fn member(c: &Connection, user_id: &str) -> R<Member> {
    let row = c.query_row(&format!("SELECT {MEMBER_COLS} FROM users WHERE id = ?1"), params![user_id], member_row).optional()?;
    member_from(c, row.ok_or(StoreError::NotFound)?)
}

/// What `me` gets at login: only the categories and channels it sees
/// ([`Visibility::visible`]), and the heads of those channels only. A
/// member that waits for its admission gets the server, itself and the
/// state of the admission, and nothing else: no tree, no roles, no other
/// member, no text, no whisper block.
pub fn snapshot(c: &Connection, me: &str, online: &dyn Fn(&str) -> bool) -> R<Snapshot> {
    let meta = server_meta(c)?;
    if is_pending(c, me)? {
        let mut m = member(c, me)?;
        m.online = online(me);
        let onboarding = OnboardingInfo { start_channel: None, ..onboarding_info(c)? };
        return Ok(Snapshot {
            server_id: meta.server_id,
            server_name: meta.server_name,
            me: me.to_string(),
            categories: vec![],
            channels: vec![],
            roles: vec![],
            members: vec![m],
            voice: vec![],
            whisper_blocks: vec![],
            text_heads: vec![],
            mentions: vec![],
            gif_key: None,
            password_set: false,
            onboarding,
            consent_due: None,
        });
    }
    let seen = visibility(c)?;
    let (categories, channels) = seen.visible(me);
    let roles = {
        roles(c)?
    };
    let raw = {
        let mut s = c.prepare(&format!("SELECT {MEMBER_COLS} FROM users WHERE left_at IS NULL ORDER BY created_at, id"))?;
        let rows = s.query_map([], member_row)?.collect::<Result<Vec<MemberRow>, _>>()?;
        rows
    };
    let mut members = Vec::with_capacity(raw.len());
    for row in raw {
        let mut m = member_from(c, row)?;
        m.online = online(&m.user_id);
        members.push(m);
    }
    let whisper_blocks = whisper_blocks_of(c, me)?;
    // Heads only for someone who may read the channels, and only of those it sees.
    let mut text_heads = if perms_of(c, me).is_ok_and(|p| p & perm::SEE_CHANNEL != 0) { text_heads(c)? } else { Vec::new() };
    text_heads.retain(|h| channels.iter().any(|ch| ch.id == h.channel_id));
    let mentions = mention_heads(c, me, &channels)?;
    // The start channel as this member sees it: never one it does not see.
    let mut onboarding = onboarding_info(c)?;
    onboarding.start_channel = seen.start_channel(me, start_channel_setting(c)?.as_deref());
    let consent_due = consent_due(c, me)?;
    // `gif_key` is the caller's to fill in: it comes from the configuration.
    Ok(Snapshot { server_id: meta.server_id, server_name: meta.server_name, me: me.to_string(), categories, channels, roles, members, voice: vec![], whisper_blocks, text_heads, mentions, gif_key: None, password_set: false, onboarding, consent_due })
}

/// (id, expires_at, max_uses, uses, revoked)
type InviteState = (String, Option<i64>, Option<i64>, i64, i64);

/// The id of a usable invite (exists, not revoked, not expired, uses left),
/// or `BadInvite`. Reads only: nothing is consumed.
fn usable_invite(c: &Connection, invite_code: &str, now: i64) -> R<String> {
    let row: Option<InviteState> = c
        .query_row(
            "SELECT id, expires_at, max_uses, uses, revoked FROM invites WHERE code_hash = ?1",
            params![hash_code(invite_code)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let (invite_id, expires_at, max_uses, uses, revoked) = row.ok_or(StoreError::BadInvite)?;
    if revoked != 0 || expires_at.is_some_and(|e| e <= now) || max_uses.is_some_and(|m| uses >= m) {
        return Err(StoreError::BadInvite);
    }
    Ok(invite_id)
}

/// Whether `invite_code` could register right now, without consuming it.
/// The WebSocket layer checks this before the server password, so a caller
/// without a valid invite learns nothing about the password.
/// [`register_user`] checks again when it consumes the invite.
pub fn check_invite(c: &Connection, invite_code: &str, now: i64) -> R<()> {
    usable_invite(c, invite_code, now).map(|_| ())
}

pub fn register_user(c: &mut Connection, invite_code: &str, name: &str, sign_pub: &[u8], kem_pub: &[u8], now: i64) -> R<Member> {
    let name = name_of(name)?;
    if sign_pub.len() != SIGN_PUB_LEN || kem_pub.len() != KEM_PUB_LEN {
        return Err(StoreError::Invalid);
    }
    let tx = begin(c)?;
    if tx.query_row("SELECT EXISTS(SELECT 1 FROM bans WHERE sign_pub = ?1)", params![sign_pub], |r| r.get::<_, bool>(0))? {
        return Err(StoreError::Banned);
    }
    let invite_id = usable_invite(&tx, invite_code, now)?;
    tx.execute("UPDATE invites SET uses = uses + 1 WHERE id = ?1", params![invite_id])?;
    let id = new_id();
    // A newcomer waits while there are rules or a required question.
    let pending = rules_current(&tx)?.is_some() || tx.query_row("SELECT EXISTS(SELECT 1 FROM questions WHERE required = 1 AND at_join = 1)", [], |r| r.get::<_, bool>(0))?;
    tx.execute(
        "INSERT INTO users (id, name, sign_pub, kem_pub, created_at, last_seen, pending, admitted_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7)",
        params![id, name, sign_pub, kem_pub, now, pending, (!pending).then_some(now)],
    )?;
    tx.execute("INSERT INTO user_roles (user_id, role_id) VALUES (?1, ?2)", params![id, ROLE_MEMBER])?;
    let m = member(&tx, &id)?;
    tx.commit()?;
    Ok(m)
}

pub fn user_for_login(c: &Connection, user_id: &str) -> R<LoginUser> {
    let row = c
        .query_row("SELECT sign_pub, left_at IS NOT NULL FROM users WHERE id = ?1", params![user_id], |r| {
            Ok(LoginUser { sign_pub: r.get(0)?, left: r.get(1)? })
        })
        .optional()?;
    row.ok_or(StoreError::NotFound)
}

/// Refused with `Left` for a user who has left.
pub fn set_user_name(c: &mut Connection, user_id: &str, name: &str) -> R<Member> {
    let name = name_of(name)?;
    let tx = begin(c)?;
    require_live(&tx, user_id)?;
    tx.execute("UPDATE users SET name = ?2 WHERE id = ?1", params![user_id, name])?;
    let m = member(&tx, user_id)?;
    tx.commit()?;
    Ok(m)
}

pub fn touch_last_seen(c: &mut Connection, user_id: &str, now: i64) -> R<()> {
    c.execute("UPDATE users SET last_seen = ?2 WHERE id = ?1", params![user_id, now])?;
    Ok(())
}

fn live_owner_count(c: &Connection) -> R<i64> {
    Ok(c.query_row(
        "SELECT count(*) FROM user_roles ur JOIN users u ON u.id = ur.user_id \
         WHERE ur.role_id = ?1 AND u.left_at IS NULL",
        params![ROLE_OWNER],
        |r| r.get(0),
    )?)
}

/// Final: a second `leave` of the same user is refused with `Left`, so the
/// departure is reported to the others exactly once.
pub fn leave(c: &mut Connection, user_id: &str, now: i64) -> R<()> {
    let tx = begin(c)?;
    require_live(&tx, user_id)?;
    let is_owner: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM user_roles WHERE user_id = ?1 AND role_id = ?2)",
        params![user_id, ROLE_OWNER],
        |r| r.get(0),
    )?;
    if is_owner && live_owner_count(&tx)? <= 1 {
        return Err(StoreError::LastOwner);
    }
    end_membership(&tx, user_id, now)?;
    tx.commit()?;
    Ok(())
}

/// The end of a membership, by leaving, a kick, a ban or the clean-up.
/// Leaving is a soft delete, so no cascade removes what is deleted here.
/// Who comes back with an invite is a new member: it is on no list, has no
/// mention and no choice of the member it was. The proof of its consent
/// (`rule_consents`) is not touched: it belongs to the key, and
/// [`sweep_consents`] deletes it a year later.
fn end_membership(tx: &Connection, user_id: &str, at: i64) -> R<()> {
    tx.execute("UPDATE users SET left_at = ?2 WHERE id = ?1", params![user_id, at])?;
    tx.execute("DELETE FROM user_roles WHERE user_id = ?1", params![user_id])?;
    tx.execute("DELETE FROM whisper_blocks WHERE user_id = ?1 OR blocked_id = ?1", params![user_id])?;
    tx.execute("DELETE FROM access_users WHERE user_id = ?1", params![user_id])?;
    tx.execute("DELETE FROM mentions WHERE user_id = ?1", params![user_id])?;
    tx.execute("DELETE FROM user_answers WHERE user_id = ?1", params![user_id])?;
    Ok(())
}

/// `Left` for a user who has left: that is a refusal of the command, not
/// merely "no permissions". 0 for a member that waits for its admission:
/// none of its roles counts.
pub fn perms_of(c: &Connection, user_id: &str) -> R<u64> {
    require_live(c, user_id)?;
    if is_pending(c, user_id)? {
        return Ok(0);
    }
    let mut s = c.prepare("SELECT r.perms FROM user_roles ur JOIN roles r ON r.id = ur.role_id WHERE ur.user_id = ?1")?;
    let perms = s.query_map(params![user_id], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(perms.into_iter().fold(0u64, |acc, p| acc | p as u64))
}

// -------------------------------------------------------- server password

const SERVER_PASSWORD_KEY: &str = "server_password";

/// What was set from the app: `None` if nothing ever was (the start
/// configuration decides), `Some(None)` if the password was removed
/// there, `Some(Some(..))` the stored hash.
pub fn stored_password(c: &Connection) -> R<Option<Option<crate::codes::Password>>> {
    match meta_get(c, SERVER_PASSWORD_KEY)? {
        None => Ok(None),
        Some(s) if s.is_empty() => Ok(Some(None)),
        Some(s) => crate::codes::Password::from_stored(&s).map(|p| Some(Some(p))).ok_or_else(|| bad_value("server_password is not a stored password")),
    }
}

/// Sets (`MANAGE_SERVER`) or removes the server password; from then on
/// the start configuration's value no longer counts.
pub fn set_server_password(c: &mut Connection, actor_id: &str, password: Option<&crate::codes::Password>, at: i64) -> R<()> {
    let tx = begin(c)?;
    actor(&tx, actor_id, perm::MANAGE_SERVER)?;
    let value = match password {
        None => String::new(),
        Some(p) => p.to_stored().ok_or(StoreError::Invalid)?,
    };
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![SERVER_PASSWORD_KEY, value],
    )?;
    audit(&tx, actor_id, "server-password", if password.is_some() { "gesetzt" } else { "entfernt" }, "", at)?;
    tx.commit()?;
    Ok(())
}

// ------------------------------------------------------------- moderation

fn roles(c: &Connection) -> R<Vec<Role>> {
    let mut s = c.prepare("SELECT id, name, perms, builtin, rank, self_assign FROM roles ORDER BY rank DESC, name, id")?;
    let rows = s
        .query_map([], |r| {
            Ok(Role {
                id: r.get(0)?,
                name: r.get(1)?,
                perms: r.get::<_, i64>(2)? as u64,
                builtin: r.get::<_, i64>(3)? != 0,
                rank: r.get::<_, i64>(4)? as u32,
                self_assign: r.get::<_, i64>(5)? != 0,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn role(c: &Connection, id: &str) -> R<Role> {
    roles(c)?.into_iter().find(|r| r.id == id).ok_or(StoreError::NotFound)
}

fn role_ids_of(c: &Connection, user_id: &str) -> R<Vec<String>> {
    let mut s = c.prepare("SELECT role_id FROM user_roles WHERE user_id = ?1")?;
    let ids = s.query_map(params![user_id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

/// The highest rank of a live member's roles; 0 while it waits for its
/// admission.
pub fn rank_of_user(c: &Connection, user_id: &str) -> R<u32> {
    require_live(c, user_id)?;
    if is_pending(c, user_id)? {
        return Ok(0);
    }
    Ok(rank_of(&roles(c)?, &role_ids_of(c, user_id)?))
}

/// The actor's rank and perms, if it holds `needed`; `Forbidden` otherwise.
fn actor(c: &Connection, user_id: &str, needed: u64) -> R<(u32, u64)> {
    let have = perms_of(c, user_id)?;
    if have & needed != needed {
        return Err(StoreError::Forbidden);
    }
    Ok((rank_of_user(c, user_id)?, have))
}

/// `Forbidden` unless `actor_id` holds `needed` and stands above the live
/// member `target_id`. Nobody acts on itself this way.
fn above(c: &Connection, actor_id: &str, target_id: &str, needed: u64) -> R<u32> {
    let (rank, _) = actor(c, actor_id, needed)?;
    if actor_id == target_id || rank <= rank_of_user(c, target_id)? {
        return Err(StoreError::Forbidden);
    }
    Ok(rank)
}

fn user_name(c: &Connection, user_id: &str) -> R<String> {
    Ok(c.query_row("SELECT name FROM users WHERE id = ?1", params![user_id], |r| r.get(0)).optional()?.unwrap_or_default())
}

/// One line for the moderation log; the names are those of this moment.
fn audit(c: &Connection, actor_id: &str, action: &str, target: &str, detail: &str, at: i64) -> R<()> {
    audit_as(c, &user_name(c, actor_id)?, action, target, detail, at)
}

/// A line of the log in the name of `actor_name` (the server itself:
/// "Server").
fn audit_as(c: &Connection, actor_name: &str, action: &str, target: &str, detail: &str, at: i64) -> R<()> {
    c.execute(
        "INSERT INTO audit (at, actor_name, action, target, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![at, actor_name, action, target, detail],
    )?;
    Ok(())
}

/// The newest entries of the moderation log, newest first (`VIEW_AUDIT`).
pub fn audit_log(c: &Connection, actor_id: &str) -> R<Vec<AuditEntry>> {
    actor(c, actor_id, perm::VIEW_AUDIT)?;
    let mut s = c.prepare("SELECT n, at, actor_name, action, target, detail FROM audit ORDER BY n DESC LIMIT ?1")?;
    let rows = s
        .query_map(params![MAX_AUDIT_ENTRIES as i64], |r| {
            Ok(AuditEntry {
                id: r.get::<_, i64>(0)? as u64,
                at: r.get(1)?,
                actor_name: r.get(2)?,
                action: r.get(3)?,
                target: r.get(4)?,
                detail: r.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// A new role below the actor, with nothing the actor does not hold.
pub fn create_role(c: &mut Connection, actor_id: &str, name: &str, perms: u64, rank: u32, at: i64) -> R<Role> {
    let name = name_of(name)?;
    let tx = begin(c)?;
    let (my_rank, my_perms) = actor(&tx, actor_id, perm::MANAGE_ROLES)?;
    if !may_shape_role(my_rank, my_perms, rank, perms) {
        return Err(StoreError::Forbidden);
    }
    if roles(&tx)?.len() >= MAX_ROLES {
        return Err(StoreError::Limit);
    }
    let id = new_id();
    tx.execute("INSERT INTO roles (id, name, perms, builtin, rank, self_assign) VALUES (?1, ?2, ?3, 0, ?4, 0)", params![id, name, perms as i64, rank as i64])?;
    audit(&tx, actor_id, "role-create", &name, "", at)?;
    let r = role(&tx, &id)?;
    tx.commit()?;
    Ok(r)
}

/// Changes a role that is below the actor into one that is below the
/// actor. The owner role never changes; a built-in role keeps its rank.
pub fn update_role(c: &mut Connection, actor_id: &str, id: &str, name: &str, perms: u64, rank: u32, at: i64) -> R<Role> {
    let name = name_of(name)?;
    let tx = begin(c)?;
    let (my_rank, my_perms) = actor(&tx, actor_id, perm::MANAGE_ROLES)?;
    let old = role(&tx, id)?;
    if old.id == ROLE_OWNER || old.rank >= my_rank || !may_shape_role(my_rank, my_perms, rank, perms) {
        return Err(StoreError::Forbidden);
    }
    // Rights the actor does not hold stay as they are: it can neither give nor take them.
    if (old.perms ^ perms) & !my_perms != 0 {
        return Err(StoreError::Forbidden);
    }
    if old.builtin && rank != old.rank {
        return Err(StoreError::Invalid);
    }
    // The mark binds the role: whoever wants to give it more takes the mark off first.
    if old.self_assign && !may_self_assign(&Role { perms, rank, ..old.clone() }) {
        return Err(StoreError::Invalid);
    }
    tx.execute("UPDATE roles SET name = ?2, perms = ?3, rank = ?4 WHERE id = ?1", params![id, name, perms as i64, rank as i64])?;
    audit(&tx, actor_id, "role-update", &name, "", at)?;
    let r = role(&tx, id)?;
    tx.commit()?;
    Ok(r)
}

/// Deletes a role below the actor; its holders lose it. Built-in roles stay.
pub fn delete_role(c: &mut Connection, actor_id: &str, id: &str, at: i64) -> R<()> {
    let tx = begin(c)?;
    let (my_rank, _) = actor(&tx, actor_id, perm::MANAGE_ROLES)?;
    let old = role(&tx, id)?;
    if old.builtin {
        return Err(StoreError::Invalid);
    }
    if old.rank >= my_rank {
        return Err(StoreError::Forbidden);
    }
    tx.execute("DELETE FROM roles WHERE id = ?1", params![id])?;
    audit(&tx, actor_id, "role-delete", &old.name, "", at)?;
    tx.commit()?;
    Ok(())
}

/// Sets the roles `target_id` holds beside "member". The actor stands
/// above the member and above every role it gives or takes; the owner role
/// is neither given nor taken here.
pub fn set_member_roles(c: &mut Connection, actor_id: &str, target_id: &str, wanted: &[String], at: i64) -> R<Member> {
    let tx = begin(c)?;
    let my_rank = above(&tx, actor_id, target_id, perm::MANAGE_ROLES)?;
    let all = roles(&tx)?;
    let have = role_ids_of(&tx, target_id)?;
    let mut want: Vec<&String> = wanted.iter().filter(|r| r.as_str() != ROLE_MEMBER).collect();
    want.sort();
    want.dedup();
    if want.len() > MAX_ROLES {
        return Err(StoreError::Limit);
    }
    for id in &want {
        if !all.iter().any(|r| &&r.id == id) {
            return Err(StoreError::NotFound);
        }
    }
    let rank = |id: &str| all.iter().find(|r| r.id == id).map_or(0, |r| r.rank);
    let added: Vec<&String> = want.iter().copied().filter(|id| !have.contains(id)).collect();
    let removed: Vec<&String> = have.iter().filter(|id| id.as_str() != ROLE_MEMBER && !want.contains(id)).collect();
    if added.iter().chain(removed.iter()).any(|id| id.as_str() == ROLE_OWNER || rank(id) >= my_rank) {
        return Err(StoreError::Forbidden);
    }
    for id in &removed {
        tx.execute("DELETE FROM user_roles WHERE user_id = ?1 AND role_id = ?2", params![target_id, id])?;
    }
    for id in &added {
        tx.execute("INSERT INTO user_roles (user_id, role_id) VALUES (?1, ?2)", params![target_id, id])?;
    }
    let name_of_role = |id: &String| all.iter().find(|r| &r.id == id).map_or(String::new(), |r| r.name.clone());
    let detail = added.iter().map(|id| format!("+{}", name_of_role(id))).chain(removed.iter().map(|id| format!("-{}", name_of_role(id)))).collect::<Vec<_>>().join(" ");
    if !detail.is_empty() {
        audit(&tx, actor_id, "member-roles", &user_name(&tx, target_id)?, &detail, at)?;
    }
    let m = member(&tx, target_id)?;
    tx.commit()?;
    Ok(m)
}

/// Removes the member `target_id`, which stands below the actor: a kick
/// (`ban` false, `KICK_MEMBERS`), or a ban of its key as well
/// (`BAN_MEMBERS`). Like a departure otherwise: its messages stay.
/// `addr`: the address a ban blocks as well (the caller made it with
/// `ban_address`, so it is never loopback or a proxy); ignored for a kick.
pub fn remove_member(c: &mut Connection, actor_id: &str, target_id: &str, ban: bool, addr: Option<&str>, reason: &str, at: i64) -> R<()> {
    let reason = clean_reason(reason).ok_or(StoreError::Invalid)?;
    let tx = begin(c)?;
    above(&tx, actor_id, target_id, if ban { perm::BAN_MEMBERS } else { perm::KICK_MEMBERS })?;
    let name = user_name(&tx, target_id)?;
    if ban {
        tx.execute(
            "INSERT OR IGNORE INTO bans (id, sign_pub, kem_pub, name, by_name, at, reason, addr) \
             SELECT ?1, sign_pub, kem_pub, name, ?2, ?3, ?4, ?6 FROM users WHERE id = ?5",
            params![new_id(), user_name(&tx, actor_id)?, at, reason, target_id, addr],
        )?;
    }
    let with_addr = ban && addr.is_some();
    end_membership(&tx, target_id, at)?;
    audit(&tx, actor_id, if with_addr { "ban-address" } else if ban { "ban" } else { "kick" }, &name, &reason, at)?;
    tx.commit()?;
    Ok(())
}

/// Whether a ban blocks `addr` (an address as `ban_address` writes it).
pub fn address_banned(c: &Connection, addr: &str) -> R<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM bans WHERE addr = ?1)", params![addr], |r| r.get(0))?)
}

/// Mutes the member `target_id`, which stands below the actor, or lifts
/// that (`MUTE_MEMBERS`). The log line is written only for a change.
pub fn set_server_mute(c: &mut Connection, actor_id: &str, target_id: &str, on: bool, at: i64) -> R<Member> {
    let tx = begin(c)?;
    above(&tx, actor_id, target_id, perm::MUTE_MEMBERS)?;
    let changed = tx.execute("UPDATE users SET server_muted = ?2 WHERE id = ?1 AND server_muted != ?2", params![target_id, on])?;
    if changed > 0 {
        audit(&tx, actor_id, if on { "voice-mute" } else { "voice-unmute" }, &user_name(&tx, target_id)?, "", at)?;
    }
    let m = member(&tx, target_id)?;
    tx.commit()?;
    Ok(m)
}

/// The members a moderator has muted, for the voice plane at start.
pub fn server_muted(c: &Connection) -> R<Vec<String>> {
    let mut s = c.prepare("SELECT id FROM users WHERE server_muted != 0 AND left_at IS NULL")?;
    let ids = s.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

/// Hands the owner role from `actor_id` to the live member `target_id`:
/// the target becomes an owner, the actor an admin instead. Only an owner
/// may, and not to itself or to someone who is an owner already. An owner
/// never waits: a waiting target is admitted. Returns (the old owner, the
/// new owner, whether the new owner stopped waiting).
pub fn transfer_owner(c: &mut Connection, actor_id: &str, target_id: &str, at: i64) -> R<(Member, Member, bool)> {
    let tx = begin(c)?;
    require_live(&tx, actor_id)?;
    if !role_ids_of(&tx, actor_id)?.iter().any(|r| r == ROLE_OWNER) {
        return Err(StoreError::Forbidden);
    }
    require_live(&tx, target_id)?;
    if actor_id == target_id || role_ids_of(&tx, target_id)?.iter().any(|r| r == ROLE_OWNER) {
        return Err(StoreError::Invalid);
    }
    tx.execute("INSERT INTO user_roles (user_id, role_id) VALUES (?1, ?2)", params![target_id, ROLE_OWNER])?;
    tx.execute("DELETE FROM user_roles WHERE user_id = ?1 AND role_id = ?2", params![actor_id, ROLE_OWNER])?;
    tx.execute("INSERT OR IGNORE INTO user_roles (user_id, role_id) VALUES (?1, ?2)", params![actor_id, ROLE_ADMIN])?;
    let admitted = admit(&tx, target_id, at)?;
    audit(&tx, actor_id, "owner-transfer", &user_name(&tx, target_id)?, "", at)?;
    let out = (member(&tx, actor_id)?, member(&tx, target_id)?, admitted);
    tx.commit()?;
    Ok(out)
}

pub fn bans(c: &Connection, actor_id: &str) -> R<Vec<Ban>> {
    actor(c, actor_id, perm::BAN_MEMBERS)?;
    let mut s = c.prepare("SELECT id, sign_pub, kem_pub, name, by_name, at, reason, addr FROM bans ORDER BY at DESC, id")?;
    let rows = s
        .query_map([], |r| {
            let (sign, kem): (Vec<u8>, Vec<u8>) = (r.get(1)?, r.get(2)?);
            Ok(Ban { id: r.get(0)?, fingerprint: member_fingerprint(&sign, &kem), name: r.get(3)?, by_name: r.get(4)?, at: r.get(5)?, reason: r.get(6)?, address: r.get(7)? })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn unban(c: &mut Connection, actor_id: &str, id: &str, at: i64) -> R<()> {
    let tx = begin(c)?;
    actor(&tx, actor_id, perm::BAN_MEMBERS)?;
    let name: Option<String> = tx.query_row("SELECT name FROM bans WHERE id = ?1", params![id], |r| r.get(0)).optional()?;
    let name = name.ok_or(StoreError::NotFound)?;
    tx.execute("DELETE FROM bans WHERE id = ?1", params![id])?;
    audit(&tx, actor_id, "unban", &name, "", at)?;
    tx.commit()?;
    Ok(())
}

/// Checks that `actor_id` may move `target_id` into the voice channel
/// `channel_id` (`MOVE_MEMBERS`, a higher rank, the member may join there)
/// and writes the log line. A channel the actor does not see is
/// `NotFound`; one the moved member does not see is `Forbidden`, like one
/// it may not join.
pub fn voice_move(c: &mut Connection, actor_id: &str, target_id: &str, channel_id: &str, at: i64) -> R<()> {
    let tx = begin(c)?;
    above(&tx, actor_id, target_id, perm::MOVE_MEMBERS)?;
    let ch = seen_channel(&tx, actor_id, channel_id)?;
    if ch.kind != ChannelKind::Voice {
        return Err(StoreError::Invalid);
    }
    if perms_of(&tx, target_id)? & perm::JOIN == 0 || !sees_channel(&tx, target_id, channel_id)? {
        return Err(StoreError::Forbidden);
    }
    audit(&tx, actor_id, "voice-move", &user_name(&tx, target_id)?, &ch.name, at)?;
    tx.commit()?;
    Ok(())
}

// ------------------------------------------------------------- onboarding

const QUESTIONS_REV_KEY: &str = "questions_rev";

fn questions_rev(c: &Connection) -> R<u64> {
    let raw = meta_get(c, QUESTIONS_REV_KEY)?.ok_or_else(|| bad_value("questions_rev is missing"))?;
    raw.parse().map_err(|_| bad_value("questions_rev is not a number"))
}

/// What every member knows about the admission (the snapshot's part). A
/// start channel that is gone, or no text channel, is none. This is the
/// setting, not what a member is told: that is
/// [`Visibility::start_channel`] (the snapshot, `ws::onboarding_for`).
pub fn onboarding_info(c: &Connection) -> R<OnboardingInfo> {
    let has_questions = c.query_row("SELECT EXISTS(SELECT 1 FROM questions)", [], |r| r.get(0))?;
    Ok(OnboardingInfo { questions_rev: questions_rev(c)?, has_questions, rules_version: rules_current(c)?, start_channel: start_channel(c)? })
}

/// Marks role `id` as self-assignable (`on`) or takes the mark away
/// (`MANAGE_ONBOARDING` and a rank above the role's; `MANAGE_ROLES` is not
/// needed). Only a role that passes `may_self_assign` is marked. Holders
/// keep the role when the mark goes. The log line is written only for a
/// change.
pub fn set_role_self_assign(c: &mut Connection, actor_id: &str, id: &str, on: bool, at: i64) -> R<Role> {
    let tx = begin(c)?;
    let (my_rank, _) = actor(&tx, actor_id, perm::MANAGE_ONBOARDING)?;
    let old = role(&tx, id)?;
    if old.rank >= my_rank {
        return Err(StoreError::Forbidden);
    }
    if on && !may_self_assign(&old) {
        return Err(StoreError::Invalid);
    }
    if old.self_assign != on {
        tx.execute("UPDATE roles SET self_assign = ?2 WHERE id = ?1", params![id, on])?;
        audit(&tx, actor_id, if on { "role-self-assign" } else { "role-self-assign-off" }, &old.name, "", at)?;
    }
    let r = role(&tx, id)?;
    tx.commit()?;
    Ok(r)
}

/// The categories and channels whose access lists role `id`, as far as
/// `actor_id` sees them (`MANAGE_ONBOARDING`), in the order it sees them;
/// the flag: the role is listed somewhere the actor does not see.
pub fn role_opens(c: &Connection, actor_id: &str, id: &str) -> R<(Vec<String>, Vec<String>, bool)> {
    actor(c, actor_id, perm::MANAGE_ONBOARDING)?;
    role(c, id)?;
    let listed: std::collections::HashSet<(String, String)> = {
        let mut s = c.prepare("SELECT target_kind, target_id FROM access_roles WHERE role_id = ?1")?;
        let rows = s.query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        rows
    };
    let (cats, chans) = visibility(c)?.visible(actor_id);
    let is_listed = |kind: &str, id: &str| listed.contains(&(kind.to_string(), id.to_string()));
    let categories: Vec<String> = cats.into_iter().filter(|k| is_listed(KIND_CATEGORY, &k.id)).map(|k| k.id).collect();
    let channels: Vec<String> = chans.into_iter().filter(|ch| is_listed(KIND_CHANNEL, &ch.id)).map(|ch| ch.id).collect();
    let more = listed.len() > categories.len() + channels.len();
    Ok((categories, channels, more))
}

/// The revision and every question with its answers, by position; the
/// roles of an answer sorted.
pub fn questions(c: &Connection) -> R<(u64, Vec<Question>)> {
    let mut roles_of: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    {
        let mut s = c.prepare("SELECT answer_id, role_id FROM answer_roles ORDER BY role_id")?;
        let rows = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
        for (answer, role) in rows {
            roles_of.entry(answer).or_default().push(role);
        }
    }
    let mut answers_of: std::collections::HashMap<String, Vec<Answer>> = std::collections::HashMap::new();
    {
        let mut s = c.prepare("SELECT id, question_id, title, hint FROM answers ORDER BY position, id")?;
        let rows = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))?.collect::<Result<Vec<_>, _>>()?;
        for (id, question, title, hint) in rows {
            let roles = roles_of.remove(&id).unwrap_or_default();
            answers_of.entry(question).or_default().push(Answer { id, title, hint, roles });
        }
    }
    let mut s = c.prepare("SELECT id, title, hint, multi, at_join, required FROM questions ORDER BY position, id")?;
    type Row = (String, String, String, bool, bool, bool);
    let rows = s
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
        .collect::<Result<Vec<Row>, _>>()?;
    let questions = rows
        .into_iter()
        .map(|(id, title, hint, multi, at_join, required)| {
            let answers = answers_of.remove(&id).unwrap_or_default();
            Question { id, title, hint, multi, at_join, required, answers }
        })
        .collect();
    Ok((questions_rev(c)?, questions))
}

/// The answers `user` chose, in the order of the questions and answers.
pub fn chosen(c: &Connection, user: &str) -> R<Vec<String>> {
    let mut s = c.prepare(
        "SELECT ua.answer_id FROM user_answers ua JOIN answers a ON a.id = ua.answer_id JOIN questions q ON q.id = a.question_id \
         WHERE ua.user_id = ?1 ORDER BY q.position, q.id, a.position, a.id",
    )?;
    let ids = s.query_map(params![user], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

/// Of the roles in `candidates` that are marked and still pass
/// `may_self_assign` (checked a second time here, at the moment a member
/// gets the role), `user` holds exactly those its chosen answers name.
/// No other role is given or taken. True if something changed.
fn fit_roles(tx: &Connection, user: &str, candidates: &std::collections::HashSet<String>) -> R<bool> {
    let named: std::collections::HashSet<String> = {
        let mut s = tx.prepare("SELECT DISTINCT ar.role_id FROM user_answers ua JOIN answer_roles ar ON ar.answer_id = ua.answer_id WHERE ua.user_id = ?1")?;
        let rows = s.query_map(params![user], |r| r.get::<_, String>(0))?.collect::<Result<_, _>>()?;
        rows
    };
    let have = role_ids_of(tx, user)?;
    let mut changed = false;
    for r in roles(tx)?.iter().filter(|r| candidates.contains(&r.id) && r.self_assign && may_self_assign(r)) {
        match (named.contains(&r.id), have.contains(&r.id)) {
            (true, false) => {
                tx.execute("INSERT INTO user_roles (user_id, role_id) VALUES (?1, ?2)", params![user, r.id])?;
                changed = true;
            }
            (false, true) => {
                tx.execute("DELETE FROM user_roles WHERE user_id = ?1 AND role_id = ?2", params![user, r.id])?;
                changed = true;
            }
            _ => {}
        }
    }
    Ok(changed)
}

/// The marked roles some answer names: the only ones answers give and take.
fn answer_roles_named(c: &Connection) -> R<std::collections::HashSet<String>> {
    let mut s = c.prepare("SELECT DISTINCT role_id FROM answer_roles")?;
    let rows = s.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// The one rule for roles from answers, as it stands now: of the marked
/// roles some answer names, `user` holds exactly those its chosen answers
/// name. A role no answer names is never touched.
fn fit_answer_roles(tx: &Connection, user: &str) -> R<bool> {
    fit_roles(tx, user, &answer_roles_named(tx)?)
}

/// Characters of the log line of a save of the questions, like a reason
/// ([`singularity_protocol::REASON_MAX`]), so the log stays small.
const QUESTIONS_DETAIL_MAX: usize = singularity_protocol::REASON_MAX;

/// `detail` cut to [`QUESTIONS_DETAIL_MAX`] characters, ending in "…" when cut.
fn capped_detail(detail: &str) -> String {
    if detail.chars().count() <= QUESTIONS_DETAIL_MAX {
        return detail.to_string();
    }
    let mut out: String = detail.chars().take(QUESTIONS_DETAIL_MAX - 1).collect();
    out.push('…');
    out
}

/// Replaces every question (`MANAGE_ONBOARDING`). `rev` is the revision
/// the drafts were made from (`Stale` otherwise). A kept id keeps its
/// question or answer and the members' choice of it; an answer stays under
/// its question. Every role an answer names is marked. The choice of an
/// answer that is gone goes with it, the roles stay with who holds them.
/// Who chose a kept answer whose roles changed has its roles worked out
/// again by the rule of [`set_answers`] ([`fit_answer_roles`]). A required
/// question needs an answer to choose. Who waits only for a required
/// question that is gone now is admitted. Returns the new revision, the
/// members whose roles changed and the members that stopped waiting (as
/// they are after the save; one may be in both lists).
pub fn set_questions(c: &mut Connection, actor_id: &str, rev: u64, drafts: &[QuestionDraft], at: i64) -> R<(u64, Vec<Member>, Vec<Member>)> {
    use std::collections::{BTreeSet, HashMap, HashSet};
    let tx = begin(c)?;
    actor(&tx, actor_id, perm::MANAGE_ONBOARDING)?;
    let stored = questions_rev(&tx)?;
    if rev != stored {
        return Err(StoreError::Stale);
    }
    if drafts.len() > MAX_QUESTIONS {
        return Err(StoreError::Limit);
    }
    let (_, old) = questions(&tx)?;
    let all_roles = roles(&tx)?;
    let (mut seen_q, mut seen_a) = (HashSet::new(), HashSet::new());
    let mut new: Vec<Question> = Vec::with_capacity(drafts.len());
    for d in drafts {
        if d.answers.len() > MAX_ANSWERS {
            return Err(StoreError::Limit);
        }
        if d.required && d.answers.is_empty() {
            return Err(StoreError::Invalid);
        }
        let title = name_of(&d.title)?;
        let hint = clean_hint(&d.hint).ok_or(StoreError::Invalid)?;
        let id = match &d.id {
            Some(id) => {
                if !old.iter().any(|q| &q.id == id) {
                    return Err(StoreError::NotFound);
                }
                if !seen_q.insert(id.clone()) {
                    return Err(StoreError::Invalid);
                }
                id.clone()
            }
            None => new_id(),
        };
        let mut answers = Vec::with_capacity(d.answers.len());
        for a in &d.answers {
            let title = name_of(&a.title)?;
            let hint = clean_hint(&a.hint).ok_or(StoreError::Invalid)?;
            let mut roles = a.roles.clone();
            roles.sort();
            roles.dedup();
            if roles.len() > MAX_ANSWER_ROLES {
                return Err(StoreError::Limit);
            }
            if !roles.iter().all(|r| all_roles.iter().any(|x| &x.id == r && x.self_assign && may_self_assign(x))) {
                return Err(StoreError::Invalid);
            }
            let answer_id = match &a.id {
                Some(aid) => {
                    let Some(under) = old.iter().find(|q| q.answers.iter().any(|x| &x.id == aid)) else {
                        return Err(StoreError::NotFound);
                    };
                    if d.id.as_deref() != Some(under.id.as_str()) || !seen_a.insert(aid.clone()) {
                        return Err(StoreError::Invalid);
                    }
                    aid.clone()
                }
                None => new_id(),
            };
            answers.push(Answer { id: answer_id, title, hint, roles });
        }
        new.push(Question { id, title, hint, multi: d.multi, at_join: d.at_join, required: d.required, answers });
    }
    if serde_json::to_vec(&new).map_err(|_| StoreError::Invalid)?.len() > MAX_QUESTIONS_BYTES {
        return Err(StoreError::Limit);
    }

    let old_answers: HashMap<&str, &Answer> = old.iter().flat_map(|q| &q.answers).map(|a| (a.id.as_str(), a)).collect();
    let new_answers: HashSet<&str> = new.iter().flat_map(|q| &q.answers).map(|a| a.id.as_str()).collect();
    for q in old.iter().filter(|q| !new.iter().any(|n| n.id == q.id)) {
        tx.execute("DELETE FROM questions WHERE id = ?1", params![q.id])?;
    }
    for id in old_answers.keys().filter(|id| !new_answers.contains(*id)) {
        tx.execute("DELETE FROM answers WHERE id = ?1", params![id])?;
    }
    for (i, q) in new.iter().enumerate() {
        tx.execute(
            "INSERT INTO questions (id, position, title, hint, multi, at_join, required) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
             ON CONFLICT(id) DO UPDATE SET position = excluded.position, title = excluded.title, hint = excluded.hint, multi = excluded.multi, at_join = excluded.at_join, required = excluded.required",
            params![q.id, i as i64, q.title, q.hint, q.multi, q.at_join, q.required],
        )?;
        for (j, a) in q.answers.iter().enumerate() {
            tx.execute(
                "INSERT INTO answers (id, question_id, position, title, hint) VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(id) DO UPDATE SET question_id = excluded.question_id, position = excluded.position, title = excluded.title, hint = excluded.hint",
                params![a.id, q.id, j as i64, a.title, a.hint],
            )?;
            tx.execute("DELETE FROM answer_roles WHERE answer_id = ?1", params![a.id])?;
            for r in &a.roles {
                tx.execute("INSERT INTO answer_roles (answer_id, role_id) VALUES (?1, ?2)", params![a.id, r])?;
            }
        }
    }

    // What changed at the answers: the log line, and whose roles to work out again.
    let role_name = |id: &str| all_roles.iter().find(|r| r.id == id).map_or_else(|| id.to_string(), |r| r.name.clone());
    let diff = |title: &str, added: &[&String], removed: &[&String]| {
        let parts: Vec<String> = added.iter().map(|r| format!("+{}", role_name(r))).chain(removed.iter().map(|r| format!("-{}", role_name(r)))).collect();
        format!("{title}: {}", parts.join(" "))
    };
    let mut details = Vec::new();
    let mut changed_answers = Vec::new();
    for a in new.iter().flat_map(|q| &q.answers) {
        let before = old_answers.get(a.id.as_str()).map_or(&[][..], |o| o.roles.as_slice());
        let added: Vec<&String> = a.roles.iter().filter(|r| !before.contains(r)).collect();
        let removed: Vec<&String> = before.iter().filter(|r| !a.roles.contains(r)).collect();
        if added.is_empty() && removed.is_empty() {
            continue;
        }
        details.push(diff(&a.title, &added, &removed));
        if old_answers.contains_key(a.id.as_str()) {
            changed_answers.push(a.id.as_str());
        }
    }
    for a in old.iter().flat_map(|q| &q.answers).filter(|a| !new_answers.contains(a.id.as_str()) && !a.roles.is_empty()) {
        details.push(diff(&a.title, &[], &a.roles.iter().collect::<Vec<_>>()));
    }
    let mut choosers = BTreeSet::new();
    for id in &changed_answers {
        let mut s = tx.prepare("SELECT ua.user_id FROM user_answers ua JOIN users u ON u.id = ua.user_id WHERE ua.answer_id = ?1 AND u.left_at IS NULL")?;
        let ids = s.query_map(params![id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        choosers.extend(ids);
    }
    let mut refitted = Vec::new();
    for user in &choosers {
        if fit_answer_roles(&tx, user)? {
            refitted.push(user.clone());
        }
    }
    let mut admitted = Vec::new();
    for user in waiting(&tx)? {
        if admit_if_done(&tx, &user, at)? {
            admitted.push(user);
        }
    }
    let members = refitted.iter().map(|u| member(&tx, u)).collect::<R<Vec<_>>>()?;
    let admitted = admitted.iter().map(|u| member(&tx, u)).collect::<R<Vec<_>>>()?;

    let next = stored + 1;
    tx.execute("UPDATE meta SET value = ?2 WHERE key = ?1", params![QUESTIONS_REV_KEY, next.to_string()])?;
    audit(&tx, actor_id, "questions", "Fragen", &capped_detail(&details.join("; ")), at)?;
    tx.commit()?;
    Ok((next, members, admitted))
}

/// `user`'s whole choice: the ids of every answer it chooses (each one
/// existing, `NotFound` otherwise; at most one of a question that is not
/// `multi`, `Invalid` otherwise). Then it holds exactly those of the
/// marked roles some answer names that its chosen answers name
/// ([`fit_roles`]); every other role stays as it is. A waiting member
/// whose last missing required answer this is (and that has consented to
/// the rules) is admitted: the flag.
pub fn set_answers(c: &mut Connection, user: &str, answers: &[String], at: i64) -> R<(Member, bool)> {
    let tx = begin(c)?;
    require_live(&tx, user)?;
    let mut ids = answers.to_vec();
    ids.sort();
    ids.dedup();
    let mut questions_of = Vec::with_capacity(ids.len());
    for id in &ids {
        let row: Option<(String, bool)> = tx
            .query_row("SELECT q.id, q.multi FROM answers a JOIN questions q ON q.id = a.question_id WHERE a.id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        questions_of.push(row.ok_or(StoreError::NotFound)?);
    }
    let mut per_question: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (q, multi) in &questions_of {
        let n = per_question.entry(q.as_str()).or_default();
        *n += 1;
        if !multi && *n > 1 {
            return Err(StoreError::Invalid);
        }
    }
    tx.execute("DELETE FROM user_answers WHERE user_id = ?1", params![user])?;
    for id in &ids {
        tx.execute("INSERT INTO user_answers (user_id, answer_id) VALUES (?1, ?2)", params![user, id])?;
    }
    fit_answer_roles(&tx, user)?;
    let admitted = admit_if_done(&tx, user, at)?;
    let m = member(&tx, user)?;
    tx.commit()?;
    Ok((m, admitted))
}

/// Takes a marked role that no answer names from `user` (the page's
/// "Weitere"). A role an answer names is changed through the answer
/// (`Invalid`), as is every role that is not marked.
pub fn drop_self_role(c: &mut Connection, user: &str, role_id: &str) -> R<Member> {
    let tx = begin(c)?;
    require_live(&tx, user)?;
    let r = role(&tx, role_id)?;
    let named: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM answer_roles WHERE role_id = ?1)", params![role_id], |r| r.get(0))?;
    if !r.self_assign || named {
        return Err(StoreError::Invalid);
    }
    tx.execute("DELETE FROM user_roles WHERE user_id = ?1 AND role_id = ?2", params![user, role_id])?;
    let m = member(&tx, user)?;
    tx.commit()?;
    Ok(m)
}

// ------------------------------------------------------- rules, admission

const RULES_CURRENT_KEY: &str = "rules_current";
const WELCOME_KEY: &str = "welcome_text";
const START_CHANNEL_KEY: &str = "start_channel";
const PENDING_DAYS_KEY: &str = "pending_days";
/// How long the proof of consent is kept after the key's last membership
/// ended (owner decision: one year).
pub const CONSENT_KEEP_SECS: i64 = 365 * 86400;

fn meta_set(c: &Connection, key: &str, value: &str) -> R<()> {
    c.execute("INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value])?;
    Ok(())
}

fn meta_del(c: &Connection, key: &str) -> R<()> {
    c.execute("DELETE FROM meta WHERE key = ?1", params![key])?;
    Ok(())
}

/// The version of the rules in force; `None`: the server has none.
fn rules_current(c: &Connection) -> R<Option<u32>> {
    meta_get(c, RULES_CURRENT_KEY)?.map(|v| v.parse().map_err(|_| bad_value("rules_current is not a number"))).transpose()
}

fn welcome_text(c: &Connection) -> R<String> {
    Ok(meta_get(c, WELCOME_KEY)?.unwrap_or_default())
}

fn pending_days(c: &Connection) -> R<u32> {
    meta_get(c, PENDING_DAYS_KEY)?.map_or(Ok(7), |v| v.parse().map_err(|_| bad_value("pending_days is not a number")))
}

/// The start channel as it is set (`None`: the default), whether or not
/// the channel still exists: [`Visibility::start_channel`] resolves it
/// for each member.
pub fn start_channel_setting(c: &Connection) -> R<Option<String>> {
    meta_get(c, START_CHANNEL_KEY)
}

/// The start channel, if it is set and still a text channel.
fn start_channel(c: &Connection) -> R<Option<String>> {
    let Some(id) = meta_get(c, START_CHANNEL_KEY)? else { return Ok(None) };
    Ok(match get_channel(c, &id) {
        Ok(ch) if ch.kind == ChannelKind::Text => Some(id),
        Ok(_) | Err(StoreError::NotFound) => None,
        Err(e) => return Err(e),
    })
}

/// (sign_pub, kem_pub, created_at) of a user, live or not.
fn key_of(c: &Connection, user_id: &str) -> R<(Vec<u8>, Vec<u8>, i64)> {
    c.query_row("SELECT sign_pub, kem_pub, created_at FROM users WHERE id = ?1", params![user_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?
        .ok_or(StoreError::NotFound)
}

fn consent_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Consent> {
    Ok(Consent { version: r.get::<_, i64>(0)? as u32, at: r.get(1)? })
}

/// The consents `user_id` gave as this member: by its key, since it
/// registered. A key that comes back is a new member and consents anew;
/// the consents of its earlier membership stay beside, but do not count.
fn membership_consents(c: &Connection, user_id: &str) -> R<Vec<Consent>> {
    let (sign, _, since) = key_of(c, user_id)?;
    let mut s = c.prepare("SELECT version, at FROM rule_consents WHERE sign_pub = ?1 AND at >= ?2 ORDER BY at, n")?;
    let rows = s.query_map(params![sign, since], consent_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Writes the consent of `user_id` to `version` by its key, once per
/// membership and version.
fn write_consent(tx: &Connection, user_id: &str, version: u32, at: i64) -> R<()> {
    if membership_consents(tx, user_id)?.iter().any(|x| x.version == version) {
        return Ok(());
    }
    let (sign, kem, _) = key_of(tx, user_id)?;
    tx.execute(
        "INSERT INTO rule_consents (sign_pub, fingerprint, version, at) VALUES (?1, ?2, ?3, ?4)",
        params![sign, member_fingerprint(&sign, &kem), version as i64, at],
    )?;
    Ok(())
}

/// The live members that wait for their admission, oldest first.
fn waiting(c: &Connection) -> R<Vec<String>> {
    let mut s = c.prepare("SELECT id FROM users WHERE left_at IS NULL AND pending = 1 ORDER BY created_at, id")?;
    let ids = s.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

/// Clears the waiting mark of `user_id`; true if it was set.
fn admit(tx: &Connection, user_id: &str, at: i64) -> R<bool> {
    Ok(tx.execute("UPDATE users SET pending = 0, admitted_at = ?2 WHERE id = ?1 AND pending = 1", params![user_id, at])? > 0)
}

/// Admits the waiting member `user` if nothing is missing any more: its
/// consent to the rules in force (as this member; nothing when there are
/// no rules) and an answer to every required question asked at join. A
/// member that was admitted before and waits again ([`enforce_rules`])
/// needs the consent only: its roles and answers stay as they were.
/// True if it stopped waiting now.
fn admit_if_done(tx: &Connection, user: &str, at: i64) -> R<bool> {
    if !is_pending(tx, user)? {
        return Ok(false);
    }
    if let Some(current) = rules_current(tx)? {
        if !membership_consents(tx, user)?.iter().any(|x| x.version == current) {
            return Ok(false);
        }
    }
    let admitted_before: bool = tx.query_row("SELECT admitted_at IS NOT NULL FROM users WHERE id = ?1", params![user], |r| r.get(0))?;
    if admitted_before {
        return admit(tx, user, at);
    }
    let unanswered: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM questions q WHERE q.required = 1 AND q.at_join = 1 AND NOT EXISTS( \
         SELECT 1 FROM user_answers ua JOIN answers a ON a.id = ua.answer_id WHERE ua.user_id = ?1 AND a.question_id = q.id))",
        params![user],
        |r| r.get(0),
    )?;
    if unanswered {
        return Ok(false);
    }
    admit(tx, user, at)
}

/// What a member reads before it consents: the welcome, the rules in force
/// (`None`: there are none) and its own consents as this member.
pub fn rules(c: &Connection, user: &str) -> R<(String, Option<RulesText>, Vec<Consent>)> {
    require_live(c, user)?;
    let text = match rules_current(c)? {
        None => None,
        Some(v) => Some(c.query_row("SELECT version, text, at FROM rule_versions WHERE version = ?1", params![v as i64], |r| {
            Ok(RulesText { version: r.get::<_, i64>(0)? as u32, text: r.get(1)?, at: r.get(2)? })
        })?),
    };
    Ok((welcome_text(c)?, text, membership_consents(c, user)?))
}

/// `user` consents to `version` of the rules, which must be the one in
/// force (`Stale` otherwise, also when there are none). The consent is
/// written by its key and fingerprint (no line in the log). A member
/// that is asked before a deadline only gains the consent; one that waits
/// (a newcomer, or after [`enforce_rules`]) is admitted once nothing else
/// is missing. Returns the member and whether it stopped waiting.
pub fn accept_rules(c: &mut Connection, user: &str, version: u32, at: i64) -> R<(Member, bool)> {
    let tx = begin(c)?;
    require_live(&tx, user)?;
    if rules_current(&tx)? != Some(version) {
        return Err(StoreError::Stale);
    }
    write_consent(&tx, user, version, at)?;
    let admitted = admit_if_done(&tx, user, at)?;
    let m = member(&tx, user)?;
    tx.commit()?;
    Ok((m, admitted))
}

/// Whether `user_id` (live) holds the owner role.
fn holds_owner(c: &Connection, user_id: &str) -> R<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM user_roles WHERE user_id = ?1 AND role_id = ?2)", params![user_id, ROLE_OWNER], |r| r.get(0))?)
}

/// The deadline of the rules in force (`None`: none, or no rules).
fn current_due(c: &Connection) -> R<Option<(u32, i64)>> {
    let Some(v) = rules_current(c)? else { return Ok(None) };
    let due: Option<i64> = c.query_row("SELECT due_at FROM rule_versions WHERE version = ?1", params![v as i64], |r| r.get(0))?;
    Ok(due.map(|d| (v, d)))
}

/// Until when `user` must consent to the rules in force: `None` when they
/// set no deadline, it consented already, it waits or it is an owner (an
/// owner never waits).
pub fn consent_due(c: &Connection, user: &str) -> R<Option<i64>> {
    let Some((version, due)) = current_due(c)? else { return Ok(None) };
    if is_pending(c, user)? || holds_owner(c, user)? || membership_consents(c, user)?.iter().any(|x| x.version == version) {
        return Ok(None);
    }
    Ok(Some(due))
}

/// The live admitted members, owners excepted, without a consent to
/// `version` as members, oldest first.
fn lacking_consent(c: &Connection, version: u32) -> R<Vec<String>> {
    let mut s = c.prepare(
        "SELECT u.id FROM users u WHERE u.left_at IS NULL AND u.pending = 0 \
         AND NOT EXISTS(SELECT 1 FROM user_roles ur WHERE ur.user_id = u.id AND ur.role_id = ?2) \
         AND NOT EXISTS(SELECT 1 FROM rule_consents rc WHERE rc.sign_pub = u.sign_pub AND rc.version = ?1 AND rc.at >= u.created_at) \
         ORDER BY u.created_at, u.id",
    )?;
    let ids = s.query_map(params![version as i64, ROLE_OWNER], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

/// Publishes a new version of the rules (`MANAGE_ONBOARDING`): one higher
/// than every version before, also one that was switched off. The
/// publisher consents to it in the same step. With
/// [`RulesAsk::NewMembers`] it asks new members only: who is a member
/// stays one. With [`RulesAsk::Everyone`] (at most [`MAX_CONSENT_DAYS`]
/// days) every member must consent by `at + days` days, or it waits from
/// then on ([`enforce_rules`], also for 0 days: the caller runs it right
/// after). The version in force decides: a newer one for new members only
/// cancels an open deadline. Returns the version and who is to be told
/// of the deadline (the admitted members, owners excepted, that have not
/// consented to it; nobody for new members only).
pub fn publish_rules(c: &mut Connection, actor_id: &str, text: &str, ask: RulesAsk, at: i64) -> R<(u32, Vec<String>)> {
    let text = clean_rules(text).ok_or(StoreError::Invalid)?;
    let due_at = match ask {
        RulesAsk::NewMembers => None,
        RulesAsk::Everyone { days } if days <= MAX_CONSENT_DAYS => Some(at + days as i64 * 86400),
        RulesAsk::Everyone { .. } => return Err(StoreError::Invalid),
    };
    let tx = begin(c)?;
    actor(&tx, actor_id, perm::MANAGE_ONBOARDING)?;
    let last: i64 = tx.query_row("SELECT COALESCE(MAX(version), 0) FROM rule_versions", [], |r| r.get(0))?;
    let version = u32::try_from(last + 1).map_err(|_| StoreError::Limit)?;
    tx.execute(
        "INSERT INTO rule_versions (version, text, at, by_name, due_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![version as i64, text, at, user_name(&tx, actor_id)?, due_at],
    )?;
    meta_set(&tx, RULES_CURRENT_KEY, &version.to_string())?;
    write_consent(&tx, actor_id, version, at)?;
    audit(&tx, actor_id, "rules-publish", "Regeln", &version.to_string(), at)?;
    let tell = if due_at.is_some() { lacking_consent(&tx, version)? } else { Vec::new() };
    tx.commit()?;
    Ok((version, tell))
}

/// Carries out the deadline of the rules in force once it is reached
/// (`due_at <= now`): every live member that is no owner, is admitted and
/// has not consented to them as a member waits from now on. It runs on
/// every tick of the clock after the deadline, not once per version, so a
/// member that stops being an owner later (`TransferOwner`) waits from
/// the next tick on; who waits already is skipped. Its roles and answers
/// stay and count again once it is admitted ([`accept_rules`]). Writes
/// the line "rules-enforced" in the name of "Server" with the count when
/// anyone started to wait. Returns who started to wait.
pub fn enforce_rules(c: &mut Connection, now: i64) -> R<Vec<String>> {
    let tx = begin(c)?;
    let Some((version, due)) = current_due(&tx)? else { return Ok(Vec::new()) };
    if due > now {
        return Ok(Vec::new());
    }
    let wait = lacking_consent(&tx, version)?;
    if wait.is_empty() {
        return Ok(wait);
    }
    for id in &wait {
        tx.execute("UPDATE users SET pending = 1 WHERE id = ?1", params![id])?;
    }
    audit_as(&tx, "Server", "rules-enforced", "Regeln", &wait.len().to_string(), now)?;
    tx.commit()?;
    Ok(wait)
}

/// Switches the rules off (`MANAGE_ONBOARDING`). Every waiting member that
/// lacked only the consent is admitted; the consents stay. Returns the
/// members that stopped waiting. Off already: nothing happens.
pub fn retire_rules(c: &mut Connection, actor_id: &str, at: i64) -> R<Vec<Member>> {
    let tx = begin(c)?;
    actor(&tx, actor_id, perm::MANAGE_ONBOARDING)?;
    if rules_current(&tx)?.is_none() {
        return Ok(Vec::new());
    }
    meta_del(&tx, RULES_CURRENT_KEY)?;
    let mut admitted = Vec::new();
    for user in waiting(&tx)? {
        if admit_if_done(&tx, &user, at)? {
            admitted.push(member(&tx, &user)?);
        }
    }
    audit(&tx, actor_id, "rules-off", "Regeln", "", at)?;
    tx.commit()?;
    Ok(admitted)
}

/// The settings of the admission, for who manages it.
#[derive(Debug, Clone, PartialEq)]
pub struct OnboardingSettings {
    pub welcome: String,
    pub start_channel: Option<String>,
    pub pending_days: u32,
    /// Every published version, newest first.
    pub versions: Vec<RulesVersion>,
    /// Live members that consented to the version in force as members (0
    /// without rules).
    pub accepted: u32,
    /// Live members that wait for their admission.
    pub waiting: u32,
    /// Live members.
    pub members: u32,
}

/// The settings of the admission and the counts (`MANAGE_ONBOARDING`).
pub fn onboarding(c: &Connection, actor_id: &str) -> R<OnboardingSettings> {
    actor(c, actor_id, perm::MANAGE_ONBOARDING)?;
    let versions = {
        let mut s = c.prepare("SELECT version, at, by_name, due_at FROM rule_versions ORDER BY version DESC")?;
        let rows = s.query_map([], |r| Ok(RulesVersion { version: r.get::<_, i64>(0)? as u32, at: r.get(1)?, by_name: r.get(2)?, due_at: r.get(3)? }))?.collect::<Result<Vec<_>, _>>()?;
        rows
    };
    let accepted: i64 = match rules_current(c)? {
        None => 0,
        Some(v) => c.query_row(
            "SELECT count(*) FROM users u WHERE u.left_at IS NULL AND EXISTS( \
             SELECT 1 FROM rule_consents rc WHERE rc.sign_pub = u.sign_pub AND rc.version = ?1 AND rc.at >= u.created_at)",
            params![v as i64],
            |r| r.get(0),
        )?,
    };
    let (waiting, members): (i64, i64) = c.query_row("SELECT COALESCE(SUM(pending), 0), count(*) FROM users WHERE left_at IS NULL", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    // A start channel the actor does not see is not named to it.
    let start = match start_channel(c)? {
        Some(id) => match seen_channel(c, actor_id, &id) {
            Ok(_) => Some(id),
            Err(StoreError::NotFound) => None,
            Err(e) => return Err(e),
        },
        None => None,
    };
    Ok(OnboardingSettings {
        welcome: welcome_text(c)?,
        start_channel: start,
        pending_days: pending_days(c)?,
        versions,
        accepted: accepted as u32,
        waiting: waiting as u32,
        members: members as u32,
    })
}

/// Sets the welcome, the start channel and the days a member may wait
/// (`MANAGE_ONBOARDING`). The start channel is a text channel the actor
/// sees (`NotFound` otherwise); the days at most [`MAX_PENDING_DAYS`].
/// `None` goes back to the default, except when the channel that is set
/// is one the actor does not see: [`onboarding`] showed it none, so its
/// `None` is not a choice and the channel stays.
pub fn set_onboarding(c: &mut Connection, actor_id: &str, welcome: &str, start: Option<&str>, days: u32, at: i64) -> R<()> {
    let welcome = clean_welcome(welcome).ok_or(StoreError::Invalid)?;
    if days > MAX_PENDING_DAYS {
        return Err(StoreError::Invalid);
    }
    let tx = begin(c)?;
    actor(&tx, actor_id, perm::MANAGE_ONBOARDING)?;
    if let Some(id) = start {
        if seen_channel(&tx, actor_id, id)?.kind != ChannelKind::Text {
            return Err(StoreError::NotFound);
        }
    }
    meta_set(&tx, WELCOME_KEY, &welcome)?;
    match start {
        Some(id) => meta_set(&tx, START_CHANNEL_KEY, id)?,
        None => {
            let hidden = match meta_get(&tx, START_CHANNEL_KEY)? {
                Some(id) => match get_channel(&tx, &id) {
                    Ok(_) => !sees_channel(&tx, actor_id, &id)?,
                    Err(StoreError::NotFound) => false,
                    Err(e) => return Err(e),
                },
                None => false,
            };
            if !hidden {
                meta_del(&tx, START_CHANNEL_KEY)?;
            }
        }
    }
    meta_set(&tx, PENDING_DAYS_KEY, &days.to_string())?;
    audit(&tx, actor_id, "onboarding", "Aufnahme", &days.to_string(), at)?;
    tx.commit()?;
    Ok(())
}

/// Every consent of the key of `user_id` (a live or a former member),
/// oldest first, with its fingerprint: the actor's own, or anyone's with
/// `VIEW_AUDIT`.
pub fn consents_of(c: &Connection, actor_id: &str, user_id: &str) -> R<(String, Vec<Consent>)> {
    require_live(c, actor_id)?;
    if actor_id != user_id {
        actor(c, actor_id, perm::VIEW_AUDIT)?;
    }
    let (sign, kem, _) = key_of(c, user_id)?;
    let mut s = c.prepare("SELECT version, at FROM rule_consents WHERE sign_pub = ?1 ORDER BY at, n")?;
    let rows = s.query_map(params![sign], consent_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok((member_fingerprint(&sign, &kem), rows))
}

/// Every consent given under `fingerprint` (as `member_fingerprint`
/// writes it; letters in either case), oldest first (`VIEW_AUDIT`). Finds
/// those of former members too.
pub fn find_consents(c: &Connection, actor_id: &str, fingerprint: &str) -> R<Vec<Consent>> {
    actor(c, actor_id, perm::VIEW_AUDIT)?;
    let fp = fingerprint.trim().to_uppercase();
    let mut s = c.prepare("SELECT version, at FROM rule_consents WHERE fingerprint = ?1 ORDER BY at, n")?;
    let rows = s.query_map(params![fp], consent_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// The clean-up: removes, like a kick, every live member that waits since
/// it registered (never admitted; who waits after [`enforce_rules`] is
/// never removed) for `pending_days` days or more, owners
/// excepted, with a line in the log in the name of "Server". 0 days:
/// nobody. Returns the removed members.
pub fn sweep_pending(c: &mut Connection, now: i64) -> R<Vec<String>> {
    let tx = begin(c)?;
    let days = pending_days(&tx)?;
    if days == 0 {
        return Ok(Vec::new());
    }
    let due: Vec<(String, String)> = {
        let mut s = tx.prepare(
            "SELECT u.id, u.name FROM users u WHERE u.left_at IS NULL AND u.pending = 1 AND u.admitted_at IS NULL AND u.created_at + ?1 <= ?2 \
             AND NOT EXISTS(SELECT 1 FROM user_roles ur WHERE ur.user_id = u.id AND ur.role_id = ?3) ORDER BY u.created_at, u.id",
        )?;
        let rows = s.query_map(params![days as i64 * 86400, now, ROLE_OWNER], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<_>, _>>()?;
        rows
    };
    for (id, name) in &due {
        end_membership(&tx, id, now)?;
        audit_as(&tx, "Server", "pending-removed", name, "", now)?;
    }
    tx.commit()?;
    Ok(due.into_iter().map(|(id, _)| id).collect())
}

/// Deletes the proof of consent of every key whose last membership ended
/// [`CONSENT_KEEP_SECS`] ago or longer. A key that is a live member keeps
/// all of its proof; a key that never was a member here keeps none.
/// Returns the number of rows deleted.
pub fn sweep_consents(c: &mut Connection, now: i64) -> R<usize> {
    let n = c.execute(
        "DELETE FROM rule_consents WHERE NOT EXISTS(SELECT 1 FROM users u WHERE u.sign_pub = rule_consents.sign_pub AND u.left_at IS NULL) \
         AND COALESCE((SELECT MAX(u.left_at) FROM users u WHERE u.sign_pub = rule_consents.sign_pub), ?1) <= ?2",
        params![i64::MIN, now - CONSENT_KEEP_SECS],
    )?;
    Ok(n)
}

// --------------------------------------------------------- whisper blocks

/// `user_id` blocks (`on`) or allows again the direct whisper of
/// `blocked_id`. Idempotent. Refuses oneself (`Invalid`), an unknown or
/// departed member (`NotFound`) and more than [`MAX_WHISPER_BLOCKS`] blocks.
pub fn set_whisper_block(c: &mut Connection, user_id: &str, blocked_id: &str, on: bool) -> R<()> {
    if user_id == blocked_id {
        return Err(StoreError::Invalid);
    }
    let tx = begin(c)?;
    require_live(&tx, user_id)?;
    if on {
        match require_live(&tx, blocked_id) {
            Ok(()) => {}
            Err(StoreError::Left) => return Err(StoreError::NotFound),
            Err(e) => return Err(e),
        }
        let already: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM whisper_blocks WHERE user_id = ?1 AND blocked_id = ?2)",
            params![user_id, blocked_id],
            |r| r.get(0),
        )?;
        if !already {
            let n: i64 = tx.query_row("SELECT count(*) FROM whisper_blocks WHERE user_id = ?1", params![user_id], |r| r.get(0))?;
            if n >= MAX_WHISPER_BLOCKS {
                return Err(StoreError::Limit);
            }
            tx.execute("INSERT INTO whisper_blocks (user_id, blocked_id) VALUES (?1, ?2)", params![user_id, blocked_id])?;
        }
    } else {
        tx.execute("DELETE FROM whisper_blocks WHERE user_id = ?1 AND blocked_id = ?2", params![user_id, blocked_id])?;
    }
    tx.commit()?;
    Ok(())
}

/// Whose direct whisper `user_id` blocks, sorted.
pub fn whisper_blocks_of(c: &Connection, user_id: &str) -> R<Vec<String>> {
    let mut s = c.prepare("SELECT blocked_id FROM whisper_blocks WHERE user_id = ?1 ORDER BY blocked_id")?;
    let rows = s.query_map(params![user_id], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
    Ok(rows)
}

/// Every `(blocker, blocked)` pair, for the voice hub at start.
pub fn all_whisper_blocks(c: &Connection) -> R<Vec<(String, String)>> {
    let mut s = c.prepare("SELECT user_id, blocked_id FROM whisper_blocks ORDER BY user_id, blocked_id")?;
    let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(String, String)>, _>>()?;
    Ok(rows)
}

// ------------------------------------------------------------- ownership

pub fn set_owner_code(c: &mut Connection, code: &str) -> R<()> {
    c.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![OWNER_CODE_KEY, hash_code(code)],
    )?;
    Ok(())
}

pub fn has_owner(c: &Connection) -> R<bool> {
    Ok(live_owner_count(c)? > 0)
}

/// Makes `user_id` an owner with the owner code. An owner never waits: a
/// waiting member is admitted (the flag).
pub fn claim_owner(c: &mut Connection, user_id: &str, code: &str, at: i64) -> R<(Member, bool)> {
    let tx = begin(c)?;
    let stored = meta_get(&tx, OWNER_CODE_KEY)?.ok_or(StoreError::BadOwnerCode)?;
    if !password_matches(&stored, &hash_code(code)) {
        return Err(StoreError::BadOwnerCode);
    }
    require_live(&tx, user_id)?;
    tx.execute("INSERT OR IGNORE INTO user_roles (user_id, role_id) VALUES (?1, ?2)", params![user_id, ROLE_OWNER])?;
    tx.execute("DELETE FROM meta WHERE key = ?1", params![OWNER_CODE_KEY])?;
    let admitted = admit(&tx, user_id, at)?;
    let m = member(&tx, user_id)?;
    tx.commit()?;
    Ok((m, admitted))
}

// --------------------------------------------------------------- invites

/// now + secs with checked arithmetic; `secs == 0` is allowed (already
/// expired); more than [`INVITE_MAX_LIFETIME_SECS`] or an overflow is `Invalid`.
pub fn invite_expiry(now: i64, expires_in_secs: Option<u64>) -> R<Option<i64>> {
    let Some(secs) = expires_in_secs else { return Ok(None) };
    if secs > INVITE_MAX_LIFETIME_SECS {
        return Err(StoreError::Invalid);
    }
    now.checked_add(secs as i64).map(Some).ok_or(StoreError::Invalid)
}

fn invite_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Invite> {
    Ok(Invite {
        id: r.get(0)?,
        created_by: r.get(1)?,
        created_at: r.get(2)?,
        expires_at: r.get(3)?,
        max_uses: r.get::<_, Option<i64>>(4)?.map(|v| v.clamp(0, u32::MAX as i64) as u32),
        uses: r.get::<_, i64>(5)?.clamp(0, u32::MAX as i64) as u32,
        revoked: r.get::<_, i64>(6)? != 0,
    })
}

const INVITE_COLS: &str = "id, created_by, created_at, expires_at, max_uses, uses, revoked";

/// Returns the invite and its plaintext code; only the hash is stored.
pub fn create_invite(
    c: &mut Connection,
    created_by: Option<&str>,
    expires_at: Option<i64>,
    max_uses: Option<u32>,
    now: i64,
) -> R<(Invite, String)> {
    if max_uses == Some(0) {
        return Err(StoreError::Invalid);
    }
    let id = new_id();
    let code = new_invite_code();
    let tx = begin(c)?;
    // `None` is the CLI; a named creator must still be a member.
    if let Some(by) = created_by {
        require_live(&tx, by)?;
    }
    tx.execute(
        "INSERT INTO invites (id, code_hash, created_by, created_at, expires_at, max_uses) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, hash_code(&code), created_by, now, expires_at, max_uses.map(i64::from)],
    )?;
    tx.commit()?;
    let invite = Invite { id, created_by: created_by.map(str::to_string), created_at: now, expires_at, max_uses, uses: 0, revoked: false };
    Ok((invite, code))
}

pub fn list_invites(c: &Connection) -> R<Vec<Invite>> {
    let mut s = c.prepare(&format!("SELECT {INVITE_COLS} FROM invites ORDER BY created_at, id"))?;
    let rows = s.query_map([], invite_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn revoke_invite(c: &mut Connection, id: &str) -> R<()> {
    if c.execute("UPDATE invites SET revoked = 1 WHERE id = ?1", params![id])? == 0 {
        return Err(StoreError::NotFound);
    }
    Ok(())
}

// ------------------------------------------------------------- structure

const CATEGORY_COLS: &str = "id, name, position, access";

fn category_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Category> {
    Ok(Category { id: r.get(0)?, name: r.get(1)?, position: r.get::<_, i64>(2)? as u32, restricted: r.get::<_, String>(3)? == ACCESS_ONLY })
}

fn kind_str(k: ChannelKind) -> &'static str {
    match k {
        ChannelKind::Voice => "voice",
        ChannelKind::Text => "text",
        ChannelKind::Forum => "forum",
    }
}

/// Row -> `Channel`; the outer result is the SQL read, the inner the kind parse.
fn channel_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<R<Channel>> {
    let kind: String = r.get(2)?;
    let kind = match kind.as_str() {
        "voice" => ChannelKind::Voice,
        "text" => ChannelKind::Text,
        "forum" => ChannelKind::Forum,
        _ => return Ok(Err(bad_value("unknown channel kind"))),
    };
    // The lock mark: the access in force (the channel's own, else its
    // category's) is not "everyone". Nothing to inherit from is closed.
    let (own, of_category): (String, Option<String>) = (r.get(6)?, r.get(7)?);
    let restricted = match own.as_str() {
        ACCESS_EVERYONE => false,
        ACCESS_INHERIT => of_category.as_deref() != Some(ACCESS_EVERYONE),
        _ => true,
    };
    Ok(Ok(Channel { id: r.get(0)?, category_id: r.get(1)?, kind, name: r.get(3)?, position: r.get::<_, i64>(4)? as u32, e2e: r.get::<_, i64>(5)? != 0, restricted }))
}

/// Columns 6 and 7 are the channel's own access and its category's.
const CHANNEL_FROM: &str = "SELECT ch.id, COALESCE(ch.category_id, ''), ch.kind, ch.name, ch.position, ch.e2e, ch.access, k.access \
     FROM channels ch LEFT JOIN categories k ON k.id = ch.category_id";

fn get_category(c: &Connection, id: &str) -> R<Category> {
    c.query_row(&format!("SELECT {CATEGORY_COLS} FROM categories WHERE id = ?1"), params![id], category_row)
        .optional()?
        .ok_or(StoreError::NotFound)
}

fn get_channel(c: &Connection, id: &str) -> R<Channel> {
    c.query_row(&format!("{CHANNEL_FROM} WHERE ch.id = ?1"), params![id], channel_row)
        .optional()?
        .ok_or(StoreError::NotFound)?
}

/// The channel, whoever asks. Nothing a member named may be answered from
/// this: use [`seen_channel`] there.
pub fn channel(c: &Connection, id: &str) -> R<Channel> {
    get_channel(c, id)
}

// ------------------------------------------------------------- visibility

const ACCESS_EVERYONE: &str = "everyone";
const ACCESS_INHERIT: &str = "inherit";
const ACCESS_ONLY: &str = "only";
const KIND_CATEGORY: &str = "category";
const KIND_CHANNEL: &str = "channel";

/// (target kind, target id) -> the ids listed for it, sorted.
type AccessLists = std::collections::HashMap<(String, String), Vec<String>>;

fn access_lists(c: &Connection, table: &str, column: &str) -> R<AccessLists> {
    let mut s = c.prepare(&format!("SELECT target_kind, target_id, {column} FROM {table} ORDER BY {column}"))?;
    let rows = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?.collect::<Result<Vec<_>, _>>()?;
    let mut out = AccessLists::new();
    for (kind, id, listed) in rows {
        out.entry((kind, id)).or_default().push(listed);
    }
    Ok(out)
}

fn access_from(state: &str, kind: &str, id: &str, roles: &AccessLists, users: &AccessLists) -> R<Access> {
    let key = (kind.to_string(), id.to_string());
    match state {
        ACCESS_EVERYONE => Ok(Access::Everyone),
        ACCESS_INHERIT if kind == KIND_CHANNEL => Ok(Access::Inherit),
        ACCESS_ONLY => Ok(Access::Only { roles: roles.get(&key).cloned().unwrap_or_default(), users: users.get(&key).cloned().unwrap_or_default() }),
        _ => Err(bad_value("unknown access")),
    }
}

/// `only`: just this member (enough to answer for it, and cheap);
/// `None`: every live member. A member that waits for its admission is not
/// in it at all: it sees nothing and is among no viewers, whatever its
/// roles (also `MANAGE_CHANNELS`).
fn load_view(c: &Connection, only: Option<&str>) -> R<Visibility> {
    let mut members: std::collections::HashMap<String, Seer> = std::collections::HashMap::new();
    {
        let mut s = c.prepare(
            "SELECT u.id, ur.role_id, r.perms FROM users u LEFT JOIN user_roles ur ON ur.user_id = u.id LEFT JOIN roles r ON r.id = ur.role_id \
             WHERE u.left_at IS NULL AND u.pending = 0 AND (?1 IS NULL OR u.id = ?1)",
        )?;
        let rows = s
            .query_map(params![only], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<i64>>(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        for (id, role, perms) in rows {
            let seer = members.entry(id).or_default();
            seer.roles.extend(role);
            seer.manage |= perms.is_some_and(|p| p as u64 & perm::MANAGE_CHANNELS != 0);
        }
    }
    let roles = access_lists(c, "access_roles", "role_id")?;
    let users = access_lists(c, "access_users", "user_id")?;
    let categories = {
        let mut s = c.prepare(&format!("SELECT {CATEGORY_COLS} FROM categories"))?;
        let rows = s.query_map([], |r| Ok((category_row(r)?, r.get::<_, String>(3)?)))?.collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for (k, state) in rows {
            let access = access_from(&state, KIND_CATEGORY, &k.id, &roles, &users)?;
            out.push((k, access));
        }
        out
    };
    let channels = {
        let mut s = c.prepare(CHANNEL_FROM)?;
        let rows = s.query_map([], |r| Ok((channel_row(r)?, r.get::<_, String>(6)?)))?.collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for (ch, state) in rows {
            let ch = ch?;
            let access = access_from(&state, KIND_CHANNEL, &ch.id, &roles, &users)?;
            out.push((ch, access));
        }
        out
    };
    Ok(Visibility::new(members, categories, channels))
}

/// Who sees what, for every live member, read in one go. Every decision
/// about visibility is taken on this ([`Visibility`]).
pub fn visibility(c: &Connection) -> R<Visibility> {
    load_view(c, None)
}

/// Whether the live member `user` sees `channel_id` right now. False for
/// an unknown channel and for someone who is no live member.
pub fn sees_channel(c: &Connection, user: &str, channel_id: &str) -> R<bool> {
    Ok(load_view(c, Some(user))?.sees_channel(user, channel_id))
}

/// The channel if `user` sees it; `NotFound` otherwise, exactly as for a
/// channel that does not exist. Every command a member aims at a channel
/// starts here.
pub fn seen_channel(c: &Connection, user: &str, channel_id: &str) -> R<Channel> {
    let ch = get_channel(c, channel_id)?;
    if !sees_channel(c, user, channel_id)? {
        return Err(StoreError::NotFound);
    }
    Ok(ch)
}

fn target_parts(target: &AccessTarget) -> (&'static str, &str) {
    match target {
        AccessTarget::Category { id } => (KIND_CATEGORY, id),
        AccessTarget::Channel { id } => (KIND_CHANNEL, id),
    }
}

/// The name of the target, or `NotFound`.
fn target_name(c: &Connection, target: &AccessTarget) -> R<String> {
    Ok(match target {
        AccessTarget::Category { id } => get_category(c, id)?.name,
        AccessTarget::Channel { id } => get_channel(c, id)?.name,
    })
}

/// Who sees `target`, as it is stored: the lists sorted. `NotFound` for an
/// unknown target. Not for members: see [`get_access`].
pub fn access_of(c: &Connection, target: &AccessTarget) -> R<Access> {
    target_name(c, target)?;
    let (kind, id) = target_parts(target);
    let table = if kind == KIND_CATEGORY { "categories" } else { "channels" };
    let state: String = c.query_row(&format!("SELECT access FROM {table} WHERE id = ?1"), params![id], |r| r.get(0))?;
    let list = |table: &str, column: &str| -> R<AccessLists> {
        let mut s = c.prepare(&format!("SELECT {column} FROM {table} WHERE target_kind = ?1 AND target_id = ?2 ORDER BY {column}"))?;
        let ids = s.query_map(params![kind, id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        Ok(AccessLists::from([((kind.to_string(), id.to_string()), ids)]))
    };
    access_from(&state, kind, id, &list("access_roles", "role_id")?, &list("access_users", "user_id")?)
}

/// `access_of` for a member: the lists are told only to who manages
/// channels (`Forbidden` otherwise, whether the target exists or not).
pub fn get_access(c: &Connection, actor_id: &str, target: &AccessTarget) -> R<Access> {
    actor(c, actor_id, perm::MANAGE_CHANNELS)?;
    access_of(c, target)
}

/// Stores `access` for an existing target. `Invalid`: `Inherit` on a
/// category. `Limit`: more than `MAX_ROLES` roles or `MAX_ACCESS_USERS`
/// members. `NotFound`: a role that does not exist, or someone who is no
/// live member. An id named twice counts once.
fn write_access(tx: &Transaction<'_>, target: &AccessTarget, access: &Access) -> R<()> {
    let (kind, id) = target_parts(target);
    let none: &[String] = &[];
    let (state, roles, users) = match access {
        Access::Everyone => (ACCESS_EVERYONE, none, none),
        Access::Inherit if kind == KIND_CHANNEL => (ACCESS_INHERIT, none, none),
        Access::Inherit => return Err(StoreError::Invalid),
        Access::Only { roles, users } => (ACCESS_ONLY, roles.as_slice(), users.as_slice()),
    };
    let unique = |ids: &[String]| -> Vec<String> {
        let mut v = ids.to_vec();
        v.sort();
        v.dedup();
        v
    };
    let (roles, users) = (unique(roles), unique(users));
    if roles.len() > MAX_ROLES || users.len() > MAX_ACCESS_USERS {
        return Err(StoreError::Limit);
    }
    for r in &roles {
        role(tx, r)?;
    }
    for u in &users {
        match require_live(tx, u) {
            Ok(()) => {}
            Err(StoreError::Left) => return Err(StoreError::NotFound),
            Err(e) => return Err(e),
        }
    }
    let table = if kind == KIND_CATEGORY { "categories" } else { "channels" };
    if tx.execute(&format!("UPDATE {table} SET access = ?2 WHERE id = ?1"), params![id, state])? == 0 {
        return Err(StoreError::NotFound);
    }
    tx.execute("DELETE FROM access_roles WHERE target_kind = ?1 AND target_id = ?2", params![kind, id])?;
    tx.execute("DELETE FROM access_users WHERE target_kind = ?1 AND target_id = ?2", params![kind, id])?;
    for r in &roles {
        tx.execute("INSERT INTO access_roles (target_kind, target_id, role_id) VALUES (?1, ?2, ?3)", params![kind, id, r])?;
    }
    for u in &users {
        tx.execute("INSERT INTO access_users (target_kind, target_id, user_id) VALUES (?1, ?2, ?3)", params![kind, id, u])?;
    }
    Ok(())
}

/// Sets who sees a category or a channel (`MANAGE_CHANNELS`, checked in
/// the transaction and before the target is looked at, so the answer to
/// someone without the right says nothing about the target). The log line
/// counts the listed roles and members and names none of them: the log is
/// read by members that may not read the lists.
pub fn set_access(c: &mut Connection, actor_id: &str, target: &AccessTarget, access: &Access, at: i64) -> R<()> {
    let tx = begin(c)?;
    actor(&tx, actor_id, perm::MANAGE_CHANNELS)?;
    let name = target_name(&tx, target)?;
    write_access(&tx, target, access)?;
    let detail = match access_of(&tx, target)? {
        Access::Everyone => "alle".to_string(),
        Access::Inherit => "wie die Kategorie".to_string(),
        Access::Only { roles, users } => format!("nur (Rollen: {}, Mitglieder: {})", roles.len(), users.len()),
    };
    audit(&tx, actor_id, "access", &name, &detail, at)?;
    tx.commit()?;
    Ok(())
}

/// Switch a voice channel's end-to-end mode. Text and forum channels carry no voice.
pub fn set_channel_e2e(c: &mut Connection, id: &str, on: bool) -> R<Channel> {
    let tx = begin(c)?;
    if get_channel(&tx, id)?.kind != ChannelKind::Voice {
        return Err(StoreError::Invalid);
    }
    tx.execute("UPDATE channels SET e2e = ?2 WHERE id = ?1", params![id, on as i64])?;
    tx.commit()?;
    get_channel(c, id)
}

fn channels_in(c: &Connection, ids: &[String]) -> R<Vec<Channel>> {
    ids.iter().map(|id| get_channel(c, id)).collect()
}

/// Ids of a category's channels in position order.
fn channel_order(c: &Connection, category_id: &str) -> R<Vec<String>> {
    let mut s = c.prepare("SELECT id FROM channels WHERE category_id = ?1 ORDER BY position, id")?;
    let rows = s.query_map(params![category_id], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn category_order(c: &Connection) -> R<Vec<String>> {
    let mut s = c.prepare("SELECT id FROM categories ORDER BY position, id")?;
    let rows = s.query_map([], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Writes dense positions for `order` into `table`; returns the ids whose
/// stored position actually changed.
fn renumber(tx: &Transaction<'_>, table: &str, order: &[String]) -> R<Vec<String>> {
    let mut changed = Vec::new();
    for (i, id) in order.iter().enumerate() {
        let n = tx.execute(&format!("UPDATE {table} SET position = ?2 WHERE id = ?1 AND position != ?2"), params![id, i as i64])?;
        if n > 0 {
            changed.push(id.clone());
        }
    }
    Ok(changed)
}

fn categories_in(c: &Connection, ids: &[String]) -> R<Vec<Category>> {
    ids.iter().map(|id| get_category(c, id)).collect()
}

pub fn create_category(c: &mut Connection, name: &str) -> R<Category> {
    let name = name_of(name)?;
    let tx = begin(c)?;
    let n: i64 = tx.query_row("SELECT count(*) FROM categories", [], |r| r.get(0))?;
    if n as usize >= MAX_CATEGORIES {
        return Err(StoreError::Limit);
    }
    let id = new_id();
    tx.execute("INSERT INTO categories (id, name, position) VALUES (?1, ?2, ?3)", params![id, name, n])?;
    tx.commit()?;
    Ok(Category { id, name, position: n as u32, restricted: false })
}

pub fn rename_category(c: &mut Connection, id: &str, name: &str) -> R<Category> {
    let name = name_of(name)?;
    if c.execute("UPDATE categories SET name = ?2 WHERE id = ?1", params![id, name])? == 0 {
        return Err(StoreError::NotFound);
    }
    get_category(c, id)
}

/// Returns every category whose position changed.
pub fn move_category(c: &mut Connection, id: &str, position: u32) -> R<Vec<Category>> {
    let tx = begin(c)?;
    let mut order = category_order(&tx)?;
    let from = order.iter().position(|x| x == id).ok_or(StoreError::NotFound)?;
    let moved = order.remove(from);
    order.insert((position as usize).min(order.len()), moved);
    let changed = renumber(&tx, "categories", &order)?;
    let out = categories_in(&tx, &changed)?;
    tx.commit()?;
    Ok(out)
}

/// Refused with `NotEmpty` while it has channels. Returns the categories
/// whose position changed by the renumbering.
pub fn delete_category(c: &mut Connection, id: &str) -> R<Vec<Category>> {
    let tx = begin(c)?;
    get_category(&tx, id)?;
    let channels: i64 = tx.query_row("SELECT count(*) FROM channels WHERE category_id = ?1", params![id], |r| r.get(0))?;
    if channels > 0 {
        return Err(StoreError::NotEmpty);
    }
    tx.execute("DELETE FROM categories WHERE id = ?1", params![id])?;
    let order = category_order(&tx)?;
    let changed = renumber(&tx, "categories", &order)?;
    let out = categories_in(&tx, &changed)?;
    tx.commit()?;
    Ok(out)
}

/// A channel that is seen like its category.
pub fn create_channel(c: &mut Connection, category_id: &str, kind: ChannelKind, name: &str) -> R<Channel> {
    create_channel_with(c, category_id, kind, name, &Access::Inherit)
}

/// A new channel with its access, stored in one transaction: it never
/// exists with another access than the one asked for. The lists are
/// checked as in [`set_access`].
pub fn create_channel_with(c: &mut Connection, category_id: &str, kind: ChannelKind, name: &str, access: &Access) -> R<Channel> {
    let name = name_of(name)?;
    let tx = begin(c)?;
    get_category(&tx, category_id)?;
    let total: i64 = tx.query_row("SELECT count(*) FROM channels", [], |r| r.get(0))?;
    if total as usize >= MAX_CHANNELS {
        return Err(StoreError::Limit);
    }
    let pos: i64 = tx.query_row("SELECT count(*) FROM channels WHERE category_id = ?1", params![category_id], |r| r.get(0))?;
    let id = new_id();
    tx.execute(
        "INSERT INTO channels (id, category_id, kind, name, position) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, category_id, kind_str(kind), name, pos],
    )?;
    write_access(&tx, &AccessTarget::Channel { id: id.clone() }, access)?;
    let out = get_channel(&tx, &id)?;
    tx.commit()?;
    Ok(out)
}

pub fn rename_channel(c: &mut Connection, id: &str, name: &str) -> R<Channel> {
    let name = name_of(name)?;
    if c.execute("UPDATE channels SET name = ?2 WHERE id = ?1", params![id, name])? == 0 {
        return Err(StoreError::NotFound);
    }
    get_channel(c, id)
}

/// Returns every channel that changed category or position, in both categories.
pub fn move_channel(c: &mut Connection, id: &str, category_id: &str, position: u32) -> R<Vec<Channel>> {
    let tx = begin(c)?;
    let cur = get_channel(&tx, id)?;
    get_category(&tx, category_id)?;
    let mut changed = Vec::new();
    if cur.category_id != category_id {
        let mut src = channel_order(&tx, &cur.category_id)?;
        src.retain(|x| x != id);
        changed.extend(renumber(&tx, "channels", &src)?);
    }
    let mut dst = channel_order(&tx, category_id)?;
    dst.retain(|x| x != id);
    dst.insert((position as usize).min(dst.len()), id.to_string());
    tx.execute("UPDATE channels SET category_id = ?2 WHERE id = ?1", params![id, category_id])?;
    if cur.category_id != category_id {
        // The category changed, so it is part of the delta even if its position did not.
        changed.push(id.to_string());
    }
    for x in renumber(&tx, "channels", &dst)? {
        if !changed.contains(&x) {
            changed.push(x);
        }
    }
    let out = channels_in(&tx, &changed)?;
    tx.commit()?;
    Ok(out)
}

/// Returns the channels of its category whose position changed.
pub fn delete_channel(c: &mut Connection, id: &str) -> R<Vec<Channel>> {
    let tx = begin(c)?;
    let cur = get_channel(&tx, id)?;
    tx.execute("DELETE FROM channels WHERE id = ?1", params![id])?;
    let order = channel_order(&tx, &cur.category_id)?;
    let changed = renumber(&tx, "channels", &order)?;
    let out = channels_in(&tx, &changed)?;
    tx.commit()?;
    Ok(out)
}

// --------------------------------------------------------------- messages

/// A message with the message it answers joined in (same origin, same
/// channel): columns 8.. are the answered one's id, seq, author and text.
const MESSAGE_FROM: &str = "SELECT m.origin, m.id, m.channel_id, m.seq, m.author, m.at, m.edited_at, m.text, p.id, p.seq, p.author, p.text, m.gif, m.mentions \
     FROM messages m LEFT JOIN messages p ON p.origin = m.origin AND p.id = m.reply_id AND p.channel_id = m.channel_id";

fn message_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Message> {
    let reply = match r.get::<_, Option<String>>(8)? {
        None => None,
        Some(id) => Some(ReplyInfo {
            id,
            seq: r.get::<_, i64>(9)? as u64,
            author: r.get(10)?,
            // A deleted message has no text, so nothing of it is quoted.
            excerpt: r.get::<_, Option<String>>(11)?.map(|t| excerpt_of(&t)),
        }),
    };
    Ok(Message {
        origin: r.get(0)?,
        id: r.get(1)?,
        channel_id: r.get(2)?,
        seq: r.get::<_, i64>(3)? as u64,
        author: r.get(4)?,
        at: r.get(5)?,
        edited_at: r.get(6)?,
        text: r.get(7)?,
        reply,
        // Filled in by `with_files`.
        files: Vec::new(),
        previews: Vec::new(),
        // What does not read as a valid reference is not passed on.
        gif: r.get::<_, Option<String>>(12)?.and_then(|j| serde_json::from_str::<GifRef>(&j).ok()).filter(gif_ok),
        // Filled in by `with_files`.
        reactions: Vec::new(),
        // What does not read is "none": then every such token is text.
        mentions: r.get::<_, Option<String>>(13)?.and_then(|j| serde_json::from_str::<BroadMentions>(&j).ok()).unwrap_or_default(),
    })
}

/// The reactions to a message: the emoji in the order of their first
/// reaction, the members of each in the order they reacted.
fn reactions_of(c: &Connection, origin: &str, id: &str) -> R<Vec<Reaction>> {
    // Two reactions may carry the same millisecond: the row id, which
    // grows with every insert, orders those.
    let mut s = c.prepare("SELECT emoji, user_id FROM reactions WHERE origin = ?1 AND message_id = ?2 ORDER BY at, rowid")?;
    let rows = s.query_map(params![origin, id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
    let mut out: Vec<Reaction> = Vec::new();
    for (emoji, user) in rows {
        match out.iter_mut().find(|r| r.emoji == emoji) {
            Some(r) => r.users.push(user),
            None => out.push(Reaction { emoji, users: vec![user] }),
        }
    }
    Ok(out)
}

/// The files of a message, in the order they were attached.
fn files_of(c: &Connection, origin: &str, id: &str) -> R<Vec<FileInfo>> {
    let mut s = c.prepare("SELECT id, name, size, image FROM files WHERE message_origin = ?1 AND message_id = ?2 AND state = 'attached' ORDER BY position")?;
    let rows = s
        .query_map(params![origin, id], |r| Ok(FileInfo { id: r.get(0)?, name: r.get(1)?, size: r.get::<_, i64>(2)? as u64, image: r.get(3)? }))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn previews_of(c: &Connection, origin: &str, id: &str) -> R<Vec<LinkPreview>> {
    let mut s = c.prepare("SELECT url, site, title, description, image_file FROM previews WHERE message_origin = ?1 AND message_id = ?2 ORDER BY position")?;
    let rows = s
        .query_map(params![origin, id], |r| Ok(LinkPreview { url: r.get(0)?, site: r.get(1)?, title: r.get(2)?, description: r.get(3)?, image: r.get(4)? }))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Adds what hangs on a message: its files, its link previews and the
/// reactions to it.
fn with_files(c: &Connection, mut m: Message) -> R<Message> {
    m.files = files_of(c, &m.origin, &m.id)?;
    m.previews = previews_of(c, &m.origin, &m.id)?;
    m.reactions = reactions_of(c, &m.origin, &m.id)?;
    Ok(m)
}

/// Removes the link previews of a message and their pictures' rows (the
/// bytes go with the next sweep).
fn drop_previews(tx: &Transaction<'_>, origin: &str, id: &str) -> R<()> {
    tx.execute("DELETE FROM previews WHERE message_origin = ?1 AND message_id = ?2", params![origin, id])?;
    tx.execute("DELETE FROM files WHERE message_origin = ?1 AND message_id = ?2 AND state = 'preview'", params![origin, id])?;
    Ok(())
}

/// The channel if messages can live in it: a text channel, or a voice
/// channel (its chat). `Invalid` for a forum channel.
fn text_channel(c: &Connection, channel_id: &str) -> R<Channel> {
    let ch = get_channel(c, channel_id)?;
    if ch.kind == ChannelKind::Forum {
        return Err(StoreError::Invalid);
    }
    Ok(ch)
}

/// The rights `user` needs to write into (`write`) or read `channel`: a
/// voice channel's chat belongs to who may enter it.
pub fn text_rights(channel: &Channel, write: bool) -> u64 {
    let enter = if channel.kind == ChannelKind::Voice { perm::JOIN } else { 0 };
    perm::SEE_CHANNEL | enter | if write { perm::WRITE } else { 0 }
}

/// Checks that `user` is a live member that sees `channel_id` and holds
/// the rights for it, and returns the channel. `NotFound` for a channel it
/// does not see, as for one that does not exist; `Forbidden` without the
/// rights.
pub fn may_text(c: &Connection, user: &str, channel_id: &str, write: bool) -> R<Channel> {
    let have = perms_of(c, user)?;
    seen_channel(c, user, channel_id)?;
    let ch = text_channel(c, channel_id)?;
    let need = text_rights(&ch, write);
    if have & need != need {
        return Err(StoreError::Forbidden);
    }
    Ok(ch)
}

/// Stores a new message of `author` at the end of `channel_id`; `at` is
/// unix milliseconds. True if it is new: the same `nonce` of the same
/// author again returns the message stored the first time (also when that
/// one was edited since), and `Invalid` if it names another channel.
/// `reply_to`: the id of a message of the same channel that this one
/// answers; `NotFound` if there is none or it was deleted.
/// `files`: ids of files the author uploaded into this channel, stored
/// completely and attached to nothing yet (`NotFound` otherwise; `Invalid`
/// for more than `MAX_MESSAGE_FILES` or a file named twice). With files
/// the text may be empty.
#[allow(clippy::too_many_arguments)]
pub fn post_message(
    c: &mut Connection,
    author: &str,
    channel_id: &str,
    nonce: &str,
    text: &str,
    reply_to: Option<&str>,
    files: &[String],
    at: i64,
) -> R<(Message, bool)> {
    post_message_with(c, author, channel_id, nonce, text, reply_to, files, None, true, at).map(|p| (p.message, p.new))
}

/// What `post_message_with` did.
#[derive(Debug, Clone, PartialEq)]
pub struct Posted {
    pub message: Message,
    /// False: the nonce was known, `message` is the one stored then.
    pub new: bool,
    /// The members that got an unread mention by this message, and
    /// whether through a role or everyone (`true`) or by name.
    pub mentioned: Vec<(String, bool)>,
}

/// `post_message` with a GIF reference (`Invalid` unless `gif_ok`; with
/// one the text may be empty, as with files) and with the mentions.
///
/// The text is read for mention tokens (`mentions_in`). A role or
/// everyone token is honoured only if the author holds `MENTION_ROLES`
/// and `broad_allowed` (the caller's rate limit had room); what was
/// honoured is stored with the message (`Message.mentions`), a role that
/// does not exist is not. An unread mention is written for the members
/// that may read the channel (`text_readers`) and are named, hold an
/// honoured role, or (everyone honoured) just read it; never for the
/// author, and for nobody that holds `MAX_UNREAD_MENTIONS` in this
/// channel already. Mentioning someone who cannot read the channel does
/// nothing and tells the author nothing.
#[allow(clippy::too_many_arguments)]
pub fn post_message_with(
    c: &mut Connection,
    author: &str,
    channel_id: &str,
    nonce: &str,
    text: &str,
    reply_to: Option<&str>,
    files: &[String],
    gif: Option<&GifRef>,
    broad_allowed: bool,
    at: i64,
) -> R<Posted> {
    if gif.is_some_and(|g| !gif_ok(g)) {
        return Err(StoreError::Invalid);
    }
    let bare = files.is_empty() && gif.is_none();
    let text = if bare { clean_text(text) } else { clean_text_with_files(text) }.ok_or(StoreError::Invalid)?;
    if files.len() > MAX_MESSAGE_FILES || files.iter().enumerate().any(|(i, f)| files[..i].contains(f)) {
        return Err(StoreError::Invalid);
    }
    if !valid_text_nonce(nonce) {
        return Err(StoreError::Invalid);
    }
    let tx = begin(c)?;
    may_text(&tx, author, channel_id, true)?;
    let before = tx.query_row(&format!("{MESSAGE_FROM} WHERE m.author = ?1 AND m.nonce = ?2"), params![author, nonce], message_row).optional()?;
    if let Some(m) = before {
        return if m.channel_id == channel_id { Ok(Posted { message: with_files(&tx, m)?, new: false, mentioned: Vec::new() }) } else { Err(StoreError::Invalid) };
    }
    if !files.is_empty() && perms_of(&tx, author)? & perm::ATTACH == 0 {
        return Err(StoreError::Forbidden);
    }
    let origin = meta_get(&tx, "server_id")?.ok_or_else(|| bad_value("no server id"))?;
    let seq: i64 = tx.query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM messages WHERE channel_id = ?1", params![channel_id], |r| r.get(0))?;
    let reply = match reply_to {
        None => None,
        Some(parent) => {
            let p = get_message(&tx, channel_id, parent)?;
            let Some(parent_text) = &p.text else { return Err(StoreError::NotFound) };
            Some(ReplyInfo { id: p.id, seq: p.seq, author: p.author, excerpt: Some(excerpt_of(parent_text)) })
        }
    };
    let id = new_id();
    let tokens = mentions_in(&text);
    let honoured = honoured_mentions(&tx, author, &tokens, broad_allowed)?;
    tx.execute(
        "INSERT INTO messages (origin, id, channel_id, seq, author, at, text, nonce, reply_id, gif, mentions) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![origin, id, channel_id, seq, author, at, text, nonce, reply.as_ref().map(|r| r.id.as_str()), gif.map(|g| serde_json::to_string(g).unwrap_or_default()), mentions_json(&honoured)],
    )?;
    let mentioned = write_mentions(&tx, author, channel_id, &origin, &id, seq, &tokens, &honoured)?;
    for (position, file) in files.iter().enumerate() {
        let taken = tx.execute(
            "UPDATE files SET state = 'attached', message_origin = ?1, message_id = ?2, position = ?3 \
             WHERE id = ?4 AND state = 'ready' AND uploader = ?5 AND channel_id = ?6",
            params![origin, id, position as i64, file, author, channel_id],
        )?;
        if taken != 1 {
            // Dropping the transaction takes the message back with it.
            return Err(StoreError::NotFound);
        }
    }
    let attached = files_of(&tx, &origin, &id)?;
    tx.commit()?;
    Ok(Posted {
        message: Message { origin, id, channel_id: channel_id.to_string(), seq: seq as u64, author: author.to_string(), at, edited_at: None, text: Some(text), reply, files: attached, previews: Vec::new(), gif: gif.cloned(), reactions: Vec::new(), mentions: honoured },
        new: true,
        mentioned,
    })
}

// --------------------------------------------------------------- mentions

/// `messages.mentions`: the honoured role and everyone mentions, `NULL` for none.
fn mentions_json(honoured: &BroadMentions) -> Option<String> {
    (!honoured.is_empty()).then(|| serde_json::to_string(honoured).unwrap_or_default())
}

/// The role and everyone mentions among `tokens` that count: all of them
/// if `author` holds `MENTION_ROLES` and `allowed`, none otherwise. Roles
/// that do not exist are left out. Any existing role may be mentioned,
/// also one above the author: mentioning a role is not acting on it.
fn honoured_mentions(c: &Connection, author: &str, tokens: &MentionTokens, allowed: bool) -> R<BroadMentions> {
    if !(tokens.everyone || !tokens.roles.is_empty()) || !allowed || perms_of(c, author)? & perm::MENTION_ROLES == 0 {
        return Ok(BroadMentions::default());
    }
    let known = roles(c)?;
    Ok(BroadMentions { everyone: tokens.everyone, roles: tokens.roles.iter().filter(|id| known.iter().any(|r| &r.id == *id)).cloned().collect() })
}

/// The live members that hold one of `roles`.
fn holders_of(c: &Connection, roles: &[String]) -> R<std::collections::HashSet<String>> {
    let mut out = std::collections::HashSet::new();
    let mut s = c.prepare("SELECT user_id FROM user_roles WHERE role_id = ?1")?;
    for role in roles {
        for user in s.query_map(params![role], |r| r.get::<_, String>(0))? {
            out.insert(user?);
        }
    }
    Ok(out)
}

/// Writes the unread mentions of a new message and returns them (member,
/// broad): see `post_message_with`. Only readers of the channel get one.
#[allow(clippy::too_many_arguments)]
fn write_mentions(tx: &Transaction<'_>, author: &str, channel_id: &str, origin: &str, id: &str, seq: i64, tokens: &MentionTokens, honoured: &BroadMentions) -> R<Vec<(String, bool)>> {
    if tokens.users.is_empty() && honoured.is_empty() {
        return Ok(Vec::new());
    }
    let by_role = holders_of(tx, &honoured.roles)?;
    let mut out = Vec::new();
    for reader in text_readers(tx, channel_id)? {
        if reader == author {
            continue;
        }
        // Named and through a role: one mention, and it is the direct one.
        let broad = if tokens.users.contains(&reader) {
            false
        } else if honoured.everyone || by_role.contains(&reader) {
            true
        } else {
            continue;
        };
        let unread: i64 = tx.query_row("SELECT count(*) FROM mentions WHERE user_id = ?1 AND channel_id = ?2", params![reader, channel_id], |r| r.get(0))?;
        if unread >= MAX_UNREAD_MENTIONS as i64 {
            continue;
        }
        tx.execute(
            "INSERT INTO mentions (user_id, channel_id, origin, message_id, seq, broad) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![reader, channel_id, origin, id, seq, broad],
        )?;
        out.push((reader, broad));
    }
    Ok(out)
}

/// The unread mentions of `user` in `channel_id`, as they are stored.
/// Whether the member may know of the channel is the caller's to decide.
pub fn mention_head(c: &Connection, user: &str, channel_id: &str) -> R<MentionHead> {
    let (direct, broad): (i64, i64) = c.query_row(
        "SELECT COALESCE(SUM(broad = 0), 0), COALESCE(SUM(broad = 1), 0) FROM mentions WHERE user_id = ?1 AND channel_id = ?2",
        params![user, channel_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(MentionHead { channel_id: channel_id.to_string(), direct: direct as u32, broad: broad as u32 })
}

/// The unread mentions of `user` in those of `channels` (the ones it
/// sees) that it may read right now; only channels that have any. A
/// mention in a channel that is hidden from the member stays stored and
/// is not told until the member sees the channel again.
pub fn mention_heads(c: &Connection, user: &str, channels: &[Channel]) -> R<Vec<MentionHead>> {
    let Ok(have) = perms_of(c, user) else { return Ok(Vec::new()) };
    let mut s = c.prepare("SELECT channel_id, SUM(broad = 0), SUM(broad = 1) FROM mentions WHERE user_id = ?1 GROUP BY channel_id ORDER BY channel_id")?;
    let rows = s
        .query_map(params![user], |r| Ok(MentionHead { channel_id: r.get(0)?, direct: r.get::<_, i64>(1)? as u32, broad: r.get::<_, i64>(2)? as u32 }))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().filter(|h| channels.iter().any(|ch| ch.id == h.channel_id && ch.kind != ChannelKind::Forum && have & text_rights(ch, false) == text_rights(ch, false))).collect())
}

/// `user` has read `channel_id` up to sequence `upto`: its unread
/// mentions up to there are forgotten. Returns what is left. `NotFound`
/// for a channel it does not see, as for one that does not exist;
/// `Forbidden` if it may not read it.
pub fn mentions_read(c: &mut Connection, user: &str, channel_id: &str, upto: u64) -> R<MentionHead> {
    let tx = begin(c)?;
    may_text(&tx, user, channel_id, false)?;
    tx.execute("DELETE FROM mentions WHERE user_id = ?1 AND channel_id = ?2 AND seq <= ?3", params![user, channel_id, upto.min(i64::MAX as u64) as i64])?;
    let head = mention_head(&tx, user, channel_id)?;
    tx.commit()?;
    Ok(head)
}

/// After an edit: the unread mentions of the message that its new text no
/// longer covers go, and what was honoured shrinks to the tokens that are
/// still there. Nothing is added: an edit never notifies, and a role or
/// everyone token it brings in is not honoured. Returns what is honoured
/// now and the members whose unread mentions changed.
fn shrink_mentions(tx: &Transaction<'_>, m: &Message, text: &str) -> R<(BroadMentions, Vec<String>)> {
    let tokens = mentions_in(text);
    let honoured = BroadMentions { everyone: m.mentions.everyone && tokens.everyone, roles: m.mentions.roles.iter().filter(|r| tokens.roles.contains(r)).cloned().collect() };
    let by_role = holders_of(tx, &honoured.roles)?;
    let rows = {
        let mut s = tx.prepare("SELECT user_id, broad FROM mentions WHERE origin = ?1 AND message_id = ?2 ORDER BY user_id")?;
        let rows = s.query_map(params![m.origin, m.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
        rows
    };
    let mut changed = Vec::new();
    for (user, broad) in rows {
        let named = tokens.users.contains(&user);
        let through = honoured.everyone || by_role.contains(&user);
        if (!broad && named) || (broad && through) {
            continue;
        }
        if !broad && through {
            // No longer named, still reached through a role or everyone.
            tx.execute("UPDATE mentions SET broad = 1 WHERE user_id = ?1 AND origin = ?2 AND message_id = ?3", params![user, m.origin, m.id])?;
        } else {
            tx.execute("DELETE FROM mentions WHERE user_id = ?1 AND origin = ?2 AND message_id = ?3", params![user, m.origin, m.id])?;
        }
        changed.push(user);
    }
    tx.execute("UPDATE messages SET mentions = ?1 WHERE origin = ?2 AND id = ?3", params![mentions_json(&honoured), m.origin, m.id])?;
    Ok((honoured, changed))
}

fn get_message(c: &Connection, channel_id: &str, id: &str) -> R<Message> {
    let m = c
        .query_row(&format!("{MESSAGE_FROM} WHERE m.channel_id = ?1 AND m.id = ?2"), params![channel_id, id], message_row)
        .optional()?
        .ok_or(StoreError::NotFound)?;
    with_files(c, m)
}

/// A changed message, and the members whose unread mentions changed with
/// it (an edit took their mention out, or the message was deleted).
#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    pub message: Message,
    pub unmentioned: Vec<String>,
}

/// `edit_message_told` for who only wants the message.
pub fn edit_message(c: &mut Connection, user: &str, channel_id: &str, id: &str, text: &str, at: i64) -> R<Message> {
    edit_message_told(c, user, channel_id, id, text, at).map(|c| c.message)
}

/// `delete_message_told` for who only wants the message.
pub fn delete_message(c: &mut Connection, user: &str, channel_id: &str, id: &str, at: i64) -> R<Message> {
    delete_message_told(c, user, channel_id, id, at).map(|c| c.message)
}

/// Replaces the text of `user`'s own message. `NotFound` for an unknown or
/// deleted message, `Forbidden` for another member's. Mentions only ever
/// shrink by an edit (`shrink_mentions`).
pub fn edit_message_told(c: &mut Connection, user: &str, channel_id: &str, id: &str, text: &str, at: i64) -> R<Changed> {
    let tx = begin(c)?;
    may_text(&tx, user, channel_id, true)?;
    let mut m = get_message(&tx, channel_id, id)?;
    // A message that carries files or a GIF may lose all its text.
    let text = if m.files.is_empty() && m.gif.is_none() { clean_text(text) } else { clean_text_with_files(text) }.ok_or(StoreError::Invalid)?;
    if m.text.is_none() {
        return Err(StoreError::NotFound);
    }
    if m.author != user {
        return Err(StoreError::Forbidden);
    }
    tx.execute("UPDATE messages SET text = ?1, edited_at = ?2 WHERE origin = ?3 AND id = ?4", params![text, at, m.origin, m.id])?;
    tx.execute(
        "INSERT INTO message_events (origin, message_id, kind, at, by, text) VALUES (?1, ?2, 'edit', ?3, ?4, ?5)",
        params![m.origin, m.id, at, user, text],
    )?;
    // The links may have changed: the old previews go, new ones are fetched.
    drop_previews(&tx, &m.origin, &m.id)?;
    m.previews.clear();
    let (honoured, unmentioned) = shrink_mentions(&tx, &m, &text)?;
    tx.commit()?;
    m.text = Some(text);
    m.edited_at = Some(at);
    m.mentions = honoured;
    Ok(Changed { message: m, unmentioned })
}

/// Deletes a message: `user`'s own, or anyone's with `MANAGE_MESSAGES`.
/// The text is erased, here and in the stored edits; the entry stays so
/// the sequence has no hole. `NotFound` if it is unknown or already deleted.
/// Its reactions and the unread mentions it caused go with it.
pub fn delete_message_told(c: &mut Connection, user: &str, channel_id: &str, id: &str, at: i64) -> R<Changed> {
    let tx = begin(c)?;
    let have = perms_of(&tx, user)?;
    seen_channel(&tx, user, channel_id)?;
    let ch = text_channel(&tx, channel_id)?;
    let read = text_rights(&ch, false);
    if have & read != read {
        return Err(StoreError::Forbidden);
    }
    let mut m = get_message(&tx, channel_id, id)?;
    if m.text.is_none() {
        return Err(StoreError::NotFound);
    }
    if m.author != user {
        // Someone else's message: the right, and a rank above the author's.
        // An author that is no longer a member stands at rank 0.
        if have & perm::MANAGE_MESSAGES == 0 {
            return Err(StoreError::Forbidden);
        }
        let theirs = match rank_of_user(&tx, &m.author) {
            Ok(r) => r,
            Err(StoreError::Left | StoreError::NotFound) => 0,
            Err(e) => return Err(e),
        };
        if rank_of_user(&tx, user)? <= theirs {
            return Err(StoreError::Forbidden);
        }
    }
    tx.execute("UPDATE messages SET text = NULL, gif = NULL, mentions = NULL, edited_at = ?1 WHERE origin = ?2 AND id = ?3", params![at, m.origin, m.id])?;
    let unmentioned = {
        let mut s = tx.prepare("SELECT user_id FROM mentions WHERE origin = ?1 AND message_id = ?2 ORDER BY user_id")?;
        let rows = s.query_map(params![m.origin, m.id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        rows
    };
    tx.execute("DELETE FROM mentions WHERE origin = ?1 AND message_id = ?2", params![m.origin, m.id])?;
    tx.execute("UPDATE message_events SET text = NULL WHERE origin = ?1 AND message_id = ?2", params![m.origin, m.id])?;
    // Its files go with it: the rows here, the bytes with the next sweep.
    tx.execute("DELETE FROM files WHERE message_origin = ?1 AND message_id = ?2", params![m.origin, m.id])?;
    tx.execute("DELETE FROM previews WHERE message_origin = ?1 AND message_id = ?2", params![m.origin, m.id])?;
    // The reactions go with it; their emoji in the events were blanked above.
    tx.execute("DELETE FROM reactions WHERE origin = ?1 AND message_id = ?2", params![m.origin, m.id])?;
    m.files.clear();
    m.previews.clear();
    m.reactions.clear();
    m.mentions = BroadMentions::default();
    m.gif = None;
    tx.execute(
        "INSERT INTO message_events (origin, message_id, kind, at, by, text) VALUES (?1, ?2, 'delete', ?3, ?4, NULL)",
        params![m.origin, m.id, at, user],
    )?;
    if m.author != user {
        let author: Option<String> = tx.query_row("SELECT name FROM users WHERE id = ?1", params![m.author], |r| r.get(0)).optional()?;
        audit(&tx, user, "message-delete", &author.unwrap_or_default(), &ch.name, at)?;
    }
    tx.commit()?;
    m.text = None;
    m.edited_at = Some(at);
    Ok(Changed { message: m, unmentioned })
}

/// Adds (`on`) or takes back `user`'s reaction `emoji` to a message of
/// `channel_id`. Who may write there may react (a channel it does not see
/// is `NotFound`, missing rights `Forbidden`). `Invalid` unless
/// `reaction_ok`; `NotFound` for an unknown or deleted message; `Limit`
/// for one emoji more than `MAX_MESSAGE_REACTIONS` on the message or one
/// reaction more than `MAX_REACTION_ROWS`. True if something changed: the
/// same reaction twice, or taking back one that is not there, is fine and
/// changes nothing. A change is written as an event of the message
/// (`react`, `unreact`) with the emoji as its text.
pub fn react(c: &mut Connection, user: &str, channel_id: &str, id: &str, emoji: &str, on: bool, at: i64) -> R<bool> {
    let tx = begin(c)?;
    may_text(&tx, user, channel_id, true)?;
    if !reaction_ok(emoji) {
        return Err(StoreError::Invalid);
    }
    let m = get_message(&tx, channel_id, id)?;
    if m.text.is_none() {
        return Err(StoreError::NotFound);
    }
    let changed = if on {
        let mine = m.reactions.iter().any(|r| r.emoji == emoji && r.users.iter().any(|u| u == user));
        if !mine {
            let known = m.reactions.iter().any(|r| r.emoji == emoji);
            let rows: usize = m.reactions.iter().map(|r| r.users.len()).sum();
            if (!known && m.reactions.len() >= MAX_MESSAGE_REACTIONS) || rows >= MAX_REACTION_ROWS {
                return Err(StoreError::Limit);
            }
            tx.execute("INSERT INTO reactions (origin, message_id, emoji, user_id, at) VALUES (?1, ?2, ?3, ?4, ?5)", params![m.origin, m.id, emoji, user, at])?;
        }
        !mine
    } else {
        tx.execute("DELETE FROM reactions WHERE origin = ?1 AND message_id = ?2 AND emoji = ?3 AND user_id = ?4", params![m.origin, m.id, emoji, user])? > 0
    };
    if changed {
        tx.execute(
            "INSERT INTO message_events (origin, message_id, kind, at, by, text) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![m.origin, m.id, if on { "react" } else { "unreact" }, at, user, emoji],
        )?;
    }
    tx.commit()?;
    Ok(changed)
}

/// A moderator removes the reactions `emoji` of other members from a
/// message: `MANAGE_MESSAGES`, and only those of members that stand
/// strictly below the actor (who left stands at rank 0), the same rule as
/// for deleting another member's message. Returns whose reactions went.
/// `Forbidden` without the right, and when there are such reactions but
/// none of a member below the actor; no reaction with that emoji at all
/// is fine and changes nothing. Each removal is an `unreact` event by the
/// actor, and the act is one line in the moderation log.
pub fn remove_reaction(c: &mut Connection, actor_id: &str, channel_id: &str, id: &str, emoji: &str, at: i64) -> R<Vec<String>> {
    let tx = begin(c)?;
    let have = perms_of(&tx, actor_id)?;
    seen_channel(&tx, actor_id, channel_id)?;
    let ch = text_channel(&tx, channel_id)?;
    let read = text_rights(&ch, false);
    if have & read != read || have & perm::MANAGE_MESSAGES == 0 {
        return Err(StoreError::Forbidden);
    }
    if !reaction_ok(emoji) {
        return Err(StoreError::Invalid);
    }
    let m = get_message(&tx, channel_id, id)?;
    if m.text.is_none() {
        return Err(StoreError::NotFound);
    }
    let Some(theirs) = m.reactions.iter().find(|r| r.emoji == emoji) else { return Ok(Vec::new()) };
    let mine = rank_of_user(&tx, actor_id)?;
    let mut removed = Vec::new();
    for user in &theirs.users {
        let rank = match rank_of_user(&tx, user) {
            Ok(r) => r,
            Err(StoreError::Left | StoreError::NotFound) => 0,
            Err(e) => return Err(e),
        };
        if user != actor_id && rank < mine {
            removed.push(user.clone());
        }
    }
    // The actor's own reaction is not another member's: it takes that
    // back with `react`.
    if removed.is_empty() {
        return if theirs.users.iter().all(|u| u == actor_id) { Ok(removed) } else { Err(StoreError::Forbidden) };
    }
    for user in &removed {
        tx.execute("DELETE FROM reactions WHERE origin = ?1 AND message_id = ?2 AND emoji = ?3 AND user_id = ?4", params![m.origin, m.id, emoji, user])?;
        tx.execute(
            "INSERT INTO message_events (origin, message_id, kind, at, by, text) VALUES (?1, ?2, 'unreact', ?3, ?4, ?5)",
            params![m.origin, m.id, at, actor_id, emoji],
        )?;
    }
    audit(&tx, actor_id, "reaction-remove", &ch.name, emoji, at)?;
    tx.commit()?;
    Ok(removed)
}

/// The newest `limit` messages of `channel_id` below sequence `before`
/// (`None`: the newest of all), ascending, cut so that the page stays below
/// `MAX_PAGE_BYTES`; and whether older ones exist. `user` must be allowed
/// to read the channel.
pub fn history(c: &Connection, user: &str, channel_id: &str, before: Option<u64>, limit: usize) -> R<(Vec<Message>, bool)> {
    may_text(c, user, channel_id, false)?;
    let before = before.map_or(i64::MAX, |b| b.min(i64::MAX as u64) as i64);
    let mut s = c.prepare(&format!("{MESSAGE_FROM} WHERE m.channel_id = ?1 AND m.seq < ?2 ORDER BY m.seq DESC LIMIT ?3"))?;
    let newest_first = s.query_map(params![channel_id, before, limit as i64], message_row)?.collect::<Result<Vec<_>, _>>()?;
    let newest_first = newest_first.into_iter().map(|m| with_files(c, m)).collect::<R<Vec<_>>>()?;
    let mut page = cut_page(newest_first, MAX_PAGE_BYTES);
    page.reverse();
    let more = match page.first() {
        Some(first) => first.seq > 1,
        None => false,
    };
    Ok((page, more))
}

/// Keeps messages from the front while their serialized size stays within
/// `max_bytes`; always at least one, so a page can never be empty for size.
fn cut_page(messages: Vec<Message>, max_bytes: usize) -> Vec<Message> {
    let mut used = 0usize;
    let mut out = Vec::new();
    for m in messages {
        // Field names and punctuation: a generous fixed share per message.
        let json_len = |t: &String| serde_json::to_string(t).map_or(t.len() * 6, |s| s.len());
        used += 300 + m.text.as_ref().map_or(0, json_len) + m.reply.as_ref().and_then(|r| r.excerpt.as_ref()).map_or(0, json_len);
        used += m.files.iter().map(|f| 120 + json_len(&f.name)).sum::<usize>();
        used += m.reactions.iter().map(|r| 30 + json_len(&r.emoji) + r.users.iter().map(|u| u.len() + 3).sum::<usize>()).sum::<usize>();
        if used > max_bytes && !out.is_empty() {
            break;
        }
        out.push(m);
    }
    out
}

// ------------------------------------------------------------------ files

/// Unattached files one member may have announced at a time.
pub const MAX_OPEN_UPLOADS: i64 = 20;

/// Announces an upload of `user` into `channel_id` and returns the new
/// file's id. Needs the right to write there and `ATTACH`. `Invalid` for a
/// name that cleans to nothing or a size of 0; `Limit` for a file above
/// `max_file`, when all files together would exceed `max_total`, or with
/// too many unfinished uploads.
#[allow(clippy::too_many_arguments)]
pub fn file_begin(c: &mut Connection, user: &str, channel_id: &str, name: &str, size: u64, max_file: u64, max_total: u64, now: i64) -> R<String> {
    let name = clean_file_name(name).ok_or(StoreError::Invalid)?;
    if size == 0 {
        return Err(StoreError::Invalid);
    }
    if size > max_file {
        return Err(StoreError::Limit);
    }
    let tx = begin(c)?;
    may_text(&tx, user, channel_id, true)?;
    if perms_of(&tx, user)? & perm::ATTACH == 0 {
        return Err(StoreError::Forbidden);
    }
    let open: i64 = tx.query_row("SELECT count(*) FROM files WHERE uploader = ?1 AND state IN ('pending', 'ready')", params![user], |r| r.get(0))?;
    let stored: i64 = tx.query_row("SELECT COALESCE(SUM(size), 0) FROM files", [], |r| r.get(0))?;
    if open >= MAX_OPEN_UPLOADS || (stored as u64).saturating_add(size) > max_total {
        return Err(StoreError::Limit);
    }
    let id = new_id();
    tx.execute(
        "INSERT INTO files (id, channel_id, uploader, name, size, created_at, state) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending')",
        params![id, channel_id, user, name, size as i64, now],
    )?;
    tx.commit()?;
    Ok(id)
}

/// The bytes of an announced file are on disk: it can be attached now.
/// `NotFound` unless it is still waiting for them.
pub fn file_stored(c: &mut Connection, id: &str, image: Option<&str>) -> R<()> {
    let n = c.execute("UPDATE files SET state = 'ready', image = ?2 WHERE id = ?1 AND state = 'pending'", params![id, image])?;
    if n == 1 {
        Ok(())
    } else {
        Err(StoreError::NotFound)
    }
}

/// Checks that `user` may read `file_id` as a file of a message of
/// `channel_id`.
pub fn file_for_download(c: &Connection, user: &str, channel_id: &str, file_id: &str) -> R<()> {
    may_text(c, user, channel_id, false)?;
    let found: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM files WHERE id = ?1 AND channel_id = ?2 AND state IN ('attached', 'preview'))",
        params![file_id, channel_id],
        |r| r.get(0),
    )?;
    if found {
        Ok(())
    } else {
        Err(StoreError::NotFound)
    }
}

/// Removes the rows of files that were announced before `older_than`
/// (unix seconds) and never attached, and returns the ids of every file
/// that still has a row: what may stay on disk.
pub fn sweep_files(c: &mut Connection, older_than: i64) -> R<std::collections::HashSet<String>> {
    let tx = begin(c)?;
    tx.execute("DELETE FROM files WHERE state IN ('pending', 'ready') AND created_at < ?1", params![older_than])?;
    let keep = {
        let mut s = tx.prepare("SELECT id FROM files")?;
        let rows = s.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<std::collections::HashSet<_>, _>>()?;
        rows
    };
    tx.commit()?;
    Ok(keep)
}

// --------------------------------------------------------------- previews

/// One preview as the fetcher found it, ready to store: the picture's
/// bytes are written to disk by the caller under `image_file`.
pub struct NewPreview {
    pub url: String,
    pub site: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    /// (file id, size, type) of the picture.
    pub image: Option<(String, u64, String)>,
}

/// Stores the previews of a message and returns it as it reads now.
/// `NotFound` (nothing stored) if the message is gone, deleted, or its
/// text no longer links to exactly `urls`: it was edited while the server
/// was fetching, and a newer fetch is on its way.
pub fn set_previews(c: &mut Connection, channel_id: &str, id: &str, urls: &[String], previews: Vec<NewPreview>, now: i64) -> R<Message> {
    let tx = begin(c)?;
    let m = get_message(&tx, channel_id, id)?;
    match &m.text {
        Some(text) if extract_links(text) == urls => {}
        _ => return Err(StoreError::NotFound),
    }
    drop_previews(&tx, &m.origin, &m.id)?;
    for (position, p) in previews.into_iter().enumerate() {
        let image_file = match &p.image {
            None => None,
            Some((file_id, size, kind)) => {
                tx.execute(
                    "INSERT INTO files (id, channel_id, uploader, name, size, image, created_at, state, message_origin, message_id, position) \
                     VALUES (?1, ?2, '', 'vorschau', ?3, ?4, ?5, 'preview', ?6, ?7, ?8)",
                    params![file_id, channel_id, *size as i64, kind, now, m.origin, m.id, position as i64],
                )?;
                Some(file_id.clone())
            }
        };
        tx.execute(
            "INSERT INTO previews (message_origin, message_id, position, url, site, title, description, image_file) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![m.origin, m.id, position as i64, p.url, p.site, p.title, p.description, image_file],
        )?;
    }
    let out = get_message(&tx, channel_id, id)?;
    tx.commit()?;
    Ok(out)
}

/// Bytes of all stored files, for the storage limit.
pub fn files_total(c: &Connection) -> R<u64> {
    Ok(c.query_row("SELECT COALESCE(SUM(size), 0) FROM files", [], |r| r.get::<_, i64>(0))? as u64)
}

// ----------------------------------------------------------------- search

/// Messages the newest of which are looked at per search; older ones are
/// not searched (the answer says so with `more`).
pub const SEARCH_SCAN: usize = 20_000;

/// The messages `user` may read whose text contains `query` (letters
/// compared without case), newest first, at most `limit`; in `channel` or
/// in every channel. The flag says whether there may be more: further
/// matches, or messages older than the newest `scan` that were not looked
/// at. `Invalid` for a query `clean_query` refuses.
pub fn search(c: &Connection, user: &str, query: &str, channel: Option<&str>, limit: usize, scan: usize) -> R<(Vec<Message>, bool)> {
    let needle = clean_query(query).ok_or(StoreError::Invalid)?.to_lowercase();
    let have = perms_of(c, user)?;
    let readable: Vec<String> = match channel {
        Some(id) => vec![may_text(c, user, id, false)?.id],
        None => {
            // Only what the member sees is searched at all.
            let (_, seen) = load_view(c, Some(user))?.visible(user);
            seen.into_iter().filter(|ch| ch.kind != ChannelKind::Forum && have & text_rights(ch, false) == text_rights(ch, false)).map(|ch| ch.id).collect()
        }
    };
    let mut s = c.prepare(&format!("{MESSAGE_FROM} WHERE m.text IS NOT NULL ORDER BY m.at DESC, m.seq DESC LIMIT ?1"))?;
    let mut rows = s.query(params![scan as i64])?;
    let (mut found, mut looked, mut more) = (Vec::new(), 0usize, false);
    while let Some(r) = rows.next()? {
        looked += 1;
        let m = message_row(r)?;
        if !readable.contains(&m.channel_id) || !m.text.as_ref().is_some_and(|t| t.to_lowercase().contains(&needle)) {
            continue;
        }
        if found.len() == limit {
            more = true;
            break;
        }
        found.push(m);
    }
    let found = found.into_iter().map(|m| with_files(c, m)).collect::<R<Vec<_>>>()?;
    Ok((found, more || looked == scan))
}

/// The newest sequence number of every channel that has messages.
pub fn text_heads(c: &Connection) -> R<Vec<TextHead>> {
    let mut s = c.prepare("SELECT channel_id, MAX(seq) FROM messages GROUP BY channel_id ORDER BY channel_id")?;
    let rows = s.query_map([], |r| Ok(TextHead { channel_id: r.get(0)?, last_seq: r.get::<_, i64>(1)? as u64 }))?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Who gets the events of the messages of `channel_id`: the live members
/// that see the channel and hold the rights to read it.
pub fn text_readers(c: &Connection, channel_id: &str) -> R<Vec<String>> {
    let channel = get_channel(c, channel_id)?;
    let viewers = visibility(c)?.viewers_of_channel(channel_id);
    Ok(members_with(c, text_rights(&channel, false))?.into_iter().filter(|u| viewers.contains(u)).collect())
}

/// The live, admitted members that hold all of `rights`. On its own it says
/// nothing about who sees a channel: see [`text_readers`].
pub fn members_with(c: &Connection, rights: u64) -> R<Vec<String>> {
    let mut s = c.prepare(
        "SELECT u.id, r.perms FROM users u JOIN user_roles ur ON ur.user_id = u.id JOIN roles r ON r.id = ur.role_id WHERE u.left_at IS NULL AND u.pending = 0 ORDER BY u.id",
    )?;
    let rows = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))?.collect::<Result<Vec<_>, _>>()?;
    let mut out: Vec<(String, u64)> = Vec::new();
    for (id, perms) in rows {
        match out.last_mut() {
            Some((last, have)) if *last == id => *have |= perms,
            _ => out.push((id, perms)),
        }
    }
    Ok(out.into_iter().filter(|(_, have)| have & rights == rights).map(|(id, _)| id).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::*;
    use crate::db::test_conn;
    use rusqlite::Connection;
    use singularity_protocol::AnswerDraft;
    use tempfile::TempDir;

    fn db() -> (TempDir, Connection) {
        test_conn()
    }
    fn sp() -> Vec<u8> {
        vec![7; SIGN_PUB_LEN]
    }
    fn kp() -> Vec<u8> {
        vec![9; KEM_PUB_LEN]
    }
    fn invite(c: &mut Connection) -> String {
        create_invite(c, None, None, None, 0).unwrap().1
    }
    fn user(c: &mut Connection, name: &str) -> Member {
        let code = invite(c);
        register_user(c, &code, name, &sp(), &kp(), 1).unwrap()
    }
    fn count(c: &Connection, table: &str) -> i64 {
        c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }
    fn positions(cats: &[Category]) -> Vec<(String, u32)> {
        let mut v: Vec<_> = cats.iter().map(|c| (c.name.clone(), c.position)).collect();
        v.sort_by_key(|x| x.1);
        v
    }

    #[test]
    fn a_password_set_from_the_app_is_kept_as_a_hash() {
        let (_d, mut c) = db();
        let o = user(&mut c, "O");
        assert!(stored_password(&c).unwrap().is_none(), "nothing set: the configuration decides");
        let p = crate::codes::Password::hashed("Raid 2026!");
        assert!(matches!(set_server_password(&mut c, &o.user_id, Some(&p), 1), Err(StoreError::Forbidden)));
        c.execute("INSERT INTO user_roles (user_id, role_id) VALUES (?1, 'owner')", params![o.user_id]).unwrap();
        set_server_password(&mut c, &o.user_id, Some(&p), 1).unwrap();
        let raw: String = c.query_row("SELECT value FROM meta WHERE key = 'server_password'", [], |r| r.get(0)).unwrap();
        assert!(!raw.contains("Raid"));
        assert!(stored_password(&c).unwrap().unwrap().unwrap().matches("Raid 2026!"));
        set_server_password(&mut c, &o.user_id, None, 2).unwrap();
        assert_eq!(stored_password(&c).unwrap(), Some(None), "removed is remembered, not forgotten");
        assert!(matches!(set_server_password(&mut c, &o.user_id, Some(&crate::codes::Password::Plain("x".into())), 3), Err(StoreError::Invalid)));
    }

    #[test]
    fn e2e_flag_is_stored_and_only_for_voice_channels() {
        let (_d, mut c) = db();
        let cat = create_category(&mut c, "A").unwrap();
        let v = create_channel(&mut c, &cat.id, ChannelKind::Voice, "Funk").unwrap();
        let t = create_channel(&mut c, &cat.id, ChannelKind::Text, "Text").unwrap();
        assert!(!v.e2e);
        assert!(set_channel_e2e(&mut c, &v.id, true).unwrap().e2e);
        assert!(channel(&c, &v.id).unwrap().e2e);
        let me = user(&mut c, "A");
        assert!(snapshot(&c, &me.user_id, &|_| false).unwrap().channels.iter().any(|ch| ch.id == v.id && ch.e2e));
        assert!(!set_channel_e2e(&mut c, &v.id, false).unwrap().e2e);
        assert!(matches!(set_channel_e2e(&mut c, &t.id, true), Err(StoreError::Invalid)));
        assert!(matches!(set_channel_e2e(&mut c, "nope", true), Err(StoreError::NotFound)));
    }

    #[test]
    fn block_round_trip() {
        let (_d, mut c) = db();
        let (a, b, x) = (user(&mut c, "A").user_id, user(&mut c, "B").user_id, user(&mut c, "X").user_id);
        assert!(whisper_blocks_of(&c, &a).unwrap().is_empty());
        set_whisper_block(&mut c, &a, &b, true).unwrap();
        set_whisper_block(&mut c, &a, &b, true).unwrap(); // idempotent
        set_whisper_block(&mut c, &a, &x, true).unwrap();
        let mut want = vec![b.clone(), x.clone()];
        want.sort();
        assert_eq!(whisper_blocks_of(&c, &a).unwrap(), want);
        // One direction only.
        assert!(whisper_blocks_of(&c, &b).unwrap().is_empty());
        assert_eq!(all_whisper_blocks(&c).unwrap().len(), 2);
        set_whisper_block(&mut c, &a, &b, false).unwrap();
        set_whisper_block(&mut c, &a, &b, false).unwrap(); // idempotent
        assert_eq!(whisper_blocks_of(&c, &a).unwrap(), vec![x]);
    }

    #[test]
    fn block_refuses_self_and_strangers() {
        let (_d, mut c) = db();
        let (a, b) = (user(&mut c, "A").user_id, user(&mut c, "B").user_id);
        assert!(matches!(set_whisper_block(&mut c, &a, &a, true), Err(StoreError::Invalid)));
        assert!(matches!(set_whisper_block(&mut c, &a, "nobody", true), Err(StoreError::NotFound)));
        assert!(matches!(set_whisper_block(&mut c, "nobody", &a, true), Err(StoreError::NotFound)));
        leave(&mut c, &b, 9).unwrap();
        assert!(matches!(set_whisper_block(&mut c, &a, &b, true), Err(StoreError::NotFound)));
        assert!(matches!(set_whisper_block(&mut c, &b, &a, true), Err(StoreError::Left)));
        assert_eq!(count(&c, "whisper_blocks"), 0);
    }

    #[test]
    fn block_limit_is_per_member() {
        let (_d, mut c) = db();
        let (a, b) = (user(&mut c, "A").user_id, user(&mut c, "B").user_id);
        // Fill A's list directly: registering 500 members would dominate the test.
        c.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
        for i in 0..MAX_WHISPER_BLOCKS {
            c.execute("INSERT INTO whisper_blocks (user_id, blocked_id) VALUES (?1, ?2)", params![a, format!("ghost-{i}")]).unwrap();
        }
        assert!(matches!(set_whisper_block(&mut c, &a, &b, true), Err(StoreError::Limit)));
        // Allowing again and another member's own list are not affected.
        set_whisper_block(&mut c, &a, "ghost-0", false).unwrap();
        set_whisper_block(&mut c, &a, &b, true).unwrap();
        set_whisper_block(&mut c, &b, &a, true).unwrap();
    }

    #[test]
    fn leaving_removes_blocks_both_ways() {
        let (_d, mut c) = db();
        let (a, b, x) = (user(&mut c, "A").user_id, user(&mut c, "B").user_id, user(&mut c, "X").user_id);
        set_whisper_block(&mut c, &a, &b, true).unwrap();
        set_whisper_block(&mut c, &b, &a, true).unwrap();
        set_whisper_block(&mut c, &x, &b, true).unwrap();
        set_whisper_block(&mut c, &x, &a, true).unwrap();
        leave(&mut c, &b, 9).unwrap();
        assert_eq!(all_whisper_blocks(&c).unwrap(), vec![(x.clone(), a.clone())]);
    }

    #[test]
    fn snapshot_shows_only_my_blocks() {
        let (_d, mut c) = db();
        let (a, b, x) = (user(&mut c, "A").user_id, user(&mut c, "B").user_id, user(&mut c, "X").user_id);
        set_whisper_block(&mut c, &a, &b, true).unwrap();
        set_whisper_block(&mut c, &x, &a, true).unwrap();
        assert_eq!(snapshot(&c, &a, &|_| false).unwrap().whisper_blocks, vec![b.clone()]);
        assert!(snapshot(&c, &b, &|_| false).unwrap().whisper_blocks.is_empty());
        assert_eq!(snapshot(&c, &x, &|_| false).unwrap().whisper_blocks, vec![a]);
    }

    #[test]
    fn register_consumes_an_invite_and_grants_member() {
        let (_d, mut c) = db();
        let (inv, code) = create_invite(&mut c, None, None, None, 0).unwrap();
        let m = register_user(&mut c, &code, "Ada", &sp(), &kp(), 5).unwrap();
        assert_eq!(m.roles, vec!["member"]);
        assert_eq!(perms_of(&c, &m.user_id).unwrap(), perm::MEMBER_DEFAULT);
        let l = list_invites(&c).unwrap();
        assert_eq!(l.iter().find(|i| i.id == inv.id).unwrap().uses, 1);
    }

    #[test]
    fn register_rejects_bad_invites() {
        let (_d, mut c) = db();
        let (revoked, rcode) = create_invite(&mut c, None, None, None, 0).unwrap();
        revoke_invite(&mut c, &revoked.id).unwrap();
        let (_e, ecode) = create_invite(&mut c, None, Some(100), None, 0).unwrap();
        let (_u, ucode) = create_invite(&mut c, None, None, Some(1), 0).unwrap();
        register_user(&mut c, &ucode, "First", &sp(), &kp(), 1).unwrap();
        let users = count(&c, "users");
        let uses = |c: &Connection| list_invites(c).unwrap().iter().map(|i| i.uses).collect::<Vec<_>>();
        let before = uses(&c);
        for code in ["nonsense", &rcode, &ecode, &ucode] {
            let r = register_user(&mut c, code, "X", &sp(), &kp(), 100);
            assert!(matches!(r, Err(StoreError::BadInvite)), "{code}");
        }
        assert_eq!(uses(&c), before);
        assert_eq!(count(&c, "users"), users);
    }

    #[test]
    fn register_rejects_wrong_key_lengths_and_bad_names() {
        let (_d, mut c) = db();
        let code = invite(&mut c);
        let short_sp = vec![0; SIGN_PUB_LEN - 1];
        let short_kp = vec![0; KEM_PUB_LEN - 1];
        assert!(matches!(register_user(&mut c, &code, "A", &short_sp, &kp(), 1), Err(StoreError::Invalid)));
        assert!(matches!(register_user(&mut c, &code, "A", &sp(), &short_kp, 1), Err(StoreError::Invalid)));
        assert!(matches!(register_user(&mut c, &code, "  ", &sp(), &kp(), 1), Err(StoreError::Invalid)));
        assert_eq!(list_invites(&c).unwrap()[0].uses, 0);
        assert_eq!(count(&c, "users"), 0);
    }

    #[test]
    fn claim_owner_is_single_use() {
        let (_d, mut c) = db();
        let a = user(&mut c, "A");
        let b = user(&mut c, "B");
        let code = new_owner_code();
        set_owner_code(&mut c, &code).unwrap();
        assert!(!has_owner(&c).unwrap());
        assert!(matches!(claim_owner(&mut c, &a.user_id, "AAAA-AAAA-AAAA", 1), Err(StoreError::BadOwnerCode)));
        assert!(!has_owner(&c).unwrap());
        let m = claim_owner(&mut c, &a.user_id, &code.to_lowercase(), 1).unwrap().0;
        assert!(m.roles.iter().any(|r| r == "owner"));
        assert!(has_owner(&c).unwrap());
        assert!(matches!(claim_owner(&mut c, &b.user_id, &code, 1), Err(StoreError::BadOwnerCode)));
    }

    #[test]
    fn claim_owner_without_a_stored_code_fails() {
        let (_d, mut c) = db();
        let a = user(&mut c, "A");
        assert!(matches!(claim_owner(&mut c, &a.user_id, "AAAA-AAAA-AAAA", 1), Err(StoreError::BadOwnerCode)));
    }

    #[test]
    fn a_second_owner_code_adds_an_owner() {
        let (_d, mut c) = db();
        let a = user(&mut c, "A");
        let b = user(&mut c, "B");
        for u in [&a, &b] {
            let code = new_owner_code();
            set_owner_code(&mut c, &code).unwrap();
            claim_owner(&mut c, &u.user_id, &code, 1).unwrap();
        }
        assert!(member(&c, &a.user_id).unwrap().roles.contains(&"owner".to_string()));
        assert!(member(&c, &b.user_id).unwrap().roles.contains(&"owner".to_string()));
    }

    #[test]
    fn sole_owner_cannot_leave_but_one_of_two_can() {
        let (_d, mut c) = db();
        let a = user(&mut c, "A");
        let b = user(&mut c, "B");
        let code = new_owner_code();
        set_owner_code(&mut c, &code).unwrap();
        claim_owner(&mut c, &a.user_id, &code, 1).unwrap();
        assert!(matches!(leave(&mut c, &a.user_id, 9), Err(StoreError::LastOwner)));
        let code = new_owner_code();
        set_owner_code(&mut c, &code).unwrap();
        claim_owner(&mut c, &b.user_id, &code, 1).unwrap();
        leave(&mut c, &a.user_id, 9).unwrap();
        assert!(has_owner(&c).unwrap());
        assert!(matches!(perms_of(&c, &a.user_id), Err(StoreError::Left)));
    }

    /// Every write that names a departed user as actor or subject is refused
    /// with `Left` and changes nothing.
    #[test]
    fn a_left_user_can_write_nothing() {
        let (_d, mut c) = db();
        let a = user(&mut c, "A");
        leave(&mut c, &a.user_id, 9).unwrap();
        assert!(matches!(set_user_name(&mut c, &a.user_id, "Geist"), Err(StoreError::Left)));
        assert_eq!(member(&c, &a.user_id).unwrap().name, "A");
        assert!(matches!(leave(&mut c, &a.user_id, 10), Err(StoreError::Left)), "leaving is reported once");
        let invites = count(&c, "invites");
        assert!(matches!(create_invite(&mut c, Some(&a.user_id), None, None, 0), Err(StoreError::Left)));
        assert_eq!(count(&c, "invites"), invites);
        let code = new_owner_code();
        set_owner_code(&mut c, &code).unwrap();
        assert!(matches!(claim_owner(&mut c, &a.user_id, &code, 1), Err(StoreError::Left)));
        assert!(!has_owner(&c).unwrap());
        assert!(matches!(perms_of(&c, &a.user_id), Err(StoreError::Left)));
        assert!(matches!(perms_of(&c, "nobody"), Err(StoreError::NotFound)));
        assert!(matches!(create_invite(&mut c, Some("nobody"), None, None, 0), Err(StoreError::NotFound)));
    }

    #[test]
    fn check_invite_does_not_consume() {
        let (_d, mut c) = db();
        let (_inv, code) = create_invite(&mut c, None, None, Some(1), 0).unwrap();
        check_invite(&c, &code, 1).unwrap();
        check_invite(&c, &code, 1).unwrap();
        assert_eq!(list_invites(&c).unwrap()[0].uses, 0);
        assert!(matches!(check_invite(&c, "nonsense", 1), Err(StoreError::BadInvite)));
        register_user(&mut c, &code, "A", &sp(), &kp(), 1).unwrap();
        assert!(matches!(check_invite(&c, &code, 1), Err(StoreError::BadInvite)), "used up");
    }

    #[test]
    fn left_user_is_gone_from_snapshot_but_row_remains() {
        let (_d, mut c) = db();
        let a = user(&mut c, "A");
        let b = user(&mut c, "B");
        leave(&mut c, &b.user_id, 5).unwrap();
        let s = snapshot(&c, &a.user_id, &|_| false).unwrap();
        assert_eq!(s.members.len(), 1);
        assert_eq!(s.members[0].user_id, a.user_id);
        let l = user_for_login(&c, &b.user_id).unwrap();
        assert!(l.left);
        assert_eq!(l.sign_pub, sp());
        assert!(!user_for_login(&c, &a.user_id).unwrap().left);
        assert!(matches!(user_for_login(&c, "nope"), Err(StoreError::NotFound)));
    }

    #[test]
    fn category_limit_is_64() {
        let (_d, mut c) = db();
        for i in 0..MAX_CATEGORIES {
            create_category(&mut c, &format!("c{i}")).unwrap();
        }
        assert!(matches!(create_category(&mut c, "one more"), Err(StoreError::Limit)));
    }

    #[test]
    fn channel_limit_is_500() {
        let (_d, mut c) = db();
        let a = create_category(&mut c, "a").unwrap();
        let b = create_category(&mut c, "b").unwrap();
        for i in 0..MAX_CHANNELS {
            let cat = if i % 2 == 0 { &a } else { &b };
            create_channel(&mut c, &cat.id, ChannelKind::Text, &format!("ch{i}")).unwrap();
        }
        assert!(matches!(create_channel(&mut c, &a.id, ChannelKind::Voice, "x"), Err(StoreError::Limit)));
    }

    #[test]
    fn unknown_category_is_not_found() {
        let (_d, mut c) = db();
        assert!(matches!(create_channel(&mut c, "nope", ChannelKind::Voice, "x"), Err(StoreError::NotFound)));
    }

    #[test]
    fn positions_stay_dense() {
        let (_d, mut c) = db();
        let me = user(&mut c, "X").user_id;
        let a = create_category(&mut c, "A").unwrap();
        let b = create_category(&mut c, "B").unwrap();
        let cc = create_category(&mut c, "C").unwrap();
        assert_eq!((a.position, b.position, cc.position), (0, 1, 2));
        let ch = move_category(&mut c, &cc.id, 0).unwrap();
        assert_eq!(ch.len(), 3);
        assert_eq!(positions(&ch), vec![("C".into(), 0), ("A".into(), 1), ("B".into(), 2)]);
        let ch = move_category(&mut c, &a.id, 99).unwrap();
        assert_eq!(positions(&ch).last().unwrap(), &("A".to_string(), 2));
        let snap = snapshot(&c, &me, &|_| false).unwrap();
        assert_eq!(positions(&snap.categories), vec![("C".into(), 0), ("B".into(), 1), ("A".into(), 2)]);

        let rest = delete_category(&mut c, &b.id).unwrap();
        assert_eq!(positions(&rest), vec![("A".into(), 1)]);
        let snap = snapshot(&c, &me, &|_| false).unwrap();
        assert_eq!(snap.categories.iter().map(|c| c.position).collect::<Vec<_>>(), vec![0, 1]);

        // channels across categories
        let c1 = create_channel(&mut c, &cc.id, ChannelKind::Text, "one").unwrap();
        let c2 = create_channel(&mut c, &cc.id, ChannelKind::Voice, "two").unwrap();
        let c3 = create_channel(&mut c, &cc.id, ChannelKind::Forum, "three").unwrap();
        assert_eq!((c1.position, c2.position, c3.position), (0, 1, 2));
        let changed = move_channel(&mut c, &c1.id, &a.id, 5).unwrap();
        let by = |n: &str| changed.iter().find(|x| x.name == n).unwrap();
        assert_eq!((by("one").category_id.as_str(), by("one").position), (a.id.as_str(), 0));
        assert_eq!(by("two").position, 0);
        assert_eq!(by("three").position, 1);
        let snap = snapshot(&c, &me, &|_| false).unwrap();
        for cat in [&a.id, &cc.id] {
            let mut p: Vec<_> = snap.channels.iter().filter(|x| &x.category_id == cat).map(|x| x.position).collect();
            p.sort();
            assert_eq!(p, (0..p.len() as u32).collect::<Vec<_>>());
        }
        let rest = delete_channel(&mut c, &c2.id).unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!((rest[0].name.as_str(), rest[0].position), ("three", 0));
    }

    #[test]
    fn delete_category_with_channels_is_refused() {
        let (_d, mut c) = db();
        let a = create_category(&mut c, "A").unwrap();
        create_channel(&mut c, &a.id, ChannelKind::Text, "x").unwrap();
        assert!(matches!(delete_category(&mut c, &a.id), Err(StoreError::NotEmpty)));
        assert_eq!(count(&c, "categories"), 1);
        assert!(matches!(delete_category(&mut c, "nope"), Err(StoreError::NotFound)));
    }

    #[test]
    fn hostile_names_are_refused_everywhere() {
        let (_d, mut c) = db();
        let u = user(&mut c, "U");
        let cat = create_category(&mut c, "cat").unwrap();
        let ch = create_channel(&mut c, &cat.id, ChannelKind::Text, "ch").unwrap();
        let long = "x".repeat(5000);
        for bad in ["   ", "a\u{0007}b", "a\u{202E}b", long.as_str()] {
            assert!(matches!(set_server_name(&mut c, bad), Err(StoreError::Invalid)), "{bad:?}");
            assert!(matches!(create_category(&mut c, bad), Err(StoreError::Invalid)));
            assert!(matches!(rename_category(&mut c, &cat.id, bad), Err(StoreError::Invalid)));
            assert!(matches!(create_channel(&mut c, &cat.id, ChannelKind::Text, bad), Err(StoreError::Invalid)));
            assert!(matches!(rename_channel(&mut c, &ch.id, bad), Err(StoreError::Invalid)));
            assert!(matches!(set_user_name(&mut c, &u.user_id, bad), Err(StoreError::Invalid)));
        }
        set_server_name(&mut c, "<script>").unwrap();
        assert_eq!(server_meta(&c).unwrap().server_name, "<script>");
        assert_eq!(rename_category(&mut c, &cat.id, "<script>").unwrap().name, "<script>");
        assert_eq!(rename_channel(&mut c, &ch.id, "<b>").unwrap().name, "<b>");
        assert_eq!(set_user_name(&mut c, &u.user_id, "<i>").unwrap().name, "<i>");
    }

    #[test]
    fn snapshot_reflects_online_callback() {
        let (_d, mut c) = db();
        let a = user(&mut c, "A");
        let b = user(&mut c, "B");
        let s = snapshot(&c, &a.user_id, &|id| id == a.user_id).unwrap();
        assert_eq!(s.me, a.user_id);
        assert!(s.members.iter().find(|m| m.user_id == a.user_id).unwrap().online);
        assert!(!s.members.iter().find(|m| m.user_id == b.user_id).unwrap().online);
        assert_eq!(s.roles.len(), 4);
        assert_eq!(s.server_id, server_meta(&c).unwrap().server_id);
    }

    #[test]
    fn invite_expiry_bounds() {
        assert_eq!(invite_expiry(100, None).unwrap(), None);
        assert_eq!(invite_expiry(100, Some(0)).unwrap(), Some(100));
        assert_eq!(invite_expiry(100, Some(INVITE_MAX_LIFETIME_SECS)).unwrap(), Some(100 + INVITE_MAX_LIFETIME_SECS as i64));
        assert!(matches!(invite_expiry(100, Some(INVITE_MAX_LIFETIME_SECS + 1)), Err(StoreError::Invalid)));
        assert!(matches!(invite_expiry(i64::MAX, Some(1)), Err(StoreError::Invalid)));
        assert!(matches!(invite_expiry(0, Some(u64::MAX)), Err(StoreError::Invalid)));
    }

    #[test]
    fn invite_with_zero_uses_is_refused() {
        let (_d, mut c) = db();
        assert!(matches!(create_invite(&mut c, None, None, Some(0), 0), Err(StoreError::Invalid)));
        assert_eq!(count(&c, "invites"), 0);
    }

    #[test]
    fn error_codes_map_to_protocol_constants() {
        assert_eq!(StoreError::BadInvite.code(), ERR_BAD_INVITE);
        assert_eq!(StoreError::BadOwnerCode.code(), ERR_BAD_OWNER_CODE);
        assert_eq!(StoreError::LastOwner.code(), ERR_LAST_OWNER);
        assert_eq!(StoreError::Left.code(), ERR_LEFT);
        assert_eq!(StoreError::Db(rusqlite::Error::QueryReturnedNoRows).code(), ERR_INVALID);
    }

    /// The CLI (`owner-code`, `invite`) opens a second connection from another
    /// process while the server writes. Neither side may see "database is locked".
    #[test]
    fn writes_from_a_second_connection_do_not_lock_each_other_out() {
        let (dir, mut c1) = db();
        let mut c2 = crate::db::test_conn_in(dir.path());
        let a = user(&mut c1, "A");
        let writer = std::thread::spawn(move || {
            let mut made = 0;
            for i in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(3));
                let (_, code) = create_invite(&mut c2, None, None, None, 0).expect("second connection: create_invite");
                register_user(&mut c2, &code, &format!("T{i}"), &sp(), &kp(), 1).expect("second connection: register_user");
                set_owner_code(&mut c2, &new_owner_code()).expect("second connection: set_owner_code");
                made += 1;
            }
            made
        });
        for i in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(3));
            let code = invite(&mut c1);
            register_user(&mut c1, &code, &format!("M{i}"), &sp(), &kp(), 1).expect("first connection: register_user");
            set_user_name(&mut c1, &a.user_id, &format!("A{i}")).expect("first connection: set_user_name");
            let cat = create_category(&mut c1, &format!("k{i}"));
            if let Ok(cat) = cat {
                move_category(&mut c1, &cat.id, 0).expect("first connection: move_category");
                delete_category(&mut c1, &cat.id).expect("first connection: delete_category");
            }
        }
        assert_eq!(writer.join().unwrap(), 40);
        assert_eq!(count(&c1, "users"), 1 + 40 + 40);
    }

    #[test]
    fn touch_last_seen_and_rename_user() {
        let (_d, mut c) = db();
        let a = user(&mut c, "A");
        touch_last_seen(&mut c, &a.user_id, 77).unwrap();
        let seen: i64 = c.query_row("SELECT last_seen FROM users WHERE id = ?1", [&a.user_id], |r| r.get(0)).unwrap();
        assert_eq!(seen, 77);
        assert_eq!(set_user_name(&mut c, &a.user_id, " Bob ").unwrap().name, "Bob");
        assert!(matches!(set_user_name(&mut c, "nope", "x"), Err(StoreError::NotFound)));
    }

    // --- messages ---

    fn nonce(n: u32) -> String {
        format!("{n:032x}")
    }

    /// A text channel "Log" and a voice channel "Funk" in one category.
    fn text_world(c: &mut Connection) -> (Member, Member, Channel, Channel) {
        let (a, b) = (user(c, "A"), user(c, "B"));
        let cat = create_category(c, "K").unwrap();
        let log = create_channel(c, &cat.id, ChannelKind::Text, "Log").unwrap();
        let funk = create_channel(c, &cat.id, ChannelKind::Voice, "Funk").unwrap();
        (a, b, log, funk)
    }

    fn set_member_perms(c: &Connection, perms: u64) {
        c.execute("UPDATE roles SET perms = ?1 WHERE id = 'member'", params![perms as i64]).unwrap();
    }

    #[test]
    fn messages_get_a_sequence_per_channel_without_gaps() {
        let (_d, mut c) = db();
        let (a, b, log, funk) = text_world(&mut c);
        let origin = server_meta(&c).unwrap().server_id;
        for n in 1..=5u32 {
            let who = if n % 2 == 0 { &a } else { &b };
            let (m, new) = post_message(&mut c, &who.user_id, &log.id, &nonce(n), &format!(" Nr {n} "), None, &[], 1000 + n as i64).unwrap();
            assert!(new);
            assert_eq!((m.seq, m.text.as_deref(), m.at, m.edited_at), (n as u64, Some(format!("Nr {n}").as_str()), 1000 + n as i64, None));
            assert_eq!((m.origin.as_str(), m.channel_id.as_str(), m.author.as_str()), (origin.as_str(), log.id.as_str(), who.user_id.as_str()));
        }
        // The chat of a voice channel counts on its own.
        let (m, _) = post_message(&mut c, &a.user_id, &funk.id, &nonce(100), "im Funk", None, &[], 1).unwrap();
        assert_eq!(m.seq, 1);
        assert_eq!(text_heads(&c).unwrap().iter().map(|h| h.last_seq).sum::<u64>(), 6);
        let ids: std::collections::HashSet<String> = history(&c, &a.user_id, &log.id, None, 50).unwrap().0.into_iter().map(|m| m.id).collect();
        assert_eq!(ids.len(), 5, "every message has its own id");
    }

    #[test]
    fn a_repeated_nonce_returns_the_first_message() {
        let (_d, mut c) = db();
        let (a, b, log, funk) = text_world(&mut c);
        let (first, new) = post_message(&mut c, &a.user_id, &log.id, &nonce(1), "eins", None, &[], 1).unwrap();
        assert!(new);
        let (again, new) = post_message(&mut c, &a.user_id, &log.id, &nonce(1), "anderer Text", None, &[], 2).unwrap();
        assert!(!new);
        assert_eq!(again, first);
        assert_eq!(count(&c, "messages"), 1);
        // Another author may use the same nonce; the same author not in another channel.
        assert!(post_message(&mut c, &b.user_id, &log.id, &nonce(1), "zwei", None, &[], 3).unwrap().1);
        assert!(matches!(post_message(&mut c, &a.user_id, &funk.id, &nonce(1), "x", None, &[], 4), Err(StoreError::Invalid)));
    }

    #[test]
    fn bad_messages_are_refused() {
        let (_d, mut c) = db();
        let (a, _b, log, _funk) = text_world(&mut c);
        let cat = create_category(&mut c, "F").unwrap();
        let forum = create_channel(&mut c, &cat.id, ChannelKind::Forum, "Forum").unwrap();
        for text in ["", "   ", &"x".repeat(4001), "a\u{0}b"] {
            assert!(matches!(post_message(&mut c, &a.user_id, &log.id, &nonce(1), text, None, &[], 1), Err(StoreError::Invalid)), "{text:?}");
        }
        for bad in ["", "abc", &"G".repeat(32)] {
            assert!(matches!(post_message(&mut c, &a.user_id, &log.id, bad, "x", None, &[], 1), Err(StoreError::Invalid)), "{bad:?}");
        }
        assert!(matches!(post_message(&mut c, &a.user_id, &forum.id, &nonce(1), "x", None, &[], 1), Err(StoreError::Invalid)));
        assert!(matches!(post_message(&mut c, &a.user_id, "nope", &nonce(1), "x", None, &[], 1), Err(StoreError::NotFound)));
        assert!(matches!(post_message(&mut c, "ghost", &log.id, &nonce(1), "x", None, &[], 1), Err(StoreError::NotFound)));
        leave(&mut c, &a.user_id, 5).unwrap();
        assert!(matches!(post_message(&mut c, &a.user_id, &log.id, &nonce(1), "x", None, &[], 1), Err(StoreError::Left)));
        assert_eq!(count(&c, "messages"), 0);
    }

    #[test]
    fn rights_decide_who_writes_and_reads() {
        let (_d, mut c) = db();
        let (a, _b, log, funk) = text_world(&mut c);
        use singularity_protocol::perm::*;
        // Without WRITE: reading yes, writing no.
        set_member_perms(&c, SEE_CHANNEL | JOIN);
        assert!(matches!(post_message(&mut c, &a.user_id, &log.id, &nonce(1), "x", None, &[], 1), Err(StoreError::Forbidden)));
        assert!(history(&c, &a.user_id, &log.id, None, 50).is_ok());
        // The chat of a voice channel belongs to who may enter it.
        set_member_perms(&c, SEE_CHANNEL | WRITE);
        assert!(post_message(&mut c, &a.user_id, &log.id, &nonce(2), "x", None, &[], 1).is_ok());
        assert!(matches!(post_message(&mut c, &a.user_id, &funk.id, &nonce(3), "x", None, &[], 1), Err(StoreError::Forbidden)));
        assert!(matches!(history(&c, &a.user_id, &funk.id, None, 50), Err(StoreError::Forbidden)));
        // Without SEE_CHANNEL nothing, and no heads in the snapshot.
        set_member_perms(&c, WRITE | JOIN);
        assert!(matches!(history(&c, &a.user_id, &log.id, None, 50), Err(StoreError::Forbidden)));
        assert!(snapshot(&c, &a.user_id, &|_| false).unwrap().text_heads.is_empty());
        set_member_perms(&c, MEMBER_DEFAULT);
        assert_eq!(snapshot(&c, &a.user_id, &|_| false).unwrap().text_heads, vec![TextHead { channel_id: log.id.clone(), last_seq: 1 }]);
        assert_eq!(members_with(&c, text_rights(&log, false)).unwrap().len(), 2);
        set_member_perms(&c, 0);
        assert!(members_with(&c, text_rights(&log, false)).unwrap().is_empty());
    }

    #[test]
    fn only_the_author_edits_and_a_deletion_erases_the_text() {
        let (_d, mut c) = db();
        let (a, b, log, _funk) = text_world(&mut c);
        let (m, _) = post_message(&mut c, &a.user_id, &log.id, &nonce(1), "geheim eins", None, &[], 10).unwrap();
        assert!(matches!(edit_message(&mut c, &b.user_id, &log.id, &m.id, "x", 11), Err(StoreError::Forbidden)));
        assert!(matches!(edit_message(&mut c, &a.user_id, &log.id, "nope", "x", 11), Err(StoreError::NotFound)));
        assert!(matches!(edit_message(&mut c, &a.user_id, &log.id, &m.id, "  ", 11), Err(StoreError::Invalid)));
        let e = edit_message(&mut c, &a.user_id, &log.id, &m.id, " geheim zwei ", 12).unwrap();
        assert_eq!((e.text.as_deref(), e.edited_at, e.seq, e.at), (Some("geheim zwei"), Some(12), 1, 10));
        // Another member cannot delete it, the author can; then it is gone for good.
        assert!(matches!(delete_message(&mut c, &b.user_id, &log.id, &m.id, 13), Err(StoreError::Forbidden)));
        let d = delete_message(&mut c, &a.user_id, &log.id, &m.id, 14).unwrap();
        assert_eq!((d.text, d.edited_at, d.seq), (None, Some(14), 1));
        assert!(matches!(delete_message(&mut c, &a.user_id, &log.id, &m.id, 15), Err(StoreError::NotFound)));
        assert!(matches!(edit_message(&mut c, &a.user_id, &log.id, &m.id, "wieder da", 16), Err(StoreError::NotFound)));
        // No copy of either text is left anywhere in the database.
        let leftovers: i64 = c
            .query_row("SELECT (SELECT count(*) FROM messages WHERE text IS NOT NULL) + (SELECT count(*) FROM message_events WHERE text IS NOT NULL)", [], |r| r.get(0))
            .unwrap();
        assert_eq!(leftovers, 0);
        let kinds: Vec<String> = c.prepare("SELECT kind FROM message_events ORDER BY n").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(kinds, ["edit", "delete"]);
        // The entry stays: the next message is number 2, and the page shows the hole.
        assert_eq!(post_message(&mut c, &b.user_id, &log.id, &nonce(2), "weiter", None, &[], 20).unwrap().0.seq, 2);
        let (page, more) = history(&c, &b.user_id, &log.id, None, 50).unwrap();
        assert_eq!(page.iter().map(|m| (m.seq, m.text.is_some())).collect::<Vec<_>>(), vec![(1, false), (2, true)]);
        assert!(!more);
    }

    #[test]
    fn a_member_with_manage_messages_deletes_others() {
        let (_d, mut c) = db();
        let (a, b, log, _funk) = text_world(&mut c);
        claim_owner_for_test(&mut c, &b.user_id);
        let (m, _) = post_message(&mut c, &a.user_id, &log.id, &nonce(1), "weg damit", None, &[], 1).unwrap();
        assert!(matches!(edit_message(&mut c, &b.user_id, &log.id, &m.id, "x", 2), Err(StoreError::Forbidden)), "editing stays the author's");
        assert_eq!(delete_message(&mut c, &b.user_id, &log.id, &m.id, 3).unwrap().text, None);
    }

    #[test]
    fn deleting_anothers_message_needs_a_higher_rank() {
        let (_d, mut c) = db();
        let (a, b, log, _funk) = text_world(&mut c);
        let (owner, admin, mod1, mod2) = (user(&mut c, "O"), user(&mut c, "Ad"), user(&mut c, "M1"), user(&mut c, "M2"));
        claim_owner_for_test(&mut c, &owner.user_id);
        give(&c, &admin.user_id, "admin");
        give(&c, &mod1.user_id, "moderator");
        give(&c, &mod2.user_id, "moderator");
        let mut n = 0;
        let mut post = |c: &mut Connection, who: &str| {
            n += 1;
            post_message(c, who, &log.id, &nonce(n), "x", None, &[], n as i64).unwrap().0
        };
        // A moderator: not the owner's, not an admin's, not its equal's.
        for author in [&owner.user_id, &admin.user_id, &mod2.user_id] {
            let m = post(&mut c, author);
            assert!(matches!(delete_message(&mut c, &mod1.user_id, &log.id, &m.id, 50), Err(StoreError::Forbidden)));
            assert!(history(&c, &a.user_id, &log.id, None, 50).unwrap().0.iter().any(|x| x.id == m.id && x.text.is_some()));
        }
        // A member's, and its own.
        let m = post(&mut c, &a.user_id);
        assert_eq!(delete_message(&mut c, &mod1.user_id, &log.id, &m.id, 51).unwrap().text, None);
        let m = post(&mut c, &mod1.user_id);
        assert_eq!(delete_message(&mut c, &mod1.user_id, &log.id, &m.id, 52).unwrap().text, None);
        // An admin a moderator's, the owner an admin's.
        let m = post(&mut c, &mod2.user_id);
        assert_eq!(delete_message(&mut c, &admin.user_id, &log.id, &m.id, 53).unwrap().text, None);
        let m = post(&mut c, &admin.user_id);
        assert_eq!(delete_message(&mut c, &owner.user_id, &log.id, &m.id, 54).unwrap().text, None);
        // Who left stands at rank 0, whatever it was before.
        let m = post(&mut c, &b.user_id);
        leave(&mut c, &b.user_id, 55).unwrap();
        assert_eq!(delete_message(&mut c, &mod1.user_id, &log.id, &m.id, 56).unwrap().text, None);
    }

    // --- reactions ---

    fn shown(m: &Message) -> Vec<(String, Vec<String>)> {
        m.reactions.iter().map(|r| (r.emoji.clone(), r.users.clone())).collect()
    }

    fn the_message(c: &Connection, user: &str, channel: &str, id: &str) -> Message {
        history(c, user, channel, None, 50).unwrap().0.into_iter().find(|m| m.id == id).unwrap()
    }

    fn events(c: &Connection) -> Vec<(String, String, Option<String>)> {
        c.prepare("SELECT kind, by, text FROM message_events ORDER BY n").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
    }

    #[test]
    fn reactions_are_added_once_taken_back_once_and_keep_their_order() {
        let (_d, mut c) = db();
        let (a, b, log, funk) = text_world(&mut c);
        let (a, b) = (a.user_id, b.user_id);
        let (m, _) = post_message(&mut c, &a, &log.id, &nonce(1), "wer kommt?", None, &[], 1).unwrap();
        assert!(m.reactions.is_empty());
        assert!(react(&mut c, &b, &log.id, &m.id, "👍", true, 10).unwrap());
        assert!(!react(&mut c, &b, &log.id, &m.id, "👍", true, 11).unwrap(), "the same reaction twice changes nothing");
        assert!(react(&mut c, &a, &log.id, &m.id, "🎉", true, 12).unwrap(), "the author may react to its own message");
        assert!(react(&mut c, &a, &log.id, &m.id, "👍", true, 12).unwrap());
        assert!(react(&mut c, &b, &log.id, &m.id, "🎉", true, 12).unwrap());
        // The emoji in the order of their first reaction, the members in the order they reacted.
        let want = vec![("👍".to_string(), vec![b.clone(), a.clone()]), ("🎉".to_string(), vec![a.clone(), b.clone()])];
        assert_eq!(shown(&the_message(&c, &a, &log.id, &m.id)), want);
        // History, search, a reply's own copy and an edit carry them.
        assert_eq!(shown(&search(&c, &b, "kommt", None, 50, 1000).unwrap().0[0]), want);
        assert_eq!(shown(&edit_message(&mut c, &a, &log.id, &m.id, "wer kommt heute?", 13).unwrap()), want);
        let (again, new) = post_message(&mut c, &a, &log.id, &nonce(1), "x", None, &[], 14).unwrap();
        assert!(!new);
        assert_eq!(shown(&again), want);
        // Taken back once; the second time nothing changes. Someone else's stays.
        assert!(react(&mut c, &b, &log.id, &m.id, "👍", false, 15).unwrap());
        assert!(!react(&mut c, &b, &log.id, &m.id, "👍", false, 16).unwrap());
        assert!(!react(&mut c, &b, &log.id, &m.id, "😀", false, 16).unwrap(), "taking back what was never there");
        // (The order is that of the reactions that are left: the first 👍 is gone.)
        assert_eq!(shown(&the_message(&c, &a, &log.id, &m.id)), vec![("🎉".to_string(), vec![a.clone(), b.clone()]), ("👍".to_string(), vec![a.clone()])]);
        // An emoji whose last reaction went and comes back stands at the end.
        assert!(react(&mut c, &a, &log.id, &m.id, "👍", false, 17).unwrap());
        assert!(react(&mut c, &b, &log.id, &m.id, "👍", true, 18).unwrap());
        assert_eq!(shown(&the_message(&c, &a, &log.id, &m.id)).iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["🎉", "👍"]);
        // One event per change, none for what changed nothing: who, and the emoji.
        let ev: Vec<(String, String, Option<String>)> = events(&c).into_iter().filter(|e| e.0 != "edit").collect();
        let line = |kind: &str, by: &String, emoji: &str| (kind.to_string(), by.clone(), Some(emoji.to_string()));
        assert_eq!(ev, vec![line("react", &b, "👍"), line("react", &a, "🎉"), line("react", &a, "👍"), line("react", &b, "🎉"), line("unreact", &b, "👍"), line("unreact", &a, "👍"), line("react", &b, "👍")]);
        // The chat of a voice channel takes reactions too; a message of another channel is not found there.
        let (v, _) = post_message(&mut c, &a, &funk.id, &nonce(2), "im Funk", None, &[], 20).unwrap();
        assert!(react(&mut c, &b, &funk.id, &v.id, "👍", true, 21).unwrap());
        assert!(matches!(react(&mut c, &b, &funk.id, &m.id, "👍", true, 21), Err(StoreError::NotFound)));
        assert!(matches!(react(&mut c, &b, &log.id, "nope", "👍", true, 21), Err(StoreError::NotFound)));
    }

    #[test]
    fn a_reaction_needs_an_emoji_the_right_to_write_and_sight_of_the_channel() {
        let (_d, mut c) = db();
        let (o, a, b, log, _funk) = access_world(&mut c);
        let (m, _) = post_message(&mut c, &a, &log.id, &nonce(1), "x", None, &[], 1).unwrap();
        for bad in ["", "a", "ok", "👍👍", " ", "👍\u{202E}", "<b>", &"👍".repeat(17)] {
            assert!(matches!(react(&mut c, &b, &log.id, &m.id, bad, true, 2), Err(StoreError::Invalid)), "{bad:?}");
            assert!(matches!(react(&mut c, &b, &log.id, &m.id, bad, false, 2), Err(StoreError::Invalid)), "{bad:?}");
        }
        // Who may not write may not react, and not take a reaction back either.
        assert!(react(&mut c, &b, &log.id, &m.id, "👍", true, 3).unwrap());
        set_member_perms(&c, perm::SEE_CHANNEL | perm::JOIN);
        assert!(matches!(react(&mut c, &b, &log.id, &m.id, "🎉", true, 4), Err(StoreError::Forbidden)));
        assert!(matches!(react(&mut c, &b, &log.id, &m.id, "👍", false, 4), Err(StoreError::Forbidden)));
        set_member_perms(&c, perm::MEMBER_DEFAULT);
        // A channel the member does not see answers like one that does not
        // exist, whatever else is wrong with the command.
        set_access(&mut c, &o, &ch(&log.id), &only(&[], &[&a]), 5).unwrap();
        let unknown = "00000000-0000-4000-8000-000000000000";
        for channel in [log.id.as_str(), unknown] {
            for emoji in ["🎉", "kein Emoji"] {
                for on in [true, false] {
                    assert!(matches!(react(&mut c, &b, channel, &m.id, emoji, on, 6), Err(StoreError::NotFound)), "{channel} {emoji} {on}");
                }
                assert!(matches!(remove_reaction(&mut c, &b, channel, &m.id, emoji, 6), Err(StoreError::NotFound)));
            }
        }
        // B's reaction from before is still there for who sees the channel, and nothing was written.
        assert_eq!(shown(&the_message(&c, &a, &log.id, &m.id)), vec![("👍".to_string(), vec![b.clone()])]);
        assert_eq!(events(&c).len(), 1);
        // Who left writes nothing.
        leave(&mut c, &a, 7).unwrap();
        assert!(matches!(react(&mut c, &a, &log.id, &m.id, "👍", true, 8), Err(StoreError::Left)));
        // Its reactions stay, like its messages.
        set_access(&mut c, &o, &ch(&log.id), &Access::Inherit, 9).unwrap();
        let (m2, _) = post_message(&mut c, &b, &log.id, &nonce(2), "y", None, &[], 10).unwrap();
        assert!(react(&mut c, &b, &log.id, &m2.id, "👍", true, 11).unwrap());
        leave(&mut c, &b, 12).unwrap();
        assert_eq!(shown(&the_message(&c, &o, &log.id, &m2.id)), vec![("👍".to_string(), vec![b.clone()])]);
    }

    #[test]
    fn reactions_are_bounded_per_message() {
        let (_d, mut c) = db();
        let (a, b, log, _funk) = text_world(&mut c);
        let (a, b) = (a.user_id, b.user_id);
        let (m, _) = post_message(&mut c, &a, &log.id, &nonce(1), "x", None, &[], 1).unwrap();
        // Twenty different emoji, not one more; one of the twenty by another member is fine.
        let emoji: Vec<String> = (0..=MAX_MESSAGE_REACTIONS as u32).map(|i| char::from_u32(0x1F600 + i).unwrap().to_string()).collect();
        for e in &emoji[..MAX_MESSAGE_REACTIONS] {
            assert!(react(&mut c, &a, &log.id, &m.id, e, true, 2).unwrap());
        }
        assert!(matches!(react(&mut c, &a, &log.id, &m.id, &emoji[MAX_MESSAGE_REACTIONS], true, 3), Err(StoreError::Limit)));
        assert!(matches!(react(&mut c, &b, &log.id, &m.id, &emoji[MAX_MESSAGE_REACTIONS], true, 3), Err(StoreError::Limit)));
        assert!(react(&mut c, &b, &log.id, &m.id, &emoji[0], true, 3).unwrap());
        // One goes, another may come.
        assert!(react(&mut c, &a, &log.id, &m.id, &emoji[1], false, 4).unwrap());
        assert!(react(&mut c, &b, &log.id, &m.id, &emoji[MAX_MESSAGE_REACTIONS], true, 5).unwrap());
        assert_eq!(the_message(&c, &a, &log.id, &m.id).reactions.len(), MAX_MESSAGE_REACTIONS);
        // Five hundred reactions in all: the rows of members that reacted
        // before (written straight into the table, they need no account).
        let (m2, _) = post_message(&mut c, &a, &log.id, &nonce(2), "y", None, &[], 6).unwrap();
        for i in 0..MAX_REACTION_ROWS - 1 {
            c.execute("INSERT INTO reactions (origin, message_id, emoji, user_id, at) VALUES (?1, ?2, '👍', ?3, 7)", params![m2.origin, m2.id, format!("u{i}")]).unwrap();
        }
        assert!(react(&mut c, &a, &log.id, &m2.id, "👍", true, 8).unwrap(), "the 500th");
        assert!(matches!(react(&mut c, &b, &log.id, &m2.id, "👍", true, 9), Err(StoreError::Limit)), "the 501st");
        assert!(matches!(react(&mut c, &b, &log.id, &m2.id, "🎉", true, 9), Err(StoreError::Limit)));
        // Taking back is never refused for the limit, and a refusal wrote nothing.
        assert!(react(&mut c, &a, &log.id, &m2.id, "👍", false, 10).unwrap());
        assert_eq!(count(&c, "reactions"), (MAX_MESSAGE_REACTIONS + 1 + MAX_REACTION_ROWS - 1) as i64);
        // A full message still fits a page (a frame holds 64 KiB).
        for i in 0..MAX_REACTION_ROWS - 1 {
            c.execute("UPDATE reactions SET user_id = ?1 WHERE user_id = ?2", params![new_id(), format!("u{i}")]).unwrap();
        }
        let page = history(&c, &a, &log.id, None, 50).unwrap().0;
        assert!(serde_json::to_string(&page).unwrap().len() < 60 * 1024);
    }

    #[test]
    fn a_deleted_message_loses_its_reactions_everywhere() {
        let (_d, mut c) = db();
        let (a, b, log, _funk) = text_world(&mut c);
        let (a, b) = (a.user_id, b.user_id);
        let (m, _) = post_message(&mut c, &a, &log.id, &nonce(1), "x", None, &[], 1).unwrap();
        let (keep, _) = post_message(&mut c, &a, &log.id, &nonce(2), "y", None, &[], 1).unwrap();
        for (who, emoji) in [(&a, "👍"), (&b, "👍"), (&b, "🎉")] {
            react(&mut c, who, &log.id, &m.id, emoji, true, 2).unwrap();
        }
        react(&mut c, &b, &log.id, &m.id, "🎉", false, 3).unwrap();
        react(&mut c, &b, &log.id, &keep.id, "🎉", true, 3).unwrap();
        let d = delete_message(&mut c, &a, &log.id, &m.id, 4).unwrap();
        assert!(d.reactions.is_empty());
        assert!(the_message(&c, &b, &log.id, &m.id).reactions.is_empty());
        // No row and no emoji in an event is left of it; the other message keeps its own.
        let left: i64 = c.query_row("SELECT count(*) FROM reactions WHERE message_id = ?1", params![m.id], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
        let texts: i64 = c.query_row("SELECT count(*) FROM message_events WHERE message_id = ?1 AND text IS NOT NULL", params![m.id], |r| r.get(0)).unwrap();
        assert_eq!(texts, 0, "the emoji in the events are erased with the text");
        let kinds: Vec<String> = events(&c).into_iter().map(|e| e.0).collect();
        assert_eq!(kinds, ["react", "react", "react", "unreact", "react", "delete"]);
        assert_eq!(shown(&the_message(&c, &a, &log.id, &keep.id)), vec![("🎉".to_string(), vec![b.clone()])]);
        // Nothing is added to what is deleted.
        assert!(matches!(react(&mut c, &b, &log.id, &m.id, "👍", true, 5), Err(StoreError::NotFound)));
        assert!(matches!(react(&mut c, &b, &log.id, &m.id, "👍", false, 5), Err(StoreError::NotFound)));
        // The reactions go with the channel as well.
        delete_channel(&mut c, &log.id).unwrap();
        assert_eq!(count(&c, "reactions"), 0);
    }

    #[test]
    fn a_moderator_removes_reactions_of_members_below_it_only() {
        let (_d, mut c) = db();
        let (a, b, log, _funk) = text_world(&mut c);
        let (a, b) = (a.user_id, b.user_id);
        let (owner, mod1, mod2) = (user(&mut c, "O").user_id, user(&mut c, "M1").user_id, user(&mut c, "M2").user_id);
        claim_owner_for_test(&mut c, &owner);
        give(&c, &mod1, "moderator");
        give(&c, &mod2, "moderator");
        // A role with the right and the rank of a plain member, and one with a rank and without the right.
        new_role(&c, "janitor", perm::MANAGE_MESSAGES);
        c.execute("UPDATE roles SET rank = 0 WHERE id = 'janitor'", []).unwrap();
        new_role(&c, "elder", 0);
        let (janitor, elder) = (user(&mut c, "J").user_id, user(&mut c, "E").user_id);
        give(&c, &janitor, "janitor");
        give(&c, &elder, "elder");
        let (m, _) = post_message(&mut c, &a, &log.id, &nonce(1), "x", None, &[], 1).unwrap();
        let all = [&a, &b, &mod1, &mod2, &owner];
        let fill = |c: &mut Connection| {
            for who in all {
                react(c, who, &log.id, &m.id, "💩", true, 2).unwrap();
            }
        };
        fill(&mut c);
        let users = |c: &Connection| shown(&the_message(c, &a, &log.id, &m.id)).into_iter().find(|r| r.0 == "💩").map(|r| r.1).unwrap_or_default();
        let logged = |c: &Connection| audit_log(c, &owner).unwrap().into_iter().filter(|e| e.action == "reaction-remove").map(|e| (e.actor_name, e.target, e.detail)).collect::<Vec<_>>();
        // The right without the rank; the rank without the right; neither.
        assert!(matches!(remove_reaction(&mut c, &janitor, &log.id, &m.id, "💩", 3), Err(StoreError::Forbidden)));
        assert!(matches!(remove_reaction(&mut c, &elder, &log.id, &m.id, "💩", 3), Err(StoreError::Forbidden)));
        assert!(matches!(remove_reaction(&mut c, &b, &log.id, &m.id, "💩", 3), Err(StoreError::Forbidden)));
        assert_eq!(users(&c).len(), 5);
        assert!(logged(&c).is_empty(), "a refusal is not logged");
        let before = events(&c).len();
        // A moderator: the members' go; its own, its equal's and the owner's stay.
        let mut removed = remove_reaction(&mut c, &mod1, &log.id, &m.id, "💩", 4).unwrap();
        removed.sort();
        let mut want = vec![a.clone(), b.clone()];
        want.sort();
        assert_eq!(removed, want);
        assert_eq!(users(&c), vec![mod1.clone(), mod2.clone(), owner.clone()]);
        // Each removal is an event by the moderator, the act one line in the log.
        let ev = events(&c);
        assert_eq!(ev.len(), before + 2);
        assert!(ev[before..].iter().all(|e| *e == ("unreact".to_string(), mod1.clone(), Some("💩".to_string()))));
        assert_eq!(logged(&c), vec![("M1".to_string(), "Log".to_string(), "💩".to_string())]);
        // Nobody below it is left: refused, and not logged again.
        assert!(matches!(remove_reaction(&mut c, &mod1, &log.id, &m.id, "💩", 5), Err(StoreError::Forbidden)));
        assert_eq!(logged(&c).len(), 1);
        // The owner removes the moderators'; its own stays (it takes that back itself).
        assert_eq!(remove_reaction(&mut c, &owner, &log.id, &m.id, "💩", 6).unwrap().len(), 2);
        assert_eq!(users(&c), vec![owner.clone()]);
        assert!(remove_reaction(&mut c, &owner, &log.id, &m.id, "💩", 7).unwrap().is_empty(), "only its own is left: nothing to do");
        assert!(remove_reaction(&mut c, &owner, &log.id, &m.id, "🎉", 7).unwrap().is_empty(), "nobody reacted with that");
        assert_eq!(logged(&c).len(), 2);
        // Who left stands at rank 0, whatever it was before.
        react(&mut c, &mod2, &log.id, &m.id, "💩", true, 8).unwrap();
        leave(&mut c, &mod2, 9).unwrap();
        assert_eq!(remove_reaction(&mut c, &mod1, &log.id, &m.id, "💩", 10).unwrap(), vec![mod2.clone()]);
        // Bad input, an unknown and a deleted message.
        assert!(matches!(remove_reaction(&mut c, &owner, &log.id, &m.id, "kein Emoji", 11), Err(StoreError::Invalid)));
        assert!(matches!(remove_reaction(&mut c, &owner, &log.id, "nope", "💩", 11), Err(StoreError::NotFound)));
        assert!(matches!(remove_reaction(&mut c, &owner, "nope", &m.id, "💩", 11), Err(StoreError::NotFound)));
        delete_message(&mut c, &a, &log.id, &m.id, 12).unwrap();
        assert!(matches!(remove_reaction(&mut c, &owner, &log.id, &m.id, "💩", 13), Err(StoreError::NotFound)));
    }

    // --- mentions ---

    const ROLE_A: &str = "aaaaaaaa-0000-4000-8000-000000000001";
    const ROLE_B: &str = "bbbbbbbb-0000-4000-8000-000000000002";

    fn at(user: &str) -> String {
        format!("<@{user}>")
    }
    fn at_role(role: &str) -> String {
        format!("<@&{role}>")
    }
    fn head_of(c: &Connection, user: &str, channel: &str) -> (u32, u32) {
        let h = mention_head(c, user, channel).unwrap();
        (h.direct, h.broad)
    }
    /// Posts with the mentions allowed and returns who got one.
    fn mention(c: &mut Connection, author: &str, channel: &str, n: u32, text: &str) -> Posted {
        post_message_with(c, author, channel, &nonce(n), text, None, &[], None, true, n as i64).unwrap()
    }
    fn sorted(mut v: Vec<(String, bool)>) -> Vec<(String, bool)> {
        v.sort();
        v
    }
    fn snapshot_heads(c: &Connection, user: &str) -> Vec<(String, u32, u32)> {
        snapshot(c, user, &|_| false).unwrap().mentions.into_iter().map(|h| (h.channel_id, h.direct, h.broad)).collect()
    }

    #[test]
    fn a_named_member_gets_an_unread_mention_and_the_author_none() {
        let (_d, mut c) = db();
        let (o, a, b, log, funk) = access_world(&mut c);
        let p = mention(&mut c, &a, &log.id, 1, &format!("hallo {} und {}", at(&b), at(&a)));
        assert!(p.new);
        assert_eq!(p.mentioned, vec![(b.clone(), false)]);
        assert!(p.message.mentions.is_empty(), "nothing broad was asked for");
        assert_eq!((head_of(&c, &b, &log.id), head_of(&c, &a, &log.id), head_of(&c, &o, &log.id)), ((1, 0), (0, 0), (0, 0)));
        // Named twice in one message is one mention; a second message a second one.
        assert_eq!(mention(&mut c, &o, &log.id, 2, &format!("{0} {0}", at(&b))).mentioned.len(), 1);
        assert_eq!(head_of(&c, &b, &log.id), (2, 0));
        // Per channel: the chat of the voice channel counts on its own.
        mention(&mut c, &a, &funk.id, 3, &at(&b));
        assert_eq!((head_of(&c, &b, &log.id), head_of(&c, &b, &funk.id)), ((2, 0), (1, 0)));
        let mut want = vec![(log.id.clone(), 2, 0), (funk.id.clone(), 1, 0)];
        want.sort();
        assert_eq!(snapshot_heads(&c, &b), want);
        assert!(snapshot_heads(&c, &a).is_empty() && snapshot_heads(&c, &o).is_empty());
        // The same nonce again writes nothing and names nobody.
        let again = post_message_with(&mut c, &a, &log.id, &nonce(1), &at(&b), None, &[], None, true, 9).unwrap();
        assert!(!again.new && again.mentioned.is_empty());
        assert_eq!(head_of(&c, &b, &log.id), (2, 0));
        // Someone that does not exist, a channel token and a name typed by hand mention nobody.
        let p = mention(&mut c, &a, &log.id, 4, &format!("<@00000000-0000-4000-8000-000000000000> <#{}> @B @alle", log.id));
        assert!(p.mentioned.is_empty());
        assert_eq!(count(&c, "mentions"), 3);
    }

    #[test]
    fn roles_and_everyone_are_mentioned_with_the_right_and_within_the_rate() {
        let (_d, mut c) = db();
        let (o, a, b, log, _funk) = access_world(&mut c);
        let x = user(&mut c, "X").user_id;
        new_role(&c, ROLE_A, 0);
        give(&c, &b, ROLE_A);
        give(&c, &x, "moderator");
        let text = format!("{} {} {} <@everyone>", at_role(ROLE_A), at_role("moderator"), at_role(ROLE_B));
        // Every member holds the right from the start (decision D5 c).
        assert_eq!(perms_of(&c, &a).unwrap() & perm::MENTION_ROLES, perm::MENTION_ROLES);
        // Outside the sender's rate: stored as it is, honoured not at all.
        let p = post_message_with(&mut c, &a, &log.id, &nonce(1), &text, None, &[], None, false, 1).unwrap();
        assert_eq!((p.message.text.as_deref(), p.message.mentions.is_empty(), p.mentioned.len()), (Some(text.as_str()), true, 0));
        // Without the right: the same, whatever the rate says. A name still works.
        set_member_perms(&c, perm::MEMBER_DEFAULT & !perm::MENTION_ROLES);
        let p = mention(&mut c, &a, &log.id, 2, &format!("{text} {}", at(&b)));
        assert!(p.message.mentions.is_empty());
        assert_eq!(p.mentioned, vec![(b.clone(), false)]);
        assert_eq!(the_message(&c, &b, &log.id, &p.message.id).mentions, BroadMentions::default());
        assert_eq!(count(&c, "mentions"), 1);
        mentions_read(&mut c, &b, &log.id, 99).unwrap();
        // With it: the roles that exist are honoured, in the order of the text.
        set_member_perms(&c, perm::MEMBER_DEFAULT);
        let roles_only = format!("{} {} {}", at_role(ROLE_A), at_role("moderator"), at_role(ROLE_B));
        let p = mention(&mut c, &a, &log.id, 3, &roles_only);
        assert_eq!(p.message.mentions, BroadMentions { everyone: false, roles: vec![ROLE_A.to_string(), "moderator".to_string()] });
        assert_eq!(sorted(p.mentioned), sorted(vec![(b.clone(), true), (x.clone(), true)]));
        assert_eq!((head_of(&c, &b, &log.id), head_of(&c, &x, &log.id), head_of(&c, &o, &log.id), head_of(&c, &a, &log.id)), ((0, 1), (0, 1), (0, 0), (0, 0)));
        // What was honoured is read back with the message, also by a search.
        assert_eq!(the_message(&c, &o, &log.id, &p.message.id).mentions, p.message.mentions);
        assert_eq!(search(&c, &o, "moderator", None, 50, 1000).unwrap().0.iter().find(|m| m.id == p.message.id).unwrap().mentions, p.message.mentions);
        // Everyone: all that read the channel, but not the author.
        let p = mention(&mut c, &a, &log.id, 4, "<@everyone> antreten");
        assert_eq!(p.message.mentions, BroadMentions { everyone: true, roles: vec![] });
        assert_eq!(sorted(p.mentioned), sorted(vec![(o.clone(), true), (b.clone(), true), (x.clone(), true)]));
        // Named and reached through a role in one message: one mention, the direct one.
        let p = mention(&mut c, &a, &log.id, 5, &format!("{} {} <@everyone>", at_role(ROLE_A), at(&b)));
        assert_eq!(sorted(p.mentioned), sorted(vec![(o.clone(), true), (b.clone(), false), (x.clone(), true)]));
        assert_eq!(head_of(&c, &b, &log.id), (1, 2));
        // A role above the author may be mentioned: that is not acting on it.
        assert_eq!(mention(&mut c, &a, &log.id, 6, &at_role("owner")).mentioned, vec![(o.clone(), true)]);
        // The role every member holds reaches every reader, like everyone.
        assert_eq!(mention(&mut c, &a, &log.id, 7, &at_role("member")).mentioned.len(), 3);
        // A sixth role token is text (five count).
        for i in 1..=5 {
            new_role(&c, &format!("11111111-0000-4000-8000-00000000000{i}"), 0);
        }
        let six: String = (1..=5).map(|i| at_role(&format!("11111111-0000-4000-8000-00000000000{i}"))).chain([at_role(ROLE_A)]).collect();
        let p = mention(&mut c, &a, &log.id, 8, &six);
        assert_eq!(p.message.mentions.roles.len(), 5);
        assert!(p.mentioned.is_empty(), "the sixth role, the one someone holds, did not count");
    }

    #[test]
    fn a_mention_never_reaches_someone_that_cannot_read_the_channel() {
        let (_d, mut c) = db();
        let (o, a, b, log, funk) = access_world(&mut c);
        new_role(&c, ROLE_A, 0);
        give(&c, &b, ROLE_A);
        // Only A (and the owner, who manages channels) sees "Log".
        set_access(&mut c, &o, &ch(&log.id), &only(&[], &[&a]), 1).unwrap();
        // By name, by role and by everyone: B gets no row, no head, nothing in its snapshot.
        for (n, text) in [(1, at(&b)), (2, at_role(ROLE_A)), (3, "<@everyone>".to_string()), (4, format!("{} {} <@everyone>", at(&b), at_role(ROLE_A)))] {
            let p = mention(&mut c, &o, &log.id, n, &text);
            assert!(p.mentioned.iter().all(|(u, _)| *u == a), "{text}: {:?}", p.mentioned);
            assert_eq!(head_of(&c, &b, &log.id), (0, 0), "{text}");
        }
        assert_eq!(count(&c, "mentions"), 2, "the two times everyone was honoured, for A");
        assert!(snapshot_heads(&c, &b).is_empty());
        let rows: i64 = c.query_row("SELECT count(*) FROM mentions WHERE user_id = ?1", params![b], |r| r.get(0)).unwrap();
        assert_eq!(rows, 0);
        // The sender is told nothing about it: what it asked for is honoured all the same.
        assert_eq!(mention(&mut c, &o, &log.id, 5, &at_role(ROLE_A)).message.mentions.roles, vec![ROLE_A.to_string()]);
        // Reading and "read up to" in the hidden channel: no such channel.
        let unknown = "00000000-0000-4000-8000-000000000000";
        for id in [log.id.as_str(), unknown] {
            assert!(matches!(mentions_read(&mut c, &b, id, 99), Err(StoreError::NotFound)), "{id}");
        }
        // Seeing is not enough: who may not read gets none either. The chat
        // of a voice channel belongs to who may enter it.
        set_member_perms(&c, (perm::MEMBER_DEFAULT & !perm::JOIN) | perm::MENTION_ROLES);
        let p = mention(&mut c, &o, &funk.id, 6, &format!("{} {} <@everyone>", at(&a), at(&b)));
        assert!(p.mentioned.is_empty(), "{:?}", p.mentioned);
        assert!(matches!(mentions_read(&mut c, &b, &funk.id, 99), Err(StoreError::Forbidden)));
        // Without SEE_CHANNEL: nothing anywhere.
        set_access(&mut c, &o, &ch(&log.id), &Access::Inherit, 7).unwrap();
        set_member_perms(&c, perm::MEMBER_DEFAULT & !perm::SEE_CHANNEL);
        let before = count(&c, "mentions");
        let p = mention(&mut c, &o, &log.id, 7, &format!("{} {} {} <@everyone>", at(&a), at(&b), at_role(ROLE_A)));
        assert!(p.mentioned.is_empty());
        assert_eq!(count(&c, "mentions"), before);
        assert!(snapshot_heads(&c, &a).is_empty(), "and what A had is not shown while it may not read");
        set_member_perms(&c, perm::MEMBER_DEFAULT);
        assert_eq!(snapshot_heads(&c, &a), vec![(log.id.clone(), 0, 2)]);
    }

    #[test]
    fn unread_mentions_are_capped_read_and_gone_with_the_member() {
        let (_d, mut c) = db();
        let (o, a, b, log, funk) = access_world(&mut c);
        // A hundred are kept per member and channel; the next ones are not written.
        for n in 1..=(MAX_UNREAD_MENTIONS as u32 + 3) {
            let p = mention(&mut c, &a, &log.id, n, &at(&b));
            assert_eq!(p.mentioned.len(), usize::from(n <= MAX_UNREAD_MENTIONS as u32), "{n}");
        }
        assert_eq!(head_of(&c, &b, &log.id), (MAX_UNREAD_MENTIONS as u32, 0));
        // Another channel and another member have their own count.
        assert_eq!(mention(&mut c, &a, &funk.id, 500, &at(&b)).mentioned.len(), 1);
        assert_eq!(mention(&mut c, &a, &log.id, 501, &format!("{} {}", at(&b), at(&o))).mentioned, vec![(o.clone(), false)]);
        // Read up to a sequence: those go, the later ones stay.
        assert_eq!(mentions_read(&mut c, &b, &log.id, 40).unwrap(), MentionHead { channel_id: log.id.clone(), direct: 60, broad: 0 });
        assert_eq!(mentions_read(&mut c, &b, &log.id, 40).unwrap().direct, 60, "again changes nothing");
        assert_eq!(mentions_read(&mut c, &b, &log.id, 0).unwrap().direct, 60);
        // There is room again.
        assert_eq!(mention(&mut c, &a, &log.id, 502, &at(&b)).mentioned.len(), 1);
        assert_eq!(mentions_read(&mut c, &b, &log.id, u64::MAX).unwrap(), MentionHead { channel_id: log.id.clone(), direct: 0, broad: 0 });
        assert_eq!(head_of(&c, &b, &funk.id), (1, 0), "the other channel was not read");
        assert_eq!(snapshot_heads(&c, &b), vec![(funk.id.clone(), 1, 0)]);
        // Nobody reads for someone else.
        assert_eq!(head_of(&c, &o, &log.id), (1, 0));
        assert!(matches!(mentions_read(&mut c, "nobody", &log.id, 99), Err(StoreError::NotFound)));
        // Who leaves, and who is removed, leaves no row behind.
        mention(&mut c, &o, &log.id, 503, &format!("{} {}", at(&a), at(&b)));
        leave(&mut c, &b, 600).unwrap();
        let rows = |c: &Connection, user: &str| c.query_row("SELECT count(*) FROM mentions WHERE user_id = ?1", params![user], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((rows(&c, &b), rows(&c, &a)), (0, 1));
        remove_member(&mut c, &o, &a, false, None, "", 601).unwrap();
        assert_eq!(rows(&c, &a), 0);
        assert!(matches!(mentions_read(&mut c, &b, &log.id, 99), Err(StoreError::Left)));
        // The rows go with the channel.
        delete_channel(&mut c, &log.id).unwrap();
        delete_channel(&mut c, &funk.id).unwrap();
        assert_eq!(count(&c, "mentions"), 0);
    }

    #[test]
    fn an_edit_takes_mentions_away_and_never_adds_one() {
        let (_d, mut c) = db();
        let (o, a, b, log, _funk) = access_world(&mut c);
        let x = user(&mut c, "X").user_id;
        new_role(&c, ROLE_A, 0);
        give(&c, &b, ROLE_A);
        give(&c, &x, ROLE_A);
        let text = format!("{} {} {}", at(&b), at(&o), at_role(ROLE_A));
        let m = mention(&mut c, &a, &log.id, 1, &text).message;
        assert_eq!((head_of(&c, &b, &log.id), head_of(&c, &o, &log.id), head_of(&c, &x, &log.id)), ((1, 0), (1, 0), (0, 1)));
        // Nothing about the mentions changed: nobody's count changes.
        let e = edit_message_told(&mut c, &a, &log.id, &m.id, &format!("neu: {text}"), 2).unwrap();
        assert!(e.unmentioned.is_empty());
        assert_eq!(e.message.mentions.roles, vec![ROLE_A.to_string()]);
        // B is no longer named but still reached through its role: one
        // mention still, a broad one now. The owner's is gone.
        let e = edit_message_told(&mut c, &a, &log.id, &m.id, &format!("nur noch {}", at_role(ROLE_A)), 3).unwrap();
        let mut want = vec![b.clone(), o.clone()];
        want.sort();
        assert_eq!(e.unmentioned, want);
        assert_eq!((head_of(&c, &b, &log.id), head_of(&c, &o, &log.id), head_of(&c, &x, &log.id)), ((0, 1), (0, 0), (0, 1)));
        // An edit adds nothing: not a name, not a role, not everyone.
        new_role(&c, ROLE_B, 0);
        give(&c, &o, ROLE_B);
        let e = edit_message_told(&mut c, &a, &log.id, &m.id, &format!("{} {} {} {} <@everyone>", at_role(ROLE_A), at(&b), at(&o), at_role(ROLE_B)), 4).unwrap();
        assert!(e.unmentioned.is_empty());
        assert_eq!(e.message.mentions, BroadMentions { everyone: false, roles: vec![ROLE_A.to_string()] }, "what the edit brought in is not honoured");
        assert_eq!((head_of(&c, &b, &log.id), head_of(&c, &o, &log.id), head_of(&c, &x, &log.id)), ((0, 1), (0, 0), (0, 1)));
        assert_eq!(the_message(&c, &o, &log.id, &m.id).mentions, e.message.mentions);
        // The role token goes: its mentions go, and it does not come back with a later edit.
        let e = edit_message_told(&mut c, &a, &log.id, &m.id, "ohne alles", 5).unwrap();
        let mut want = vec![b.clone(), x.clone()];
        want.sort();
        assert_eq!(e.unmentioned, want);
        assert!(e.message.mentions.is_empty());
        assert_eq!(count(&c, "mentions"), 0);
        let stored: Option<String> = c.query_row("SELECT mentions FROM messages WHERE id = ?1", params![m.id], |r| r.get(0)).unwrap();
        assert_eq!(stored, None);
        let e = edit_message_told(&mut c, &a, &log.id, &m.id, &text, 6).unwrap();
        assert!(e.unmentioned.is_empty() && e.message.mentions.is_empty());
        assert_eq!(count(&c, "mentions"), 0);
        // A mention that was read is not counted again by an edit either.
        let m2 = mention(&mut c, &a, &log.id, 2, &at(&b)).message;
        mentions_read(&mut c, &b, &log.id, m2.seq).unwrap();
        assert!(edit_message_told(&mut c, &a, &log.id, &m2.id, &format!("{} nochmal", at(&b)), 7).unwrap().unmentioned.is_empty());
        assert_eq!(head_of(&c, &b, &log.id), (0, 0));
    }

    #[test]
    fn a_deleted_message_mentions_nobody_any_more() {
        let (_d, mut c) = db();
        let (o, a, b, log, _funk) = access_world(&mut c);
        let m = mention(&mut c, &a, &log.id, 1, &format!("{} <@everyone>", at(&b))).message;
        let keep = mention(&mut c, &a, &log.id, 2, &at(&b)).message;
        assert_eq!((head_of(&c, &b, &log.id), head_of(&c, &o, &log.id)), ((2, 0), (0, 1)));
        let d = delete_message_told(&mut c, &a, &log.id, &m.id, 3).unwrap();
        let mut want = vec![b.clone(), o.clone()];
        want.sort();
        assert_eq!(d.unmentioned, want);
        assert!(d.message.mentions.is_empty());
        assert_eq!((head_of(&c, &b, &log.id), head_of(&c, &o, &log.id)), ((1, 0), (0, 0)));
        // Nothing of it is left: not the rows, not what was honoured.
        let rows: i64 = c.query_row("SELECT count(*) FROM mentions WHERE message_id = ?1", params![m.id], |r| r.get(0)).unwrap();
        assert_eq!(rows, 0);
        let stored: Option<String> = c.query_row("SELECT mentions FROM messages WHERE id = ?1", params![m.id], |r| r.get(0)).unwrap();
        assert_eq!(stored, None);
        assert!(the_message(&c, &b, &log.id, &m.id).mentions.is_empty());
        // The other message's mention stays until it is read.
        assert_eq!(mentions_read(&mut c, &b, &log.id, keep.seq).unwrap().direct, 0);
        // A moderator's deletion does the same.
        let m3 = mention(&mut c, &a, &log.id, 3, &at(&b)).message;
        assert_eq!(delete_message_told(&mut c, &o, &log.id, &m3.id, 4).unwrap().unmentioned, vec![b.clone()]);
        assert_eq!(count(&c, "mentions"), 0);
    }

    #[test]
    fn the_snapshot_shows_the_mentions_of_visible_channels_only() {
        let (_d, mut c) = db();
        let (o, a, b, log, funk) = access_world(&mut c);
        mention(&mut c, &o, &log.id, 1, &format!("{} {}", at(&a), at(&b)));
        mention(&mut c, &o, &funk.id, 2, &format!("{} <@everyone>", at(&a)));
        let mut both = vec![(log.id.clone(), 1, 0), (funk.id.clone(), 1, 0)];
        both.sort();
        assert_eq!(snapshot_heads(&c, &a), both);
        let mut of_b = vec![(log.id.clone(), 1, 0), (funk.id.clone(), 0, 1)];
        of_b.sort();
        assert_eq!(snapshot_heads(&c, &b), of_b);
        // "Log" is hidden from A: its mention there is not told ...
        set_access(&mut c, &o, &ch(&log.id), &only(&[], &[&b]), 3).unwrap();
        assert_eq!(snapshot_heads(&c, &a), vec![(funk.id.clone(), 1, 0)]);
        assert!(!serde_json::to_string(&snapshot(&c, &a, &|_| false).unwrap()).unwrap().contains(&log.id));
        // ... and it comes back, as it was, when A sees the channel again.
        set_access(&mut c, &o, &ch(&log.id), &Access::Inherit, 4).unwrap();
        assert_eq!(snapshot_heads(&c, &a), both);
        // Someone who is no member has none.
        assert!(snapshot(&c, "nobody", &|_| false).unwrap().mentions.is_empty());
    }

    fn claim_owner_for_test(c: &mut Connection, user_id: &str) {
        c.execute("INSERT INTO user_roles (user_id, role_id) VALUES (?1, 'owner')", params![user_id]).unwrap();
    }

    #[test]
    fn history_pages_backwards_and_reports_more() {
        let (_d, mut c) = db();
        let (a, _b, log, _funk) = text_world(&mut c);
        for n in 1..=120u32 {
            post_message(&mut c, &a.user_id, &log.id, &nonce(n), &format!("m{n}"), None, &[], n as i64).unwrap();
        }
        let seqs = |p: &[Message]| p.iter().map(|m| m.seq).collect::<Vec<_>>();
        let (p1, more) = history(&c, &a.user_id, &log.id, None, 50).unwrap();
        assert_eq!((seqs(&p1), more), ((71..=120).collect::<Vec<u64>>(), true));
        let (p2, more) = history(&c, &a.user_id, &log.id, Some(71), 50).unwrap();
        assert_eq!((seqs(&p2), more), ((21..=70).collect::<Vec<u64>>(), true));
        let (p3, more) = history(&c, &a.user_id, &log.id, Some(21), 50).unwrap();
        assert_eq!((seqs(&p3), more), ((1..=20).collect::<Vec<u64>>(), false));
        assert_eq!(history(&c, &a.user_id, &log.id, Some(1), 50).unwrap(), (vec![], false));
        assert_eq!(seqs(&history(&c, &a.user_id, &log.id, Some(u64::MAX), 3).unwrap().0), vec![118, 119, 120]);
        assert!(matches!(history(&c, &a.user_id, "nope", None, 50), Err(StoreError::NotFound)));
    }

    #[test]
    fn a_page_of_long_messages_is_cut_by_size_and_never_empty() {
        let (_d, mut c) = db();
        let (a, _b, log, _funk) = text_world(&mut c);
        // 4000 backslashes: two bytes each as JSON.
        let long = "\\".repeat(4000);
        for n in 1..=20u32 {
            post_message(&mut c, &a.user_id, &log.id, &nonce(n), &long, None, &[], n as i64).unwrap();
        }
        let (page, more) = history(&c, &a.user_id, &log.id, None, 50).unwrap();
        assert!(more);
        assert!(!page.is_empty() && page.len() < 20, "{} messages", page.len());
        assert_eq!(page.last().unwrap().seq, 20, "the newest are kept");
        let size = serde_json::to_string(&page).unwrap().len();
        assert!(size <= MAX_PAGE_BYTES + 1024, "{size} bytes");
        // One message larger than the budget still comes alone.
        assert_eq!(cut_page(page.clone(), 10).len(), 1);
        assert!(cut_page(Vec::new(), 10).is_empty());
    }

    #[test]
    fn a_reply_names_the_message_it_answers_and_follows_its_changes() {
        let (_d, mut c) = db();
        let (a, b, log, funk) = text_world(&mut c);
        let (first, _) = post_message(&mut c, &a.user_id, &log.id, &nonce(1), "Wer übernimmt\n die Wache?", None, &[], 1).unwrap();
        assert_eq!(first.reply, None);
        let (answer, new) = post_message(&mut c, &b.user_id, &log.id, &nonce(2), "ich", Some(&first.id), &[], 2).unwrap();
        assert!(new);
        let want = ReplyInfo { id: first.id.clone(), seq: 1, author: a.user_id.clone(), excerpt: Some("Wer übernimmt die Wache?".into()) };
        assert_eq!(answer.reply, Some(want.clone()));
        // A reply to a reply is a reply like any other.
        let (third, _) = post_message(&mut c, &a.user_id, &log.id, &nonce(3), "danke", Some(&answer.id), &[], 3).unwrap();
        assert_eq!(third.reply.as_ref().map(|r| (r.seq, r.excerpt.as_deref())), Some((2, Some("ich"))));
        // The history carries the same, and a repeated nonce returns it too.
        let (page, _) = history(&c, &a.user_id, &log.id, None, 50).unwrap();
        assert_eq!(page.iter().map(|m| m.reply.as_ref().map(|r| r.seq)).collect::<Vec<_>>(), vec![None, Some(1), Some(2)]);
        assert_eq!(post_message(&mut c, &b.user_id, &log.id, &nonce(2), "ich", Some(&first.id), &[], 9).unwrap().0, answer);
        // The answered message is edited: every later read quotes the new text.
        edit_message(&mut c, &a.user_id, &log.id, &first.id, "Wer übernimmt den Nordturm?", 4).unwrap();
        let (page, _) = history(&c, &a.user_id, &log.id, None, 50).unwrap();
        assert_eq!(page[1].reply.as_ref().unwrap().excerpt.as_deref(), Some("Wer übernimmt den Nordturm?"));
        // It is deleted: the reply stays, and quotes nothing of it any more.
        delete_message(&mut c, &a.user_id, &log.id, &first.id, 5).unwrap();
        let (page, _) = history(&c, &a.user_id, &log.id, None, 50).unwrap();
        assert_eq!(page[1].reply, Some(ReplyInfo { excerpt: None, ..want }));
        assert_eq!(page[1].text.as_deref(), Some("ich"));
        // What cannot be answered: a deleted message, an unknown one, one of another channel.
        assert!(matches!(post_message(&mut c, &b.user_id, &log.id, &nonce(4), "x", Some(&first.id), &[], 6), Err(StoreError::NotFound)));
        assert!(matches!(post_message(&mut c, &b.user_id, &log.id, &nonce(5), "x", Some("nope"), &[], 6), Err(StoreError::NotFound)));
        assert!(matches!(post_message(&mut c, &b.user_id, &funk.id, &nonce(6), "x", Some(&answer.id), &[], 6), Err(StoreError::NotFound)));
        // A long text is quoted as one short line.
        let (long, _) = post_message(&mut c, &a.user_id, &log.id, &nonce(7), &"wort ".repeat(100), None, &[], 7).unwrap();
        let (r, _) = post_message(&mut c, &b.user_id, &log.id, &nonce(8), "ok", Some(&long.id), &[], 8).unwrap();
        let ex = r.reply.unwrap().excerpt.unwrap();
        assert!(ex.chars().count() == singularity_protocol::MAX_EXCERPT_CHARS && ex.ends_with('…'));
    }

    const MB: u64 = 1024 * 1024;

    /// Announces a file and marks it stored, as an upload does.
    fn ready_file(c: &mut Connection, user: &str, channel: &str, name: &str, size: u64, image: Option<&str>) -> String {
        let id = file_begin(c, user, channel, name, size, 25 * MB, 100 * MB, 100).unwrap();
        file_stored(c, &id, image).unwrap();
        id
    }

    #[test]
    fn files_are_announced_stored_attached_and_read() {
        let (_d, mut c) = db();
        let (a, b, log, funk) = text_world(&mut c);
        let pic = ready_file(&mut c, &a.user_id, &log.id, "/tmp/../Bild.png", 2048, Some("image/png"));
        let doc = ready_file(&mut c, &a.user_id, &log.id, "Bericht.pdf", 9000, None);
        // A file alone is a message; the text may be empty then.
        let (m, _) = post_message(&mut c, &a.user_id, &log.id, &nonce(1), "  ", None, &[pic.clone(), doc.clone()], 1).unwrap();
        assert_eq!(m.text.as_deref(), Some(""));
        assert_eq!(
            m.files,
            vec![
                FileInfo { id: pic.clone(), name: "Bild.png".into(), size: 2048, image: Some("image/png".into()) },
                FileInfo { id: doc.clone(), name: "Bericht.pdf".into(), size: 9000, image: None },
            ]
        );
        // The history carries them, in the order they were named; a repeated nonce too.
        assert_eq!(history(&c, &b.user_id, &log.id, None, 50).unwrap().0[0].files, m.files);
        assert_eq!(post_message(&mut c, &a.user_id, &log.id, &nonce(1), "x", None, &[], 9).unwrap().0, m);
        // Whoever may read the channel may fetch them, as files of that channel only.
        assert!(file_for_download(&c, &b.user_id, &log.id, &pic).is_ok());
        assert!(matches!(file_for_download(&c, &b.user_id, &funk.id, &pic), Err(StoreError::NotFound)));
        assert!(matches!(file_for_download(&c, &b.user_id, &log.id, "nope"), Err(StoreError::NotFound)));
        set_member_perms(&c, 0);
        assert!(matches!(file_for_download(&c, &b.user_id, &log.id, &pic), Err(StoreError::Forbidden)));
        set_member_perms(&c, perm::MEMBER_DEFAULT);
        // Without files the text may not be empty; with them it may be edited away.
        assert!(matches!(post_message(&mut c, &a.user_id, &log.id, &nonce(2), " ", None, &[], 2), Err(StoreError::Invalid)));
        assert_eq!(edit_message(&mut c, &a.user_id, &log.id, &m.id, "", 3).unwrap().text.as_deref(), Some(""));
    }

    #[test]
    fn a_file_is_attached_once_by_its_uploader_in_its_channel() {
        let (_d, mut c) = db();
        let (a, b, log, funk) = text_world(&mut c);
        let f = ready_file(&mut c, &a.user_id, &log.id, "a.txt", 10, None);
        let pending = file_begin(&mut c, &a.user_id, &log.id, "b.txt", 10, MB, 10 * MB, 100).unwrap();
        // Another member's file, a file of another channel, one whose bytes never came, an unknown one.
        assert!(matches!(post_message(&mut c, &b.user_id, &log.id, &nonce(1), "x", None, std::slice::from_ref(&f), 1), Err(StoreError::NotFound)));
        assert!(matches!(post_message(&mut c, &a.user_id, &funk.id, &nonce(2), "x", None, std::slice::from_ref(&f), 1), Err(StoreError::NotFound)));
        assert!(matches!(post_message(&mut c, &a.user_id, &log.id, &nonce(3), "x", None, std::slice::from_ref(&pending), 1), Err(StoreError::NotFound)));
        assert!(matches!(post_message(&mut c, &a.user_id, &log.id, &nonce(4), "x", None, &["nope".into()], 1), Err(StoreError::NotFound)));
        assert!(matches!(post_message(&mut c, &a.user_id, &log.id, &nonce(5), "x", None, &[f.clone(), f.clone()], 1), Err(StoreError::Invalid)));
        assert_eq!(count(&c, "messages"), 0, "a refused attachment leaves no message behind");
        // Once, and then it belongs to that message.
        assert_eq!(post_message(&mut c, &a.user_id, &log.id, &nonce(6), "x", None, std::slice::from_ref(&f), 1).unwrap().0.files.len(), 1);
        assert!(matches!(post_message(&mut c, &a.user_id, &log.id, &nonce(7), "y", None, std::slice::from_ref(&f), 2), Err(StoreError::NotFound)));
        // More than ten files on one message are refused.
        let many: Vec<String> = (0..11).map(|i| ready_file(&mut c, &a.user_id, &log.id, &format!("f{i}"), 1, None)).collect();
        assert!(matches!(post_message(&mut c, &a.user_id, &log.id, &nonce(8), "x", None, &many, 3), Err(StoreError::Invalid)));
        assert_eq!(post_message(&mut c, &a.user_id, &log.id, &nonce(9), "x", None, &many[..10], 3).unwrap().0.files.len(), 10);
        // Without ATTACH: no announcement and no attachment.
        set_member_perms(&c, perm::SEE_CHANNEL | perm::WRITE);
        assert!(matches!(file_begin(&mut c, &a.user_id, &log.id, "c.txt", 1, MB, 10 * MB, 100), Err(StoreError::Forbidden)));
        assert!(matches!(post_message(&mut c, &a.user_id, &log.id, &nonce(10), "x", None, &many[10..], 4), Err(StoreError::Forbidden)));
    }

    #[test]
    fn upload_limits_are_enforced_when_the_file_is_announced() {
        let (_d, mut c) = db();
        let (a, b, log, _funk) = text_world(&mut c);
        let begin = |c: &mut Connection, who: &Member, name: &str, size: u64| file_begin(c, &who.user_id, &log.id, name, size, 10 * MB, 25 * MB, 100);
        assert!(matches!(begin(&mut c, &a, "x", 0), Err(StoreError::Invalid)));
        assert!(matches!(begin(&mut c, &a, "///", 5), Err(StoreError::Invalid)));
        assert!(matches!(begin(&mut c, &a, "x", 10 * MB + 1), Err(StoreError::Limit)));
        // 10 + 10 fit into 25, a third 10 does not, whoever asks; 5 still do.
        begin(&mut c, &a, "eins", 10 * MB).unwrap();
        begin(&mut c, &b, "zwei", 10 * MB).unwrap();
        assert!(matches!(begin(&mut c, &b, "drei", 10 * MB), Err(StoreError::Limit)));
        begin(&mut c, &b, "klein", 5 * MB).unwrap();
        assert!(matches!(begin(&mut c, &a, "noch eins", 1), Err(StoreError::Limit)));
        // A file is stored once; a second "stored" for it is refused.
        let (_d2, mut c2) = db();
        let (a2, _b2, log2, _f2) = text_world(&mut c2);
        let id = file_begin(&mut c2, &a2.user_id, &log2.id, "x", 1, MB, MB, 100).unwrap();
        file_stored(&mut c2, &id, None).unwrap();
        assert!(matches!(file_stored(&mut c2, &id, None), Err(StoreError::NotFound)));
        assert!(matches!(file_stored(&mut c2, "nope", None), Err(StoreError::NotFound)));
        // At most MAX_OPEN_UPLOADS unfinished ones per member.
        for i in 1..MAX_OPEN_UPLOADS {
            file_begin(&mut c2, &a2.user_id, &log2.id, &format!("f{i}"), 1, MB, 100 * MB, 100).unwrap();
        }
        assert!(matches!(file_begin(&mut c2, &a2.user_id, &log2.id, "zu viel", 1, MB, 100 * MB, 100), Err(StoreError::Limit)));
    }

    #[test]
    fn files_go_with_their_message_their_channel_and_when_nobody_attaches_them() {
        let (_d, mut c) = db();
        let (a, _b, log, funk) = text_world(&mut c);
        let kept = ready_file(&mut c, &a.user_id, &log.id, "bleibt", 1, None);
        let gone = ready_file(&mut c, &a.user_id, &log.id, "geht", 1, None);
        let in_funk = ready_file(&mut c, &a.user_id, &funk.id, "im Funk", 1, None);
        let never = ready_file(&mut c, &a.user_id, &log.id, "nie angehängt", 1, None);
        post_message(&mut c, &a.user_id, &log.id, &nonce(1), "x", None, std::slice::from_ref(&kept), 1).unwrap();
        let (m, _) = post_message(&mut c, &a.user_id, &log.id, &nonce(2), "y", None, std::slice::from_ref(&gone), 2).unwrap();
        post_message(&mut c, &a.user_id, &funk.id, &nonce(3), "z", None, std::slice::from_ref(&in_funk), 3).unwrap();
        let ids = |c: &mut Connection, older_than: i64| {
            let mut v: Vec<String> = sweep_files(c, older_than).unwrap().into_iter().collect();
            v.sort();
            v
        };
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        // Nothing is old enough yet (they were announced at second 100).
        assert_eq!(ids(&mut c, 100), sorted(vec![kept.clone(), gone.clone(), in_funk.clone(), never.clone()]));
        // The message is deleted: its file's row is gone at once, and it is no longer served.
        let d = delete_message(&mut c, &a.user_id, &log.id, &m.id, 4).unwrap();
        assert!(d.files.is_empty());
        assert!(matches!(file_for_download(&c, &a.user_id, &log.id, &gone), Err(StoreError::NotFound)));
        assert_eq!(ids(&mut c, 100), sorted(vec![kept.clone(), in_funk.clone(), never.clone()]));
        // The channel is deleted: its files' rows go with it.
        delete_channel(&mut c, &funk.id).unwrap();
        assert_eq!(ids(&mut c, 100), sorted(vec![kept.clone(), never.clone()]));
        // Later: what was never attached goes; what a message carries stays for good.
        assert_eq!(ids(&mut c, 101), vec![kept.clone()]);
        assert_eq!(ids(&mut c, i64::MAX), vec![kept]);
    }

    #[test]
    fn a_gif_message_carries_a_checked_reference_and_loses_it_when_deleted() {
        let (_d, mut c) = db();
        let (a, b, log, _funk) = text_world(&mut c);
        let gif = GifRef { provider: "klipy".into(), id: "42".into(), title: "Hallo".into(), url: "https://static.klipy.com/ii/ab/cd/x.webp".into(), width: 320, height: 240 };
        // A GIF alone is a message.
        let m = post_message_with(&mut c, &a.user_id, &log.id, &nonce(1), "", None, &[], Some(&gif), true, 1).unwrap().message;
        assert_eq!((m.text.as_deref(), m.gif.as_ref()), (Some(""), Some(&gif)));
        assert_eq!(history(&c, &b.user_id, &log.id, None, 50).unwrap().0[0].gif.as_ref(), Some(&gif));
        assert_eq!(post_message_with(&mut c, &a.user_id, &log.id, &nonce(1), "x", None, &[], None, true, 9).unwrap().message, m, "a repeated nonce");
        // A reference that does not point at the provider is refused.
        for bad in ["https://evil.example/x.gif", "http://static.klipy.com/x.gif", "https://static.klipy.com/x.gif?u=1", "javascript:alert(1)"] {
            let g = GifRef { url: bad.into(), ..gif.clone() };
            assert!(matches!(post_message_with(&mut c, &a.user_id, &log.id, &nonce(2), "", None, &[], Some(&g), true, 2), Err(StoreError::Invalid)), "{bad}");
        }
        // One that is stored damaged (or by an older rule) is not passed on.
        c.execute("UPDATE messages SET gif = ?1 WHERE id = ?2", params![r#"{"provider":"klipy","id":"1","title":"","url":"https://evil.example/x.gif","width":1,"height":1}"#, m.id]).unwrap();
        assert_eq!(history(&c, &b.user_id, &log.id, None, 50).unwrap().0[0].gif, None);
        c.execute("UPDATE messages SET gif = 'kein json' WHERE id = ?1", params![m.id]).unwrap();
        assert_eq!(history(&c, &b.user_id, &log.id, None, 50).unwrap().0[0].gif, None);
        // Deleted: the reference is gone from the database.
        let m2 = post_message_with(&mut c, &a.user_id, &log.id, &nonce(3), "mit Text", None, &[], Some(&gif), true, 3).unwrap().message;
        assert_eq!(delete_message(&mut c, &a.user_id, &log.id, &m2.id, 4).unwrap().gif, None);
        let left: i64 = c.query_row("SELECT count(*) FROM messages WHERE id = ?1 AND gif IS NOT NULL", params![m2.id], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn search_finds_text_the_member_may_read() {
        let (_d, mut c) = db();
        let (a, b, log, funk) = text_world(&mut c);
        let say = |c: &mut Connection, ch: &str, n: u32, text: &str| post_message(c, &a.user_id, ch, &nonce(n), text, None, &[], n as i64).unwrap().0;
        say(&mut c, &log.id, 1, "Die Wache am Nordturm ist ruhig");
        say(&mut c, &funk.id, 2, "ÄRGER an der wache Süd");
        let gone = say(&mut c, &log.id, 3, "Wache gelöscht");
        say(&mut c, &log.id, 4, "nichts dergleichen");
        delete_message(&mut c, &a.user_id, &log.id, &gone.id, 9).unwrap();
        let texts = |r: R<(Vec<Message>, bool)>| r.unwrap().0.into_iter().map(|m| m.text.unwrap()).collect::<Vec<_>>();
        // Case does not matter, also for umlauts; newest first; deleted text is not found.
        assert_eq!(texts(search(&c, &b.user_id, "wache", None, 50, 1000)), ["ÄRGER an der wache Süd", "Die Wache am Nordturm ist ruhig"]);
        assert_eq!(texts(search(&c, &b.user_id, " ärger ", None, 50, 1000)), ["ÄRGER an der wache Süd"]);
        assert_eq!(texts(search(&c, &b.user_id, "wache", Some(&log.id), 50, 1000)), ["Die Wache am Nordturm ist ruhig"]);
        assert!(texts(search(&c, &b.user_id, "gelöscht", None, 50, 1000)).is_empty());
        // A wildcard character is a character.
        assert!(texts(search(&c, &b.user_id, "%%", None, 50, 1000)).is_empty());
        // Queries that are refused; a channel that does not exist.
        assert!(matches!(search(&c, &b.user_id, "w", None, 50, 1000), Err(StoreError::Invalid)));
        assert!(matches!(search(&c, &b.user_id, "wache", Some("nope"), 50, 1000), Err(StoreError::NotFound)));
        // Rights: without JOIN the voice channel's chat is not searched, without sight nothing is.
        set_member_perms(&c, perm::SEE_CHANNEL);
        assert_eq!(texts(search(&c, &b.user_id, "wache", None, 50, 1000)), ["Die Wache am Nordturm ist ruhig"]);
        assert!(matches!(search(&c, &b.user_id, "wache", Some(&funk.id), 50, 1000), Err(StoreError::Forbidden)));
        set_member_perms(&c, 0);
        assert!(texts(search(&c, &b.user_id, "wache", None, 50, 1000)).is_empty());
    }

    #[test]
    fn search_says_when_there_is_more() {
        let (_d, mut c) = db();
        let (a, _b, log, _funk) = text_world(&mut c);
        for n in 1..=30u32 {
            post_message(&mut c, &a.user_id, &log.id, &nonce(n), &format!("treffer {n}"), None, &[], n as i64).unwrap();
        }
        let (found, more) = search(&c, &a.user_id, "treffer", None, 10, 1000).unwrap();
        assert_eq!((found.len(), more), (10, true));
        assert_eq!(found[0].text.as_deref(), Some("treffer 30"));
        let (found, more) = search(&c, &a.user_id, "treffer", None, 50, 1000).unwrap();
        assert_eq!((found.len(), more), (30, false));
        // Only the newest messages are looked at; the answer says that older ones were not.
        let (found, more) = search(&c, &a.user_id, "treffer 1", None, 50, 5).unwrap();
        assert_eq!((found.len(), more), (0, true));
    }

    #[test]
    fn previews_are_stored_with_the_message_and_go_with_its_links() {
        let (_d, mut c) = db();
        let (a, b, log, _funk) = text_world(&mut c);
        let (m, _) = post_message(&mut c, &a.user_id, &log.id, &nonce(1), "siehe https://a.example/x und https://b.example", None, &[], 1).unwrap();
        assert!(m.previews.is_empty());
        let urls = vec!["https://a.example/x".to_string(), "https://b.example".to_string()];
        let new = |url: &str, image: Option<&str>| NewPreview {
            url: url.into(),
            site: Some("Seite".into()),
            title: Some("Titel".into()),
            description: None,
            image: image.map(|id| (id.to_string(), 900, "image/png".to_string())),
        };
        let stored = set_previews(&mut c, &log.id, &m.id, &urls, vec![new(&urls[0], Some("bild-1")), new(&urls[1], None)], 50).unwrap();
        assert_eq!(stored.previews.len(), 2);
        assert_eq!(stored.previews[0], LinkPreview { url: urls[0].clone(), site: Some("Seite".into()), title: Some("Titel".into()), description: None, image: Some("bild-1".into()) });
        assert_eq!(stored.previews[1].image, None);
        assert!(stored.files.is_empty(), "a preview's picture is no attachment");
        // The history carries them; the picture is fetched like a file of the channel and counts for storage.
        assert_eq!(history(&c, &b.user_id, &log.id, None, 50).unwrap().0[0].previews, stored.previews);
        assert!(file_for_download(&c, &b.user_id, &log.id, "bild-1").is_ok());
        assert_eq!(files_total(&c).unwrap(), 900);
        // It is not swept as an unattached upload.
        assert!(sweep_files(&mut c, i64::MAX).unwrap().contains("bild-1"));
        // A fetch for an older text is refused and changes nothing.
        assert!(matches!(set_previews(&mut c, &log.id, &m.id, &urls[..1], vec![new(&urls[0], Some("bild-2"))], 51), Err(StoreError::NotFound)));
        assert!(matches!(set_previews(&mut c, &log.id, "nope", &urls, vec![], 51), Err(StoreError::NotFound)));
        assert_eq!(history(&c, &b.user_id, &log.id, None, 50).unwrap().0[0].previews.len(), 2);
        // The text is edited: its previews and their picture are gone at once.
        let edited = edit_message(&mut c, &a.user_id, &log.id, &m.id, "jetzt nur https://b.example", 2).unwrap();
        assert!(edited.previews.is_empty());
        assert!(matches!(file_for_download(&c, &b.user_id, &log.id, "bild-1"), Err(StoreError::NotFound)));
        assert!(!sweep_files(&mut c, 0).unwrap().contains("bild-1"));
        // New previews for the new text; then the message is deleted and everything goes.
        let again = set_previews(&mut c, &log.id, &m.id, &urls[1..], vec![new(&urls[1], Some("bild-3"))], 52).unwrap();
        assert_eq!(again.previews.len(), 1);
        let d = delete_message(&mut c, &a.user_id, &log.id, &m.id, 3).unwrap();
        assert!(d.previews.is_empty());
        assert_eq!((count(&c, "previews"), count(&c, "files")), (0, 0));
        assert!(matches!(set_previews(&mut c, &log.id, &m.id, &urls[1..], vec![], 53), Err(StoreError::NotFound)));
    }

    #[test]
    fn deleting_a_channel_deletes_its_messages() {
        let (_d, mut c) = db();
        let (a, _b, log, funk) = text_world(&mut c);
        let (m, _) = post_message(&mut c, &a.user_id, &log.id, &nonce(1), "x", None, &[], 1).unwrap();
        edit_message(&mut c, &a.user_id, &log.id, &m.id, "y", 2).unwrap();
        post_message(&mut c, &a.user_id, &funk.id, &nonce(2), "z", None, &[], 3).unwrap();
        delete_channel(&mut c, &log.id).unwrap();
        assert_eq!((count(&c, "messages"), count(&c, "message_events")), (1, 0));
        assert_eq!(text_heads(&c).unwrap(), vec![TextHead { channel_id: funk.id, last_seq: 1 }]);
    }

    // --- visibility ---

    fn only(roles: &[&str], users: &[&str]) -> Access {
        Access::Only { roles: roles.iter().map(|s| s.to_string()).collect(), users: users.iter().map(|s| s.to_string()).collect() }
    }
    fn ch(id: &str) -> AccessTarget {
        AccessTarget::Channel { id: id.to_string() }
    }
    fn cat(id: &str) -> AccessTarget {
        AccessTarget::Category { id: id.to_string() }
    }
    fn new_role(c: &Connection, id: &str, perms: u64) {
        c.execute("INSERT INTO roles (id, name, perms, builtin, rank) VALUES (?1, ?1, ?2, 0, 10)", params![id, perms as i64]).unwrap();
    }
    fn give(c: &Connection, user: &str, role: &str) {
        c.execute("INSERT INTO user_roles (user_id, role_id) VALUES (?1, ?2)", params![user, role]).unwrap();
    }

    /// An owner, two members, the text channel "Log" and the voice channel "Funk".
    fn access_world(c: &mut Connection) -> (String, String, String, Channel, Channel) {
        let (a, b, log, funk) = text_world(c);
        let o = user(c, "O").user_id;
        claim_owner_for_test(c, &o);
        (o, a.user_id, b.user_id, log, funk)
    }

    #[test]
    fn access_is_stored_read_and_checked() {
        let (_d, mut c) = db();
        let (o, a, b, log, _funk) = access_world(&mut c);
        let k = log.category_id.clone();
        new_role(&c, "r1", 0);
        // What exists is open: a category for everyone, a channel like its category.
        assert_eq!(access_of(&c, &cat(&k)).unwrap(), Access::Everyone);
        assert_eq!(access_of(&c, &ch(&log.id)).unwrap(), Access::Inherit);
        // Only who manages channels sets and reads it; the answer says nothing about the target.
        assert!(matches!(set_access(&mut c, &a, &ch(&log.id), &Access::Everyone, 1), Err(StoreError::Forbidden)));
        assert!(matches!(set_access(&mut c, &a, &ch("nope"), &Access::Everyone, 1), Err(StoreError::Forbidden)));
        assert!(matches!(get_access(&c, &a, &ch(&log.id)), Err(StoreError::Forbidden)));
        assert!(matches!(get_access(&c, &a, &ch("nope")), Err(StoreError::Forbidden)));
        // Stored sorted, each id once.
        set_access(&mut c, &o, &ch(&log.id), &only(&["r1", "member", "r1"], &[&b, &a, &b]), 5).unwrap();
        let mut users = vec![a.clone(), b.clone()];
        users.sort();
        assert_eq!(get_access(&c, &o, &ch(&log.id)).unwrap(), Access::Only { roles: vec!["member".into(), "r1".into()], users });
        assert!(channel(&c, &log.id).unwrap().restricted);
        // Replaced whole, not merged.
        set_access(&mut c, &o, &ch(&log.id), &only(&[], &[&a]), 6).unwrap();
        assert_eq!(access_of(&c, &ch(&log.id)).unwrap(), only(&[], &[&a]));
        assert_eq!((count(&c, "access_roles"), count(&c, "access_users")), (0, 1));
        set_access(&mut c, &o, &cat(&k), &only(&["r1"], &[]), 7).unwrap();
        assert_eq!(access_of(&c, &cat(&k)).unwrap(), only(&["r1"], &[]));
        set_access(&mut c, &o, &ch(&log.id), &Access::Inherit, 8).unwrap();
        assert_eq!((access_of(&c, &ch(&log.id)).unwrap(), count(&c, "access_users")), (Access::Inherit, 0));
        assert!(channel(&c, &log.id).unwrap().restricted, "it follows its restricted category");
        set_access(&mut c, &o, &ch(&log.id), &Access::Everyone, 9).unwrap();
        assert!(!channel(&c, &log.id).unwrap().restricted, "its own access counts");
        // Refusals change nothing.
        assert!(matches!(set_access(&mut c, &o, &cat(&k), &Access::Inherit, 9), Err(StoreError::Invalid)));
        assert!(matches!(set_access(&mut c, &o, &cat("nope"), &Access::Everyone, 9), Err(StoreError::NotFound)));
        assert!(matches!(set_access(&mut c, &o, &ch("nope"), &Access::Everyone, 9), Err(StoreError::NotFound)));
        assert!(matches!(set_access(&mut c, &o, &ch(&log.id), &only(&["nope"], &[]), 9), Err(StoreError::NotFound)));
        assert!(matches!(set_access(&mut c, &o, &ch(&log.id), &only(&[], &["nobody"]), 9), Err(StoreError::NotFound)));
        let many: Vec<String> = (0..=MAX_ACCESS_USERS).map(|i| format!("u{i}")).collect();
        assert!(matches!(set_access(&mut c, &o, &ch(&log.id), &Access::Only { roles: vec![], users: many }, 9), Err(StoreError::Limit)));
        let many: Vec<String> = (0..=MAX_ROLES).map(|i| format!("r{i}")).collect();
        assert!(matches!(set_access(&mut c, &o, &ch(&log.id), &Access::Only { roles: many, users: vec![] }, 9), Err(StoreError::Limit)));
        assert_eq!(access_of(&c, &ch(&log.id)).unwrap(), Access::Everyone);
        assert_eq!(access_of(&c, &cat(&k)).unwrap(), only(&["r1"], &[]));
        assert!(matches!(access_of(&c, &ch("nope")), Err(StoreError::NotFound)));
        // The log counts and names nobody.
        let lines: Vec<(String, String, String)> = audit_log(&c, &o).unwrap().into_iter().filter(|e| e.action == "access").map(|e| (e.action, e.target, e.detail)).collect();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[4], ("access".into(), "Log".into(), "nur (Rollen: 2, Mitglieder: 2)".into()));
        assert_eq!(lines[2].1, "K");
        assert_eq!((lines[1].2.as_str(), lines[0].2.as_str()), ("wie die Kategorie", "alle"));
    }

    #[test]
    fn someone_who_left_cannot_be_listed_and_leaves_every_list() {
        let (_d, mut c) = db();
        let (o, a, b, log, funk) = access_world(&mut c);
        let x = user(&mut c, "X").user_id;
        claim_owner_for_test(&mut c, &x);
        set_access(&mut c, &o, &ch(&log.id), &only(&[], &[&a, &b]), 1).unwrap();
        set_access(&mut c, &o, &cat(&log.category_id), &only(&[], &[&a, &b]), 1).unwrap();
        set_access(&mut c, &o, &ch(&funk.id), &only(&[], &[&b]), 1).unwrap();
        leave(&mut c, &a, 2).unwrap();
        assert_eq!(access_of(&c, &ch(&log.id)).unwrap(), only(&[], &[&b]));
        assert_eq!(access_of(&c, &cat(&log.category_id)).unwrap(), only(&[], &[&b]));
        remove_member(&mut c, &o, &b, false, None, "", 3).unwrap();
        assert_eq!(count(&c, "access_users"), 0);
        // The channel stays restricted: nobody is listed, only managers see it.
        assert_eq!(access_of(&c, &ch(&funk.id)).unwrap(), only(&[], &[]));
        assert!(matches!(set_access(&mut c, &o, &ch(&log.id), &only(&[], &[&a]), 4), Err(StoreError::NotFound)));
        // A deleted role leaves its lists too.
        new_role(&c, "r1", 0);
        set_access(&mut c, &o, &ch(&log.id), &only(&["r1"], &[]), 5).unwrap();
        c.execute("UPDATE roles SET rank = 1 WHERE id = 'r1'", []).unwrap();
        delete_role(&mut c, &o, "r1", 6).unwrap();
        assert_eq!(access_of(&c, &ch(&log.id)).unwrap(), only(&[], &[]));
        // And the lists go with the channel and the category.
        set_access(&mut c, &o, &ch(&log.id), &only(&["member"], &[&x]), 7).unwrap();
        delete_channel(&mut c, &log.id).unwrap();
        delete_channel(&mut c, &funk.id).unwrap();
        set_access(&mut c, &o, &cat(&log.category_id), &only(&["member"], &[&x]), 8).unwrap();
        delete_category(&mut c, &log.category_id).unwrap();
        assert_eq!((count(&c, "access_roles"), count(&c, "access_users")), (0, 0));
    }

    #[test]
    fn a_channel_is_created_with_its_access_or_not_at_all() {
        let (_d, mut c) = db();
        let (_o, a, _b, log, _funk) = access_world(&mut c);
        let k = log.category_id.clone();
        let made = create_channel_with(&mut c, &k, ChannelKind::Text, "Geheim", &only(&["member"], &[&a])).unwrap();
        assert!(made.restricted);
        assert_eq!(access_of(&c, &ch(&made.id)).unwrap(), only(&["member"], &[&a]));
        assert!(!create_channel_with(&mut c, &k, ChannelKind::Text, "Offen", &Access::Everyone).unwrap().restricted);
        assert!(!create_channel(&mut c, &k, ChannelKind::Text, "Wie K").unwrap().restricted);
        let before = count(&c, "channels");
        assert!(matches!(create_channel_with(&mut c, &k, ChannelKind::Text, "X", &only(&["nope"], &[])), Err(StoreError::NotFound)));
        assert!(matches!(create_channel_with(&mut c, &k, ChannelKind::Text, "X", &only(&[], &["nobody"])), Err(StoreError::NotFound)));
        assert_eq!(count(&c, "channels"), before, "a refused access leaves no channel behind");
    }

    #[test]
    fn the_snapshot_holds_only_what_the_member_sees() {
        let (_d, mut c) = db();
        let (o, a, b, log, funk) = access_world(&mut c);
        let k2 = create_category(&mut c, "Privat").unwrap();
        let secret = create_channel(&mut c, &k2.id, ChannelKind::Text, "Geheim").unwrap();
        post_message(&mut c, &o, &secret.id, &nonce(1), "x", None, &[], 1).unwrap();
        post_message(&mut c, &o, &log.id, &nonce(2), "x", None, &[], 1).unwrap();
        set_access(&mut c, &o, &cat(&k2.id), &only(&[], &[&a]), 1).unwrap();
        set_access(&mut c, &o, &ch(&funk.id), &only(&[], &[&b]), 1).unwrap();
        let ids = |s: &Snapshot| {
            let mut v: Vec<String> = s.categories.iter().map(|k| k.name.clone()).chain(s.channels.iter().map(|c| c.name.clone())).collect();
            v.sort();
            v
        };
        let heads = |s: &Snapshot| s.text_heads.iter().map(|h| h.channel_id.clone()).collect::<Vec<_>>();
        let sa = snapshot(&c, &a, &|_| false).unwrap();
        assert_eq!(ids(&sa), ["Geheim", "K", "Log", "Privat"]);
        assert!(sa.channels.iter().find(|c| c.name == "Geheim").unwrap().restricted);
        assert!(sa.categories.iter().find(|c| c.name == "Privat").unwrap().restricted);
        assert!(!sa.channels.iter().find(|c| c.name == "Log").unwrap().restricted);
        let mut want = vec![log.id.clone(), secret.id.clone()];
        want.sort();
        assert_eq!(heads(&sa), want);
        let sb = snapshot(&c, &b, &|_| false).unwrap();
        assert_eq!(ids(&sb), ["Funk", "K", "Log"]);
        assert_eq!(heads(&sb), vec![log.id.clone()], "no head of a channel it does not see");
        assert!(sb.channels.iter().find(|c| c.name == "Funk").unwrap().restricted);
        // Who manages channels sees everything; the members are the same for all.
        let so = snapshot(&c, &o, &|_| false).unwrap();
        assert_eq!(ids(&so), ["Funk", "Geheim", "K", "Log", "Privat"]);
        assert_eq!((sa.members.len(), sb.members.len(), so.members.len()), (3, 3, 3));
        assert_eq!(sa.roles, so.roles);
        // A category is shown for the one channel in it that is seen.
        set_access(&mut c, &o, &ch(&secret.id), &Access::Everyone, 2).unwrap();
        assert_eq!(ids(&snapshot(&c, &b, &|_| false).unwrap()), ["Funk", "Geheim", "K", "Log", "Privat"]);
        // Someone who is no member sees nothing.
        let none = snapshot(&c, "nobody", &|_| false).unwrap();
        assert!(none.categories.is_empty() && none.channels.is_empty() && none.text_heads.is_empty());
    }

    #[test]
    fn the_whole_view_and_the_view_of_one_member_agree() {
        let (_d, mut c) = db();
        let (o, a, b, log, funk) = access_world(&mut c);
        new_role(&c, "r1", 0);
        new_role(&c, "mgr", perm::MANAGE_CHANNELS);
        let m = user(&mut c, "M").user_id;
        give(&c, &m, "mgr");
        give(&c, &a, "r1");
        let k2 = create_category(&mut c, "P").unwrap();
        let x = create_channel_with(&mut c, &k2.id, ChannelKind::Text, "x", &Access::Inherit).unwrap();
        let y = create_channel_with(&mut c, &k2.id, ChannelKind::Voice, "y", &Access::Everyone).unwrap();
        set_access(&mut c, &o, &cat(&k2.id), &only(&["r1"], &[]), 1).unwrap();
        set_access(&mut c, &o, &ch(&funk.id), &only(&[], &[&b]), 1).unwrap();
        let gone = user(&mut c, "G").user_id;
        leave(&mut c, &gone, 2).unwrap();
        let all = visibility(&c).unwrap();
        for u in [&o, &a, &b, &m, &gone, &"nobody".to_string()] {
            for id in [&log.id, &funk.id, &x.id, &y.id, &"nope".to_string()] {
                assert_eq!(sees_channel(&c, u, id).unwrap(), all.sees_channel(u, id), "{u} {id}");
                assert_eq!(seen_channel(&c, u, id).is_ok(), all.sees_channel(u, id));
            }
        }
        assert!(all.sees_channel(&a, &x.id) && !all.sees_channel(&b, &x.id) && all.sees_channel(&b, &y.id));
        assert!(all.sees_channel(&m, &funk.id), "a manager sees everything");
        assert!(!all.knows(&gone) && !all.sees_channel(&gone, &log.id), "who left sees nothing");
        assert!(matches!(seen_channel(&c, &a, &funk.id), Err(StoreError::NotFound)));
        assert!(matches!(seen_channel(&c, &a, "nope"), Err(StoreError::NotFound)));
    }

    #[test]
    fn text_of_a_channel_one_does_not_see_is_not_found() {
        let (_d, mut c) = db();
        let (o, a, b, log, funk) = access_world(&mut c);
        const MB: u64 = 1024 * 1024;
        let pic = ready_file(&mut c, &a, &log.id, "Bild.png", 2048, Some("image/png"));
        let (m, _) = post_message(&mut c, &a, &log.id, &nonce(1), "geheime Wache", None, std::slice::from_ref(&pic), 1).unwrap();
        post_message(&mut c, &a, &funk.id, &nonce(2), "offene Wache", None, &[], 2).unwrap();
        assert_eq!(text_readers(&c, &log.id).unwrap().len(), 3);
        // From now on only B (and the owner, who manages channels) sees "Log".
        set_access(&mut c, &o, &ch(&log.id), &only(&[], &[&b]), 3).unwrap();
        let mut readers = vec![b.clone(), o.clone()];
        readers.sort();
        assert_eq!(text_readers(&c, &log.id).unwrap(), readers);
        // Every way in answers as for a channel that does not exist ...
        let unknown = "00000000-0000-4000-8000-000000000000";
        for id in [log.id.as_str(), unknown] {
            assert!(matches!(may_text(&c, &a, id, false), Err(StoreError::NotFound)));
            assert!(matches!(history(&c, &a, id, None, 50), Err(StoreError::NotFound)));
            assert!(matches!(post_message(&mut c, &a, id, &nonce(9), "x", None, &[], 4), Err(StoreError::NotFound)));
            assert!(matches!(edit_message(&mut c, &a, id, &m.id, "y", 4), Err(StoreError::NotFound)));
            assert!(matches!(delete_message(&mut c, &a, id, &m.id, 4), Err(StoreError::NotFound)));
            assert!(matches!(search(&c, &a, "wache", Some(id), 50, 1000), Err(StoreError::NotFound)));
            assert!(matches!(file_begin(&mut c, &a, id, "x.txt", 1, MB, MB, 4), Err(StoreError::NotFound)));
            assert!(matches!(file_for_download(&c, &a, id, &pic), Err(StoreError::NotFound)));
        }
        // ... the author's own message included, and a repeated nonce too.
        assert!(matches!(post_message(&mut c, &a, &log.id, &nonce(1), "geheime Wache", None, &[], 4), Err(StoreError::NotFound)));
        // The search over everything leaves the channel out.
        let texts = |r: R<(Vec<Message>, bool)>| r.unwrap().0.into_iter().map(|m| m.text.unwrap()).collect::<Vec<_>>();
        assert_eq!(texts(search(&c, &a, "wache", None, 50, 1000)), ["offene Wache"]);
        assert_eq!(texts(search(&c, &b, "wache", None, 50, 1000)), ["offene Wache", "geheime Wache"]);
        // Nothing was changed by the refused commands.
        assert_eq!(history(&c, &b, &log.id, None, 50).unwrap().0[0].text.as_deref(), Some("geheime Wache"));
        assert!(file_for_download(&c, &b, &log.id, &pic).is_ok());
        // A manager moderates in any channel.
        assert!(delete_message(&mut c, &o, &log.id, &m.id, 5).is_ok());
        // Access back: everything as before.
        set_access(&mut c, &o, &ch(&log.id), &Access::Inherit, 6).unwrap();
        assert!(history(&c, &a, &log.id, None, 50).is_ok());
        assert_eq!(text_readers(&c, &log.id).unwrap().len(), 3);
        // Rights still count beside visibility.
        set_member_perms(&c, 0);
        assert!(matches!(history(&c, &a, &log.id, None, 50), Err(StoreError::Forbidden)));
        assert_eq!(text_readers(&c, &log.id).unwrap(), vec![o.clone()]);
    }

    #[test]
    fn a_member_is_moved_only_where_both_see() {
        let (_d, mut c) = db();
        let (o, a, b, _log, funk) = access_world(&mut c);
        // A moderator that does not manage channels.
        let m = user(&mut c, "M").user_id;
        give(&c, &m, "moderator");
        let k = funk.category_id.clone();
        let hidden = create_channel_with(&mut c, &k, ChannelKind::Voice, "Stab", &only(&[], &[&b])).unwrap();
        // The moderator does not see it: as if it did not exist.
        assert!(matches!(voice_move(&mut c, &m, &a, &hidden.id, 1), Err(StoreError::NotFound)));
        assert!(matches!(voice_move(&mut c, &m, &a, "nope", 1), Err(StoreError::NotFound)));
        // The owner sees it, the moved member does not.
        assert!(matches!(voice_move(&mut c, &o, &a, &hidden.id, 1), Err(StoreError::Forbidden)));
        voice_move(&mut c, &o, &b, &hidden.id, 1).unwrap();
        voice_move(&mut c, &m, &a, &funk.id, 1).unwrap();
        let before = audit_log(&c, &o).unwrap().len();
        assert!(matches!(voice_move(&mut c, &o, &a, &hidden.id, 2), Err(StoreError::Forbidden)));
        assert_eq!(audit_log(&c, &o).unwrap().len(), before, "a refused move is not logged");
    }

    // --- onboarding ---

    /// A role a member may give itself once it is marked: rank 0, harmless rights.
    fn free_role(c: &Connection, id: &str) {
        c.execute("INSERT INTO roles (id, name, perms, builtin, rank) VALUES (?1, ?1, ?2, 0, 0)", params![id, (perm::SEE_CHANNEL | perm::JOIN) as i64]).unwrap();
    }
    fn marked(c: &mut Connection, owner: &str, id: &str) {
        free_role(c, id);
        set_role_self_assign(c, owner, id, true, 1).unwrap();
    }
    fn ad(id: Option<&str>, title: &str, roles: &[&str]) -> AnswerDraft {
        AnswerDraft { id: id.map(String::from), title: title.into(), hint: String::new(), roles: roles.iter().map(|s| s.to_string()).collect() }
    }
    fn qd(id: Option<&str>, title: &str, multi: bool, answers: Vec<AnswerDraft>) -> QuestionDraft {
        QuestionDraft { id: id.map(String::from), title: title.into(), hint: String::new(), multi, at_join: true, required: false, answers }
    }
    /// The id of the answer titled `title`.
    fn answer_id(c: &Connection, title: &str) -> String {
        questions(c).unwrap().1.into_iter().flat_map(|q| q.answers).find(|a| a.title == title).unwrap().id
    }
    fn question_id(c: &Connection, title: &str) -> String {
        questions(c).unwrap().1.into_iter().find(|q| q.title == title).unwrap().id
    }
    fn roles_of(c: &Connection, user: &str) -> Vec<String> {
        member(c, user).unwrap().roles
    }
    fn rank_role(c: &Connection, id: &str, perms: u64, rank: u32) {
        c.execute("INSERT INTO roles (id, name, perms, builtin, rank) VALUES (?1, ?1, ?2, 0, ?3)", params![id, perms as i64, rank as i64]).unwrap();
    }
    fn actions(c: &Connection, owner: &str) -> Vec<(String, String, String)> {
        audit_log(c, owner).unwrap().into_iter().rev().map(|e| (e.action, e.target, e.detail)).collect()
    }

    #[test]
    fn marking_needs_the_right_and_the_rank_and_a_harmless_role() {
        let (_d, mut c) = db();
        let (o, a, _b, _log, _funk) = access_world(&mut c);
        free_role(&c, "games");
        // A member may not, nor may who manages roles without the new right.
        assert!(matches!(set_role_self_assign(&mut c, &a, "games", true, 1), Err(StoreError::Forbidden)));
        let m = user(&mut c, "M").user_id;
        rank_role(&c, "roler", perm::MANAGE_ROLES, 600);
        give(&c, &m, "roler");
        assert!(matches!(set_role_self_assign(&mut c, &m, "games", true, 1), Err(StoreError::Forbidden)));
        // The new right needs a rank above the role's.
        let x = user(&mut c, "X").user_id;
        rank_role(&c, "onb", perm::MANAGE_ONBOARDING, 0);
        give(&c, &x, "onb");
        assert!(matches!(set_role_self_assign(&mut c, &x, "games", true, 1), Err(StoreError::Forbidden)));
        c.execute("UPDATE roles SET rank = 50 WHERE id = 'onb'", []).unwrap();
        assert!(set_role_self_assign(&mut c, &x, "games", true, 1).unwrap().self_assign);
        assert!(set_role_self_assign(&mut c, &x, "games", false, 2).map(|r| !r.self_assign).unwrap());
        // What may_self_assign refuses is refused, by anyone.
        assert!(matches!(set_role_self_assign(&mut c, &o, ROLE_MEMBER, true, 3), Err(StoreError::Invalid)), "built in");
        assert!(matches!(set_role_self_assign(&mut c, &o, "moderator", true, 3), Err(StoreError::Invalid)), "built in");
        rank_role(&c, "ranked", perm::SEE_CHANNEL, 1);
        assert!(matches!(set_role_self_assign(&mut c, &o, "ranked", true, 3), Err(StoreError::Invalid)), "rank 1");
        for (i, bit) in [perm::KICK_MEMBERS, perm::MANAGE_CHANNELS, perm::MANAGE_ROLES, perm::MENTION_ROLES, perm::VIEW_AUDIT, perm::MANAGE_ONBOARDING].into_iter().enumerate() {
            let id = format!("bad{i}");
            rank_role(&c, &id, perm::SEE_CHANNEL | bit, 0);
            assert!(matches!(set_role_self_assign(&mut c, &o, &id, true, 3), Err(StoreError::Invalid)), "right {bit}");
        }
        assert!(matches!(set_role_self_assign(&mut c, &o, ROLE_OWNER, true, 3), Err(StoreError::Forbidden)));
        assert!(matches!(set_role_self_assign(&mut c, &o, "nope", true, 3), Err(StoreError::NotFound)));
        // The owner marks; the snapshot shows it; the log has a line per change.
        set_role_self_assign(&mut c, &o, "games", true, 4).unwrap();
        set_role_self_assign(&mut c, &o, "games", true, 5).unwrap();
        let snap = snapshot(&c, &a, &|_| false).unwrap();
        assert!(snap.roles.iter().find(|r| r.id == "games").unwrap().self_assign);
        assert!(snap.roles.iter().filter(|r| r.id != "games").all(|r| !r.self_assign));
        let lines: Vec<_> = actions(&c, &o).into_iter().filter(|l| l.0.starts_with("role-self-assign")).collect();
        assert_eq!(
            lines,
            vec![
                ("role-self-assign".to_string(), "games".to_string(), String::new()),
                ("role-self-assign-off".to_string(), "games".to_string(), String::new()),
                ("role-self-assign".to_string(), "games".to_string(), String::new()),
            ]
        );
        // A new role starts unmarked.
        assert!(!create_role(&mut c, &o, "Neu", 0, 0, 6).unwrap().self_assign);
    }

    #[test]
    fn a_marked_role_cannot_be_edited_out_of_the_allowed_range() {
        let (_d, mut c) = db();
        let (o, _a, _b, _log, _funk) = access_world(&mut c);
        marked(&mut c, &o, "games");
        assert!(matches!(update_role(&mut c, &o, "games", "games", perm::SEE_CHANNEL, 1, 2), Err(StoreError::Invalid)));
        assert!(matches!(update_role(&mut c, &o, "games", "games", perm::SEE_CHANNEL | perm::KICK_MEMBERS, 0, 2), Err(StoreError::Invalid)));
        assert!(matches!(update_role(&mut c, &o, "games", "games", perm::MANAGE_ONBOARDING, 0, 2), Err(StoreError::Invalid)));
        // Inside the allowed range it changes as before and keeps its mark.
        let r = update_role(&mut c, &o, "games", "Spiele", perm::SPEAK | perm::WRITE, 0, 3).unwrap();
        assert_eq!((r.name.as_str(), r.perms, r.rank, r.self_assign), ("Spiele", perm::SPEAK | perm::WRITE, 0, true));
        // Without the mark anything the actor may do is possible again.
        set_role_self_assign(&mut c, &o, "games", false, 4).unwrap();
        assert_eq!(update_role(&mut c, &o, "games", "Spiele", perm::KICK_MEMBERS, 5, 5).unwrap().rank, 5);
    }

    #[test]
    fn questions_are_replaced_whole_and_checked() {
        let (_d, mut c) = db();
        let (o, a, _b, log, _funk) = access_world(&mut c);
        marked(&mut c, &o, "g1");
        marked(&mut c, &o, "g2");
        free_role(&c, "plain");
        assert_eq!(questions(&c).unwrap(), (0, vec![]));
        // No start channel set: the first text channel the member sees.
        assert_eq!(snapshot(&c, &a, &|_| false).unwrap().onboarding, OnboardingInfo { questions_rev: 0, has_questions: false, rules_version: None, start_channel: Some(log.id.clone()) });
        let draft = || vec![qd(None, "Spiel", false, vec![ad(None, "WoW", &["g1"]), ad(None, "EVE", &["g2", "g1"])]), qd(None, "Zeit", true, vec![ad(None, "Abends", &[])])];
        // Only with the right, and only from the stored revision.
        assert!(matches!(set_questions(&mut c, &a, 0, &draft(), 1), Err(StoreError::Forbidden)));
        assert!(matches!(set_questions(&mut c, &o, 1, &draft(), 1), Err(StoreError::Stale)));
        assert_eq!(StoreError::Stale.code(), singularity_protocol::ERR_STALE);
        let (rev, changed, _) = set_questions(&mut c, &o, 0, &draft(), 1).unwrap();
        assert_eq!((rev, changed), (1, vec![]));
        let (rev, qs) = questions(&c).unwrap();
        assert_eq!(rev, 1);
        type Shape = Vec<(String, Vec<(String, Vec<String>)>)>;
        let titles: Shape =
            qs.iter().map(|q| (q.title.clone(), q.answers.iter().map(|a| (a.title.clone(), a.roles.clone())).collect())).collect();
        assert_eq!(
            titles,
            vec![
                ("Spiel".to_string(), vec![("WoW".to_string(), vec!["g1".to_string()]), ("EVE".to_string(), vec!["g1".to_string(), "g2".to_string()])]),
                ("Zeit".to_string(), vec![("Abends".to_string(), vec![])]),
            ]
        );
        assert!(!qs[0].multi && qs[1].multi && qs[0].at_join);
        assert_eq!(snapshot(&c, &a, &|_| false).unwrap().onboarding, OnboardingInfo { questions_rev: 1, has_questions: true, rules_version: None, start_channel: Some(log.id.clone()) });
        // The same draft again is stale now.
        assert!(matches!(set_questions(&mut c, &o, 0, &draft(), 2), Err(StoreError::Stale)));
        // A role that is not marked, or not there.
        for role in ["plain", "nope", ROLE_MEMBER] {
            let d = vec![qd(None, "Q", true, vec![ad(None, "A", &[role])])];
            assert!(matches!(set_questions(&mut c, &o, 1, &d, 2), Err(StoreError::Invalid)), "{role}");
        }
        // Names and hints.
        assert!(matches!(set_questions(&mut c, &o, 1, &[qd(None, " ", true, vec![])], 2), Err(StoreError::Invalid)));
        assert!(matches!(set_questions(&mut c, &o, 1, &[qd(None, "Q", true, vec![ad(None, "", &[])])], 2), Err(StoreError::Invalid)));
        let mut long_hint = qd(None, "Q", true, vec![]);
        long_hint.hint = "x".repeat(singularity_protocol::HINT_MAX + 1);
        assert!(matches!(set_questions(&mut c, &o, 1, &[long_hint], 2), Err(StoreError::Invalid)));
        let mut bad_hint = qd(None, "Q", true, vec![ad(None, "A", &[])]);
        bad_hint.answers[0].hint = "a\nb".into();
        assert!(matches!(set_questions(&mut c, &o, 1, &[bad_hint], 2), Err(StoreError::Invalid)));
        // The limits.
        let many_q: Vec<_> = (0..=MAX_QUESTIONS).map(|i| qd(None, &format!("Q{i}"), true, vec![])).collect();
        assert!(matches!(set_questions(&mut c, &o, 1, &many_q, 2), Err(StoreError::Limit)));
        let many_a: Vec<_> = (0..=MAX_ANSWERS).map(|i| ad(None, &format!("A{i}"), &[])).collect();
        assert!(matches!(set_questions(&mut c, &o, 1, &[qd(None, "Q", true, many_a)], 2), Err(StoreError::Limit)));
        let ids: Vec<String> = (0..=MAX_ANSWER_ROLES).map(|i| format!("m{i}")).collect();
        for id in &ids {
            marked(&mut c, &o, id);
        }
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        assert!(matches!(set_questions(&mut c, &o, 1, &[qd(None, "Q", true, vec![ad(None, "A", &refs)])], 2), Err(StoreError::Limit)));
        set_questions(&mut c, &o, 1, &[qd(None, "Q", true, vec![ad(None, "A", &refs[..MAX_ANSWER_ROLES])])], 2).unwrap();
        // All at their longest is more than a frame holds.
        let big = |n: usize| -> Vec<QuestionDraft> {
            (0..MAX_QUESTIONS)
                .map(|i| {
                    let mut q = qd(None, &format!("{i}{}", "ä".repeat(60)), true, (0..n).map(|j| ad(None, &format!("{j}{}", "ä".repeat(60)), &[])).collect());
                    q.hint = "ä".repeat(singularity_protocol::HINT_MAX);
                    for a in &mut q.answers {
                        a.hint = "ä".repeat(singularity_protocol::HINT_MAX);
                    }
                    q
                })
                .collect()
        };
        assert!(matches!(set_questions(&mut c, &o, 2, &big(MAX_ANSWERS), 3), Err(StoreError::Limit)));
        set_questions(&mut c, &o, 2, &big(4), 3).unwrap();
        // An id that is not there, or that sits under another question.
        let (rev, _, _) = set_questions(&mut c, &o, 3, &draft(), 4).unwrap();
        assert!(matches!(set_questions(&mut c, &o, rev, &[qd(Some("nope"), "Q", true, vec![])], 5), Err(StoreError::NotFound)));
        assert!(matches!(set_questions(&mut c, &o, rev, &[qd(None, "Q", true, vec![ad(Some("nope"), "A", &[])])], 5), Err(StoreError::NotFound)));
        let wow = answer_id(&c, "WoW");
        let zeit = question_id(&c, "Zeit");
        assert!(matches!(set_questions(&mut c, &o, rev, &[qd(Some(&zeit), "Zeit", true, vec![ad(Some(&wow), "WoW", &[])])], 5), Err(StoreError::Invalid)));
        assert!(matches!(set_questions(&mut c, &o, rev, &[qd(None, "Neu", true, vec![ad(Some(&wow), "WoW", &[])])], 5), Err(StoreError::Invalid)));
        assert!(matches!(set_questions(&mut c, &o, rev, &[qd(Some(&zeit), "Zeit", true, vec![]), qd(Some(&zeit), "Zeit", true, vec![])], 5), Err(StoreError::Invalid)));
        // Refusals changed nothing.
        assert_eq!(questions(&c).unwrap().0, rev);
        // Emptied, the server has no questions.
        assert_eq!(set_questions(&mut c, &o, rev, &[], 6).unwrap().0, rev + 1);
        assert_eq!(snapshot(&c, &a, &|_| false).unwrap().onboarding, OnboardingInfo { questions_rev: rev + 1, has_questions: false, rules_version: None, start_channel: Some(log.id.clone()) });
        assert_eq!((count(&c, "questions"), count(&c, "answers"), count(&c, "answer_roles")), (0, 0, 0));
        let lines: Vec<_> = actions(&c, &o).into_iter().filter(|l| l.0 == "questions").collect();
        assert_eq!(lines.len(), 5, "one line per save");
        assert_eq!(lines[0].2, "WoW: +g1; EVE: +g1 +g2");
    }

    #[test]
    fn answers_give_and_take_exactly_their_roles() {
        let (_d, mut c) = db();
        let (o, a, _b, _log, _funk) = access_world(&mut c);
        marked(&mut c, &o, "g1");
        marked(&mut c, &o, "g2");
        marked(&mut c, &o, "g3");
        give(&c, &a, "moderator");
        let draft = vec![
            qd(None, "Spiel", false, vec![ad(None, "WoW", &["g1"]), ad(None, "EVE", &["g2"])]),
            qd(None, "Zeit", true, vec![ad(None, "Abends", &["g3"]), ad(None, "Nachts", &["g3", "g1"])]),
        ];
        set_questions(&mut c, &o, 0, &draft, 1).unwrap();
        let (wow, eve, abends, nachts) = (answer_id(&c, "WoW"), answer_id(&c, "EVE"), answer_id(&c, "Abends"), answer_id(&c, "Nachts"));
        let sorted = |v: &[&str]| {
            let mut v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
            v.sort();
            v
        };
        let m = set_answers(&mut c, &a, std::slice::from_ref(&wow), 1).unwrap().0;
        assert_eq!(m.roles, sorted(&["g1", "member", "moderator"]));
        assert_eq!(chosen(&c, &a).unwrap(), vec![wow.clone()]);
        // One answer only to a single-choice question; an answer that is not there.
        assert!(matches!(set_answers(&mut c, &a, &[wow.clone(), eve.clone()], 1), Err(StoreError::Invalid)));
        assert!(matches!(set_answers(&mut c, &a, &[wow.clone(), "nope".to_string()], 1), Err(StoreError::NotFound)));
        assert_eq!(roles_of(&c, &a), sorted(&["g1", "member", "moderator"]), "refusals change nothing");
        // Several to a multiple-choice one; a role two answers give is held once.
        set_answers(&mut c, &a, &[eve.clone(), abends.clone(), nachts.clone()], 1).unwrap();
        assert_eq!(roles_of(&c, &a), sorted(&["g1", "g2", "g3", "member", "moderator"]));
        set_answers(&mut c, &a, &[eve.clone(), abends.clone()], 1).unwrap();
        assert_eq!(roles_of(&c, &a), sorted(&["g2", "g3", "member", "moderator"]));
        let mut want = vec![eve.clone(), abends.clone()];
        want.sort_by_key(|id| [&wow, &eve, &abends, &nachts].iter().position(|x| *x == id));
        assert_eq!(chosen(&c, &a).unwrap(), want);
        // Nothing chosen: the answer roles go, the hand-given and the member role stay.
        set_answers(&mut c, &a, &[], 1).unwrap();
        assert_eq!(roles_of(&c, &a), sorted(&["member", "moderator"]));
        assert!(chosen(&c, &a).unwrap().is_empty());
        // A role that lost its mark is given by no answer and taken by none.
        set_role_self_assign(&mut c, &o, "g2", false, 2).unwrap();
        set_answers(&mut c, &a, std::slice::from_ref(&eve), 1).unwrap();
        assert_eq!(roles_of(&c, &a), sorted(&["member", "moderator"]));
        give(&c, &a, "g2");
        set_answers(&mut c, &a, &[], 1).unwrap();
        assert_eq!(roles_of(&c, &a), sorted(&["g2", "member", "moderator"]));
        // A marked role no answer names is not touched either.
        marked(&mut c, &o, "g4");
        give(&c, &a, "g4");
        set_answers(&mut c, &a, std::slice::from_ref(&wow), 1).unwrap();
        assert_eq!(roles_of(&c, &a), sorted(&["g1", "g2", "g4", "member", "moderator"]));
        // A member that left answers nothing.
        assert!(matches!(set_answers(&mut c, "nobody", &[], 1), Err(StoreError::NotFound)));
    }

    #[test]
    fn a_role_that_slipped_out_of_the_rule_is_not_given() {
        // The second check: a marked role changed behind the store's back.
        let (_d, mut c) = db();
        let (o, a, _b, _log, _funk) = access_world(&mut c);
        marked(&mut c, &o, "g1");
        set_questions(&mut c, &o, 0, &[qd(None, "Spiel", true, vec![ad(None, "WoW", &["g1"])])], 1).unwrap();
        c.execute("UPDATE roles SET perms = ?1 WHERE id = 'g1'", params![perm::KICK_MEMBERS as i64]).unwrap();
        let wow = answer_id(&c, "WoW");
        set_answers(&mut c, &a, &[wow], 1).unwrap();
        assert_eq!(roles_of(&c, &a), vec![ROLE_MEMBER.to_string()]);
    }

    #[test]
    fn a_deleted_answer_leaves_its_role_until_the_member_drops_it() {
        let (_d, mut c) = db();
        let (o, a, b, _log, _funk) = access_world(&mut c);
        marked(&mut c, &o, "g1");
        marked(&mut c, &o, "g2");
        marked(&mut c, &o, "g3");
        set_questions(&mut c, &o, 0, &[qd(None, "Spiel", true, vec![ad(None, "WoW", &["g1"]), ad(None, "EVE", &["g2"])])], 1).unwrap();
        let (q, wow, eve) = (question_id(&c, "Spiel"), answer_id(&c, "WoW"), answer_id(&c, "EVE"));
        set_answers(&mut c, &a, std::slice::from_ref(&wow), 1).unwrap();
        set_answers(&mut c, &b, std::slice::from_ref(&eve), 1).unwrap();
        // WoW goes: a keeps g1, its choice is gone.
        let (rev, changed, _) = set_questions(&mut c, &o, 1, &[qd(Some(&q), "Spiel", true, vec![ad(Some(&eve), "EVE", &["g2"])])], 2).unwrap();
        assert_eq!((rev, changed), (2, vec![]));
        assert!(roles_of(&c, &a).contains(&"g1".to_string()));
        assert!(chosen(&c, &a).unwrap().is_empty());
        // Dropped by the member itself; not a role an answer gives, not a built-in one.
        assert!(matches!(drop_self_role(&mut c, &b, "g2"), Err(StoreError::Invalid)), "change the answer instead");
        assert!(matches!(drop_self_role(&mut c, &a, ROLE_MEMBER), Err(StoreError::Invalid)));
        assert!(matches!(drop_self_role(&mut c, &a, "moderator"), Err(StoreError::Invalid)));
        assert!(matches!(drop_self_role(&mut c, &a, "nope"), Err(StoreError::NotFound)));
        assert!(!drop_self_role(&mut c, &a, "g1").unwrap().roles.contains(&"g1".to_string()));
        // The roles of a kept answer change: who chose it gets the new ones at once.
        let (rev, changed, _) = set_questions(&mut c, &o, rev, &[qd(Some(&q), "Spiel", true, vec![ad(Some(&eve), "EVE", &["g3"])])], 3).unwrap();
        assert_eq!(rev, 3);
        assert_eq!(changed.iter().map(|m| m.user_id.clone()).collect::<Vec<_>>(), vec![b.clone()]);
        assert_eq!(changed[0].roles, roles_of(&c, &b));
        // g2 is named by no answer now: b keeps it (decision 7) and may drop it.
        assert!(roles_of(&c, &b).contains(&"g3".to_string()) && roles_of(&c, &b).contains(&"g2".to_string()));
        assert!(!drop_self_role(&mut c, &b, "g2").unwrap().roles.contains(&"g2".to_string()));
        assert_eq!(chosen(&c, &b).unwrap(), vec![eve.clone()]);
        let last = actions(&c, &o).into_iter().rfind(|l| l.0 == "questions").unwrap();
        assert_eq!(last.2, "EVE: +g3 -g2");
        // A deleted role leaves the answers that named it.
        delete_role(&mut c, &o, "g3", 4).unwrap();
        let (_, qs) = questions(&c).unwrap();
        assert!(qs[0].answers[0].roles.is_empty());
        // The question goes: every choice of it with it, the roles stay.
        set_answers(&mut c, &a, std::slice::from_ref(&eve), 1).unwrap();
        set_questions(&mut c, &o, 3, &[], 5).unwrap();
        assert_eq!(count(&c, "user_answers"), 0);
    }

    #[test]
    fn a_change_to_an_answer_i_did_not_choose_takes_nothing_from_me() {
        let (_d, mut c) = db();
        let (o, a, _b, _log, _funk) = access_world(&mut c);
        for r in ["s", "r", "t"] {
            marked(&mut c, &o, r);
        }
        set_questions(&mut c, &o, 0, &[qd(None, "Spiel", true, vec![ad(None, "A", &[]), ad(None, "C", &["r"]), ad(None, "D", &["t"])])], 1).unwrap();
        let (q, ans_a, ans_c, ans_d) = (question_id(&c, "Spiel"), answer_id(&c, "A"), answer_id(&c, "C"), answer_id(&c, "D"));
        // a chose A and D, and holds r without choosing C (given by hand after its choice).
        set_answers(&mut c, &a, &[ans_a.clone(), ans_d.clone()], 1).unwrap();
        give(&c, &a, "r");
        // One save: A gains s, C (not chosen by a) drops r, D drops t.
        let draft = [qd(Some(&q), "Spiel", true, vec![ad(Some(&ans_a), "A", &["s"]), ad(Some(&ans_c), "C", &[]), ad(Some(&ans_d), "D", &[])])];
        let (_, changed, _) = set_questions(&mut c, &o, 1, &draft, 2).unwrap();
        assert_eq!(changed.len(), 1);
        let roles = roles_of(&c, &a);
        assert!(roles.contains(&"s".to_string()), "the new role of a chosen answer");
        assert!(roles.contains(&"r".to_string()), "a role no answer names is not touched");
        assert!(roles.contains(&"t".to_string()), "nor is one only the chosen answer named");
    }

    #[test]
    fn the_log_line_of_a_save_stays_short() {
        let (_d, mut c) = db();
        let (o, _a, _b, _log, _funk) = access_world(&mut c);
        let ids: Vec<String> = (0..MAX_ANSWER_ROLES).map(|i| format!("{i}{}", "x".repeat(60))).collect();
        for id in &ids {
            marked(&mut c, &o, id);
        }
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let answers = (0..MAX_ANSWERS).map(|j| ad(None, &format!("{j}{}", "y".repeat(60)), &refs)).collect();
        set_questions(&mut c, &o, 0, &[qd(None, "Q", true, answers)], 1).unwrap();
        let line = actions(&c, &o).into_iter().rfind(|l| l.0 == "questions").unwrap();
        assert_eq!(line.2.chars().count(), QUESTIONS_DETAIL_MAX);
        assert!(line.2.ends_with('…'));
        assert_eq!(capped_detail("kurz"), "kurz");
    }

    #[test]
    fn a_leaver_takes_its_choice_along() {
        let (_d, mut c) = db();
        let (o, a, b, _log, _funk) = access_world(&mut c);
        marked(&mut c, &o, "g1");
        set_questions(&mut c, &o, 0, &[qd(None, "Spiel", true, vec![ad(None, "WoW", &["g1"])])], 1).unwrap();
        let wow = answer_id(&c, "WoW");
        set_answers(&mut c, &a, std::slice::from_ref(&wow), 1).unwrap();
        set_answers(&mut c, &b, std::slice::from_ref(&wow), 1).unwrap();
        assert_eq!(count(&c, "user_answers"), 2);
        leave(&mut c, &a, 2).unwrap();
        assert_eq!(count(&c, "user_answers"), 1);
        remove_member(&mut c, &o, &b, false, None, "", 3).unwrap();
        assert_eq!(count(&c, "user_answers"), 0);
    }

    #[test]
    fn role_opens_names_only_what_the_asker_sees() {
        let (_d, mut c) = db();
        let (o, a, b, log, _funk) = access_world(&mut c);
        marked(&mut c, &o, "g1");
        let k = log.category_id.clone();
        // x sets up the questions but does not manage channels.
        let x = user(&mut c, "X").user_id;
        rank_role(&c, "onb", perm::MANAGE_ONBOARDING, 50);
        give(&c, &x, "onb");
        set_access(&mut c, &o, &cat(&k), &only(&["g1"], &[&x]), 1).unwrap();
        let stab = create_channel_with(&mut c, &k, ChannelKind::Text, "Stab", &only(&["g1"], &[&b])).unwrap();
        let offen = create_channel_with(&mut c, &k, ChannelKind::Text, "Offen", &only(&["g1"], &[&x])).unwrap();
        create_channel_with(&mut c, &k, ChannelKind::Text, "Andere", &only(&["onb"], &[])).unwrap();
        assert_eq!(role_opens(&c, &x, "g1").unwrap(), (vec![k.clone()], vec![offen.id.clone()], true));
        assert_eq!(role_opens(&c, &o, "g1").unwrap(), (vec![k.clone()], vec![stab.id.clone(), offen.id.clone()], false));
        assert_eq!(role_opens(&c, &o, ROLE_MEMBER).unwrap(), (vec![], vec![], false));
        assert!(matches!(role_opens(&c, &a, "g1"), Err(StoreError::Forbidden)));
        assert!(matches!(role_opens(&c, &o, "nope"), Err(StoreError::NotFound)));
    }

    // ---------------------------------------------------------- rules, waiting

    const DAY: i64 = 86400;

    /// A member with a key of its own (`key` repeated), registered at `now`.
    fn keyed(c: &mut Connection, name: &str, key: u8, now: i64) -> Member {
        let code = invite(c);
        register_user(c, &code, name, &[key; SIGN_PUB_LEN], &kp(), now).unwrap()
    }
    fn fp_of(key: u8) -> String {
        member_fingerprint(&[key; SIGN_PUB_LEN], &kp())
    }
    fn is_pending(c: &Connection, user: &str) -> bool {
        member(c, user).unwrap().pending
    }
    /// The owner "O" (key 7), the members "A" (key 11) and "B" (key 12),
    /// all registered at 1 before any rules, and the channels of `text_world`.
    fn rules_world(c: &mut Connection) -> (String, String, Channel, Channel) {
        let (o, a, b, log, funk) = access_world(c);
        // `user` gives everyone the same key; a consent belongs to a key.
        for (id, key) in [(&a, 11u8), (&b, 12u8)] {
            c.execute("UPDATE users SET sign_pub = ?2 WHERE id = ?1", params![id, vec![key; SIGN_PUB_LEN]]).unwrap();
        }
        (o, a, log, funk)
    }
    fn required_q(title: &str, answer: &str) -> QuestionDraft {
        QuestionDraft { required: true, ..qd(None, title, false, vec![ad(None, answer, &[])]) }
    }

    #[test]
    fn without_rules_and_required_questions_nobody_waits() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        // A question that is asked at join but not required changes nothing.
        set_questions(&mut c, &o, 0, &[qd(None, "Spiel", false, vec![ad(None, "WoW", &[])])], 1).unwrap();
        let n = keyed(&mut c, "N", 3, 5);
        assert!(!n.pending && !is_pending(&c, &a));
        let admitted: Option<i64> = c.query_row("SELECT admitted_at FROM users WHERE id = ?1", params![n.user_id], |r| r.get(0)).unwrap();
        assert_eq!(admitted, Some(5));
        assert_eq!(onboarding_info(&c).unwrap().rules_version, None);
    }

    #[test]
    fn a_pending_member_holding_the_admin_role_has_nothing() {
        let (_d, mut c) = db();
        let (o, a, log, funk) = rules_world(&mut c);
        give(&c, &a, "moderator");
        assert_eq!(publish_rules(&mut c, &o, "Sei nett.", RulesAsk::NewMembers, 2).unwrap().0, 1);
        let w = keyed(&mut c, "W", 3, 3);
        assert!(w.pending);
        give(&c, &w.user_id, "admin");
        // Rights, rank and the lists that count rights by themselves.
        assert_eq!(perms_of(&c, &w.user_id).unwrap(), 0);
        assert_eq!(rank_of_user(&c, &w.user_id).unwrap(), 0);
        assert!(!members_with(&c, perm::SEE_CHANNEL).unwrap().contains(&w.user_id));
        assert!(members_with(&c, perm::SEE_CHANNEL).unwrap().contains(&a));
        // Sight: no channel, in no viewer list, even with MANAGE_CHANNELS.
        for ch in [&log, &funk] {
            assert!(!sees_channel(&c, &w.user_id, &ch.id).unwrap(), "{}", ch.name);
            assert!(!visibility(&c).unwrap().viewers_of_channel(&ch.id).contains(&w.user_id));
        }
        assert!(!text_readers(&c, &log.id).unwrap().contains(&w.user_id));
        assert_eq!(visibility(&c).unwrap().visible(&w.user_id), (vec![], vec![]));
        assert!(matches!(seen_channel(&c, &w.user_id, &log.id), Err(StoreError::NotFound)));
        // Its snapshot holds itself and nothing else.
        post_message(&mut c, &o, &log.id, &nonce(1), "hallo", None, &[], 3).unwrap();
        set_whisper_block(&mut c, &w.user_id, &a, true).unwrap();
        let s = snapshot(&c, &w.user_id, &|_| true).unwrap();
        assert!(s.categories.is_empty() && s.channels.is_empty() && s.roles.is_empty() && s.voice.is_empty());
        assert!(s.text_heads.is_empty() && s.mentions.is_empty() && s.whisper_blocks.is_empty() && s.gif_key.is_none());
        assert_eq!(s.members.iter().map(|m| m.user_id.as_str()).collect::<Vec<_>>(), vec![w.user_id.as_str()]);
        assert!(s.members[0].pending && s.members[0].online);
        assert_eq!(s.onboarding.rules_version, Some(1));
        assert_eq!((s.server_name.as_str(), s.me.as_str()), ("subraum", w.user_id.as_str()));
        // The others see it, with the mark.
        let others = snapshot(&c, &a, &|_| false).unwrap();
        assert!(others.members.iter().any(|m| m.user_id == w.user_id && m.pending));
        assert_eq!(others.perms_of(&w.user_id), 0);
        // It acts on nobody, and a moderator kicks it: rank 0 is below everyone.
        assert!(matches!(remove_member(&mut c, &w.user_id, &a, false, None, "", 4), Err(StoreError::Forbidden)));
        assert!(matches!(set_member_roles(&mut c, &w.user_id, &a, &[], 4), Err(StoreError::Forbidden)));
        remove_member(&mut c, &a, &w.user_id, false, None, "", 4).unwrap();
        assert!(matches!(perms_of(&c, &w.user_id), Err(StoreError::Left)));
    }

    #[test]
    fn consent_and_the_last_required_answer_admit_and_neither_alone() {
        let (_d, mut c) = db();
        let (o, _a, _log, _funk) = rules_world(&mut c);
        set_questions(&mut c, &o, 0, &[required_q("Spiel", "WoW"), qd(None, "Zeit", true, vec![ad(None, "Abends", &[])])], 1).unwrap();
        // Rules off, a required question on: a new member waits for its answer.
        let n = keyed(&mut c, "N", 3, 2);
        assert!(n.pending);
        let (wow, abends) = (answer_id(&c, "WoW"), answer_id(&c, "Abends"));
        let (m, admitted) = set_answers(&mut c, &n.user_id, std::slice::from_ref(&abends), 3).unwrap();
        assert!(m.pending && !admitted, "a question that is not required does not count");
        let (m, admitted) = set_answers(&mut c, &n.user_id, std::slice::from_ref(&wow), 3).unwrap();
        assert!(!m.pending && admitted);
        assert_eq!(perms_of(&c, &n.user_id).unwrap(), perm::MEMBER_DEFAULT);
        let admitted_at: Option<i64> = c.query_row("SELECT admitted_at FROM users WHERE id = ?1", params![n.user_id], |r| r.get(0)).unwrap();
        assert_eq!(admitted_at, Some(3));
        // An admitted member stays admitted when it takes its answer back.
        let (m, admitted) = set_answers(&mut c, &n.user_id, &[], 4).unwrap();
        assert!(!m.pending && !admitted);

        // Rules and a required question: both are needed, in either order.
        assert_eq!(publish_rules(&mut c, &o, "Regeln", RulesAsk::NewMembers, 5).unwrap().0, 1);
        let p = keyed(&mut c, "P", 4, 6);
        let q = keyed(&mut c, "Q", 5, 6);
        assert!(matches!(accept_rules(&mut c, &p.user_id, 2, 7), Err(StoreError::Stale)));
        assert!(matches!(accept_rules(&mut c, &p.user_id, 0, 7), Err(StoreError::Stale)));
        let (m, admitted) = accept_rules(&mut c, &p.user_id, 1, 7).unwrap();
        assert!(m.pending && !admitted, "the required answer is missing");
        let (m, admitted) = set_answers(&mut c, &p.user_id, std::slice::from_ref(&wow), 8).unwrap();
        assert!(!m.pending && admitted);
        let (m, admitted) = set_answers(&mut c, &q.user_id, std::slice::from_ref(&wow), 8).unwrap();
        assert!(m.pending && !admitted, "the consent is missing");
        let (m, admitted) = accept_rules(&mut c, &q.user_id, 1, 9).unwrap();
        assert!(!m.pending && admitted);
        // A second consent to the same version writes nothing new.
        accept_rules(&mut c, &q.user_id, 1, 10).unwrap();
        assert_eq!(rules(&c, &q.user_id).unwrap().2, vec![Consent { version: 1, at: 9 }]);
        // A newer version: who waits must consent to that one.
        let r = keyed(&mut c, "R", 6, 11);
        assert_eq!(publish_rules(&mut c, &o, "Regeln 2", RulesAsk::NewMembers, 12).unwrap().0, 2);
        assert!(matches!(accept_rules(&mut c, &r.user_id, 1, 13), Err(StoreError::Stale)));
        set_answers(&mut c, &r.user_id, std::slice::from_ref(&wow), 13).unwrap();
        assert!(accept_rules(&mut c, &r.user_id, 2, 13).unwrap().1);
    }

    #[test]
    fn a_removed_required_question_admits_who_only_lacked_it() {
        let (_d, mut c) = db();
        let (o, _a, _log, _funk) = rules_world(&mut c);
        set_questions(&mut c, &o, 0, &[required_q("Spiel", "WoW")], 1).unwrap();
        let n = keyed(&mut c, "N", 3, 2);
        assert!(n.pending);
        let (_, _, admitted) = set_questions(&mut c, &o, 1, &[], 3).unwrap();
        assert_eq!(admitted.iter().map(|m| m.user_id.as_str()).collect::<Vec<_>>(), vec![n.user_id.as_str()]);
        assert!(!admitted[0].pending && !is_pending(&c, &n.user_id));
        // A required question without an answer could never be answered.
        let bare = QuestionDraft { required: true, ..qd(None, "Leer", false, vec![]) };
        assert!(matches!(set_questions(&mut c, &o, 2, &[bare], 4), Err(StoreError::Invalid)));
        // `required` is stored and read.
        set_questions(&mut c, &o, 2, &[required_q("Spiel", "WoW")], 4).unwrap();
        assert!(questions(&c).unwrap().1[0].required);
    }

    #[test]
    fn publishing_rules_asks_new_members_only_and_is_logged() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        assert!(matches!(publish_rules(&mut c, &a, "Regeln", RulesAsk::NewMembers, 2), Err(StoreError::Forbidden)));
        assert!(matches!(publish_rules(&mut c, &o, "   ", RulesAsk::NewMembers, 2), Err(StoreError::Invalid)));
        assert!(matches!(publish_rules(&mut c, &o, &"x".repeat(singularity_protocol::MAX_RULES_CHARS + 1), RulesAsk::NewMembers, 2), Err(StoreError::Invalid)));
        assert_eq!(publish_rules(&mut c, &o, " Sei nett. ", RulesAsk::NewMembers, 2).unwrap().0, 1);
        assert!(!is_pending(&c, &a) && !is_pending(&c, &o), "existing members are left alone");
        assert_eq!(perms_of(&c, &a).unwrap(), perm::MEMBER_DEFAULT);
        // The text, the version in force, the publisher's consent.
        let (welcome, text, mine) = rules(&c, &o).unwrap();
        assert_eq!((welcome.as_str(), text), ("", Some(RulesText { version: 1, text: "Sei nett.".into(), at: 2 })));
        assert_eq!(mine, vec![Consent { version: 1, at: 2 }]);
        assert!(rules(&c, &a).unwrap().2.is_empty());
        assert_eq!(onboarding_info(&c).unwrap().rules_version, Some(1));
        assert_eq!(publish_rules(&mut c, &o, "Sei nett, bitte.", RulesAsk::NewMembers, 3).unwrap().0, 2);
        let log = actions(&c, &o);
        assert_eq!(log.iter().filter(|(a, ..)| a == "rules-publish").map(|(_, _, d)| d.as_str()).collect::<Vec<_>>(), vec!["1", "2"]);
        // A version number is never used twice, also after the rules were off.
        retire_rules(&mut c, &o, 4).unwrap();
        assert_eq!(onboarding_info(&c).unwrap().rules_version, None);
        assert_eq!(rules(&c, &a).unwrap().1, None);
        assert_eq!(publish_rules(&mut c, &o, "Wieder da.", RulesAsk::NewMembers, 5).unwrap().0, 3);
    }

    #[test]
    fn retiring_rules_admits_who_only_lacked_the_consent() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        publish_rules(&mut c, &o, "Regeln", RulesAsk::NewMembers, 2).unwrap();
        let only_rules = keyed(&mut c, "R", 3, 3);
        set_questions(&mut c, &o, 0, &[required_q("Spiel", "WoW")], 4).unwrap();
        let wow = answer_id(&c, "WoW");
        let both = keyed(&mut c, "B", 4, 5);
        assert!(only_rules.pending && both.pending);
        assert!(matches!(retire_rules(&mut c, &a, 6), Err(StoreError::Forbidden)));
        let admitted = retire_rules(&mut c, &o, 6).unwrap();
        // `only_rules` registered before the question: it lacks the answer too.
        assert!(admitted.is_empty());
        set_answers(&mut c, &only_rules.user_id, std::slice::from_ref(&wow), 7).unwrap();
        assert!(!is_pending(&c, &only_rules.user_id), "rules off, answer given");
        publish_rules(&mut c, &o, "Regeln 2", RulesAsk::NewMembers, 8).unwrap();
        let lacks_consent = keyed(&mut c, "L", 5, 9);
        set_answers(&mut c, &lacks_consent.user_id, std::slice::from_ref(&wow), 9).unwrap();
        assert!(is_pending(&c, &lacks_consent.user_id));
        let admitted = retire_rules(&mut c, &o, 10).unwrap();
        assert_eq!(admitted.iter().map(|m| m.user_id.as_str()).collect::<Vec<_>>(), vec![lacks_consent.user_id.as_str()]);
        assert!(is_pending(&c, &both.user_id), "who still lacks a required answer keeps waiting");
        // The consents stay, the line is written.
        assert_eq!(rules(&c, &o).unwrap().2.len(), 2);
        assert!(actions(&c, &o).iter().any(|(a, ..)| a == "rules-off"));
        // Off twice is nothing.
        assert!(retire_rules(&mut c, &o, 11).unwrap().is_empty());
        assert_eq!(actions(&c, &o).iter().filter(|(a, ..)| a == "rules-off").count(), 2);
    }

    #[test]
    fn the_proof_survives_leave_kick_and_ban_and_is_found_by_fingerprint() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        give(&c, &a, "moderator");
        publish_rules(&mut c, &o, "Regeln", RulesAsk::NewMembers, 2).unwrap();
        let (l, k, b) = (keyed(&mut c, "L", 3, 3), keyed(&mut c, "K", 4, 3), keyed(&mut c, "B", 5, 3));
        for (m, at) in [(&l, 4), (&k, 5), (&b, 6)] {
            assert!(accept_rules(&mut c, &m.user_id, 1, at).unwrap().1);
        }
        // Who may read whose proof.
        let (fp, mine) = consents_of(&c, &l.user_id, &l.user_id).unwrap();
        assert_eq!((fp, mine), (fp_of(3), vec![Consent { version: 1, at: 4 }]));
        assert!(matches!(consents_of(&c, &l.user_id, &k.user_id), Err(StoreError::Forbidden)));
        assert!(matches!(find_consents(&c, &l.user_id, &fp_of(3)), Err(StoreError::Forbidden)));
        assert_eq!(consents_of(&c, &a, &k.user_id).unwrap().1.len(), 1, "VIEW_AUDIT reads anyone's");
        assert!(matches!(consents_of(&c, &a, "nobody"), Err(StoreError::NotFound)));
        leave(&mut c, &l.user_id, 7).unwrap();
        remove_member(&mut c, &a, &k.user_id, false, None, "", 8).unwrap();
        remove_member(&mut c, &o, &b.user_id, true, None, "", 9).unwrap();
        for (m, key, at) in [(&l, 3, 4), (&k, 4, 5), (&b, 5, 6)] {
            let want = vec![Consent { version: 1, at }];
            assert_eq!(find_consents(&c, &a, &fp_of(key)).unwrap(), want, "{}", m.name);
            assert_eq!(find_consents(&c, &a, &fp_of(key).to_lowercase()).unwrap(), want);
            assert_eq!(consents_of(&c, &a, &m.user_id).unwrap(), (fp_of(key), want), "a former member's proof, by its key");
        }
        assert!(find_consents(&c, &a, &fp_of(9)).unwrap().is_empty());
        // No line in the log for a consent.
        assert!(!actions(&c, &o).iter().any(|(a, ..)| a.contains("consent") || a == "rules-accept"));
    }

    #[test]
    fn a_returning_key_is_a_new_member_and_consents_again() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        give(&c, &a, "moderator");
        publish_rules(&mut c, &o, "Regeln", RulesAsk::NewMembers, 2).unwrap();
        let first = keyed(&mut c, "K", 3, 3);
        accept_rules(&mut c, &first.user_id, 1, 4).unwrap();
        remove_member(&mut c, &a, &first.user_id, false, None, "", 5).unwrap();
        let again = keyed(&mut c, "K", 3, 6);
        assert_ne!(again.user_id, first.user_id);
        assert!(again.pending, "the old consent does not admit the new member");
        assert!(rules(&c, &again.user_id).unwrap().2.is_empty(), "mine: the consents of this membership");
        assert!(accept_rules(&mut c, &again.user_id, 1, 7).unwrap().1);
        // Both proofs stand side by side.
        assert_eq!(find_consents(&c, &a, &fp_of(3)).unwrap(), vec![Consent { version: 1, at: 4 }, Consent { version: 1, at: 7 }]);
    }

    #[test]
    fn owners_never_wait() {
        let (_d, mut c) = db();
        let (o, _a, _log, _funk) = rules_world(&mut c);
        publish_rules(&mut c, &o, "Regeln", RulesAsk::NewMembers, 2).unwrap();
        let w = keyed(&mut c, "W", 3, 3);
        let code = new_owner_code();
        set_owner_code(&mut c, &code).unwrap();
        let (m, admitted) = claim_owner(&mut c, &w.user_id, &code, 4).unwrap();
        assert!(!m.pending && admitted);
        assert_eq!(perms_of(&c, &w.user_id).unwrap(), perm::ALL);
        let v = keyed(&mut c, "V", 4, 5);
        let (old, new, admitted) = transfer_owner(&mut c, &w.user_id, &v.user_id, 6).unwrap();
        assert!(!new.pending && admitted && !old.pending);
        assert_eq!(rank_of_user(&c, &v.user_id).unwrap(), singularity_protocol::RANK_OWNER);
        // Not waiting before: nothing to report.
        let code = new_owner_code();
        set_owner_code(&mut c, &code).unwrap();
        assert!(!claim_owner(&mut c, &o, &code, 7).unwrap().1);
    }

    #[test]
    fn leaving_and_removal_leave_the_consents_alone() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        give(&c, &a, "moderator");
        publish_rules(&mut c, &o, "Regeln", RulesAsk::NewMembers, 2).unwrap();
        let (l, k) = (keyed(&mut c, "L", 3, 3), keyed(&mut c, "K", 4, 3));
        accept_rules(&mut c, &l.user_id, 1, 4).unwrap();
        accept_rules(&mut c, &k.user_id, 1, 4).unwrap();
        let before = count(&c, "rule_consents");
        assert_eq!(before, 3);
        leave(&mut c, &l.user_id, 5).unwrap();
        remove_member(&mut c, &a, &k.user_id, true, None, "", 5).unwrap();
        assert_eq!(count(&c, "rule_consents"), before);
    }

    #[test]
    fn the_clean_up_takes_who_never_was_admitted_after_the_days() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        publish_rules(&mut c, &o, "Regeln", RulesAsk::NewMembers, 0).unwrap();
        let old = keyed(&mut c, "Alt", 3, 10);
        let young = keyed(&mut c, "Jung", 4, 10 + DAY);
        let done = keyed(&mut c, "Fertig", 5, 10);
        accept_rules(&mut c, &done.user_id, 1, 11).unwrap();
        // A waiting owner does not exist, but if it did it would stay.
        let owner_like = keyed(&mut c, "Besitz", 6, 10);
        c.execute("INSERT INTO user_roles (user_id, role_id) VALUES (?1, 'owner')", params![owner_like.user_id]).unwrap();
        set_whisper_block(&mut c, &old.user_id, &a, true).unwrap();
        assert!(sweep_pending(&mut c, 10 + 7 * DAY - 1).unwrap().is_empty(), "not yet");
        assert_eq!(sweep_pending(&mut c, 10 + 7 * DAY).unwrap(), vec![old.user_id.clone()]);
        assert!(matches!(perms_of(&c, &old.user_id), Err(StoreError::Left)));
        assert!(whisper_blocks_of(&c, &old.user_id).unwrap().is_empty());
        assert!(!is_pending(&c, &done.user_id) && is_pending(&c, &young.user_id) && is_pending(&c, &owner_like.user_id));
        let line = audit_log(&c, &o).unwrap().into_iter().find(|e| e.action == "pending-removed").unwrap();
        assert_eq!((line.actor_name.as_str(), line.target.as_str()), ("Server", "Alt"));
        // It may come back with an invite, as after a kick.
        keyed(&mut c, "Alt", 3, 10 + 8 * DAY);
        // 0 days: nobody, ever.
        set_onboarding(&mut c, &o, "", None, 0, 20).unwrap();
        assert!(sweep_pending(&mut c, 10 + 400 * DAY).unwrap().is_empty());
        set_onboarding(&mut c, &o, "", None, 1, 21).unwrap();
        let mut gone = sweep_pending(&mut c, 10 + 400 * DAY).unwrap();
        gone.sort();
        assert_eq!(gone.len(), 2, "the young one and the one that came back");
        assert!(!gone.contains(&owner_like.user_id));
    }

    #[test]
    fn the_proof_is_deleted_a_year_after_the_last_membership_ended() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        give(&c, &a, "moderator");
        publish_rules(&mut c, &o, "Regeln", RulesAsk::NewMembers, 1).unwrap();
        let gone = keyed(&mut c, "Weg", 3, 1);
        let back = keyed(&mut c, "Zurück", 4, 1);
        for m in [&gone, &back] {
            accept_rules(&mut c, &m.user_id, 1, 2).unwrap();
        }
        let left_at = 100;
        leave(&mut c, &gone.user_id, left_at).unwrap();
        leave(&mut c, &back.user_id, left_at).unwrap();
        // The returning key is a live member again: all its proof stays.
        let again = keyed(&mut c, "Zurück", 4, left_at + 10);
        accept_rules(&mut c, &again.user_id, 1, left_at + 11).unwrap();
        // A proof whose key never was a member here.
        c.execute("INSERT INTO rule_consents (sign_pub, fingerprint, version, at) VALUES (?1, 'X', 1, 1)", params![vec![8u8; SIGN_PUB_LEN]]).unwrap();
        assert_eq!(sweep_consents(&mut c, left_at + 364 * DAY).unwrap(), 1, "only the stray one");
        assert_eq!(find_consents(&c, &o, &fp_of(3)).unwrap().len(), 1, "kept at 364 days");
        assert_eq!(sweep_consents(&mut c, left_at + 365 * DAY).unwrap(), 1);
        assert!(find_consents(&c, &o, &fp_of(3)).unwrap().is_empty(), "gone at 365 days");
        assert_eq!(find_consents(&c, &o, &fp_of(4)).unwrap().len(), 2);
        // The publisher never left: its proof stays for good.
        assert_eq!(sweep_consents(&mut c, left_at + 3650 * DAY).unwrap(), 0);
        assert_eq!(rules(&c, &o).unwrap().2.len(), 1);
    }

    #[test]
    fn the_admission_settings_are_checked_and_counted() {
        let (_d, mut c) = db();
        let (o, a, log, funk) = rules_world(&mut c);
        assert!(matches!(onboarding(&c, &a), Err(StoreError::Forbidden)));
        assert!(matches!(set_onboarding(&mut c, &a, "", None, 7, 1), Err(StoreError::Forbidden)));
        let st = onboarding(&c, &o).unwrap();
        assert_eq!((st.welcome.as_str(), st.start_channel.clone(), st.pending_days, st.versions.len()), ("", None, 7, 0));
        assert_eq!((st.accepted, st.waiting, st.members), (0, 0, 3));
        // The start channel: a text channel that exists.
        assert!(matches!(set_onboarding(&mut c, &o, "", Some(&funk.id), 7, 1), Err(StoreError::NotFound)));
        assert!(matches!(set_onboarding(&mut c, &o, "", Some("nope"), 7, 1), Err(StoreError::NotFound)));
        assert!(matches!(set_onboarding(&mut c, &o, "", None, singularity_protocol::MAX_PENDING_DAYS + 1, 1), Err(StoreError::Invalid)));
        assert!(matches!(set_onboarding(&mut c, &o, &"x".repeat(singularity_protocol::MAX_WELCOME_CHARS + 1), None, 7, 1), Err(StoreError::Invalid)));
        set_onboarding(&mut c, &o, " Willkommen! ", Some(&log.id), 14, 1).unwrap();
        assert!(actions(&c, &o).iter().any(|(a, ..)| a == "onboarding"));
        assert_eq!(onboarding_info(&c).unwrap().start_channel, Some(log.id.clone()));
        publish_rules(&mut c, &o, "Regeln", RulesAsk::NewMembers, 2).unwrap();
        let w = keyed(&mut c, "W", 3, 3);
        keyed(&mut c, "X", 4, 3);
        accept_rules(&mut c, &w.user_id, 1, 4).unwrap();
        let st = onboarding(&c, &o).unwrap();
        assert_eq!((st.welcome.as_str(), st.start_channel.as_deref(), st.pending_days), ("Willkommen!", Some(log.id.as_str()), 14));
        assert_eq!(st.versions, vec![RulesVersion { version: 1, at: 2, by_name: "O".into(), due_at: None }]);
        assert_eq!((st.accepted, st.waiting, st.members), (2, 1, 5));
        assert_eq!(rules(&c, &w.user_id).unwrap().0, "Willkommen!");
        // An actor that does not see the channel that is set was shown
        // none: its `None` keeps the channel; who sees it resets it.
        let stab = create_channel_with(&mut c, &log.category_id, ChannelKind::Text, "Stab", &only(&[], &[&o])).unwrap();
        set_onboarding(&mut c, &o, "", Some(&stab.id), 14, 6).unwrap();
        let x = user(&mut c, "X2").user_id;
        c.execute("UPDATE users SET pending = 0 WHERE id = ?1", params![x]).unwrap();
        rank_role(&c, "onb", perm::MANAGE_ONBOARDING, 50);
        give(&c, &x, "onb");
        assert_eq!(onboarding(&c, &x).unwrap().start_channel, None, "not shown to who does not see it");
        set_onboarding(&mut c, &x, "Hallo", None, 14, 7).unwrap();
        assert_eq!(start_channel_setting(&c).unwrap(), Some(stab.id.clone()), "kept");
        assert_eq!(onboarding(&c, &o).unwrap().welcome, "Hallo", "the rest is saved");
        set_onboarding(&mut c, &o, "Hallo", None, 14, 8).unwrap();
        assert_eq!(start_channel_setting(&c).unwrap(), None, "reset by who sees it");
        set_onboarding(&mut c, &o, "", Some(&log.id), 14, 9).unwrap();
        // A deleted start channel is no start channel.
        delete_channel(&mut c, &log.id).unwrap();
        assert_eq!(onboarding_info(&c).unwrap().start_channel, None);
        // ... and `None` resets it, whoever sends it.
        set_onboarding(&mut c, &x, "", None, 0, 5).unwrap();
        assert_eq!(start_channel_setting(&c).unwrap(), None);
        assert_eq!(onboarding(&c, &o).unwrap().pending_days, 0);
    }

    fn due_of(c: &Connection, user: &str) -> Option<i64> {
        snapshot(c, user, &|_| false).unwrap().consent_due
    }
    fn sorted_ids(mut v: Vec<String>) -> Vec<String> {
        v.sort();
        v
    }

    #[test]
    fn asking_everyone_with_a_deadline_leaves_rights_alone_until_the_time() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        give(&c, &a, "moderator");
        let a_before = member(&c, &a).unwrap();
        let b_id = c.query_row("SELECT id FROM users WHERE name = 'B'", [], |r| r.get::<_, String>(0)).unwrap();
        // A second owner that never consents.
        let x = keyed(&mut c, "X", 13, 1).user_id;
        give(&c, &x, "owner");
        assert!(matches!(publish_rules(&mut c, &o, "R", RulesAsk::Everyone { days: singularity_protocol::MAX_CONSENT_DAYS + 1 }, 2), Err(StoreError::Invalid)));
        let at = 100;
        let due = at + 14 * DAY;
        let (version, tell) = publish_rules(&mut c, &o, "Regeln", RulesAsk::Everyone { days: 14 }, at).unwrap();
        assert_eq!(version, 1);
        // Told: the admitted members without a consent; not the owners.
        assert_eq!(sorted_ids(tell), sorted_ids(vec![a.clone(), b_id.clone()]));
        // A newcomer waits as always and is not told about a deadline.
        let w = keyed(&mut c, "W", 14, at + 1);
        assert!(w.pending);
        assert_eq!(onboarding(&c, &o).unwrap().versions[0].due_at, Some(due));
        // Until the time nothing changes; the deadline is in my snapshot.
        let perms = perms_of(&c, &a).unwrap();
        assert!(enforce_rules(&mut c, due - 1).unwrap().is_empty());
        assert!(!is_pending(&c, &a) && perms_of(&c, &a).unwrap() == perms);
        assert_eq!((due_of(&c, &a), due_of(&c, &b_id), due_of(&c, &o), due_of(&c, &x), due_of(&c, &w.user_id)), (Some(due), Some(due), None, None, None));
        // Who consents in between keeps everything and has no deadline.
        assert_eq!(accept_rules(&mut c, &b_id, 1, at + DAY).unwrap(), (member(&c, &b_id).unwrap(), false));
        assert!(!is_pending(&c, &b_id));
        assert_eq!(due_of(&c, &b_id), None);
        // At the time exactly those without a consent wait; an owner never.
        assert_eq!(enforce_rules(&mut c, due).unwrap(), vec![a.clone()]);
        assert!(is_pending(&c, &a) && !is_pending(&c, &b_id) && !is_pending(&c, &o) && !is_pending(&c, &x));
        assert_eq!(perms_of(&c, &a).unwrap(), 0);
        assert_eq!(due_of(&c, &a), None, "a waiting member has no deadline");
        // Roles are untouched.
        assert_eq!(member(&c, &a).unwrap().roles, a_before.roles);
        let line = audit_log(&c, &o).unwrap().into_iter().find(|e| e.action == "rules-enforced").unwrap();
        assert_eq!((line.actor_name.as_str(), line.detail.as_str()), ("Server", "1"));
        // A second run changes nothing.
        assert!(enforce_rules(&mut c, due + DAY).unwrap().is_empty());
        assert_eq!(actions(&c, &o).iter().filter(|(a, ..)| a == "rules-enforced").count(), 1);
        // The clean-up never takes who was admitted before.
        assert!(sweep_pending(&mut c, due + 400 * DAY).unwrap().contains(&w.user_id));
        assert!(is_pending(&c, &a));
        // Consenting admits it again, with its roles.
        assert!(accept_rules(&mut c, &a, 1, due + 2 * DAY).unwrap().1);
        assert!(!is_pending(&c, &a) && perms_of(&c, &a).unwrap() == perms);
    }

    #[test]
    fn asking_everyone_at_once_takes_effect_at_the_publication() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        let b = c.query_row("SELECT id FROM users WHERE name = 'B'", [], |r| r.get::<_, String>(0)).unwrap();
        let (_, tell) = publish_rules(&mut c, &o, "Regeln", RulesAsk::Everyone { days: 0 }, 5).unwrap();
        assert_eq!(sorted_ids(tell), sorted_ids(vec![a.clone(), b.clone()]));
        assert_eq!(sorted_ids(enforce_rules(&mut c, 5).unwrap()), sorted_ids(vec![a.clone(), b.clone()]));
        assert!(is_pending(&c, &a) && is_pending(&c, &b) && !is_pending(&c, &o));
        assert!(enforce_rules(&mut c, 6).unwrap().is_empty());
    }

    #[test]
    fn the_current_version_decides_about_the_deadline() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        publish_rules(&mut c, &o, "Regeln", RulesAsk::Everyone { days: 14 }, 2).unwrap();
        assert_eq!(due_of(&c, &a), Some(2 + 14 * DAY));
        // A version for new members only cancels the open deadline.
        let (version, tell) = publish_rules(&mut c, &o, "Regeln, korrigiert", RulesAsk::NewMembers, 3).unwrap();
        assert_eq!(version, 2);
        assert!(tell.is_empty(), "nobody is asked");
        assert_eq!(due_of(&c, &a), None);
        assert!(enforce_rules(&mut c, 2 + 30 * DAY).unwrap().is_empty());
        assert!(!is_pending(&c, &a));
        assert!(!actions(&c, &o).iter().any(|(a, ..)| a == "rules-enforced"));
        // Without rules nothing is carried out either.
        publish_rules(&mut c, &o, "Regeln 3", RulesAsk::Everyone { days: 1 }, 4).unwrap();
        retire_rules(&mut c, &o, 5).unwrap();
        assert!(enforce_rules(&mut c, 4 + 2 * DAY).unwrap().is_empty());
        assert!(!is_pending(&c, &a));
    }

    #[test]
    fn a_member_admitted_before_needs_the_consent_only() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        let b = c.query_row("SELECT id FROM users WHERE name = 'B'", [], |r| r.get::<_, String>(0)).unwrap();
        // A required question asked at join, added after A and B were admitted.
        set_questions(&mut c, &o, 0, &[required_q("Spiel", "WoW")], 1).unwrap();
        publish_rules(&mut c, &o, "Regeln", RulesAsk::Everyone { days: 0 }, 2).unwrap();
        assert_eq!(enforce_rules(&mut c, 2).unwrap().len(), 2);
        // The consent alone admits A again.
        assert!(accept_rules(&mut c, &a, 1, 3).unwrap().1);
        assert!(!is_pending(&c, &a));
        // Rules off: B, which only lacked the consent, is admitted too.
        let admitted = retire_rules(&mut c, &o, 4).unwrap();
        assert_eq!(admitted.iter().map(|m| m.user_id.as_str()).collect::<Vec<_>>(), vec![b.as_str()]);
        assert!(!is_pending(&c, &b));
        // A newcomer still needs the answer.
        publish_rules(&mut c, &o, "Regeln 2", RulesAsk::NewMembers, 5).unwrap();
        let n = keyed(&mut c, "N", 20, 6);
        assert!(!accept_rules(&mut c, &n.user_id, 2, 7).unwrap().1);
        assert!(is_pending(&c, &n.user_id));
    }

    #[test]
    fn a_former_owner_waits_from_the_next_tick_after_the_deadline() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        let b = c.query_row("SELECT id FROM users WHERE name = 'B'", [], |r| r.get::<_, String>(0)).unwrap();
        // A second owner that never consents.
        let x = keyed(&mut c, "X", 13, 1).user_id;
        give(&c, &x, "owner");
        let at = 100;
        let due = at + 14 * DAY;
        publish_rules(&mut c, &o, "Regeln", RulesAsk::Everyone { days: 14 }, at).unwrap();
        accept_rules(&mut c, &b, 1, at + 1).unwrap();
        assert_eq!(enforce_rules(&mut c, due).unwrap(), vec![a.clone()]);
        assert!(!is_pending(&c, &x));
        // After the deadline X hands its role to B and becomes an admin.
        transfer_owner(&mut c, &x, &b, due + 10).unwrap();
        assert_eq!(due_of(&c, &x), Some(due), "past, until the next tick");
        assert_eq!(enforce_rules(&mut c, due + 11).unwrap(), vec![x.clone()]);
        assert!(is_pending(&c, &x) && !is_pending(&c, &b));
        assert_eq!(perms_of(&c, &x).unwrap(), 0);
        assert_eq!(due_of(&c, &x), None);
        let enforced = |c: &Connection| actions(c, &o).iter().filter(|(a, ..)| a == "rules-enforced").count();
        assert_eq!(enforced(&c), 2);
        // Further ticks change nothing and write no line.
        for t in [due + 12, due + DAY, due + 30 * DAY] {
            assert!(enforce_rules(&mut c, t).unwrap().is_empty());
        }
        assert_eq!(enforced(&c), 2);
        // Its consent lets it in again, as an admin.
        assert!(accept_rules(&mut c, &x, 1, due + 31 * DAY).unwrap().1);
        assert!(!is_pending(&c, &x) && perms_of(&c, &x).unwrap() != 0);
    }

    #[test]
    fn a_newer_deadline_is_carried_out_once_more() {
        let (_d, mut c) = db();
        let (o, a, _log, _funk) = rules_world(&mut c);
        publish_rules(&mut c, &o, "Regeln", RulesAsk::Everyone { days: 0 }, 2).unwrap();
        assert_eq!(enforce_rules(&mut c, 2).unwrap().len(), 2);
        assert!(accept_rules(&mut c, &a, 1, 3).unwrap().1);
        // Version 2: who waits already does not start to wait again.
        let (_, tell) = publish_rules(&mut c, &o, "Regeln 2", RulesAsk::Everyone { days: 0 }, 4).unwrap();
        assert_eq!(tell, vec![a.clone()], "only the admitted are told");
        assert_eq!(enforce_rules(&mut c, 4).unwrap(), vec![a.clone()]);
        assert_eq!(actions(&c, &o).iter().filter(|(a, ..)| a == "rules-enforced").count(), 2);
    }
}
