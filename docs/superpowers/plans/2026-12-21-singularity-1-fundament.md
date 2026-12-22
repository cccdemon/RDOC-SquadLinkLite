# SubraumSingularity Part 1 (Fundament) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A persistent, self-hosted server you can start in Docker, claim as owner, invite people to and structure into categories/channels, plus a subraum client that keeps several such servers connected at once. No voice, no text yet.

**Architecture:** Three new workspace crates. `crates/singularity-protocol` holds the JSON wire types and the shared pure rules. `server/singularity` is an axum WebSocket server over an encrypted SQLite file. `apps/singularity-client` owns identities, the passphrase vault and one reconnecting WebSocket per server; the Tauri shell exposes it through `sg_*` commands and a `singularity` event, and the React UI renders tabs, channel tree and dialogs. The mesh code (`crates/protocol`, `apps/companion-core`, `server/init`) is not touched.

**Tech Stack:** Rust (axum 0.7, tokio, tokio-tungstenite 0.24, rusqlite + `bundled-sqlcipher`, ed25519-dalek 2, x25519-dalek 2, ml-kem 0.2, argon2 0.5, chacha20poly1305 0.10, keyring 3, rustls 0.23/ring), Tauri v2, React + TypeScript, vitest.

**Spec:** `docs/superpowers/specs/2026-12-21-singularity-1-fundament-design.md` (German). Umbrella decisions: `docs/superpowers/specs/2026-12-21-singularity-overview-design.md`. Approved mockup: `.superpowers/brainstorm/1498-1797857266/content/layout-v2.html`. Read all three before starting a task.

## Global Constraints

- Local Windows `cargo` does not work. Every cargo command runs in the test image (build once: `docker build -t subraum-test -f e2e/Dockerfile.test e2e`). In Git Bash, first `export MSYS_NO_PATHCONV=1`. Shorthands used below:
  - `WS` = `docker run --rm -v "$PWD:/work" -v subraum-target:/target -w /work subraum-test`
  - `TAURI` = `docker run --rm -v "$PWD:/work" -v subraum-target-tauri:/target -w /work/apps/companion/src-tauri subraum-test`
  - `FE` = `docker run --rm -v "$PWD:/work" -w /work/apps/companion subraum-test`
- `cargo clippy --all-targets -- -D warnings` must stay clean in both cargo roots; clippy warnings fail CI.
- Rust tests live in `#[cfg(test)]` modules inside the source files. Where env/IO gets in the way, split `from_env()` → `from_values(...)`; do not mock.
- Code, comments and commit messages are English. UI strings and `deploy/singularity/README.md` are German.
- `crates/protocol`, `apps/companion-core` and `server/init` must not change. Code needed from them (TLS pinning verifier, `server_url_ok`, `client_ip`, self-signed cert generation) is **copied**, not imported, so the new crates do not pull in WebRTC/audio.
- `apps/companion/src/App.tsx` and `apps/companion/src-tauri/src/lib.rs` are being edited in another worktree (`.claude/worktrees/channel-talk-keys`). Keep edits to those two files to the few lines each task names; everything else goes into new files.
- The private keys and the passphrase never cross IPC: no `sg_*` command returns them and no event carries them.
- No `#[serde(default)]` on wire types; any wire change bumps `SINGULARITY_PROTOCOL_VERSION`.
- Limits (exact): 64 categories, 500 channels, names 1–64 chars after trim with no control characters.
- UI must not look like Discord: no server bubbles, no avatars, no `#`, no chat bubbles. Follow the rules already written in `apps/companion/src/style.css` (copper only for the single primary action of a view, patina for selection, mono for technical text).
- `docs/superpowers/` is intentionally untracked. Do not `git add` it.
- Commit after every task with the message the task gives.

## Review Focus

Conditions the spec implies that a user will hit; each is pinned by a test in the task named.

1. **Wrong `DATA_KEY` on an existing database** → the server exits with a message naming `DATA_KEY`; it never creates a fresh database over the old one. (Task 2)
2. **Vault file truncated, corrupted or from a newer format** → the app reports it as damage (not as "wrong passphrase") and leaves the file byte-for-byte untouched; the Mesh tab keeps working. (Task 6, Task 7)
3. **Same identity online on two devices** → the newer connection wins; the older gets `superseded`, shows that text and does not reconnect in a loop. (Task 4, Task 7)
4. **Pinned certificate changed** (server lost its cert, or a man-in-the-middle) → hard failure with the new fingerprint shown for re-confirmation; never silently accepted. (Task 7)
5. **Hostile or odd names** (HTML, 5 000 chars, only whitespace, control characters, right-to-left overrides) in server, channel and display names → rejected at both ends beyond the limits, otherwise rendered as plain text. (Task 1, Task 5, Task 10)

---

### Task 1: Protocol crate

**Files:**
- Create: `crates/singularity-protocol/Cargo.toml`, `crates/singularity-protocol/src/lib.rs`
- Modify: `Cargo.toml` (workspace `members`: add `"crates/singularity-protocol"`)

**Interfaces:**
- Consumes: nothing.
- Produces (all `pub`, all wire types `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`):

```rust
pub const SINGULARITY_PROTOCOL_VERSION: u32 = 1;
pub const MAX_CATEGORIES: usize = 64;
pub const MAX_CHANNELS: usize = 500;
pub const NAME_MAX: usize = 64;
pub const SIGN_PUB_LEN: usize = 32;
pub const KEM_PUB_LEN: usize = 32 + 1184; // X25519 || ML-KEM-768 encapsulation key
pub const NONCE_LEN: usize = 32;
pub const ROLE_OWNER: &str = "owner";
pub const ROLE_MEMBER: &str = "member";

// error codes
pub const ERR_PROTOCOL_MISMATCH: &str = "protocol-mismatch";   // terminal
pub const ERR_BAD_SIGNATURE: &str = "bad-signature";           // terminal
pub const ERR_UNKNOWN_USER: &str = "unknown-user";             // terminal
pub const ERR_SUPERSEDED: &str = "superseded";                 // terminal
pub const ERR_LEFT: &str = "left";                             // terminal
pub const ERR_TOO_MANY_ATTEMPTS: &str = "too-many-attempts";   // terminal
pub const ERR_BAD_INVITE: &str = "bad-invite";
pub const ERR_BAD_PASSWORD: &str = "bad-password";
pub const ERR_BAD_OWNER_CODE: &str = "bad-owner-code";
pub const ERR_FORBIDDEN: &str = "forbidden";
pub const ERR_INVALID: &str = "invalid";
pub const ERR_LIMIT: &str = "limit";
pub const ERR_NOT_FOUND: &str = "not-found";
pub const ERR_NOT_EMPTY: &str = "not-empty";
pub const ERR_LAST_OWNER: &str = "last-owner";
pub fn is_terminal(code: &str) -> bool;

pub mod perm {            // u64 bitfield, persisted — never renumber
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
    pub const ALL: u64 = (1 << 15) - 1;
    pub const MEMBER_DEFAULT: u64 = SEE_CHANNEL | JOIN;
}

pub type Id = String; // UUID v4 text, or "owner"/"member" for built-in roles

#[serde(rename_all = "lowercase")]
pub enum ChannelKind { Voice, Text, Forum }
pub struct Category { pub id: Id, pub name: String, pub position: u32 }
pub struct Channel { pub id: Id, pub category_id: Id, pub kind: ChannelKind, pub name: String, pub position: u32 }
pub struct Role { pub id: Id, pub name: String, pub perms: u64, pub builtin: bool }
pub struct Member { pub user_id: Id, pub name: String, pub sign_pub: String, pub kem_pub: String, pub online: bool, pub roles: Vec<Id> } // keys: standard base64
pub struct Invite { pub id: Id, pub created_by: Option<Id>, pub created_at: i64, pub expires_at: Option<i64>, pub max_uses: Option<u32>, pub uses: u32, pub revoked: bool }
pub struct Snapshot { pub server_id: String, pub server_name: String, pub me: Id, pub categories: Vec<Category>, pub channels: Vec<Channel>, pub roles: Vec<Role>, pub members: Vec<Member> }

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
}
/// Every client frame: `{"req":7,"t":"create_category","name":"Einsatz"}`.
pub struct ClientFrame { pub req: u32, #[serde(flatten)] pub msg: ClientMsg }

#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerMsg {
    Challenge { nonce: String, server_id: String, server_pub: String, server_name: String, has_owner: bool, password_required: bool },
    Welcome { user_id: Id, snapshot: Snapshot },
    Ok { req: u32 },
    Error { req: Option<u32>, code: String, text: String },
    InviteCreated { req: u32, invite: Invite, code: String },
    Invites { req: u32, invites: Vec<Invite> },
    Pong { req: u32 },
    // events (no req)
    ServerRenamed { name: String },
    CategoryUpserted { category: Category },
    CategoryDeleted { id: Id },
    ChannelUpserted { channel: Channel },
    ChannelDeleted { id: Id },
    MemberUpserted { member: Member },
    MemberLeft { user_id: Id },
    Presence { user_id: Id, online: bool },
}

impl Snapshot {
    /// Applies an event; returns false for non-event messages (state untouched).
    pub fn apply(&mut self, ev: &ServerMsg) -> bool;
    /// OR of the perms of `user`'s roles; 0 for an unknown user.
    pub fn perms_of(&self, user: &str) -> u64;
    pub fn has_owner(&self) -> bool; // any member holding ROLE_OWNER
}

/// Trimmed name if it is 1..=NAME_MAX chars and has no control characters
/// (char::is_control) and none of U+202A..=U+202E, U+2066..=U+2069; else None.
pub fn clean_name(raw: &str) -> Option<String>;
pub fn login_payload(nonce: &[u8], server_id: &str, user_id: &str) -> Vec<u8>;      // b"subraum-singularity-login-v1" || nonce || server_id || user_id
pub fn register_payload(nonce: &[u8], server_id: &str, sign_pub: &[u8], kem_pub: &[u8]) -> Vec<u8>; // b"subraum-singularity-register-v1" || nonce || server_id || sign_pub || kem_pub
/// SHA-256(sign_pub || kem_pub), first 10 bytes, upper hex, groups of 4: "4F2A 91C0 77DE B318 0A5C".
pub fn member_fingerprint(sign_pub: &[u8], kem_pub: &[u8]) -> String;
/// Lower hex of SHA-256(server_pub), 64 chars.
pub fn server_id_of(server_pub: &[u8]) -> String;
```

Dependencies: `serde` (derive), `serde_json`, `sha2 = "0.10"`.

- [ ] **Step 1: Write the failing tests** in `lib.rs`:

```rust
#[test] fn client_frame_wire_shape() {
    let f = ClientFrame { req: 7, msg: ClientMsg::CreateCategory { name: "Einsatz".into() } };
    assert_eq!(serde_json::to_string(&f).unwrap(), r#"{"req":7,"t":"create_category","name":"Einsatz"}"#);
    assert_eq!(serde_json::from_str::<ClientFrame>(r#"{"req":7,"t":"create_category","name":"Einsatz"}"#).unwrap(), f);
}
#[test] fn every_message_round_trips() { /* one value per ClientMsg and ServerMsg variant: to_string → from_str == original */ }
#[test] fn channel_kind_is_lowercase() { assert_eq!(serde_json::to_string(&ChannelKind::Forum).unwrap(), r#""forum""#); }
#[test] fn missing_field_is_an_error() {
    assert!(serde_json::from_str::<ClientFrame>(r#"{"req":1,"t":"login","user_id":"x"}"#).is_err()); // sig missing
    assert!(serde_json::from_str::<ClientFrame>(r#"{"t":"ping"}"#).is_err());                          // req missing
}
// Unknown extra fields are ignored on purpose: versions are matched exactly by Hello{proto}, and
// serde's deny_unknown_fields is documented as unsupported together with #[serde(flatten)].
#[test] fn terminal_codes() {
    for c in [ERR_PROTOCOL_MISMATCH, ERR_BAD_SIGNATURE, ERR_UNKNOWN_USER, ERR_SUPERSEDED, ERR_LEFT, ERR_TOO_MANY_ATTEMPTS] { assert!(is_terminal(c)); }
    for c in [ERR_BAD_INVITE, ERR_BAD_PASSWORD, ERR_BAD_OWNER_CODE, ERR_FORBIDDEN, ERR_INVALID, ERR_LIMIT, ERR_NOT_FOUND, ERR_NOT_EMPTY, ERR_LAST_OWNER] { assert!(!is_terminal(c)); }
}
#[test] fn clean_name_rules() {
    assert_eq!(clean_name("  Brücke "), Some("Brücke".into()));
    assert_eq!(clean_name("   "), None);
    assert_eq!(clean_name(&"x".repeat(64)).unwrap().chars().count(), 64);
    assert_eq!(clean_name(&"x".repeat(65)), None);
    assert_eq!(clean_name(&"ü".repeat(64)).unwrap().chars().count(), 64); // chars, not bytes
    assert_eq!(clean_name("a\nb"), None);
    assert_eq!(clean_name("a\u{202E}b"), None);
    assert_eq!(clean_name("<b>x</b>"), Some("<b>x</b>".into())); // legal text; the UI must render it as text
}
#[test] fn fingerprint_format() {
    let fp = member_fingerprint(&[1u8; 32], &[2u8; KEM_PUB_LEN]);
    assert_eq!(fp.len(), 24); // 5 groups of 4 + 4 spaces
    assert!(fp.split(' ').all(|g| g.len() == 4 && g.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())));
    assert_ne!(fp, member_fingerprint(&[1u8; 32], &[3u8; KEM_PUB_LEN]));
}
#[test] fn server_id_is_64_lower_hex() { let id = server_id_of(&[9u8; 32]); assert_eq!(id.len(), 64); assert_eq!(id, id.to_lowercase()); }
#[test] fn payloads_are_domain_separated() {
    assert!(login_payload(&[0; 32], "s", "u").starts_with(b"subraum-singularity-login-v1"));
    assert_ne!(login_payload(&[0; 32], "s", "u"), register_payload(&[0; 32], "s", b"u", b""));
}
#[test] fn perm_bits_are_frozen() { assert_eq!(perm::MANAGE_CHANNELS, 64); assert_eq!(perm::MANAGE_SERVER, 16384); assert_eq!(perm::ALL, 32767); assert_eq!(perm::MEMBER_DEFAULT, 3); }
#[test] fn snapshot_apply_events() {
    // start: 1 category, 1 channel, roles owner+member, members a(owner, online) b(member, offline)
    // CategoryUpserted with a new id appends; with an existing id replaces
    // CategoryDeleted removes it; ChannelDeleted removes; ChannelUpserted replaces by id
    // MemberUpserted replaces by user_id or appends; MemberLeft removes; Presence flips `online`
    // ServerRenamed sets server_name; apply(&ServerMsg::Ok{req:1}) returns false and changes nothing
}
#[test] fn perms_and_owner() {
    // perms_of("a") == perm::ALL, perms_of("b") == perm::MEMBER_DEFAULT, perms_of("nobody") == 0, has_owner() == true;
    // after MemberLeft{a}: has_owner() == false
}
```

- [ ] **Step 2: Run to verify failure.** `$WS cargo test -p singularity-protocol` → compile errors (types missing).
- [ ] **Step 3: Implement** the items of the Interfaces block in `lib.rs`. `Snapshot::apply` keeps `categories` and `channels` in whatever order they arrive; sorting is the consumer's job.
- [ ] **Step 4: Verify.** `$WS cargo test -p singularity-protocol` → all pass. `$WS cargo clippy -p singularity-protocol --all-targets -- -D warnings` → clean.
- [ ] **Step 5: Commit.** `git add Cargo.toml Cargo.lock crates/singularity-protocol && git commit -m "feat(singularity): protocol crate with wire types and shared rules"`

---

### Task 2: Server crate, config and encrypted database

**Files:**
- Create: `server/singularity/Cargo.toml`, `server/singularity/src/lib.rs`, `src/config.rs`, `src/db.rs`, `src/migrations/0001_init.sql`, `src/main.rs` (stub `fn main() {}` until Task 5)
- Modify: `Cargo.toml` (workspace member `"server/singularity"`)

Package name `subraum-singularity`, lib name `subraum_singularity`, bin `subraum-singularity`.
Dependencies: `singularity-protocol` (path), `axum 0.7 [ws]`, `axum-server 0.7 [tls-rustls]`, `tokio [full]`, `rusqlite 0.32 [bundled-sqlcipher]`, `ed25519-dalek 2`, `rand 0.8`, `sha2`, `hex`, `base64 0.22`, `uuid 1 [v4]`, `subtle 2`, `rcgen 0.13`, `rustls 0.23 [ring]`, `rustls-pemfile 2`, `serde_json`, `futures`, `tracing`, `tracing-subscriber [env-filter]`, `anyhow`. Dev: `tokio-tungstenite 0.24`, `tempfile 3`.

**Interfaces:**
- Produces:

```rust
// config.rs
pub enum TlsMode { Provided { cert: PathBuf, key: PathBuf }, SelfSigned { sans: Vec<String> }, Plain }
pub struct Config { pub data_dir: PathBuf, pub port: u16, pub voice_port: u16, pub tls: TlsMode,
                    pub server_password: Option<String>, pub data_key: Option<String> }
pub struct RawEnv<'a> { pub data_dir: Option<&'a str>, pub port: Option<&'a str>, pub voice_port: Option<&'a str>,
    pub tls_cert: Option<&'a str>, pub tls_key: Option<&'a str>, pub tls_san: Option<&'a str>, pub plain_http: Option<&'a str>,
    pub server_password: Option<&'a str>, pub data_key: Option<&'a str>, pub allow_plaintext_data: Option<&'a str> }
impl Config { pub fn from_env() -> anyhow::Result<Config>; pub fn from_values(raw: RawEnv) -> anyhow::Result<Config>; }
// env names: DATA_DIR, PORT, VOICE_PORT, TLS_CERT, TLS_KEY, TLS_SAN, PLAIN_HTTP, SERVER_PASSWORD, DATA_KEY, ALLOW_PLAINTEXT_DATA
// defaults: data_dir "/data", port 8443, voice_port 8443

// db.rs
#[derive(Clone)] pub struct Db { /* sender to the DB thread */ }
impl Db {
    /// Opens (or creates) `<data_dir>/singularity.db`, applies the key, verifies it, sets WAL, runs migrations.
    pub fn open(data_dir: &Path, data_key: Option<&str>) -> anyhow::Result<Db>;
    /// Runs `f` on the single DB thread.
    pub async fn call<T, F>(&self, f: F) -> anyhow::Result<T>
        where T: Send + 'static, F: FnOnce(&mut rusqlite::Connection) -> anyhow::Result<T> + Send + 'static;
    pub fn call_blocking<T, F>(&self, f: F) -> anyhow::Result<T> /* same bounds; for CLI subcommands */;
}
pub const SCHEMA_VERSION: i64 = 1;
```

`0001_init.sql` tables (builder chooses column types/indexes): `meta(key TEXT PRIMARY KEY, value TEXT)`; `users(id, name, sign_pub BLOB, kem_pub BLOB, created_at, last_seen, left_at NULL)`; `roles(id, name, perms INTEGER, builtin INTEGER)`; `user_roles(user_id, role_id)`; `categories(id, name, position)`; `channels(id, category_id, kind, name, position)`; `channel_overrides(channel_id NULL, category_id NULL, role_id, allow INTEGER, deny INTEGER)`; `invites(id, code_hash UNIQUE, created_by NULL, created_at, expires_at NULL, max_uses NULL, uses, revoked)`. The migration also inserts the two built-in roles: `('owner','Besitzer', 32767, 1)` and `('member','Mitglied', 3, 1)`.

`Db::open` after migrating ensures `meta` holds `server_sk` (base64 Ed25519 secret, generated once), `server_pub`, `server_id` (= `server_id_of(server_pub)`), `server_name` (initial `"subraum"`), `schema_version`.

- [ ] **Step 1: Write the failing tests.**

`config.rs`:
```rust
fn raw<'a>() -> RawEnv<'a> { /* all None except data_key: Some("0123456789abcdef") */ }
#[test] fn defaults() { let c = Config::from_values(raw()).unwrap();
    assert_eq!(c.data_dir, PathBuf::from("/data")); assert_eq!(c.port, 8443); assert_eq!(c.voice_port, 8443);
    assert!(matches!(c.tls, TlsMode::SelfSigned { .. })); assert!(c.server_password.is_none()); }
#[test] fn refuses_to_start_without_data_key() {
    let e = Config::from_values(RawEnv { data_key: None, ..raw() }).unwrap_err().to_string(); assert!(e.contains("DATA_KEY")); }
#[test] fn plaintext_needs_explicit_opt_out() {
    let c = Config::from_values(RawEnv { data_key: None, allow_plaintext_data: Some("1"), ..raw() }).unwrap(); assert!(c.data_key.is_none()); }
#[test] fn short_data_key_is_rejected() { assert!(Config::from_values(RawEnv { data_key: Some("short"), ..raw() }).is_err()); } // < 16 chars
#[test] fn cert_without_key_is_rejected() { assert!(Config::from_values(RawEnv { tls_cert: Some("/c.pem"), ..raw() }).is_err()); }
#[test] fn plain_http_conflicts_with_cert() { assert!(Config::from_values(RawEnv { plain_http: Some("1"), tls_cert: Some("/c"), tls_key: Some("/k"), ..raw() }).is_err()); }
#[test] fn plain_http_selects_plain() { assert!(matches!(Config::from_values(RawEnv { plain_http: Some("1"), ..raw() }).unwrap().tls, TlsMode::Plain)); }
#[test] fn tls_san_is_split_and_trimmed() { /* " a.example , ,b.example" → ["a.example","b.example"] */ }
#[test] fn bad_port_is_an_error() { assert!(Config::from_values(RawEnv { port: Some("abc"), ..raw() }).is_err()); }
#[test] fn empty_server_password_means_none() { /* Some("") → None */ }
```

`db.rs` (each test in its own `tempfile::tempdir()`):
```rust
#[test] fn fresh_db_is_migrated_and_has_a_server_identity() {
    // open; meta server_id has 64 hex chars and equals server_id_of(base64-decoded server_pub); roles table has exactly "owner" and "member"; schema_version == "1"
}
#[test] fn identity_and_data_survive_reopen() { /* open, read server_id, insert a category, drop; open again with the same key: same server_id, category present */ }
#[test] fn wrong_data_key_is_refused_and_file_untouched() {
    // open with key A, drop. Record file bytes. Db::open(dir, Some(key B)) is Err and the message contains "DATA_KEY".
    // File bytes are identical afterwards. Opening with key A still works.
}
#[test] fn keyed_db_cannot_be_opened_as_plaintext_and_vice_versa() { /* both directions are Err containing "DATA_KEY" */ }
#[test] fn file_is_not_plain_sqlite_when_keyed() { /* first 16 bytes != b"SQLite format 3\0" */ }
#[tokio::test] async fn call_runs_on_one_thread_and_returns_values() { /* two calls report the same thread id; a closure returning Err surfaces as Err */ }
```

- [ ] **Step 2: Run to verify failure.** `$WS cargo test -p subraum-singularity` → compile errors.
- [ ] **Step 3: Implement `config.rs`.** A value counts as "set" only when non-empty after trim; `PLAIN_HTTP`/`ALLOW_PLAINTEXT_DATA` are true only for exactly `"1"`.
- [ ] **Step 4: Implement `db.rs`.** One `std::thread` owns the `rusqlite::Connection` and drains a channel of boxed closures. Keying: `conn.pragma_update(None, "key", key)` straight after open, then `SELECT count(*) FROM sqlite_master`; if that fails map it to an error whose text contains `DATA_KEY does not match the existing database`. Do this check **before** any write so a wrong key can never modify the file. Migrations: `include_str!` each numbered file, apply those above `meta.schema_version` inside one transaction.
- [ ] **Step 5: Verify.** `$WS cargo test -p subraum-singularity` → all pass; `$WS cargo clippy -p subraum-singularity --all-targets -- -D warnings` → clean.
- [ ] **Step 6: Commit.** `git commit -m "feat(singularity): server config and encrypted sqlite store"`

---

### Task 3: Server store — users, invites, owner code, structure

**Files:**
- Create: `server/singularity/src/store.rs`, `server/singularity/src/codes.rs`

All functions take `&mut rusqlite::Connection` (called through `Db::call`) and are synchronous, so they test without a runtime.

**Interfaces:**
- Consumes: `Db`, protocol types.
- Produces:

```rust
// codes.rs
pub fn new_owner_code() -> String;             // "XXXX-XXXX-XXXX", Crockford base32 upper, 60 random bits
pub fn new_invite_code() -> String;            // 26 chars, base32 lower, 128 random bits
pub fn hash_code(code: &str) -> String;        // lower hex SHA-256 of the code upper-cased with '-' and whitespace removed
pub fn password_matches(expected: &str, given: &str) -> bool; // constant time (subtle)

// store.rs
pub enum StoreError { NotFound, Limit, Invalid, NotEmpty, LastOwner, BadInvite, BadOwnerCode, Db(rusqlite::Error) }
impl StoreError { pub fn code(&self) -> &'static str }   // the matching ERR_* constant; Db(_) → ERR_INVALID (the caller logs the cause and sends the text "internal error")
pub fn snapshot(c: &Connection, me: &str, online: &dyn Fn(&str) -> bool) -> Result<Snapshot, StoreError>; // excludes users with left_at
pub fn server_meta(c: &Connection) -> Result<ServerMeta, StoreError>; // { server_id, server_pub: Vec<u8>, server_name }
pub fn set_server_name(c: &mut Connection, name: &str) -> Result<(), StoreError>;

pub fn register_user(c: &mut Connection, invite_code: &str, name: &str, sign_pub: &[u8], kem_pub: &[u8], now: i64) -> Result<Member, StoreError>;
    // one transaction: invite must exist, not revoked, not expired (expires_at > now), uses < max_uses → else BadInvite; uses += 1; user gets role "member"
pub fn user_for_login(c: &Connection, user_id: &str) -> Result<LoginUser, StoreError>; // { sign_pub: Vec<u8>, left: bool }; NotFound if absent
pub fn member(c: &Connection, user_id: &str) -> Result<Member, StoreError>;            // online = false; caller fills it
pub fn set_user_name(c: &mut Connection, user_id: &str, name: &str) -> Result<Member, StoreError>;
pub fn touch_last_seen(c: &mut Connection, user_id: &str, now: i64) -> Result<(), StoreError>;
pub fn leave(c: &mut Connection, user_id: &str, now: i64) -> Result<(), StoreError>;   // LastOwner if the only non-left owner; sets left_at, deletes user_roles
pub fn perms_of(c: &Connection, user_id: &str) -> Result<u64, StoreError>;

pub fn set_owner_code(c: &mut Connection, code: &str) -> Result<(), StoreError>;       // stores hash_code(code) in meta "owner_code_hash"
pub fn has_owner(c: &Connection) -> Result<bool, StoreError>;                          // any non-left user with role "owner"
pub fn claim_owner(c: &mut Connection, user_id: &str, code: &str) -> Result<Member, StoreError>;
    // BadOwnerCode if no stored hash or mismatch; on success adds role "owner" (keeps existing owners) and deletes the hash

pub const INVITE_MAX_LIFETIME_SECS: u64 = 365 * 24 * 3600;
/// now + secs with checked arithmetic; secs == 0 is allowed (already expired); secs > INVITE_MAX_LIFETIME_SECS → Invalid.
pub fn invite_expiry(now: i64, expires_in_secs: Option<u64>) -> Result<Option<i64>, StoreError>;
/// max_uses == Some(0) → Invalid.
pub fn create_invite(c: &mut Connection, created_by: Option<&str>, expires_at: Option<i64>, max_uses: Option<u32>, now: i64) -> Result<(Invite, String), StoreError>;
pub fn list_invites(c: &Connection) -> Result<Vec<Invite>, StoreError>;
pub fn revoke_invite(c: &mut Connection, id: &str) -> Result<(), StoreError>;

pub fn create_category(c: &mut Connection, name: &str) -> Result<Category, StoreError>;          // appended at the end; Limit at MAX_CATEGORIES
pub fn rename_category(c: &mut Connection, id: &str, name: &str) -> Result<Category, StoreError>;
pub fn move_category(c: &mut Connection, id: &str, position: u32) -> Result<Vec<Category>, StoreError>; // returns every category whose position changed
pub fn delete_category(c: &mut Connection, id: &str) -> Result<Vec<Category>, StoreError>;      // NotEmpty if it has channels; returns the renumbered rest
pub fn create_channel(c: &mut Connection, category_id: &str, kind: ChannelKind, name: &str) -> Result<Channel, StoreError>; // Limit at MAX_CHANNELS; NotFound for unknown category
pub fn rename_channel(c: &mut Connection, id: &str, name: &str) -> Result<Channel, StoreError>;
pub fn move_channel(c: &mut Connection, id: &str, category_id: &str, position: u32) -> Result<Vec<Channel>, StoreError>; // changed channels in both categories
pub fn delete_channel(c: &mut Connection, id: &str) -> Result<Vec<Channel>, StoreError>;
```

Rules: names are passed through `clean_name`; `None` → `Invalid`. Positions are dense `0..n` within their parent after every operation; a `position` beyond the end clamps to the end. `sign_pub`/`kem_pub` of the wrong length → `Invalid`.

- [ ] **Step 1: Write the failing tests** (`store.rs`, helper `fn db() -> (TempDir, Connection)` that opens through `Db::open` then a second keyed connection, or exposes a `#[cfg(test)] fn test_conn()` in `db.rs`):

```rust
#[test] fn owner_code_format_and_hash_normalisation() {
    let c = new_owner_code(); assert_eq!(c.len(), 14); assert_eq!(c.matches('-').count(), 2);
    assert_eq!(hash_code("abcd-efgh-jkmn"), hash_code(" ABCDEFGHJKMN ")); }
#[test] fn invite_codes_are_unique_and_26_chars() { /* 1000 codes, all distinct, len 26 */ }
#[test] fn password_matches_is_exact() { assert!(password_matches("a b", "a b")); assert!(!password_matches("a b", "a b ")); assert!(!password_matches("x", "")); }

#[test] fn register_consumes_an_invite_and_grants_member() { /* uses 0→1, member.roles == ["member"], perms_of == 3 */ }
#[test] fn register_rejects_bad_invites() {
    // unknown code, revoked, expires_at == now (expired), max_uses reached → all Err(BadInvite); the invite's `uses` is unchanged each time and no user row was added
}
#[test] fn register_rejects_wrong_key_lengths_and_bad_names() { /* 31-byte sign_pub, KEM_PUB_LEN-1 kem_pub, name "  " → Invalid; invite not consumed */ }
#[test] fn claim_owner_is_single_use() {
    // set_owner_code(code); has_owner false; claim with wrong code → BadOwnerCode, has_owner still false;
    // claim with right code → roles contain "owner", has_owner true; second claim with the same code by another user → BadOwnerCode
}
#[test] fn a_second_owner_code_adds_an_owner() { /* set_owner_code again, other user claims: both hold "owner" */ }
#[test] fn sole_owner_cannot_leave_but_one_of_two_can() { /* LastOwner; then with two owners leave succeeds and has_owner stays true */ }
#[test] fn left_user_is_gone_from_snapshot_but_row_remains() { /* snapshot members exclude; user_for_login(..).left == true */ }
#[test] fn category_limit_is_64() { /* 64 creates ok, 65th → Limit */ }
#[test] fn channel_limit_is_500() { /* across categories, 501st → Limit */ }
#[test] fn positions_stay_dense() {
    // categories A,B,C (0,1,2): move C to 0 → C0 A1 B2, return lists all three; move A to 99 → clamps to last
    // delete B → remaining are 0,1; channels: move a channel into another category → both categories dense
}
#[test] fn delete_category_with_channels_is_refused() { /* NotEmpty, nothing deleted */ }
#[test] fn hostile_names_are_refused_everywhere() {
    // for each of set_server_name, create_category, rename_category, create_channel, rename_channel, set_user_name:
    // "   ", "a\u{0007}b", "a\u{202E}b", &"x".repeat(5000) → Invalid;  "<script>" is accepted and stored verbatim
}
#[test] fn snapshot_reflects_online_callback() { /* online(&id) true for one user → that member.online == true, others false */ }
#[test] fn invite_expiry_bounds() {
    assert_eq!(invite_expiry(100, None).unwrap(), None);
    assert_eq!(invite_expiry(100, Some(0)).unwrap(), Some(100));
    assert_eq!(invite_expiry(100, Some(INVITE_MAX_LIFETIME_SECS)).unwrap(), Some(100 + INVITE_MAX_LIFETIME_SECS as i64));
    assert!(matches!(invite_expiry(100, Some(INVITE_MAX_LIFETIME_SECS + 1)), Err(StoreError::Invalid)));
    assert!(matches!(invite_expiry(i64::MAX, Some(1)), Err(StoreError::Invalid)));   // no overflow, no panic
    assert!(matches!(invite_expiry(0, Some(u64::MAX)), Err(StoreError::Invalid)));
}
#[test] fn invite_with_zero_uses_is_refused() { /* create_invite(.., max_uses: Some(0), ..) → Invalid, no row added */ }
```

- [ ] **Step 2: Run to verify failure.** `$WS cargo test -p subraum-singularity store::` → compile errors.
- [ ] **Step 3: Implement `codes.rs` and `store.rs`.** Every multi-statement operation runs in one `rusqlite::Transaction`.
- [ ] **Step 4: Verify.** `$WS cargo test -p subraum-singularity` → pass; clippy clean.
- [ ] **Step 5: Commit.** `git commit -m "feat(singularity): store layer for users, invites, ownership and channel structure"`

---

### Task 4: Server WebSocket — handshake, presence, supersede, throttle

**Files:**
- Create: `server/singularity/src/hub.rs`, `src/throttle.rs`, `src/ws.rs`, `src/tls.rs`
- Modify: `server/singularity/src/lib.rs`

**Interfaces:**
- Consumes: Tasks 1–3.
- Produces:

```rust
// lib.rs
pub struct Running { pub addr: SocketAddr, pub owner_code: Option<String>, pub cert_sha256: Option<String> }
impl Running { pub async fn shutdown(self); }
/// Binds `cfg.port` on 0.0.0.0 (port 0 = ephemeral, used by tests), opens the DB,
/// generates + stores an owner code when there is no owner, serves until shutdown.
pub async fn start(cfg: Config) -> anyhow::Result<Running>;

// hub.rs — in-memory connection registry
pub struct Hub; // Arc inside, Clone
impl Hub {
    pub fn is_online(&self, user_id: &str) -> bool;
    /// Registers a connection; returns the previous connection's kill handle if one existed.
    pub fn attach(&self, user_id: &str, tx: mpsc::UnboundedSender<ServerMsg>) -> (ConnId, Option<mpsc::UnboundedSender<ServerMsg>>);
    /// Removes it only if `id` is still the current connection. Returns true if the user went offline.
    pub fn detach(&self, user_id: &str, id: ConnId) -> bool;
    pub fn broadcast(&self, msg: &ServerMsg);                 // to every attached connection
    pub fn send_to(&self, user_id: &str, msg: ServerMsg);
}

// throttle.rs
pub struct Throttle; // per-IP failure counter
impl Throttle { pub fn new(max_failures: u32, window: Duration) -> Self; pub fn blocked(&self, ip: &str, now: Instant) -> bool; pub fn fail(&self, ip: &str, now: Instant); }
pub const IP_MAX_FAILURES: u32 = 10;
pub const IP_WINDOW: Duration = Duration::from_secs(600);
pub const CONN_MAX_FAILURES: u32 = 3;

// ws.rs — resource limits
pub const MAX_FRAME_BYTES: usize = 64 * 1024;                       // set as BOTH max_message_size and max_frame_size on WebSocketUpgrade
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);    // upgrade → Welcome, whole handshake
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(90);         // authenticated, no frame received
pub const MAX_UNAUTH_CONNS: usize = 256;                            // sockets that have not reached Welcome, server-wide
pub const MAX_UNAUTH_CONNS_PER_IP: usize = 8;
/// Counts unauthenticated sockets; the guard decrements on drop or when `promote()` is called at Welcome.
pub struct Gate; impl Gate { pub fn new() -> Self; pub fn enter(&self, ip: &str) -> Option<GateGuard>; }
```

Routes: `GET /ws` (upgrade), `GET /healthz` → `200 ok`.
`tls.rs` is a copy of `server/init/src/tls.rs` (`ensure`, `ensure_with_sans`, `fingerprint_of`, `write_private`) taking the SAN list as a parameter instead of reading `TLS_SAN`; cert and key live at `<data_dir>/tls-cert.pem` / `tls-key.pem`. `client_ip` is copied from `server/init/src/main.rs:160` (X-Forwarded-For trusted only from a loopback peer, last hop).

Connection flow (`ws.rs`):
1. First frame must be `Hello`. `proto != SINGULARITY_PROTOCOL_VERSION`, or a first frame that fails to parse → `Error{code: protocol-mismatch}` and close. A blocked IP gets `too-many-attempts` and close before anything else.
2. Server sends `Challenge` with a fresh 32-byte nonce, `server_id`, `server_pub`, `server_name`, `has_owner`, `password_required = cfg.server_password.is_some()`.
3. Client sends `Register` or `Login`; anything else → `invalid`, close.
   - `Login`: unknown user → `unknown-user`; `left` → `left`; signature over `login_payload` must verify with the stored `sign_pub` → else `bad-signature`. All three close the socket.
   - `Register`: if a password is required it must match (`bad-password`); the signature over `register_payload` must verify with the **sent** `sign_pub` (`bad-signature`, close); then `store::register_user` (`bad-invite`). `bad-password` and `bad-invite` count as failures (per connection and per IP) and leave the socket open for another `Register` against the **same** nonce; the third failure sends `too-many-attempts` and closes.
4. On success: `hub.attach`; a previous connection receives `Error{req: None, code: superseded}` and is closed. Send `Welcome{user_id, snapshot}`. Broadcast `MemberUpserted` (new registration) or `Presence{online: true}` (login) to the others.
5. On disconnect: `hub.detach`; if the user went offline, `touch_last_seen` and broadcast `Presence{online: false}`.
6. In the authenticated loop only `Ping` → `Pong{req}` is handled in this task; every other message → `Error{req, code: invalid}` (Task 5 replaces this arm).
7. Frame size is enforced by axum itself: `ws.max_message_size(MAX_FRAME_BYTES).max_frame_size(MAX_FRAME_BYTES)` on the upgrade, so an oversized frame is never buffered. A frame that does not parse as `ClientFrame` → `Error{code: invalid}` and close.
8. Before upgrading, `Gate::enter(ip)`; `None` (either limit reached) → HTTP 503, no upgrade. The guard is promoted at `Welcome`. Authenticated connections are not capped per IP (a squad behind one NAT is normal).
9. The whole handshake (steps 1–4) must finish within `HANDSHAKE_TIMEOUT`, otherwise the socket is dropped without a message. After `Welcome`, a socket that sends nothing for `IDLE_TIMEOUT` is closed (clients ping every 30 s).

- [ ] **Step 1: Write the failing tests.** Add test helpers at the bottom of `lib.rs`, modelled on `server/init/src/main.rs:1327`:

```rust
// spawn(password) -> (Running, TempDir): Config { data_dir: tmp, port: 0, tls: TlsMode::Plain, data_key: Some("0123456789abcdef"), server_password: password, .. }
// struct TestClient { ws, sign: ed25519_dalek::SigningKey, kem_pub: Vec<u8>, req: u32 }
// async fn hello(addr) -> (TestClient, Challenge fields)        // connects, sends Hello, reads Challenge
// async fn register(&mut self, ch, invite, password, name) -> ServerMsg   // builds sig over register_payload
// async fn login(addr, sign, user_id) -> (TestClient, ServerMsg)
// async fn next(&mut self) -> ServerMsg;  async fn send(&mut self, msg) -> u32;  async fn send_raw(&mut self, text)
// fn invite(run, tmp) -> String    // inserts via Db + store::create_invite
```

`ws.rs` tests:
```rust
#[tokio::test] async fn healthz_is_ok() {}
#[tokio::test] async fn wrong_protocol_version_is_refused() { /* Hello{proto: 2} → Error protocol-mismatch, then the socket closes */ }
#[tokio::test] async fn garbage_first_frame_is_refused() { /* "hi" → protocol-mismatch, close */ }
#[tokio::test] async fn challenge_describes_the_server() { /* nonce decodes to 32 bytes, server_id == server_id_of(server_pub), has_owner false, password_required false */ }
#[tokio::test] async fn register_then_login() {
    // register → Welcome; snapshot.me == user_id; snapshot.members has exactly me, online, roles ["member"]; categories empty
    // drop; login with the same key → Welcome with the same user_id
}
#[tokio::test] async fn register_with_a_signature_from_another_key_is_refused() { /* bad-signature, closed, invite uses still 0 */ }
#[tokio::test] async fn login_with_wrong_key_is_refused() { /* bad-signature */ }
#[tokio::test] async fn login_signature_is_bound_to_this_nonce() { /* sign a payload with a different nonce → bad-signature */ }
#[tokio::test] async fn login_of_unknown_user() { /* unknown-user */ }
#[tokio::test] async fn server_password_is_enforced() { /* spawn(Some("geheim")): Challenge.password_required; None or wrong → bad-password; right → Welcome */ }
#[tokio::test] async fn three_bad_invites_close_the_connection() { /* bad-invite, bad-invite, then too-many-attempts and close */ }
#[tokio::test] async fn ip_is_blocked_after_ten_failures() { /* 4 connections burn 10 failures; the next Hello gets too-many-attempts */ }
#[tokio::test] async fn second_login_supersedes_the_first() {
    // A logs in on conn1, then on conn2. conn1 receives Error{code:"superseded"} and closes. conn2 gets Welcome.
    // A third member watching sees NO Presence{online:false} for A (the user never went offline).
}
#[tokio::test] async fn presence_is_broadcast() { /* B online; A logs in → B gets Presence{A,true}; A drops → B gets Presence{A,false} */ }
#[tokio::test] async fn new_registration_is_broadcast_as_member_upserted() {}
#[tokio::test] async fn ping_pong_carries_req() {}
#[tokio::test] async fn oversized_and_malformed_frames_close() { /* a 65 KiB text frame before AND after auth closes the socket; "{}" after auth → invalid + close */ }
#[tokio::test] async fn silent_socket_is_dropped_after_the_handshake_timeout() { /* start() with a test-only 300 ms timeout: connect, send nothing → closed; send Hello then nothing → closed */ }
#[tokio::test] async fn unauthenticated_sockets_are_capped_per_ip() { /* open 8 sockets without Hello; the 9th upgrade gets HTTP 503; close one → the next upgrade succeeds */ }
#[tokio::test] async fn authenticated_sockets_do_not_count_against_the_gate() { /* 9 logged-in members from 127.0.0.1 all stay connected */ }
#[tokio::test] async fn owner_code_is_generated_only_without_owner() { /* Running.owner_code is Some on a fresh server */ }
```

`throttle.rs` tests: blocked after `max_failures` within the window; unblocked once the window has passed; IPs are independent.
`Gate` tests: the 257th `enter` across distinct IPs is `None`; dropping a guard frees a slot; `promote()` frees a slot.
To make the timeout testable, `start()` delegates to `start_with(cfg, Limits { handshake_timeout, idle_timeout })`; `start` passes the constants.
`hub.rs` tests: `attach` twice returns the first sender; `detach` with a stale `ConnId` returns false and leaves the user online.

- [ ] **Step 2: Run to verify failure.** `$WS cargo test -p subraum-singularity ws::` → compile errors.
- [ ] **Step 3: Implement `throttle.rs`, `hub.rs`, `tls.rs`.**
- [ ] **Step 4: Implement `ws.rs` and `start()`.** One task per socket: a reader loop plus an `mpsc::UnboundedReceiver<ServerMsg>` drained into the socket, so `Hub` can push to it. `start()` for `TlsMode::Plain` serves plain HTTP; the two TLS modes use `axum_server::bind_rustls` (install the `ring` crypto provider once, as `server/init` does) and fill `cert_sha256`.
- [ ] **Step 5: Verify.** `$WS cargo test -p subraum-singularity` → pass; clippy clean.
- [ ] **Step 6: Commit.** `git commit -m "feat(singularity): websocket handshake, presence and connection supersede"`

---

### Task 5: Server management commands, CLI, Docker image

**Files:**
- Modify: `server/singularity/src/ws.rs`, `server/singularity/src/main.rs`
- Create: `server/singularity/Dockerfile`, `deploy/singularity/docker-compose.yml`, `deploy/singularity/.env.example`, `deploy/singularity/README.md`

**Interfaces:**
- Consumes: Tasks 1–4.
- Produces: the full authenticated command set, and the binary.

Command table (`req` is echoed in every reply; "broadcast" goes to all connections including the sender, **after** the reply):

| ClientMsg | Needs perm | Reply | Broadcast |
| --- | --- | --- | --- |
| `ClaimOwner{code}` | none | `Ok` or `bad-owner-code` | `MemberUpserted` (claimer) |
| `SetName{name}` | none | `Ok` | `MemberUpserted` |
| `SetServerName{name}` | `MANAGE_SERVER` | `Ok` | `ServerRenamed` |
| `CreateCategory` / `RenameCategory` / `MoveCategory` | `MANAGE_CHANNELS` | `Ok` | one `CategoryUpserted` per changed category |
| `DeleteCategory` | `MANAGE_CHANNELS` | `Ok` / `not-empty` | `CategoryDeleted`, then `CategoryUpserted` for renumbered ones |
| `CreateChannel` / `RenameChannel` / `MoveChannel` | `MANAGE_CHANNELS` | `Ok` | one `ChannelUpserted` per changed channel |
| `DeleteChannel` | `MANAGE_CHANNELS` | `Ok` | `ChannelDeleted`, then `ChannelUpserted` for renumbered ones |
| `CreateInvite{expires_in_secs,max_uses}` | `MANAGE_INVITES` | `InviteCreated{invite, code}`; `invalid` via `invite_expiry` / zero uses | none |
| `ListInvites` | `MANAGE_INVITES` | `Invites` | none |
| `RevokeInvite{id}` | `MANAGE_INVITES` | `Ok` | none |
| `Leave` | none | `Ok` / `last-owner`, then close | `MemberLeft` |
| `Hello`/`Register`/`Login` after auth | — | `invalid` | none |

Missing permission → `Error{req, code: forbidden}`. Permission is read from the DB on every command (roles can change under a live connection). `ClaimOwner` failures count toward `CONN_MAX_FAILURES` and the IP throttle; the third closes with `too-many-attempts`. `StoreError::code()` supplies the code for store failures.

Binary (`main.rs`), hand-rolled argument match (no clap):
- `subraum-singularity` / `subraum-singularity serve` → `Config::from_env()`, `start()`, then log at `info`: listen address, `server_id`, the TLS fingerprint when self-signed (`TLS fingerprint (SHA-256): <hex>`), and when present the owner code in a line that is easy to grep: `OWNER CODE: XXXX-XXXX-XXXX`. Runs until SIGTERM/Ctrl-C.
- `subraum-singularity owner-code` → opens the DB with `DATA_DIR`/`DATA_KEY`, stores a new code, prints only the code to stdout.
- `subraum-singularity invite [--max-uses N] [--expires-hours H]` → `store::create_invite(created_by: None, ..)`, prints only the code. `N` must be ≥ 1 and `H` in `1..=8760`; hours are converted with `checked_mul` and go through `invite_expiry`.
- Any other argument → usage on stderr, exit code 2.

`Dockerfile` (build context = repo root, mirror `server/init/Dockerfile`): build stage `rust:1.90-bookworm` + `libssl-dev pkg-config`, `cargo build --release -p subraum-singularity`; runtime `debian:12-slim` + `libssl3 ca-certificates`, non-root user `singularity` (uid 10001) owning `/data`, `VOLUME /data`, `EXPOSE 8443/tcp 8443/udp`, `HEALTHCHECK` is omitted (no curl in the image; compose users can add one), `ENTRYPOINT ["subraum-singularity"]`.

`docker-compose.yml`: one service `singularity`, `build` from the repo root with that Dockerfile, `env_file: .env`, ports `8443:8443/tcp` and `8443:8443/udp`, named volume `singularity-data:/data`, `restart: unless-stopped`.
`.env.example`: every variable from the spec with a one-line German comment; `DATA_KEY=` empty with the comment that the server will not start without it.
`README.md` (German, short): start, where the owner code appears (`docker compose logs singularity | grep "OWNER CODE"`), first invite (`docker compose exec singularity subraum-singularity invite`), link format `subraum://s/<host[:port]>/<code>?fp=<sha256>`, new owner code, the env table, and a clearly marked section **Verschlüsselung**: `DATA_KEY` verloren heißt Daten verloren; Platte des Hosts verschlüsseln; Backups des Volumes dürfen die `.env` nicht enthalten. State that text (Part 4) will be readable by the operator and voice (Part 2) will not.

- [ ] **Step 1: Write the failing tests** in `ws.rs`:

```rust
// helper: async fn owner_and_member(run, tmp) -> (TestClient /*owner*/, TestClient /*member*/)  — registers two users, owner claims with run.owner_code
#[tokio::test] async fn claim_owner_grants_all_perms_and_is_broadcast() { /* reply Ok; both sockets get MemberUpserted with roles containing "owner" */ }
#[tokio::test] async fn claim_owner_with_wrong_code_three_times_closes() { /* bad-owner-code ×2, then too-many-attempts and close */ }
#[tokio::test] async fn member_cannot_manage_structure() { /* CreateCategory by member → forbidden; nothing broadcast */ }
#[tokio::test] async fn owner_builds_and_reorders_structure() {
    // CreateCategory "Einsatz" → Ok + CategoryUpserted{position 0} on both sockets; CreateChannel{kind: voice,"Brücke"} → ChannelUpserted
    // MoveChannel to position 0 of another category → ChannelUpserted for each changed channel; DeleteCategory with a channel → not-empty
    // DeleteChannel → ChannelDeleted; then DeleteCategory → CategoryDeleted
}
#[tokio::test] async fn reply_comes_before_the_broadcast_on_the_senders_socket() { /* first frame after the request is Ok{req}, next is the event */ }
#[tokio::test] async fn hostile_names_are_refused_over_the_wire() { /* SetName "   ", CreateCategory with 5000 chars, RenameChannel with U+202E → Error invalid; no broadcast */ }
#[tokio::test] async fn invite_lifecycle() {
    // owner CreateInvite{max_uses: 1} → InviteCreated{code}; a new client registers with it → Welcome; a second → bad-invite
    // ListInvites shows uses == 1; RevokeInvite then ListInvites shows revoked; member's CreateInvite → forbidden
}
#[tokio::test] async fn expired_invite_is_refused() { /* CreateInvite{expires_in_secs: Some(0)} → registering with it gives bad-invite */ }
#[tokio::test] async fn set_server_name_needs_manage_server() { /* member forbidden; owner Ok + ServerRenamed; a new Challenge carries the new name */ }
#[tokio::test] async fn leave_removes_the_member() { /* member Leave → Ok, socket closes, owner gets MemberLeft; login again → left */ }
#[tokio::test] async fn sole_owner_cannot_leave() { /* last-owner, socket stays open */ }
#[tokio::test] async fn state_survives_a_restart() {
    // build a category + channel, rename the server, shutdown(); start() again on the same data_dir:
    // owner logs in with the same key → snapshot has the category, channel, server name, both members; owner_code is None
}
#[tokio::test] async fn auth_messages_after_auth_are_invalid() {}
```

`main.rs` test: `fn parse_args(args: &[String]) -> Result<Cmd, String>` with `enum Cmd { Serve, OwnerCode, Invite { max_uses: Option<u32>, expires_hours: Option<u64> } }` — `[]`→Serve, `["serve"]`→Serve, `["owner-code"]`, `["invite","--max-uses","5","--expires-hours","24"]`, unknown flag → Err, `--max-uses abc` → Err, `--max-uses 0` → Err, `--expires-hours 0` → Err, `--expires-hours 8761` → Err, `--expires-hours 18446744073709551615` → Err.

Add to the `ws.rs` tests: `invite_limits_over_the_wire` — `CreateInvite{expires_in_secs: Some(u64::MAX)}` → `invalid`; `CreateInvite{max_uses: Some(0)}` → `invalid`; the server keeps running and a normal `CreateInvite` afterwards succeeds.

- [ ] **Step 2: Run to verify failure.** `$WS cargo test -p subraum-singularity` → new tests fail (`invalid` instead of the expected replies).
- [ ] **Step 3: Implement the command dispatch** in `ws.rs` per the table.
- [ ] **Step 4: Implement `main.rs`** (`parse_args`, the three commands).
- [ ] **Step 5: Verify.** `$WS cargo test -p subraum-singularity` → pass; `$WS cargo clippy --workspace --all-targets -- -D warnings` → clean.
- [ ] **Step 6: Write the Dockerfile and `deploy/singularity/*`; build and smoke-test.**

```bash
docker build -t subraum-singularity -f server/singularity/Dockerfile .
docker run --rm subraum-singularity            # expect: exits non-zero, message names DATA_KEY
docker run -d --name sg-smoke -e DATA_KEY=0123456789abcdef -p 18443:8443 subraum-singularity
docker logs sg-smoke 2>&1 | grep -E "OWNER CODE: [0-9A-Z]{4}-[0-9A-Z]{4}-[0-9A-Z]{4}"   # expect one line
docker logs sg-smoke 2>&1 | grep "TLS fingerprint"                                       # expect one line
docker exec sg-smoke subraum-singularity invite                                          # expect a 26-char code
docker exec sg-smoke id -u                                                               # expect 10001
docker rm -f sg-smoke
```

- [ ] **Step 7: Commit.** `git add server/singularity deploy/singularity && git commit -m "feat(singularity): management commands, cli and docker image"`

---

### Task 6: Client crate — identity, vault, keystore

**Files:**
- Create: `apps/singularity-client/Cargo.toml`, `src/lib.rs`, `src/identity.rs`, `src/vault.rs`, `src/keystore.rs`
- Modify: `Cargo.toml` (workspace member `"apps/singularity-client"`)

Dependencies: `singularity-protocol` (path), `ed25519-dalek 2 [rand_core]`, `x25519-dalek 2 [static_secrets]`, `ml-kem 0.2`, `rand_core 0.6 [getrandom]`, `argon2 0.5`, `chacha20poly1305 0.10`, `zeroize 1 [derive]`, `serde`, `serde_json`, `base64 0.22`, `sha2`, `anyhow`, `thiserror 1`. Under `[target.'cfg(any(windows, target_os = "macos", target_os = "linux"))'.dependencies]`: `keyring = { version = "3", features = ["apple-native", "windows-native", "async-secret-service", "tokio", "crypto-rust"] }` — these are the pure-Rust backends, so neither CI nor the Flatpak build needs libdbus; **check the feature names against docs.rs for the version cargo resolves before relying on them.** Dev: `tempfile 3`.

**Interfaces:**
- Produces:

```rust
// identity.rs
pub struct Identity { pub sign_sk: [u8; 32], pub kem_sk: Vec<u8> /* x25519 secret(32) || ML-KEM-768 decapsulation key */ } // ZeroizeOnDrop
impl Identity {
    pub fn generate() -> Identity;
    pub fn sign_pub(&self) -> [u8; 32];
    pub fn kem_pub(&self) -> Vec<u8>;                 // len == KEM_PUB_LEN
    pub fn sign(&self, payload: &[u8]) -> [u8; 64];
    pub fn fingerprint(&self) -> String;              // member_fingerprint(sign_pub, kem_pub)
}

// vault.rs
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct ServerEntry { pub url: String, pub cert_sha256: Option<String>, pub server_id: String, pub server_pub: String,
    pub server_name: String, pub user_id: String, pub name: String, pub sign_sk: String, pub kem_sk: String } // keys base64
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
pub struct VaultData { pub servers: Vec<ServerEntry> }
#[derive(thiserror::Error, Debug, PartialEq)]
pub enum VaultError { #[error("wrong passphrase")] WrongPassphrase, #[error("vault file is damaged")] Corrupt,
    #[error("vault file was written by a newer version")] UnsupportedVersion, #[error("io: {0}")] Io(String) }
pub const VAULT_FILE: &str = "identities.vault";
pub const VAULT_MAGIC: &[u8; 8] = b"SRVAULT1";
pub fn seal(data: &VaultData, passphrase: &str) -> Vec<u8>;
pub fn open(bytes: &[u8], passphrase: &str) -> Result<VaultData, VaultError>;
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), VaultError>;   // temp file in the same dir, fsync, rename
pub fn read(path: &Path) -> Result<Option<Vec<u8>>, VaultError>;            // Ok(None) when the file does not exist

// keystore.rs
pub trait Keystore: Send + Sync {
    fn available(&self) -> bool;
    fn get(&self) -> Option<String>;                 // None on any failure
    fn set(&self, passphrase: &str) -> bool;
    fn clear(&self);
}
pub struct OsKeystore;    // service "org.raumdock.subraum", account "singularity-vault"; on mobile targets: available() == false, everything a no-op
pub struct MemKeystore;   // pub, used by tests of this crate and of the Tauri shell; MemKeystore::new(available: bool)
```

File layout: `magic(8) | m_cost_kib u32 LE | t_cost u32 LE | p u32 LE | salt(16) | nonce(12) | ciphertext+tag | sha256(32)`. The trailing SHA-256 covers every byte before it. It is **unkeyed**: its only job is to tell accidental damage apart from a wrong passphrase; tampering is caught by the AEAD. Key = Argon2id(passphrase, salt) with the stored parameters, 32 bytes; cipher ChaCha20-Poly1305; AAD = the 48 header bytes. `seal` uses `m=19456, t=2, p=1` (OWASP's Argon2id minimum) and fresh random salt and nonce.

`open` checks in this order:
1. Fewer than `48 + 16 + 32` bytes → `Corrupt`.
2. Magic: `SRVAULT` followed by a byte other than `1` → `UnsupportedVersion`; any other mismatch → `Corrupt`.
3. Trailing SHA-256 does not match → `Corrupt`.
4. KDF parameters outside `8192 ≤ m_cost_kib ≤ 131072` (8–128 MiB), `1 ≤ t ≤ 10`, `1 ≤ p ≤ 4` → `Corrupt`. This runs before any allocation, so a crafted file cannot make the app reserve more than 128 MiB.
5. Argon2 returns an error (including a failed allocation) → `Corrupt`; never `unwrap`.
6. AEAD failure → `WrongPassphrase`.
7. Plaintext is not valid `VaultData` JSON → `Corrupt`.

- [ ] **Step 1: Write the failing tests.**

```rust
// identity.rs
#[test] fn key_lengths_match_the_protocol() { let i = Identity::generate(); assert_eq!(i.sign_pub().len(), SIGN_PUB_LEN); assert_eq!(i.kem_pub().len(), KEM_PUB_LEN); }
#[test] fn signature_verifies_with_the_public_key() { /* ed25519_dalek::VerifyingKey::from_bytes(&sign_pub).verify(payload, sig) is Ok; a flipped payload byte fails */ }
#[test] fn two_identities_differ() {}
#[test] fn fingerprint_matches_protocol_function() {}

// vault.rs
#[test] fn round_trip() { /* open(seal(d,"pw"),"pw") == d, with two entries */ }
#[test] fn wrong_passphrase() { assert_eq!(open(&seal(&d, "pw"), "pW"), Err(VaultError::WrongPassphrase)); }
#[test] fn every_seal_differs() { assert_ne!(seal(&d, "pw"), seal(&d, "pw")); }
#[test] fn damage_is_reported_as_corrupt_not_as_wrong_passphrase() {
    // for a bit flipped in (a) the salt, (b) the nonce, (c) the middle of the ciphertext, (d) the tag, (e) the trailing hash:
    // open(&damaged, "pw") == Err(VaultError::Corrupt) — with the CORRECT passphrase
}
#[test] fn tampering_with_a_recomputed_hash_still_fails() {
    // flip a ciphertext bit AND recompute the trailing SHA-256 → Err(WrongPassphrase) (the AEAD catches it); never Ok
    // set m_cost to 8192 AND recompute the hash → Err (header is AAD), never Ok
}
#[test] fn truncated_and_garbage_files_are_corrupt() { /* b"", 47 bytes, 95 bytes, 4096 random bytes → Corrupt */ }
#[test] fn newer_format_is_reported_as_such() { /* magic b"SRVAULT2" + anything → UnsupportedVersion */ }
#[test] fn kdf_parameters_outside_the_window_are_rejected_before_allocating() {
    // header with a valid hash and m_cost_kib = 131073, = u32::MAX, = 8191, t = 11, t = 0, p = 5, p = 0 → Corrupt each; each call returns in < 100 ms
    // m_cost_kib = 131072 with the right passphrase still opens (upper bound is inclusive)
}
#[test] fn plaintext_never_appears_in_the_file() { /* sealed bytes do not contain the entry's user_id or sign_sk as a substring */ }
#[test] fn write_atomic_replaces_and_leaves_no_temp_file() { /* write A then B: read == B; the directory holds exactly one file */ }
#[test] fn read_missing_is_none() {}

// keystore.rs
#[test] fn mem_keystore_round_trip() { /* set/get/clear */ }
#[test] fn unavailable_keystore_stores_nothing() { let k = MemKeystore::new(false); assert!(!k.set("x")); assert_eq!(k.get(), None); }
```

- [ ] **Step 2: Run to verify failure.** `$WS cargo test -p singularity-client` → compile errors.
- [ ] **Step 3: Implement `identity.rs`.** Use the same `ml-kem`/`x25519-dalek` calls as `apps/companion-core/src/crypto.rs` for key generation (read it for the API shape; do not import it).
- [ ] **Step 4: Implement `vault.rs` and `keystore.rs`.** `OsKeystore` wraps `keyring::Entry`; every keyring error is swallowed into `None`/`false` and logged at `debug`. `available()` probes once and caches the result, and the probe is **read-only**: `Entry::new(..)` then `get_password()`; `Ok(_)` or the "no entry" error means available, any other error means unavailable. It never writes, so it cannot overwrite or blank a stored passphrase. A store that turns out to be read-only is caught where it matters: `set()` returns `false` and the UI reports that "merken" did not work. Add a test with a fake backend behind a small private trait: `probe_never_writes` (the fake counts writes; after `available()` the count is 0 and a pre-existing value is unchanged).
- [ ] **Step 5: Verify.** `$WS cargo test -p singularity-client` → pass; clippy clean for the workspace.
- [ ] **Step 6: Commit.** `git commit -m "feat(singularity): client identity, passphrase vault and os keystore"`

---

### Task 7: Client crate — connection and manager

**Files:**
- Create: `apps/singularity-client/src/tls.rs`, `src/conn.rs`, `src/manager.rs`
- Modify: `apps/singularity-client/Cargo.toml` (add `tokio [full]`, `tokio-tungstenite 0.24 [rustls-tls-webpki-roots]`, `rustls 0.23 [ring]`, `futures`, `tracing`; dev-dep `subraum-singularity` (path) for a real in-process server), `src/lib.rs`

**Interfaces:**
- Consumes: Tasks 1, 4, 5, 6.
- Produces:

```rust
// tls.rs  (copied from apps/companion-core/src/signaling.rs: url_host, is_loopback, server_url_ok, PinnedCert, pinned_connector)
pub fn server_url_ok(url: &str) -> bool;                       // wss:// anywhere, ws:// only for localhost/127.0.0.1/::1
pub enum Pin { WebPki, Sha256(String), Observe(Arc<Mutex<Option<String>>>) } // Observe accepts any cert and records its SHA-256

// conn.rs
pub struct Challenge { pub nonce: Vec<u8>, pub server_id: String, pub server_pub: String, pub server_name: String, pub has_owner: bool, pub password_required: bool }
pub struct Socket; // split sink/stream wrapper: async fn send(&mut self, frame: &ClientFrame), async fn recv(&mut self) -> Result<ServerMsg>
#[derive(thiserror::Error, Debug)]
pub enum ConnectError { #[error("certificate not trusted")] UntrustedCert { sha256: String },
    #[error("certificate changed")] CertChanged { sha256: String }, #[error("{code}: {text}")] Refused { code: String, text: String },
    #[error("server identity changed")] ServerIdChanged, #[error("{0}")] Io(String) }
/// Connects, sends Hello, returns the Challenge. With `pin: None` it tries WebPKI and, if the certificate
/// fails validation, reconnects in Observe mode only to read the fingerprint and returns UntrustedCert.
/// With `pin: Some(fp)`, a mismatching certificate returns CertChanged with the certificate actually presented.
pub async fn open(url: &str, pin: Option<&str>) -> Result<(Socket, Challenge), ConnectError>;
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
pub const PING_EVERY: Duration = Duration::from_secs(30);
pub fn backoff(attempt: u32) -> Duration;   // 1s, 2s, 4s … capped at 60s

// manager.rs
pub type Sink = Arc<dyn Fn(ClientEvent) + Send + Sync>;
#[derive(Clone, Serialize, Debug, PartialEq)]
pub struct VaultStatus { pub exists: bool, pub unlocked: bool, pub remember_available: bool, pub remembered: bool }
#[derive(Clone, Serialize, Debug, PartialEq)] #[serde(tag = "state", rename_all = "snake_case")]
pub enum ConnState { Connecting, Online, Offline, Stopped { code: String }, CertChanged { expected: String, presented: String } }
#[derive(Clone, Serialize, Debug)]
pub struct ServerView { pub server_id: String, pub url: String, pub cert_sha256: Option<String> /* the pin stored in the vault; None = WebPKI */,
    pub server_name: String, pub user_id: String, pub conn: ConnState, pub snapshot: Option<Snapshot> }
#[derive(Clone, Serialize, Debug)] #[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientEvent { Vault { status: VaultStatus }, View { view: ServerView }, Delta { server_id: String, msg: ServerMsg }, Removed { server_id: String } }
#[derive(Serialize, Debug)] pub struct Prepared { pub pending: u32, pub fingerprint: String, pub server_id: String, pub server_name: String,
    pub cert_sha256: Option<String>, pub has_owner: bool, pub password_required: bool }
#[derive(thiserror::Error, Debug)]
pub enum SgError { #[error("vault is locked")] Locked, #[error(transparent)] Vault(#[from] VaultError), #[error(transparent)] Connect(#[from] ConnectError),
    #[error("{code}")] Server { code: String, text: String }, #[error("already a member of this server")] AlreadyMember,
    #[error("not connected")] Offline, #[error("timeout")] Timeout, #[error("{0}")] Other(String) }
#[derive(Serialize, Debug, PartialEq)] pub struct ImportReport { pub added: Vec<String>, pub conflicts: Vec<String> } // server_ids

pub struct Manager; // Clone (Arc inside)
impl Manager {
    pub fn new(dir: PathBuf, keystore: Arc<dyn Keystore>, sink: Sink) -> Manager;
    pub fn vault_status(&self) -> VaultStatus;
    pub async fn vault_create(&self, passphrase: &str, remember: bool) -> Result<(), SgError>;      // error if a vault file exists
    pub async fn vault_unlock(&self, passphrase: Option<&str>, remember: bool) -> Result<(), SgError>; // None → keystore; starts all connections
    pub async fn vault_change_passphrase(&self, old: &str, new: &str) -> Result<(), SgError>;
    pub fn vault_set_remember(&self, on: bool) -> Result<(), SgError>;
    pub fn state(&self) -> Vec<ServerView>;
    pub async fn prepare_join(&self, url: &str, cert_sha256: Option<String>) -> Result<Prepared, SgError>;
    pub async fn join(&self, pending: u32, invite: &str, password: Option<String>, name: &str) -> Result<String, SgError>; // server_id
    pub fn cancel_join(&self, pending: u32);
    pub async fn request(&self, server_id: &str, msg: ClientMsg) -> Result<ServerMsg, SgError>;   // Error replies → SgError::Server
    pub async fn leave(&self, server_id: &str) -> Result<(), SgError>;
    pub fn remove_local(&self, server_id: &str) -> Result<(), SgError>;
    pub fn accept_cert(&self, server_id: &str, sha256: &str) -> Result<(), SgError>;               // re-pin after CertChanged, then reconnect
    pub fn export(&self, path: &Path, passphrase: &str, server_id: Option<&str>) -> Result<(), SgError>;
    pub fn import(&self, path: &Path, passphrase: &str, replace: bool) -> Result<ImportReport, SgError>;
}
```

Behaviour that the signatures do not determine:
- The manager keeps the passphrase in a `Zeroizing<String>` while unlocked; every vault mutation re-seals and `write_atomic`s. If the vault file exists but cannot be opened (`Corrupt`/`UnsupportedVersion`), **no code path may write to it**: `vault_create` refuses, `import` refuses.
- `request` rejects `Hello`, `Register`, `Login`, `Leave` with `SgError::Other("not allowed")`.
- **Socket ownership (actor).** Each server has exactly one task, and that task is the only owner of the `Socket`. Nothing else reads or writes it. The manager holds per server an `mpsc::Sender<Cmd>` and the shared `ServerView`:

  ```rust
  enum Cmd {
      Request { msg: ClientMsg, reply: oneshot::Sender<Result<ServerMsg, SgError>> },
      Leave   { reply: oneshot::Sender<Result<(), SgError>> },
      AcceptCert { sha256: String },
      Stop,                                   // remove_local, replace on import, manager drop
  }
  async fn run(entry: ServerEntry, first: Option<(Socket, Snapshot)>, rx: mpsc::Receiver<Cmd>, shared: Shared)
  ```

  `run` loops over states. While connected it `select!`s over `socket.recv()`, `rx.recv()` and a `PING_EVERY` interval; the `req` counter and the `HashMap<u32, oneshot::Sender<..>>` of waiting requests are **local variables of the task**. A reply frame resolves its waiter, an event frame is applied and forwarded. When the socket ends, every waiter gets `Err(SgError::Offline)`. While not connected, a `Cmd::Request`/`Cmd::Leave` is answered immediately with `Err(SgError::Offline)`. `Manager::request` wraps the oneshot in `REQUEST_TIMEOUT` → `SgError::Timeout`. `first` is `Some` only for a fresh join, which hands over its already-authenticated socket.
- One task per server: `open(url, pin)` → verify `challenge.server_id == entry.server_id` (else state `Stopped{code:"server-id-changed"}`) → `Login` → `Welcome` → emit `View` with `conn: Online` and the snapshot. Events are applied to the stored snapshot with `Snapshot::apply` and forwarded as `Delta`. `ServerRenamed` also updates `server_name` in the vault.
- Disconnect or connect failure → `Offline`, retry after `backoff(attempt)`; a successful `Welcome` resets the attempt counter.
- A terminal error code (`is_terminal`) → `Stopped{code}` and **no retry**. `ConnectError::CertChanged` → `ConnState::CertChanged{expected: <stored pin>, presented}` and no retry until `accept_cert`.
- `prepare_join` opens a socket, reads the `Challenge` and **closes the socket again**. `AlreadyMember` if the vault already holds `challenge.server_id`. It generates an `Identity` and stores `{url, pin, server_id, identity}` under a `pending` id. No socket is held while the user types (the server drops silent sockets after 15 s anyway). Each pending entry gets its own `tokio::spawn`ed timer that removes it — zeroizing the keys — after `PENDING_TTL = 5 min`; `cancel_join` and a successful `join` remove it at once and abort the timer. At most 8 pending entries exist; a 9th `prepare_join` evicts the oldest.
- `join` opens a **new** connection with the pending pin, checks that `challenge.server_id` equals the pending one (else `SgError::Connect(ServerIdChanged)`), sends `Register` signed over the new nonce, and on `Welcome` writes the vault entry and passes the live socket to `run` as `first`. On `bad-invite`/`bad-password` the socket is closed and the pending entry stays usable for another `join`; on a terminal code the pending entry is dropped.
- `leave`: sends `Cmd::Leave`; **only** on the server's `Ok` does it remove the entry and emit `Removed`. `last-owner` is returned as `SgError::Server`; an unreachable server or a timeout returns `SgError::Offline`/`Timeout`. In all error cases nothing is removed. Deleting without the server's confirmation is exclusively `remove_local`.
- `export`: `server_id: None` writes all entries, `Some` exactly one, sealed under the given passphrase and written with `vault::write_atomic` (never a truncate-then-write). `import`: entries whose `server_id` is new are added and connected; existing ones go to `conflicts` unless `replace`.

- [ ] **Step 1: Write the failing tests.** `manager.rs` tests run a real server in-process via `subraum_singularity::start` (Plain mode, `ws://127.0.0.1:<port>/ws`), a `tempdir` for the vault, `MemKeystore`, and a sink that pushes into an `mpsc` so tests can `wait_for(|ev| ...)` with a 5 s timeout.

```rust
// tls.rs
#[test] fn ws_only_for_loopback() { assert!(server_url_ok("ws://127.0.0.1:1/ws")); assert!(server_url_ok("ws://[::1]:1/ws")); assert!(server_url_ok("wss://a.example/ws"));
    assert!(!server_url_ok("ws://a.example/ws")); assert!(!server_url_ok("ws://127.0.0.1.evil.example/ws")); assert!(!server_url_ok("http://a/")); }
// conn.rs
#[test] fn backoff_doubles_and_caps() { assert_eq!(backoff(0), Duration::from_secs(1)); assert_eq!(backoff(3), Duration::from_secs(8)); assert_eq!(backoff(20), Duration::from_secs(60)); }
#[tokio::test] async fn self_signed_cert_without_pin_reports_its_fingerprint() { /* server in SelfSigned mode: open(url, None) → UntrustedCert{sha256 == Running.cert_sha256} */ }
#[tokio::test] async fn pinned_cert_connects() { /* open(url, Some(fp)) → Ok challenge */ }
#[tokio::test] async fn changed_cert_is_a_hard_failure() { /* open(url, Some("00"*32)) → CertChanged{sha256 == real fp} */ }

// manager.rs
#[tokio::test] async fn create_unlock_and_remember() {
    // status: exists false. vault_create("pw", true) → exists, unlocked, remembered; keystore.get() == Some("pw")
    // new Manager on the same dir: unlocked false; vault_unlock(None, true) → unlocked. vault_set_remember(false) → keystore.get() == None
}
#[tokio::test] async fn wrong_passphrase_does_not_unlock() { /* Err(Vault(WrongPassphrase)); status.unlocked false */ }
#[tokio::test] async fn unlock_from_keystore_without_entry_fails() {}
#[tokio::test] async fn damaged_vault_is_never_overwritten() {
    // write 200 garbage bytes as identities.vault; vault_unlock → Vault(Corrupt); vault_create → Err; import → Err; file bytes unchanged
    // same with a file starting b"SRVAULT2" → Vault(UnsupportedVersion), bytes unchanged
}
#[tokio::test] async fn join_writes_the_vault_and_goes_online() {
    // prepare_join → Prepared{fingerprint non-empty, has_owner false}; join(pending, invite, None, "Deimos") → server_id
    // sink sees View{conn: Online, snapshot.members.len()==1}; state() has the view; the vault file opens with "pw" and holds one entry;
    // the Prepared.fingerprint equals member_fingerprint of the keys in the snapshot
}
#[tokio::test] async fn bad_invite_keeps_the_pending_join_alive() { /* join with "nope" → Server{code:"bad-invite"}; join again with the real invite succeeds */ }
#[tokio::test] async fn joining_twice_is_already_member() {}
#[tokio::test] async fn requests_and_deltas() { /* claim owner via request(ClaimOwner); request(CreateCategory) → Ok; sink sees Delta{CategoryUpserted}; state() snapshot contains it */ }
#[tokio::test] async fn forbidden_reply_becomes_an_error() { /* second member: request(CreateCategory) → Server{code:"forbidden"} */ }
#[tokio::test] async fn auth_messages_are_not_allowed_through_request() {}
#[tokio::test] async fn reconnects_after_a_server_restart() {
    // online; server.shutdown(); sink sees View{conn: Offline}; start the server again on the SAME port and data dir; sink sees View{conn: Online} with the old structure
}
#[tokio::test] async fn superseded_stops_without_reconnecting() {
    // export the identity, import it into a second Manager (other dir) → second goes Online;
    // first sees View{conn: Stopped{code:"superseded"}}; within 3 s the first emits no Connecting/Online and the second stays Online
}
#[tokio::test] async fn changed_certificate_stops_until_accepted() {
    // SelfSigned server; join with its fp; shutdown; delete tls-cert.pem + tls-key.pem in the data dir; restart on the same port
    // → View{conn: CertChanged{expected: old fp, presented: new fp}}, no retry; accept_cert(new fp) → Online and the vault now stores the new fp
}
#[tokio::test] async fn different_server_on_the_same_address_is_refused() { /* restart with a fresh data dir on the same port → Stopped{code:"server-id-changed"} */ }
#[tokio::test] async fn leave_removes_entry_and_emits_removed() { /* vault has no entries afterwards; a member watching gets MemberLeft */ }
#[tokio::test] async fn sole_owner_leave_keeps_the_entry() { /* Server{code:"last-owner"}; vault still has the entry */ }
#[tokio::test] async fn leave_while_unreachable_removes_nothing() { /* server down: leave → Err(Offline); vault still has the entry; no Removed event. remove_local → entry gone, Removed emitted */ }
#[tokio::test] async fn prepare_join_holds_no_socket() { /* after prepare_join returns, the server's unauthenticated-socket count is 0 */ }
#[tokio::test] async fn pending_join_expires_on_its_own() { /* Manager built with a test TTL of 200 ms: after 400 ms join(pending, ..) → Err(Other("join expired")) without any other call in between */ }
#[tokio::test] async fn ninth_pending_join_evicts_the_oldest() {}
#[tokio::test] async fn waiting_requests_fail_when_the_socket_drops() { /* send a request, shut the server down before it answers (use a paused test server or shutdown race): the future resolves to Err(Offline) or Err(Timeout), never hangs past REQUEST_TIMEOUT */ }
#[tokio::test] async fn view_carries_the_stored_pin() { /* SelfSigned server joined with fp: state()[0].cert_sha256 == Some(fp); after the cert change test, ConnState::CertChanged{expected: old fp, presented: new fp} */ }
#[tokio::test] async fn export_one_and_import_with_conflict() {
    // export(path, "x", Some(id)); fresh manager: import(path, "x", false) → added [id]; import again → conflicts [id]; with replace → added [id]
    // import with the wrong passphrase → Vault(WrongPassphrase)
}
#[tokio::test] async fn locked_manager_refuses_everything_but_unlock() { /* prepare_join, request, export → Err(Locked) */ }
#[tokio::test] async fn change_passphrase_reseals() { /* old no longer opens the file, new does; keystore updated when remembered */ }
```

- [ ] **Step 2: Run to verify failure.** `$WS cargo test -p singularity-client` → compile errors.
- [ ] **Step 3: Implement `tls.rs` and `conn.rs`.** Install the `ring` provider once (`rustls::crypto::ring::default_provider().install_default()`, ignoring "already installed").
- [ ] **Step 4: Implement `manager.rs`** as the actor described above. `Manager::new` delegates to `Manager::new_with(dir, keystore, sink, pending_ttl: Duration)` so the expiry test can pass a short TTL; `pub const PENDING_TTL: Duration = Duration::from_secs(300)`.
- [ ] **Step 5: Verify.** `$WS cargo test -p singularity-client` → pass; `$WS cargo clippy --workspace --all-targets -- -D warnings` → clean; `$WS cargo test --workspace` → the mesh tests still pass.
- [ ] **Step 6: Commit.** `git commit -m "feat(singularity): client connection manager with reconnect and pinning"`

---

### Task 8: End-to-end rig

**Files:**
- Create: `apps/singularity-client/src/bin/sg-smoke.rs`, `e2e/singularity.sh`
- Modify: `e2e/Dockerfile` (build the two new binaries alongside the existing ones at line 10)

**Interfaces:**
- Consumes: `Manager`, the server image.
- Produces: `sg-smoke`, a headless binary driven by flags; each run prints one JSON line to stdout and exits 0 on success, 1 on failure:

```
sg-smoke --dir <vault dir> --pass <passphrase> join   --url <wss://…/ws> --fp <sha256> --invite <code> --name <name>
sg-smoke --dir … --pass … claim   --code <owner code>
sg-smoke --dir … --pass … create-category --name <n>
sg-smoke --dir … --pass … create-channel  --category <name> --kind voice|text|forum --name <n>
sg-smoke --dir … --pass … snapshot            # prints the snapshot of the single server in the vault
```

`e2e/singularity.sh` (bash, `set -euo pipefail`, cleans up containers and the network on exit, modelled on `e2e/run.sh`):
1. Build `server/singularity/Dockerfile` as `subraum-singularity:e2e` and the `e2e/Dockerfile` build stage for `sg-smoke`.
2. Start the server container on a private Docker network with a named volume and `DATA_KEY`, `TLS_SAN=sg-server`.
3. Read `OWNER CODE` and `TLS fingerprint` from `docker logs` (retry up to 20 s); get an invite via `docker exec … subraum-singularity invite`.
4. In a client container on the same network: `join`, `claim`, `create-category Einsatz`, `create-channel --kind voice Brücke`.
5. `docker restart` the server.
6. `snapshot` must contain category `Einsatz`, channel `Brücke` of kind `voice`, one member holding role `owner`. Checked with `python3 -c` or `grep` on the JSON line.
7. Start a second server container on the **same volume** with a different `DATA_KEY`: it must exit non-zero and its log must contain `DATA_KEY`.
8. Print `singularity e2e: OK`.

- [ ] **Step 1: Write `sg-smoke.rs`** using `Manager` with `MemKeystore::new(false)`; it creates the vault on first use, otherwise unlocks, waits up to 15 s for `Online`, runs the command, prints the JSON.
- [ ] **Step 2: Write `e2e/singularity.sh`** and extend `e2e/Dockerfile`.
- [ ] **Step 3: Run it.** `export PATH="$PATH:/c/Program Files/Docker/Docker/resources/bin"; bash e2e/singularity.sh` → last line `singularity e2e: OK`.
- [ ] **Step 4: Verify the suite is intact.** `ONLY=rust bash e2e/test-all.sh` → passes.
- [ ] **Step 5: Commit.** `git commit -m "test(singularity): docker e2e for join, ownership and persistence"`

---

### Task 9: Tauri shell

**Files:**
- Create: `apps/companion/src-tauri/src/singularity.rs`
- Modify: `apps/companion/src-tauri/Cargo.toml` (deps `singularity-client` + `singularity-protocol` by path, `tauri-plugin-dialog = "2"`), `apps/companion/src-tauri/src/lib.rs` (four places only: `mod singularity;`, one setup line creating the manager, the new names in `generate_handler!`, and `.plugin(tauri_plugin_dialog::init())`)

The file dialogs are opened **from Rust** (`tauri_plugin_dialog::DialogExt`, `app.dialog().file()…blocking_save_file()` / `blocking_pick_file()` inside `spawn_blocking`). The webview never supplies a filesystem path, so a script injected into the UI cannot make `sg_export` overwrite an arbitrary file. Consequently: **no** `@tauri-apps/plugin-dialog` npm package and **no** `dialog:*` permission in `capabilities/` — the JS side of the plugin stays unreachable.

**Interfaces:**
- Consumes: `Manager` and its types.
- Produces: event `"singularity"` carrying `ClientEvent` as JSON, and these commands (all return `Result<T, String>`; errors are `"<code>"` for `SgError::Server`, `"cert-untrusted:<sha256>"` / `"cert-changed:<sha256>"` for those connect errors, `"locked"`, `"wrong-passphrase"`, `"vault-corrupt"`, `"vault-newer"`, `"already-member"`, `"offline"`, `"timeout"`, otherwise `"error:<text>"`):

```
sg_supported() -> bool                      // cfg!(desktop)
sg_vault_status() -> VaultStatus
sg_vault_create(passphrase: String, remember: bool)
sg_vault_unlock(passphrase: Option<String>, remember: bool)
sg_vault_change_passphrase(old: String, new: String)
sg_vault_set_remember(on: bool)
sg_state() -> Vec<ServerView>
sg_prepare_join(url: String, cert_sha256: Option<String>) -> Prepared
sg_join(pending: u32, invite: String, password: Option<String>, name: String) -> String
sg_cancel_join(pending: u32)
sg_request(server_id: String, msg: ClientMsg) -> ServerMsg
sg_leave(server_id: String)
sg_remove_local(server_id: String)
sg_accept_cert(server_id: String, sha256: String)
sg_export(passphrase: String, server_id: Option<String>) -> bool      // opens a native save dialog (default name "subraum-identitaet.vault"); false = cancelled
sg_import_pick() -> Option<String>                                    // opens a native open dialog, remembers the chosen path in Rust, returns only the file NAME for display
sg_import(passphrase: String, replace: bool) -> ImportReport         // uses the remembered path; "error:no file chosen" if there is none; the path is forgotten on success
```

Validation at the IPC boundary (pure functions in `singularity.rs`, unit-tested, following the `valid_*` pattern at `lib.rs:782`):

```rust
fn valid_passphrase(s: &str) -> bool;        // 8..=256 chars
fn valid_server_url(s: &str) -> bool;        // len <= 300 && singularity_client::tls::server_url_ok(s) && path == "/ws"
fn valid_sha256(s: &str) -> bool;            // exactly 64 hex chars
fn valid_server_id(s: &str) -> bool;         // exactly 64 lower hex chars
fn valid_invite(s: &str) -> bool;            // 1..=64 chars, ASCII alphanumeric or '-'
fn valid_password(s: &str) -> bool;          // 1..=256 chars, no control chars
fn valid_invite_request(expires_in_secs: Option<u64>, max_uses: Option<u32>) -> bool; // secs <= 365 days, max_uses != Some(0)
fn file_name_of(path: &std::path::Path) -> String;   // last component only, lossy UTF-8
fn err_string(e: &SgError) -> String;        // the mapping above
```
`name` goes through `singularity_protocol::clean_name`. `sg_request` additionally rejects any `ClientMsg` whose `name` fields fail `clean_name`, and any `CreateInvite` failing `valid_invite_request`, before it reaches the manager.

The manager is created in `setup` with `app.path().app_config_dir()`, `OsKeystore`, and a sink that does `app.emit("singularity", ev)`. It is independent of `AppState.engine`; the "one engine" rule at `lib.rs:921` is unchanged.

- [ ] **Step 1: Write the failing tests** in `singularity.rs`:

```rust
#[test] fn passphrase_bounds() { assert!(!valid_passphrase("1234567")); assert!(valid_passphrase("12345678")); assert!(!valid_passphrase(&"x".repeat(257))); }
#[test] fn server_url_rules() { assert!(valid_server_url("wss://a.example/ws")); assert!(valid_server_url("wss://a.example:8443/ws")); assert!(valid_server_url("ws://127.0.0.1:9/ws"));
    assert!(!valid_server_url("ws://a.example/ws")); assert!(!valid_server_url("wss://a.example/other")); assert!(!valid_server_url(&format!("wss://{}/ws", "a".repeat(400)))); }
#[test] fn sha256_and_server_id_shape() { /* 64 hex ok; 63, 65, non-hex rejected; server_id rejects upper case */ }
#[test] fn invite_charset() { assert!(valid_invite("abc234-xyz")); assert!(!valid_invite("")); assert!(!valid_invite("a b")); assert!(!valid_invite(&"a".repeat(65))); }
#[test] fn error_strings() {
    assert_eq!(err_string(&SgError::Locked), "locked");
    assert_eq!(err_string(&SgError::Vault(VaultError::WrongPassphrase)), "wrong-passphrase");
    assert_eq!(err_string(&SgError::Vault(VaultError::Corrupt)), "vault-corrupt");
    assert_eq!(err_string(&SgError::Vault(VaultError::UnsupportedVersion)), "vault-newer");
    assert_eq!(err_string(&SgError::Server { code: "forbidden".into(), text: "x".into() }), "forbidden");
    assert_eq!(err_string(&SgError::Connect(ConnectError::UntrustedCert { sha256: "ab".into() })), "cert-untrusted:ab");
    assert_eq!(err_string(&SgError::Connect(ConnectError::CertChanged { sha256: "ab".into() })), "cert-changed:ab");
}
#[test] fn secrets_do_not_serialize() {
    // serde_json::to_string of a ServerView, a Prepared and every ClientEvent variant contains neither "sign_sk" nor "kem_sk" nor "passphrase"
}
#[test] fn invite_request_bounds() { assert!(valid_invite_request(None, None)); assert!(valid_invite_request(Some(31_536_000), Some(1)));
    assert!(!valid_invite_request(Some(31_536_001), None)); assert!(!valid_invite_request(Some(u64::MAX), None)); assert!(!valid_invite_request(None, Some(0))); }
#[test] fn import_pick_exposes_only_the_file_name() { assert_eq!(file_name_of(std::path::Path::new("/home/u/secret dir/id.vault")), "id.vault"); }
#[test] fn no_command_takes_a_path() {
    // compile-time by construction; this test documents it: the source of this module contains no `path: String` parameter
    assert!(!include_str!("singularity.rs").contains("path: String"));
}
```

- [ ] **Step 2: Run to verify failure.** `$TAURI cargo test singularity::` → compile errors.
- [ ] **Step 3: Implement `singularity.rs` and the four edits in `lib.rs`.**
- [ ] **Step 4: Verify.** `$TAURI cargo test` → pass (the existing 50 still pass); `$TAURI cargo clippy --all-targets -- -D warnings` → clean. `package.json` and `capabilities/` are unchanged by this task (`git status` shows neither).
- [ ] **Step 5: Commit.** `git add apps/companion && git commit -m "feat(singularity): tauri commands and event bridge for the server manager"`

---

### Task 10: Frontend logic (`src/lib`)

**Files:**
- Create: `apps/companion/src/lib/singularity.ts`, `apps/companion/src/lib/singularity.test.ts`

**Interfaces:**
- Consumes: the JSON shapes of Task 1 and Task 7 (mirror them as TypeScript types in this file: `Snapshot`, `Category`, `Channel`, `ChannelKind`, `Role`, `Member`, `Invite`, `ServerMsg`, `ClientMsg`, `ServerView`, `ConnState`, `VaultStatus`, `Prepared`, `ClientEvent`).
- Produces:

```ts
export const PERM = { SEE_CHANNEL: 1, JOIN: 2, SPEAK: 4, WRITE: 8, ATTACH: 16, OPEN_THREAD: 32, MANAGE_CHANNELS: 64, MUTE_MEMBERS: 128,
  KICK_MEMBERS: 256, BAN_MEMBERS: 512, MANAGE_ROLES: 1024, WHISPER_CHANNEL: 2048, CHANNEL_COMMANDER: 4096, MANAGE_INVITES: 8192, MANAGE_SERVER: 16384 } as const;
export const NAME_MAX = 64;
export type Views = Record<string, ServerView>;                       // keyed by server_id
export function reduce(views: Views, ev: ClientEvent): Views;         // pure; "vault" events leave views unchanged
export function applyDelta(s: Snapshot, msg: ServerMsg): Snapshot;    // same rules as Snapshot::apply in Rust
export function permsOf(s: Snapshot, userId: string): number;
export function hasOwner(s: Snapshot): boolean;
export interface TreeCategory { category: Category; channels: Channel[] }
export function buildTree(s: Snapshot): TreeCategory[];               // categories by position, channels by position; channels of an unknown category are dropped
export function cleanName(raw: string): string | null;                // same rules as clean_name in Rust
export interface ServerLink { url: string; invite: string; certSha256: string | null }
export function parseServerLink(raw: string): ServerLink | null;
export function kindLabel(k: ChannelKind): "FUNK" | "TEXT" | "FORUM";
export function errorText(code: string): string;                      // German sentence for every error string of Task 9; unknown → "Unbekannter Fehler (<code>)"
export function fingerprintOf(signPubB64: string, kemPubB64: string): Promise<string>; // WebCrypto SHA-256, same format as member_fingerprint
```

`parseServerLink` rules: accepts only `subraum://s/<host[:port]>/<invite>[?fp=<64 hex>]` (case-insensitive scheme; **not** `squadlink://`); `url` = `wss://<host[:port]>/ws`, except a loopback host (`localhost`, `127.0.0.1`, `[::1]`) which gives `ws://…/ws`; host is lower-cased; `invite` must match `/^[A-Za-z0-9-]{1,64}$/`; `fp` if present must be 64 hex and is lower-cased, any other value → `null` for the whole link; surrounding whitespace is trimmed; anything else → `null`.

- [ ] **Step 1: Write the failing tests** (`singularity.test.ts`):

```ts
describe("parseServerLink", () => {
  it("parses host, invite and fingerprint", () => expect(parseServerLink(" subraum://s/Raumdock.org/k7Qm-2a?fp=" + "AB".repeat(32) + " "))
    .toEqual({ url: "wss://raumdock.org/ws", invite: "k7Qm-2a", certSha256: "ab".repeat(32) }));
  it("keeps the port", () => expect(parseServerLink("subraum://s/a.example:8443/abc")?.url).toBe("wss://a.example:8443/ws"));
  it("uses ws for loopback only", () => { expect(parseServerLink("subraum://s/127.0.0.1:9/abc")?.url).toBe("ws://127.0.0.1:9/ws");
    expect(parseServerLink("subraum://s/127.0.0.1.evil.example/abc")?.url).toBe("wss://127.0.0.1.evil.example/ws"); });
  it("rejects everything else", () => { for (const s of ["", "subraum://j/abc", "squadlink://s/a.example/abc", "https://a.example/s/abc",
    "subraum://s/a.example/", "subraum://s/a.example/a b", "subraum://s/a.example/abc?fp=xyz", "subraum://s//abc", "subraum://s/a.example/abc/extra"]) expect(parseServerLink(s)).toBeNull(); });
});
describe("cleanName", () => { /* the same eight cases as clean_name_rules in Task 1 */ });
describe("buildTree", () => {
  it("sorts by position and groups channels", () => { /* categories given as [pos 1, pos 0], channels shuffled → order by position; orphan channel dropped */ });
});
describe("applyDelta / reduce", () => {
  it("mirrors the Rust reducer", () => { /* the same sequence as snapshot_apply_events in Task 1, same end state */ });
  it("view replaces, delta patches, removed deletes", () => { /* reduce({}, view) adds; delta for an unknown server_id is a no-op; removed deletes the key */ });
  it("does not mutate its input", () => { /* Object.freeze the input views and snapshot; reduce must not throw */ });
});
describe("perms", () => { /* permsOf owner === 32767, member === 3, unknown === 0; hasOwner flips after member_left of the owner */ });
describe("errorText", () => { it("covers every code", () => { for (const c of ["protocol-mismatch","bad-signature","unknown-user","superseded","left","too-many-attempts",
  "bad-invite","bad-password","bad-owner-code","forbidden","invalid","limit","not-found","not-empty","last-owner","locked","wrong-passphrase","vault-corrupt","vault-newer",
  "already-member","offline","timeout","server-id-changed"]) expect(errorText(c)).not.toContain("Unbekannter"); expect(errorText("zzz")).toBe("Unbekannter Fehler (zzz)"); }); });
describe("fingerprintOf", () => { it("matches the Rust format", async () => { /* sign_pub = 32×0x01, kem_pub = 1216×0x02 → paste the string printed by a one-off `cargo test fingerprint_format -- --nocapture` run */ }); });
```

- [ ] **Step 2: Run to verify failure.** `$FE pnpm test -- singularity` → fails (module missing).
- [ ] **Step 3: Implement `singularity.ts`.** No React, no Tauri imports in this file.
- [ ] **Step 4: Verify.** `$FE pnpm test` → all pass (74 existing + new); `$FE pnpm build` → no type errors.
- [ ] **Step 5: Commit.** `git commit -m "feat(singularity): frontend state reducer, link parser and tree builder"`

---

### Task 11: UI — switch, tabs, vault and add-server flow

**Files:**
- Create: `apps/companion/src/singularity/useSingularity.ts`, `ServerShell.tsx`, `VaultDialog.tsx`, `AddServerDialog.tsx`, `apps/companion/src/singularity/singularity.css`
- Modify: `apps/companion/src/App.tsx` (four small edits: import; `serverMode` state from `localStorage["sa.servermode"]`; a checkbox row in the settings overlay near `App.tsx:1125`; wrapping the two top-level returns at `App.tsx:1495` and `App.tsx:1646` in `<ServerShell>` when `serverMode` is on; the deep-link listener near `App.tsx:1075` forwards `subraum://s/…` links), `apps/companion/src/lib/settings.ts` if it owns the `sa.*` key list

**Interfaces:**
- Consumes: Task 9 commands/event, Task 10 functions.
- Produces:

```ts
// useSingularity.ts
export function useSingularity(enabled: boolean): {
  supported: boolean; vault: VaultStatus | null; views: Views;
  call<T>(cmd: string, args?: Record<string, unknown>): Promise<T>;   // invoke wrapper; rejects with the error string
};
// ServerShell.tsx
export function ServerShell(props: { mesh: React.ReactNode; pendingLink: ServerLink | null; onLinkConsumed(): void }): JSX.Element;
```

Behaviour:
- Switch label: `Server-Modus (experimentell)`, hint `Verbindet subraum mit selbst gehosteten Singularity-Servern.` Default off. Hidden when `sg_supported()` is false. Off → `App` renders exactly as today (no shell, no `sg_*` calls except `sg_supported`).
- `ServerShell` renders the header from the mockup: wordmark, then tabs `Mesh`, one per `ServerView` (label `server_name`, a state mark: nothing when online, `…` connecting, `OFFLINE`, `GESTOPPT`, `ZERT`), then `+`. Tab `Mesh` shows `props.mesh` unchanged; because the existing `.screen` uses `height: 100vh`, `singularity.css` sets `.sg-shell .screen { height: 100%; }` and gives the shell a column layout with the tab bar on top. The active tab is remembered in `localStorage["sa.sgtab"]`.
- On mount with server mode on: `sg_vault_status`; if a vault exists and `remembered`, call `sg_vault_unlock(null, true)` silently; if it exists and is not remembered, server tabs are replaced by a single `Entsperren` tab that opens `VaultDialog`. Mesh stays usable in every vault state.
- `VaultDialog` modes: **create** (`Passphrase festlegen`, two fields, min 8 chars, checkbox `Passphrase merken` shown only when `remember_available`, explanatory line `Schützt deine Server-Identitäten. Ohne sie kommst du nicht mehr an deine Identitäten.`), **unlock**, **change**. Errors use `errorText`. For `vault-corrupt` / `vault-newer` the dialog shows the message plus the file path hint and offers **no** action that would overwrite the file.
- `AddServerDialog` = the three steps of the mockup:
  1. `Einladungslink` + optional `Server-Passwort`; `Verbinden` (copper) → `parseServerLink`; invalid → inline error `Kein gültiger Einladungslink.`; then `sg_prepare_join(url, certSha256)`. Secondary text action `Identität importieren` (`sg_import_pick` opens the native dialog and returns the file name → passphrase prompt showing that name → `sg_import(passphrase, false)`; on conflicts ask `Vorhandene Identität ersetzen?` and call again with `replace: true`).
     - `cert-untrusted:<fp>` → an interstitial inside the dialog: `Dieser Server benutzt ein selbst ausgestelltes Zertifikat.` + the fingerprint in mono, grouped in fours + `Vergleiche ihn mit dem Fingerabdruck aus dem Server-Log.` + buttons `Vertrauen und fortfahren` / `Abbrechen`. Trust → `sg_prepare_join(url, fp)`.
     - If no vault exists yet, `VaultDialog` (create) runs first.
  2. `Wer bist du hier?` — `Anzeigename` (prefilled from the mesh name in `sa.form`), `Fingerabdruck` read-only from `Prepared.fingerprint`, `Beitreten` → `sg_join`. `bad-invite`/`bad-password` return to step 1 with the message, keeping the `pending` id.
  3. Only if `Prepared.has_owner` is false: `Dieser Server hat noch keinen Besitzer` — `Besitzer-Code`, `Besitz übernehmen` → `sg_request(ClaimOwner)`; text action `Überspringen, ich bin nur Mitglied`.
  Closing the dialog before step 2 completes calls `sg_cancel_join`.
- A `subraum://s/…` deep link while server mode is on switches to the `+` tab with the link prefilled; while off it shows the existing notice mechanism with `Dieser Link braucht den Server-Modus (Einstellungen → Server-Modus).`
- All user-supplied strings (server names, display names) are rendered as React text children, never via `dangerouslySetInnerHTML`.
- Styling follows `style.css` variables and the mockup; class names prefixed `sg-`.

There is no React test harness in this repo (CLAUDE.md: "React state/effects themselves have no tests"), so this task is verified by typecheck, the existing vitest suite, and a manual run against a local server.

- [ ] **Step 1: Implement `useSingularity.ts`** (listen on `"singularity"`, fold with `reduce`, seed from `sg_state` on mount and whenever `vault.unlocked` flips to true).
- [ ] **Step 2: Implement `VaultDialog.tsx`, `AddServerDialog.tsx`, `ServerShell.tsx`, `singularity.css`** and the `App.tsx` edits. The server tab body is a placeholder `<div className="sg-empty">` in this task; Task 12 fills it.
- [ ] **Step 3: Typecheck and unit tests.** `$FE pnpm build` → no errors (note `noUnusedLocals`); `$FE pnpm test` → pass.
- [ ] **Step 4: Manual run.** Start a server (`docker run -d --name sg-dev -e DATA_KEY=0123456789abcdef -e TLS_SAN=localhost -p 8443:8443 subraum-singularity`), read owner code + fingerprint from its log, mint an invite, then on a machine with the toolchain run `pnpm tauri dev` and check each line:
  - Switch off: window identical to before, no tabs.
  - Switch on, no vault: tabs `Mesh` and `+`; `+` asks for a passphrase first.
  - Link `subraum://s/localhost:8443/<invite>` without `fp`: the fingerprint interstitial appears and matches the log; with `?fp=` it is skipped.
  - Wrong invite: message shown in step 1; the right one then succeeds without restarting the dialog.
  - Step 3 appears; the owner code works; a wrong one shows `errorText("bad-owner-code")`.
  - Restart the app with "merken" on: server tab is online without a prompt. With it off: `Entsperren` tab; Mesh works meanwhile.
  - Overwrite `identities.vault` with garbage: the app reports the damaged file, offers no overwrite, Mesh works; the file is unchanged afterwards.
  - Mesh tab: create and join a room as before.
  If no toolchain machine is available, say so in the task report instead of claiming the run.
- [ ] **Step 5: Commit.** `git commit -m "feat(singularity): experimental server mode with tabs, vault and join dialogs"`

---

### Task 12: UI — server view, structure management, invites, leave/export; docs

**Files:**
- Create: `apps/companion/src/singularity/ServerView.tsx`, `ChannelTree.tsx`, `MemberList.tsx`, `InvitesDialog.tsx`, `ServerMenu.tsx`
- Modify: `apps/companion/src/singularity/ServerShell.tsx` (render `ServerView`), `singularity.css`, `apps/companion/src/lib/singularity.ts` + test (one new pure function), `CHANGELOG.md`, `README.md` (env table of the new server), `CLAUDE.md`

**Interfaces:**
- Consumes: Tasks 10, 11.
- Produces in `lib/singularity.ts`:

```ts
/** Target of a drop: the new parent and index, or null if the drop changes nothing. */
export function dropTarget(tree: TreeCategory[], dragged: { kind: "category" | "channel"; id: string },
  over: { kind: "category" | "channel"; id: string }, after: boolean): { categoryId: string | null; position: number } | null;
```

Behaviour:
- `ServerView` layout as in the mockup: status line (`Server <host>` · `Online <n>` · `Ich <name> · <Besitzer|Mitglied>`), left `ChannelTree` (250 px), right pane, footer `Funk Ende-zu-Ende verschlüsselt · Text für Serverbetreiber lesbar`.
- Connection states replace the right pane with a notice: `Verbinde …`; `Keine Verbindung, neuer Versuch läuft.`; `Stopped` → `errorText(code)`; for `superseded` the text is `Diese Identität ist auf einem anderen Gerät angemeldet. Starte subraum neu, um sie hier wieder zu übernehmen.` (text only, no reconnect button in Part 1; the connection resumes on the next unlock); `CertChanged` → both fingerprints (`expected` labelled `Bisher`, `presented` labelled `Jetzt`), the warning `Das Zertifikat dieses Servers hat sich geändert. Bestätige nur, wenn der Betreiber das angekündigt hat.`, buttons `Neues Zertifikat bestätigen` (`sg_accept_cert`) and `Server entfernen`.
- `ChannelTree`: categories as mono headings, channels as bordered rows with the `kindLabel` tag. Selecting a channel shows in the right pane: name, kind, category, and one line by kind — `Funk folgt mit dem nächsten Ausbauschritt.` / `Text folgt in einem späteren Ausbauschritt.` / `Forum folgt in einem späteren Ausbauschritt.` No channel is joinable.
- With `MANAGE_CHANNELS`: `+ Kategorie` under the tree, `+` on each category heading (dialog: name + kind radio `Funk`/`Text`/`Forum`), context menu on category/channel with `Umbenennen` and `Löschen` (confirm; `not-empty` → `errorText`), drag and drop using HTML5 drag events and `dropTarget` → `MoveCategory`/`MoveChannel`. The tree re-renders from server events only (no optimistic reordering).
- `MemberList` (right pane when no channel is selected, and below the channel info): one bordered row per member — lamp (online), name, role tag for owners, fingerprint in mono computed with `fingerprintOf`. Own row marked `(ich)`.
- `ServerMenu` (the `⚙` in the status line): `Anzeigename ändern`; with `MANAGE_SERVER` `Servername ändern`; with `MANAGE_INVITES` `Einladungen`; `Besitzer-Code eingeben` (always); `Identität exportieren` (passphrase twice → `sg_export`, which opens the native save dialog itself; `false` = cancelled, no message); `Passphrase ändern`; `Passphrase merken` toggle when available; `Server verlassen`.
- `Server verlassen`: confirm dialog `Deine Identität auf diesem Server wird gelöscht. Ohne Export kommst du nicht mehr als dieselbe Person zurück.` with `Vorher exportieren`, `Verlassen`, `Abbrechen`. `last-owner` → `Du bist der einzige Besitzer und kannst den Server nicht verlassen.` `sg_leave` never deletes without the server's confirmation: on `offline`/`timeout` the dialog says `Server nicht erreichbar. Deine Mitgliedschaft dort bleibt bestehen.` and offers the separate, explicitly labelled action `Nur lokal entfernen` (`sg_remove_local`). When the view is already offline the menu shows `Nur lokal entfernen` directly.
- `InvitesDialog`: list (created, expiry, uses/max, state), `Widerrufen`, and `Neue Einladung` with optional `Gültig (Stunden)` and `Max. Nutzungen`. After creation it shows the full link `subraum://s/<host[:port]>/<code>?fp=<pinned fp if any>` built from the view's `url` and `cert_sha256` (omit `?fp=` when it is `null`), with `Kopieren`. `Max. Nutzungen` accepts 1 or more, `Gültig (Stunden)` 1–8760; out-of-range input is rejected in the dialog. The code is shown only once.

Docs in this task:
- `CHANGELOG.md` under `## Unveröffentlicht` (German): one entry that an experimental server mode exists behind a switch, for self-hosted Singularity servers, without voice or text yet.
- `README.md`: a short German section "Singularity-Server (experimentell)" pointing to `deploy/singularity/README.md`.
- `CLAUDE.md`: add the three crates to the Architecture section (one bullet each), the workspace members line, `e2e/singularity.sh`, the `DATA_KEY` fail-closed rule under gotchas, and that Singularity has its own `SINGULARITY_PROTOCOL_VERSION` separate from the mesh protocol. Update the test counts.

- [ ] **Step 1: Write the failing test** for `dropTarget` in `singularity.test.ts`:

```ts
describe("dropTarget", () => {
  // tree: A[a1,a2], B[b1]
  it("moves a channel within its category", () => expect(dropTarget(tree, ch("a1"), ch("a2"), true)).toEqual({ categoryId: "A", position: 1 }));
  it("moves a channel into another category", () => expect(dropTarget(tree, ch("a1"), ch("b1"), false)).toEqual({ categoryId: "B", position: 0 }));
  it("drops a channel on a category heading at its end", () => expect(dropTarget(tree, ch("a1"), cat("B"), true)).toEqual({ categoryId: "B", position: 1 }));
  it("reorders categories", () => expect(dropTarget(tree, cat("B"), cat("A"), false)).toEqual({ categoryId: null, position: 0 }));
  it("returns null for a no-op", () => { expect(dropTarget(tree, ch("a1"), ch("a1"), true)).toBeNull(); expect(dropTarget(tree, ch("a1"), ch("a2"), false)).toBeNull(); });
  it("never drops a category into a channel", () => expect(dropTarget(tree, cat("A"), ch("b1"), true)).toEqual({ categoryId: null, position: 1 }));
});
```

- [ ] **Step 2: Run to verify failure.** `$FE pnpm test -- singularity` → `dropTarget` undefined.
- [ ] **Step 3: Implement `dropTarget`, then the five components and the shell wiring.**
- [ ] **Step 4: Typecheck and tests.** `$FE pnpm build`; `$FE pnpm test` → pass.
- [ ] **Step 5: Manual run** against the dev server from Task 11, with a second identity in a second app data dir (or `sg-smoke`) as plain member:
  - Owner: create two categories and channels of all three kinds; rename; drag a channel across categories and a category above another; the member's window follows live.
  - Names: `<img src=x onerror=alert(1)>` as channel and display name shows as literal text; a 65-char name and a blank name are refused with a message.
  - Member: sees no management controls; `Einladungen` absent.
  - Invite: create with max 1 use, copy the link, join with it from the second identity; a third attempt is refused.
  - Member list: fingerprints shown on both sides are identical for the same person.
  - Stop the server container: tab shows `OFFLINE`, right pane the notice; start it: back online with the structure intact.
  - Import the owner's export in the second app instance: the first shows the "anderes Gerät" text and stays stopped.
  - Leave as member: tab disappears, owner sees the member vanish. Owner `Server verlassen` → the last-owner message.
  - Compare the result with the mockup: no `#`, no avatars, no bubbles, copper only on the primary action of each dialog.
- [ ] **Step 6: Write the docs** listed above.
- [ ] **Step 7: Full suite.** `bash e2e/test-all.sh` → all four stages pass; `bash e2e/singularity.sh` → `singularity e2e: OK`.
- [ ] **Step 8: Commit.** `git add apps/companion CHANGELOG.md README.md CLAUDE.md && git commit -m "feat(singularity): server view with channel tree, invites and identity export"`
