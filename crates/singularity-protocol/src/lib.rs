//! Wire types and pure rules shared by the Singularity server and client.
//!
//! Versions are matched exactly via `Hello { proto }`; there are no
//! compatibility shims and no `#[serde(default)]` on wire types.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub mod voice;

pub const SINGULARITY_PROTOCOL_VERSION: u32 = 2;
pub const MAX_CATEGORIES: usize = 64;
pub const MAX_CHANNELS: usize = 500;
pub const NAME_MAX: usize = 64;
pub const SIGN_PUB_LEN: usize = 32;
/// X25519 || ML-KEM-768 encapsulation key.
pub const KEM_PUB_LEN: usize = 32 + 1184;
pub const NONCE_LEN: usize = 32;
pub const ROLE_OWNER: &str = "owner";
pub const ROLE_MEMBER: &str = "member";

// Error codes. The first six are terminal: the client must not reconnect.
pub const ERR_PROTOCOL_MISMATCH: &str = "protocol-mismatch";
pub const ERR_BAD_SIGNATURE: &str = "bad-signature";
pub const ERR_UNKNOWN_USER: &str = "unknown-user";
pub const ERR_SUPERSEDED: &str = "superseded";
pub const ERR_LEFT: &str = "left";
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

/// True for error codes after which the server closes the socket (after
/// sending the error). It does not by itself mean "stop for good": the client
/// treats `too-many-attempts` as "retry later" (the server's throttle is
/// temporary) and stops reconnecting only for the others.
pub fn is_terminal(code: &str) -> bool {
    matches!(
        code,
        ERR_PROTOCOL_MISMATCH | ERR_BAD_SIGNATURE | ERR_UNKNOWN_USER | ERR_SUPERSEDED | ERR_LEFT | ERR_TOO_MANY_ATTEMPTS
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
    pub const ALL: u64 = (1 << 16) - 1;
    pub const MEMBER_DEFAULT: u64 = SEE_CHANNEL | JOIN | SPEAK;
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub id: Id,
    pub category_id: Id,
    pub kind: ChannelKind,
    pub name: String,
    pub position: u32,
    pub e2e: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceStateInfo {
    pub user_id: Id,
    pub channel_id: Id,
    pub muted: bool,
    pub deafened: bool,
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
    CreateCategory { name: String },
    RenameCategory { id: Id, name: String },
    MoveCategory { id: Id, position: u32 },
    DeleteCategory { id: Id },
    CreateChannel { category_id: Id, kind: ChannelKind, name: String },
    RenameChannel { id: Id, name: String },
    MoveChannel { id: Id, category_id: Id, position: u32 },
    DeleteChannel { id: Id },
    CreateInvite { expires_in_secs: Option<u64>, max_uses: Option<u32> },
    ListInvites,
    RevokeInvite { id: Id },
    Leave,
    Ping,
    /// `sid` is 8 random bytes as hex, picked by the client so it can sign its
    /// session KEM key before the reply.
    VoiceJoin { channel_id: Id, sid: String, kem_pub: String, kem_sig: String },
    VoiceLeave,
    VoiceSetState { muted: bool, deafened: bool },
    SetVoiceEncryption { channel_id: Id, on: bool },
    VoiceKeys { keys: Vec<VoiceKeyOut> },
    VoiceKeyRequest { from: Id },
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
    CategoryUpserted { category: Category },
    CategoryDeleted { id: Id },
    ChannelUpserted { channel: Channel },
    ChannelDeleted { id: Id },
    MemberUpserted { member: Member },
    MemberLeft { user_id: Id },
    Presence { user_id: Id, online: bool },
    VoiceJoined { req: u32, channel_id: Id, session: VoiceSession, peers: Vec<VoicePeerInfo>, secret: Option<VoiceSecretInfo> },
    /// To all members; `None` = left voice.
    VoiceState { user_id: Id, state: Option<VoiceStateInfo> },
    VoicePeerJoined { peer: VoicePeerInfo },
    VoicePeerLeft { user_id: Id },
    VoiceSecret { secret: VoiceSecretInfo },
    VoiceKey { from: Id, epoch: u32, kem: Option<String>, wrapped: String, sig: String },
    VoiceKeyRequested { by: Id },
    VoiceModeChanged { channel_id: Id, e2e: bool, by: Id },
    /// To the user whose voice session the server ended: "channel-deleted", "superseded" or
    /// "reset" (the room's secret generation is exhausted).
    VoiceEnded { reason: String },
}

impl Snapshot {
    /// Applies an event; returns false for non-event messages (state untouched).
    /// Order is whatever arrives; sorting is the consumer's job.
    pub fn apply(&mut self, ev: &ServerMsg) -> bool {
        match ev {
            ServerMsg::ServerRenamed { name } => self.server_name = name.clone(),
            ServerMsg::CategoryUpserted { category } => upsert(&mut self.categories, category, |c| &c.id),
            ServerMsg::CategoryDeleted { id } => self.categories.retain(|c| &c.id != id),
            ServerMsg::ChannelUpserted { channel } => upsert(&mut self.channels, channel, |c| &c.id),
            ServerMsg::ChannelDeleted { id } => {
                self.channels.retain(|c| &c.id != id);
                self.voice.retain(|v| &v.channel_id != id);
            }
            ServerMsg::MemberUpserted { member } => upsert(&mut self.members, member, |m| &m.user_id),
            ServerMsg::MemberLeft { user_id } => {
                self.members.retain(|m| &m.user_id != user_id);
                self.voice.retain(|v| &v.user_id != user_id);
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

    /// OR of the perms of `user`'s roles; 0 for an unknown user.
    pub fn perms_of(&self, user: &str) -> u64 {
        let Some(m) = self.members.iter().find(|m| m.user_id == user) else {
            return 0;
        };
        self.roles.iter().filter(|r| m.roles.contains(&r.id)).fold(0, |acc, r| acc | r.perms)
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

/// Trimmed name if it is 1..=NAME_MAX chars and has no control characters
/// and no bidi override/isolate characters (U+202A..=U+202E, U+2066..=U+2069).
pub fn clean_name(raw: &str) -> Option<String> {
    let t = raw.trim();
    let n = t.chars().count();
    if n == 0 || n > NAME_MAX {
        return None;
    }
    if t.chars().any(|c| c.is_control() || ('\u{202A}'..='\u{202E}').contains(&c) || ('\u{2066}'..='\u{2069}').contains(&c)) {
        return None;
    }
    Some(t.to_string())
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
        Category { id: id.into(), name: format!("cat-{id}"), position: pos }
    }
    fn chan(id: &str, cat_id: &str) -> Channel {
        Channel { id: id.into(), category_id: cat_id.into(), kind: ChannelKind::Voice, name: format!("ch-{id}"), position: 0, e2e: false }
    }
    fn member(id: &str, roles: &[&str], online: bool) -> Member {
        Member { user_id: id.into(), name: id.into(), sign_pub: "c2ln".into(), kem_pub: "a2Vt".into(), online, roles: roles.iter().map(|r| r.to_string()).collect() }
    }
    fn snap() -> Snapshot {
        Snapshot {
            server_id: "sid".into(),
            server_name: "Srv".into(),
            me: "a".into(),
            categories: vec![cat("c1", 0)],
            channels: vec![chan("h1", "c1")],
            roles: vec![
                Role { id: ROLE_OWNER.into(), name: "Owner".into(), perms: perm::ALL, builtin: true },
                Role { id: ROLE_MEMBER.into(), name: "Member".into(), perms: perm::MEMBER_DEFAULT, builtin: true },
            ],
            members: vec![member("a", &[ROLE_OWNER], true), member("b", &[ROLE_MEMBER], false)],
            voice: vec![],
        }
    }
    fn voice_state(user: &str, ch: &str) -> VoiceStateInfo {
        VoiceStateInfo { user_id: user.into(), channel_id: ch.into(), muted: false, deafened: false }
    }
    fn voice_peer() -> VoicePeerInfo {
        VoicePeerInfo { user_id: "a".into(), index: 4, sid: "00112233aabbccdd".into(), kem_pub: "k".into(), kem_sig: "s".into() }
    }
    fn voice_session() -> VoiceSession {
        VoiceSession { sid: "00112233aabbccdd".into(), key_c2s: "a".into(), key_s2c: "b".into(), udp_port: 9000, index: 1 }
    }
    fn voice_key_out() -> VoiceKeyOut {
        VoiceKeyOut { to: "u".into(), epoch: 1, kem: None, wrapped: "w".into(), sig: "s".into() }
    }
    fn invite() -> Invite {
        Invite { id: "i1".into(), created_by: Some("a".into()), created_at: 100, expires_at: None, max_uses: Some(3), uses: 1, revoked: false }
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
            ClientMsg::CreateCategory { name: "n".into() },
            ClientMsg::RenameCategory { id: "i".into(), name: "n".into() },
            ClientMsg::MoveCategory { id: "i".into(), position: 2 },
            ClientMsg::DeleteCategory { id: "i".into() },
            ClientMsg::CreateChannel { category_id: "c".into(), kind: ChannelKind::Text, name: "n".into() },
            ClientMsg::RenameChannel { id: "i".into(), name: "n".into() },
            ClientMsg::MoveChannel { id: "i".into(), category_id: "c".into(), position: 1 },
            ClientMsg::DeleteChannel { id: "i".into() },
            ClientMsg::CreateInvite { expires_in_secs: Some(60), max_uses: None },
            ClientMsg::ListInvites,
            ClientMsg::RevokeInvite { id: "i".into() },
            ClientMsg::Leave,
            ClientMsg::Ping,
            ClientMsg::VoiceJoin { channel_id: "c".into(), sid: "00112233aabbccdd".into(), kem_pub: "k".into(), kem_sig: "s".into() },
            ClientMsg::VoiceLeave,
            ClientMsg::VoiceSetState { muted: true, deafened: false },
            ClientMsg::SetVoiceEncryption { channel_id: "c".into(), on: true },
            ClientMsg::VoiceKeys { keys: vec![voice_key_out()] },
            ClientMsg::VoiceKeyRequest { from: "u".into() },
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
            ServerMsg::CategoryUpserted { category: cat("c", 1) },
            ServerMsg::CategoryDeleted { id: "c".into() },
            ServerMsg::ChannelUpserted { channel: chan("h", "c") },
            ServerMsg::ChannelDeleted { id: "h".into() },
            ServerMsg::MemberUpserted { member: member("m", &[], true) },
            ServerMsg::MemberLeft { user_id: "m".into() },
            ServerMsg::Presence { user_id: "m".into(), online: false },
            ServerMsg::VoiceJoined { req: 6, channel_id: "c".into(), session: voice_session(), peers: vec![voice_peer()], secret: Some(VoiceSecretInfo { epoch: 2, secret: "sec".into() }) },
            ServerMsg::VoiceJoined { req: 7, channel_id: "c".into(), session: voice_session(), peers: vec![], secret: None },
            ServerMsg::VoiceState { user_id: "a".into(), state: Some(voice_state("a", "c")) },
            ServerMsg::VoiceState { user_id: "a".into(), state: None },
            ServerMsg::VoicePeerJoined { peer: voice_peer() },
            ServerMsg::VoicePeerLeft { user_id: "a".into() },
            ServerMsg::VoiceSecret { secret: VoiceSecretInfo { epoch: 3, secret: "sec".into() } },
            ServerMsg::VoiceKey { from: "a".into(), epoch: 1, kem: Some("k".into()), wrapped: "w".into(), sig: "s".into() },
            ServerMsg::VoiceKey { from: "a".into(), epoch: 1, kem: None, wrapped: "w".into(), sig: "s".into() },
            ServerMsg::VoiceKeyRequested { by: "a".into() },
            ServerMsg::VoiceModeChanged { channel_id: "c".into(), e2e: true, by: "a".into() },
            ServerMsg::VoiceEnded { reason: "superseded".into() },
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

    #[test]
    fn version_and_perm_bits_part_2() {
        assert_eq!(SINGULARITY_PROTOCOL_VERSION, 2);
        assert_eq!(perm::MANAGE_VOICE_ENCRYPTION, 32768);
        assert_eq!(perm::ALL, 65535);
        assert_eq!(perm::MEMBER_DEFAULT, 7);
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
}
