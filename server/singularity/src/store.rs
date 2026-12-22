//! Synchronous store functions over the keyed connection. Each multi-statement
//! operation runs in one transaction; the WebSocket layer calls them through
//! `Db::call`.

use std::fmt;

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use singularity_protocol::{
    clean_name, Category, Channel, ChannelKind, Invite, Member, Role, Snapshot, ERR_BAD_INVITE, ERR_BAD_OWNER_CODE, ERR_INVALID,
    ERR_LAST_OWNER, ERR_LEFT, ERR_LIMIT, ERR_NOT_EMPTY, ERR_NOT_FOUND, KEM_PUB_LEN, MAX_CATEGORIES, MAX_CHANNELS, ROLE_MEMBER, ROLE_OWNER,
    SIGN_PUB_LEN,
};

use crate::codes::{hash_code, new_invite_code, password_matches};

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

fn new_id() -> String {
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

const MEMBER_COLS: &str = "id, name, sign_pub, kem_pub";

fn member_from(c: &Connection, id: String, name: String, sign: Vec<u8>, kem: Vec<u8>) -> R<Member> {
    let mut s = c.prepare("SELECT role_id FROM user_roles WHERE user_id = ?1 ORDER BY role_id")?;
    let roles = s.query_map(params![id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(Member { user_id: id, name, sign_pub: B64.encode(sign), kem_pub: B64.encode(kem), online: false, roles })
}

pub fn member(c: &Connection, user_id: &str) -> R<Member> {
    let row = c
        .query_row(&format!("SELECT {MEMBER_COLS} FROM users WHERE id = ?1"), params![user_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    let (id, name, sign, kem) = row.ok_or(StoreError::NotFound)?;
    member_from(c, id, name, sign, kem)
}

pub fn snapshot(c: &Connection, me: &str, online: &dyn Fn(&str) -> bool) -> R<Snapshot> {
    let meta = server_meta(c)?;
    let categories = list_categories(c)?;
    let channels = {
        let mut s = c.prepare(
            "SELECT id, COALESCE(category_id, ''), kind, name, position, e2e FROM channels ORDER BY category_id, position",
        )?;
        let rows = s.query_map([], channel_row)?.collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().collect::<R<Vec<_>>>()?
    };
    let roles = {
        let mut s = c.prepare("SELECT id, name, perms, builtin FROM roles ORDER BY id")?;
        let rows = s
            .query_map([], |r| {
                Ok(Role { id: r.get(0)?, name: r.get(1)?, perms: r.get::<_, i64>(2)? as u64, builtin: r.get::<_, i64>(3)? != 0 })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    let raw = {
        let mut s = c.prepare(&format!("SELECT {MEMBER_COLS} FROM users WHERE left_at IS NULL ORDER BY created_at, id"))?;
        let rows = s
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<Vec<(String, String, Vec<u8>, Vec<u8>)>, _>>()?;
        rows
    };
    let mut members = Vec::with_capacity(raw.len());
    for (id, name, sign, kem) in raw {
        let mut m = member_from(c, id, name, sign, kem)?;
        m.online = online(&m.user_id);
        members.push(m);
    }
    let whisper_blocks = whisper_blocks_of(c, me)?;
    Ok(Snapshot { server_id: meta.server_id, server_name: meta.server_name, me: me.to_string(), categories, channels, roles, members, voice: vec![], whisper_blocks })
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
    let invite_id = usable_invite(&tx, invite_code, now)?;
    tx.execute("UPDATE invites SET uses = uses + 1 WHERE id = ?1", params![invite_id])?;
    let id = new_id();
    tx.execute(
        "INSERT INTO users (id, name, sign_pub, kem_pub, created_at, last_seen) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![id, name, sign_pub, kem_pub, now],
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
    tx.execute("UPDATE users SET left_at = ?2 WHERE id = ?1", params![user_id, now])?;
    tx.execute("DELETE FROM user_roles WHERE user_id = ?1", params![user_id])?;
    // Leaving is a soft delete, so no cascade removes these.
    tx.execute("DELETE FROM whisper_blocks WHERE user_id = ?1 OR blocked_id = ?1", params![user_id])?;
    tx.commit()?;
    Ok(())
}

/// `Left` for a user who has left: that is a refusal of the command, not
/// merely "no permissions".
pub fn perms_of(c: &Connection, user_id: &str) -> R<u64> {
    require_live(c, user_id)?;
    let mut s = c.prepare("SELECT r.perms FROM user_roles ur JOIN roles r ON r.id = ur.role_id WHERE ur.user_id = ?1")?;
    let perms = s.query_map(params![user_id], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(perms.into_iter().fold(0u64, |acc, p| acc | p as u64))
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

pub fn claim_owner(c: &mut Connection, user_id: &str, code: &str) -> R<Member> {
    let tx = begin(c)?;
    let stored = meta_get(&tx, OWNER_CODE_KEY)?.ok_or(StoreError::BadOwnerCode)?;
    if !password_matches(&stored, &hash_code(code)) {
        return Err(StoreError::BadOwnerCode);
    }
    require_live(&tx, user_id)?;
    tx.execute("INSERT OR IGNORE INTO user_roles (user_id, role_id) VALUES (?1, ?2)", params![user_id, ROLE_OWNER])?;
    tx.execute("DELETE FROM meta WHERE key = ?1", params![OWNER_CODE_KEY])?;
    let m = member(&tx, user_id)?;
    tx.commit()?;
    Ok(m)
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

fn list_categories(c: &Connection) -> R<Vec<Category>> {
    let mut s = c.prepare("SELECT id, name, position FROM categories ORDER BY position, id")?;
    let rows = s.query_map([], category_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn category_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Category> {
    Ok(Category { id: r.get(0)?, name: r.get(1)?, position: r.get::<_, i64>(2)? as u32 })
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
    Ok(Ok(Channel { id: r.get(0)?, category_id: r.get(1)?, kind, name: r.get(3)?, position: r.get::<_, i64>(4)? as u32, e2e: r.get::<_, i64>(5)? != 0 }))
}

const CHANNEL_COLS: &str = "id, COALESCE(category_id, ''), kind, name, position, e2e";

fn get_category(c: &Connection, id: &str) -> R<Category> {
    c.query_row("SELECT id, name, position FROM categories WHERE id = ?1", params![id], category_row)
        .optional()?
        .ok_or(StoreError::NotFound)
}

fn get_channel(c: &Connection, id: &str) -> R<Channel> {
    c.query_row(&format!("SELECT {CHANNEL_COLS} FROM channels WHERE id = ?1"), params![id], channel_row)
        .optional()?
        .ok_or(StoreError::NotFound)?
}

pub fn channel(c: &Connection, id: &str) -> R<Channel> {
    get_channel(c, id)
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
    Ok(Category { id, name, position: n as u32 })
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

pub fn create_channel(c: &mut Connection, category_id: &str, kind: ChannelKind, name: &str) -> R<Channel> {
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
    tx.commit()?;
    Ok(Channel { id, category_id: category_id.to_string(), kind, name, position: pos as u32, e2e: false })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::*;
    use crate::db::test_conn;
    use rusqlite::Connection;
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
        assert_eq!(perms_of(&c, &m.user_id).unwrap(), 7);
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
        assert!(matches!(claim_owner(&mut c, &a.user_id, "AAAA-AAAA-AAAA"), Err(StoreError::BadOwnerCode)));
        assert!(!has_owner(&c).unwrap());
        let m = claim_owner(&mut c, &a.user_id, &code.to_lowercase()).unwrap();
        assert!(m.roles.iter().any(|r| r == "owner"));
        assert!(has_owner(&c).unwrap());
        assert!(matches!(claim_owner(&mut c, &b.user_id, &code), Err(StoreError::BadOwnerCode)));
    }

    #[test]
    fn claim_owner_without_a_stored_code_fails() {
        let (_d, mut c) = db();
        let a = user(&mut c, "A");
        assert!(matches!(claim_owner(&mut c, &a.user_id, "AAAA-AAAA-AAAA"), Err(StoreError::BadOwnerCode)));
    }

    #[test]
    fn a_second_owner_code_adds_an_owner() {
        let (_d, mut c) = db();
        let a = user(&mut c, "A");
        let b = user(&mut c, "B");
        for u in [&a, &b] {
            let code = new_owner_code();
            set_owner_code(&mut c, &code).unwrap();
            claim_owner(&mut c, &u.user_id, &code).unwrap();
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
        claim_owner(&mut c, &a.user_id, &code).unwrap();
        assert!(matches!(leave(&mut c, &a.user_id, 9), Err(StoreError::LastOwner)));
        let code = new_owner_code();
        set_owner_code(&mut c, &code).unwrap();
        claim_owner(&mut c, &b.user_id, &code).unwrap();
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
        assert!(matches!(claim_owner(&mut c, &a.user_id, &code), Err(StoreError::Left)));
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
        let a = create_category(&mut c, "A").unwrap();
        let b = create_category(&mut c, "B").unwrap();
        let cc = create_category(&mut c, "C").unwrap();
        assert_eq!((a.position, b.position, cc.position), (0, 1, 2));
        let ch = move_category(&mut c, &cc.id, 0).unwrap();
        assert_eq!(ch.len(), 3);
        assert_eq!(positions(&ch), vec![("C".into(), 0), ("A".into(), 1), ("B".into(), 2)]);
        let ch = move_category(&mut c, &a.id, 99).unwrap();
        assert_eq!(positions(&ch).last().unwrap(), &("A".to_string(), 2));
        let snap = snapshot(&c, "x", &|_| false).unwrap();
        assert_eq!(positions(&snap.categories), vec![("C".into(), 0), ("B".into(), 1), ("A".into(), 2)]);

        let rest = delete_category(&mut c, &b.id).unwrap();
        assert_eq!(positions(&rest), vec![("A".into(), 1)]);
        let snap = snapshot(&c, "x", &|_| false).unwrap();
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
        let snap = snapshot(&c, "x", &|_| false).unwrap();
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
        assert_eq!(s.roles.len(), 2);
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
}
