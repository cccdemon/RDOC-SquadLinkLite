//! Owns the vault and one reconnecting connection per server.
//!
//! Every server has exactly one task ([`run`]) that owns its [`Socket`];
//! the manager reaches it only through an `mpsc::Sender<Cmd>` and reads the
//! shared [`ServerView`]. Vault mutations are serialised (one lock around
//! "change a copy → seal → write_atomic") and the in-memory state is replaced
//! only after the write succeeded.
//!
//! Keystore note: `Manager::new`/`new_with`, `vault_status`, `vault_create`,
//! `vault_unlock`, `vault_change_passphrase`, `vault_set_remember` and `lock`
//! may call the OS keystore. On Linux the keystore (Secret Service via zbus)
//! panics when it is called on a tokio runtime worker thread or inside
//! `Handle::block_on` ("Cannot start a runtime from within a runtime"). Callers
//! must run them off the runtime: on a blocking-pool thread with only the
//! runtime handle entered, and async ones polled there by
//! `futures::executor::block_on` (what the Tauri shell's `pooled` does).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::Serialize;
use singularity_protocol::{
    clean_name, clean_text, is_terminal, login_payload, member_fingerprint, register_payload, valid_text_nonce, ClientFrame, Message, ClientMsg, ServerMsg, Snapshot, ERR_COMMANDER_TAKEN, ERR_LEFT,
    ERR_LIMIT, ERR_NOT_FOUND, ERR_TOO_MANY_ATTEMPTS,
};
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;
use tokio::time::Instant;
use zeroize::Zeroizing;

use crate::conn::{backoff, msg_kind, open, ConnectError, Incoming, Socket, PING_EVERY, REQUEST_TIMEOUT};
use crate::identity::Identity;
use crate::keystore::Keystore;
use crate::tls::{parse_pin, server_url_ok, url_host};
use crate::vault::{self, ServerEntry, VaultData, VaultError, VAULT_FILE};
use crate::voice::core::LEFT_RESET;
use crate::voice::driver::{DriverOut, VoiceDriver};
use crate::voice::{VoiceEvent, VoiceIo};

/// How long a prepared join stays usable.
pub const PENDING_TTL: Duration = Duration::from_secs(300);
/// At most this many prepared joins; the oldest is evicted.
pub const MAX_PENDING: usize = 8;
/// `ConnState::Stopped` code when the address now answers as another server.
pub const ERR_SERVER_ID_CHANGED: &str = "server-id-changed";
/// `VoiceEvent::Left` reason when the user (or the app) ended voice.
pub const VOICE_LEFT: &str = "left";
/// `VoiceEvent::Left` reason when the connection stopped on a certificate change.
pub const VOICE_CERT_CHANGED: &str = "cert-changed";
/// `VoiceEvent::Left` reason when I have to consent to the rules again
/// (the server's `VoiceEnded`, or a new snapshot while in voice).
pub const VOICE_RULES: &str = "rules";
/// `ConnState::Stopped` code when a stored identity cannot be decoded.
pub const ERR_BAD_IDENTITY: &str = "bad-identity";
/// Delay before reconnecting after the server answered `too-many-attempts`
/// (its throttle is temporary, so this is not a stop).
pub const THROTTLED_RETRY: Duration = Duration::from_secs(60);
/// At most one vault write per server for a changed server name in this
/// interval (the latest name wins), so a server sending many `ServerRenamed`
/// cannot make the client run Argon2 and rewrite the vault in a loop.
pub const NAME_WRITE_EVERY: Duration = Duration::from_secs(5);
/// Shown when neither the server's name nor the URL host is a valid name.
const FALLBACK_NAME: &str = "Server";
const CMD_QUEUE: usize = 32;
const CLOSE_GRACE: Duration = Duration::from_secs(2);
/// While a voice session is active on a connection, the WebSocket is pinged
/// this often ...
pub const VOICE_PING_EVERY: Duration = Duration::from_secs(5);
/// ... and counts as dropped after this long without receiving anything
/// (instead of `PING_EVERY` × 3), so a dead TCP path does not leave voice
/// dead for minutes.
pub const VOICE_SILENCE_DROP: Duration = Duration::from_secs(15);

/// Receives every event. Voice events are emitted one at a time under an
/// ordering lock (so a `Left` can never be overtaken); the sink may read
/// the manager (`voice_channel`, `state`), but must not call, from inside
/// the sink, `lock`, `remove_local`, `leave`, or any `voice_*` call
/// (`voice_join`, `voice_leave`, `voice_set_state`): they take the ordering
/// lock the sink runs under, or wait on a server task that may be blocked
/// in this very sink call. Hand those to another task.
pub type Sink = Arc<dyn Fn(ClientEvent) + Send + Sync>;

#[derive(Clone, Serialize, Debug, PartialEq)]
pub struct VaultStatus {
    pub exists: bool,
    pub unlocked: bool,
    pub remember_available: bool,
    pub remembered: bool,
}

#[derive(Clone, Serialize, Debug, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ConnState {
    Connecting,
    Online,
    Offline,
    Stopped { code: String },
    /// `expected` is the stored pin ("" when the entry relied on WebPKI).
    CertChanged { expected: String, presented: String },
}

#[derive(Clone, Serialize, Debug)]
pub struct ServerView {
    pub server_id: String,
    pub url: String,
    /// The pin stored in the vault; None = WebPKI (or plain loopback).
    pub cert_sha256: Option<String>,
    pub server_name: String,
    pub user_id: String,
    pub conn: ConnState,
    pub snapshot: Option<Snapshot>,
    /// False while this server's identity exists only in memory because the
    /// vault write failed; the next successful vault write stores it.
    pub saved: bool,
}

#[derive(Clone, Serialize, Debug)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientEvent {
    Vault { status: VaultStatus },
    View { view: ServerView },
    Delta { server_id: String, msg: ServerMsg },
    Removed { server_id: String },
    /// The server voice session on `server_id`. Never carries key material.
    Voice { server_id: String, ev: VoiceEvent },
}

#[derive(Serialize, Debug)]
pub struct Prepared {
    pub pending: u32,
    /// Fingerprint of the freshly generated identity (public keys only).
    pub fingerprint: String,
    pub server_id: String,
    pub server_name: String,
    pub cert_sha256: Option<String>,
    pub has_owner: bool,
    pub password_required: bool,
}

#[derive(thiserror::Error, Debug)]
pub enum SgError {
    #[error("vault is locked")]
    Locked,
    #[error(transparent)]
    Vault(#[from] VaultError),
    #[error(transparent)]
    Connect(#[from] ConnectError),
    #[error("{code}")]
    Server { code: String, text: String },
    #[error("already a member of this server")]
    AlreadyMember,
    #[error("not connected")]
    Offline,
    #[error("timeout")]
    Timeout,
    /// Another voice operation is in progress, or the voice session is on
    /// another server.
    #[error("voice is busy")]
    VoiceBusy,
    /// No voice session (on that server, or at all).
    #[error("not in voice")]
    NotInVoice,
    #[error("{0}")]
    Other(String),
}

fn other(s: &str) -> SgError {
    SgError::Other(s.to_string())
}

/// The name to store and show for a server: the server-supplied `raw` only if
/// it passes `clean_name` (the server is not trusted to have checked it),
/// otherwise the host of `url`.
pub fn display_name(raw: &str, url: &str) -> String {
    clean_name(raw).or_else(|| url_host(url).and_then(|h| clean_name(&h))).unwrap_or_else(|| FALLBACK_NAME.to_string())
}

#[derive(Serialize, Debug, PartialEq)]
pub struct ImportReport {
    /// server_ids that were added (or replaced, with `replace`).
    pub added: Vec<String>,
    /// server_ids already present and left as they were.
    pub conflicts: Vec<String>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Why a vault file that exists could not be used.
#[derive(Clone, Copy, Debug)]
enum Damage {
    Corrupt,
    Unsupported,
}

/// The vault as the manager knows it. Only `Unlocked` (a file that opened)
/// and `Absent` (no file; `vault_create` only) lead to a write, so a file
/// that failed to open is never written over.
enum VaultState {
    Absent,
    Locked,
    Damaged(Damage),
    Unlocked { pass: Zeroizing<String>, data: VaultData },
}

impl VaultState {
    fn refusal(&self) -> SgError {
        match self {
            VaultState::Damaged(Damage::Corrupt) => SgError::Vault(VaultError::Corrupt),
            VaultState::Damaged(Damage::Unsupported) => SgError::Vault(VaultError::UnsupportedVersion),
            _ => SgError::Locked,
        }
    }
}

/// A prepared join: the identity waits here, never on a socket.
struct PendingJoin {
    url: String,
    pin: Option<String>,
    server_id: String,
    server_pub: String,
    identity: Identity,
    expires: Instant,
    timer: Option<AbortHandle>,
}

impl Drop for PendingJoin {
    fn drop(&mut self) {
        if let Some(t) = &self.timer {
            t.abort();
        }
    }
}

#[derive(Default)]
struct Pending {
    next: u32,
    entries: BTreeMap<u32, PendingJoin>,
    /// server_ids whose pending entry is out on a `join` right now.
    joining: HashSet<String>,
}

/// The answer to a voice join: on success a token the caller drops once it
/// has the result; the session's events wait for that.
type JoinReply = oneshot::Sender<Result<oneshot::Sender<()>, SgError>>;

enum Cmd {
    Request { msg: ClientMsg, reply: oneshot::Sender<Result<ServerMsg, SgError>> },
    Leave { reply: oneshot::Sender<Result<(), SgError>> },
    VoiceJoin { channel_id: String, io: VoiceIo, reply: JoinReply },
    VoiceLeave { reply: oneshot::Sender<Result<(), SgError>> },
    VoiceSetState { muted: bool, deafened: bool, reply: oneshot::Sender<Result<(), SgError>> },
    VoiceSetTrust { spec: TrustSpec, reply: oneshot::Sender<Result<TrustAck, SgError>> },
    VoiceSetE2eOnly { on: bool, reply: oneshot::Sender<Result<(), SgError>> },
    VoiceAllowStandard { channel_id: String, reply: oneshot::Sender<Result<(), SgError>> },
    Stop,
}

/// One whisper list of the voice session: slot 1..=8, the channels and the
/// persons it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WhisperList {
    pub slot: u8,
    pub channels: Vec<String>,
    pub users: Vec<String>,
}

/// One page of a channel's history, ascending by sequence. `more`: older
/// messages exist.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TextPage {
    pub messages: Vec<Message>,
    pub more: bool,
}

/// Everything the user decided about whispering on one server, handed over
/// in one piece: the lists, and the fingerprint the user expects of a
/// member (one entry per person of a list, one per confirmed contact; a
/// member may be named more than once). `rev` orders the hand-overs: one
/// that is not newer than the one in force is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustSpec {
    pub rev: u64,
    pub lists: Vec<WhisperList>,
    /// `(user id, fingerprint as `member_fingerprint` prints it)`.
    pub expected: Vec<(String, String)>,
}

impl TrustSpec {
    /// Stands for a hand-over that could not be read at all (the caller's
    /// own check refused it): `voice_set_trust` refuses it too and, like
    /// for every broken hand-over, leaves nothing in force.
    pub fn unreadable(rev: u64) -> TrustSpec {
        TrustSpec { rev, lists: Vec::new(), expected: vec![(String::new(), String::new())] }
    }
}

/// What is in force after a `TrustSpec` was taken over: its revision and
/// the members that do not show an expected fingerprint right now (they
/// get no whisper key).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TrustAck {
    pub rev: u64,
    pub distrusted: Vec<String>,
}

/// `SgError::Server.code` of a hand-over that is not newer than the one in
/// force (a client-side refusal, never sent by a server).
pub const ERR_STALE: &str = "stale";
/// Most `expected` entries of a `TrustSpec`.
pub const MAX_EXPECTED: usize = 4096;

/// A fingerprint without spaces, upper case: how two are compared.
fn plain_fp(fp: &str) -> String {
    fp.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_uppercase()
}

/// The members of `expected` that do not show the expected fingerprint in
/// `snapshot`, sorted. A member that is gone, or whose keys do not decode,
/// shows none.
fn distrusted_in(expected: &[(String, String)], snapshot: Option<&Snapshot>) -> Vec<String> {
    let shown = |user: &str| -> Option<String> {
        let m = snapshot?.members.iter().find(|m| m.user_id == user)?;
        Some(plain_fp(&member_fingerprint(&B64.decode(&m.sign_pub).ok()?, &B64.decode(&m.kem_pub).ok()?)))
    };
    let mut out: Vec<String> = expected.iter().filter(|(user, fp)| shown(user).as_deref() != Some(plain_fp(fp).as_str())).map(|(user, _)| user.clone()).collect();
    out.sort();
    out.dedup();
    out
}

/// A server answers a list change it rate-limited: the newest list of that
/// slot is sent once more this long after.
const LIST_RETRY_AFTER: Duration = Duration::from_secs(5);

/// What the manager and the server's task share.
struct Shared {
    server_id: String,
    view: Mutex<ServerView>,
    /// Set before `Removed` is emitted; the task emits nothing afterwards.
    removed: AtomicBool,
    sink: Sink,
    mgr: Weak<Inner>,
    /// Delay before retrying after `too-many-attempts`.
    throttled_retry: Duration,
    /// Members whose refused key change was logged (once each).
    key_warned: Mutex<HashSet<String>>,
    /// The first identity keys `(sign_pub, kem_pub)` seen for every user id
    /// on this connection (Welcome snapshot, then first-sight upserts).
    /// `MemberLeft` keeps the entry; a new connection starts a new map.
    /// Locked after `view` when both are held.
    member_keys: Mutex<HashMap<String, (String, String)>>,
    /// The voice driver's fallback re-probe interval.
    #[cfg(test)]
    voice_reprobe: Duration,
    /// `(VOICE_PING_EVERY, VOICE_SILENCE_DROP)`, shortened by tests.
    #[cfg(test)]
    voice_liveness: (Duration, Duration),
}

/// Debounce state of one server's name write.
#[derive(Default)]
struct NameSync {
    /// The newest name not yet handed to a write.
    latest: Option<String>,
    /// A write task is waiting.
    scheduled: bool,
    /// When the last write was started.
    last: Option<Instant>,
}

struct ServerHandle {
    tx: mpsc::Sender<Cmd>,
    shared: Arc<Shared>,
    task: AbortHandle,
}

struct Inner {
    dir: PathBuf,
    keystore: Arc<dyn Keystore>,
    sink: Sink,
    pending_ttl: Duration,
    rt: Option<tokio::runtime::Handle>,
    remembered: AtomicBool,
    /// Held around every "mutate → seal → write" so writes never interleave.
    write: Mutex<()>,
    vault: Mutex<VaultState>,
    servers: Mutex<HashMap<String, ServerHandle>>,
    pending: Mutex<Pending>,
    /// Joined servers held in memory whose vault write failed; persisted by
    /// the next successful write.
    unsaved: Mutex<HashSet<String>>,
    throttled_retry: Mutex<Duration>,
    /// Debounced server-name writes, per server_id.
    names: Mutex<HashMap<String, NameSync>>,
    name_every: Mutex<Duration>,
    /// (server_id, channel_id) of the voice session, from the join until its
    /// `Left` (kept while it is interrupted). Only ever held briefly.
    voice: Mutex<Option<(String, String)>>,
    /// Held across every voice event's sink call (and the removal that
    /// emits a `Left` itself), so voice events keep their order and none
    /// follows a server's removal.
    voice_emit: Mutex<()>,
    /// Serialises `voice_join`/`voice_leave`.
    voice_op: tokio::sync::Mutex<()>,
    /// Servers with "send end-to-end only" on (`voice_set_e2e_only`).
    e2e_only: Mutex<HashSet<String>>,
    #[cfg(test)]
    voice_reprobe: Mutex<Duration>,
    #[cfg(test)]
    voice_liveness: Mutex<(Duration, Duration)>,
    /// Successful vault writes by `mutate` (tests count them).
    #[cfg(test)]
    writes: std::sync::atomic::AtomicUsize,
}

impl Drop for Inner {
    fn drop(&mut self) {
        let servers = std::mem::take(&mut *lock(&self.servers));
        for (_, h) in servers {
            h.shared.removed.store(true, Ordering::SeqCst);
            h.task.abort();
        }
        drop(std::mem::take(&mut lock(&self.pending).entries));
    }
}

#[derive(Clone)]
pub struct Manager {
    inner: Arc<Inner>,
}

fn join_err(e: tokio::task::JoinError) -> SgError {
    SgError::Other(format!("internal error: {e}"))
}

impl Manager {
    /// Reads the keystore (whether a passphrase is remembered): see the
    /// keystore note in the module docs, call it off the runtime.
    pub fn new(dir: PathBuf, keystore: Arc<dyn Keystore>, sink: Sink) -> Manager {
        Manager::new_with(dir, keystore, sink, PENDING_TTL)
    }

    /// Like [`Manager::new`] (same keystore note), with the pending-join TTL.
    pub fn new_with(dir: PathBuf, keystore: Arc<dyn Keystore>, sink: Sink, pending_ttl: Duration) -> Manager {
        let state = match dir.join(VAULT_FILE).try_exists() {
            Ok(false) => VaultState::Absent,
            // Present, or unknowable: either way nothing may create it anew.
            _ => VaultState::Locked,
        };
        let remembered = keystore.get().map(Zeroizing::new).is_some();
        Manager {
            inner: Arc::new(Inner {
                dir,
                keystore,
                sink,
                pending_ttl,
                rt: tokio::runtime::Handle::try_current().ok(),
                remembered: AtomicBool::new(remembered),
                write: Mutex::new(()),
                vault: Mutex::new(state),
                servers: Mutex::new(HashMap::new()),
                pending: Mutex::new(Pending::default()),
                unsaved: Mutex::new(HashSet::new()),
                throttled_retry: Mutex::new(THROTTLED_RETRY),
                names: Mutex::new(HashMap::new()),
                name_every: Mutex::new(NAME_WRITE_EVERY),
                voice: Mutex::new(None),
                voice_emit: Mutex::new(()),
                voice_op: tokio::sync::Mutex::new(()),
                e2e_only: Mutex::new(HashSet::new()),
                #[cfg(test)]
                voice_reprobe: Mutex::new(crate::voice::driver::REPROBE_EVERY),
                #[cfg(test)]
                voice_liveness: Mutex::new((VOICE_PING_EVERY, VOICE_SILENCE_DROP)),
                #[cfg(test)]
                writes: std::sync::atomic::AtomicUsize::new(0),
            }),
        }
    }

    fn vault_path(&self) -> PathBuf {
        self.inner.dir.join(VAULT_FILE)
    }

    fn spawn(&self, fut: impl Future<Output = ()> + Send + 'static) -> Result<AbortHandle, SgError> {
        match tokio::runtime::Handle::try_current().ok().or_else(|| self.inner.rt.clone()) {
            Some(h) => Ok(h.spawn(fut).abort_handle()),
            None => Err(other("no async runtime")),
        }
    }

    fn emit(&self, ev: ClientEvent) {
        (self.inner.sink)(ev)
    }

    fn emit_vault(&self) {
        self.emit(ClientEvent::Vault { status: self.vault_status() });
    }

    fn check_unlocked(&self) -> Result<(), SgError> {
        match &*lock(&self.inner.vault) {
            VaultState::Unlocked { .. } => Ok(()),
            other => Err(other.refusal()),
        }
    }

    /// Change a copy of the data, seal, write; only then replace the state.
    /// `f` returning `Err` writes nothing.
    fn mutate<R>(&self, f: impl FnOnce(&mut VaultData) -> Result<R, SgError>) -> Result<R, SgError> {
        let _w = lock(&self.inner.write);
        let (pass, mut data) = match &*lock(&self.inner.vault) {
            VaultState::Unlocked { pass, data } => (pass.clone(), data.clone()),
            other => return Err(other.refusal()),
        };
        let r = f(&mut data)?;
        vault::write_atomic(&self.vault_path(), &vault::seal(&data, &pass))?;
        #[cfg(test)]
        self.inner.writes.fetch_add(1, Ordering::SeqCst);
        *lock(&self.inner.vault) = VaultState::Unlocked { pass, data };
        self.mark_saved();
        Ok(r)
    }

    /// After a successful write of the whole vault: every entry held only in
    /// memory is now on disk. Caller holds the write lock.
    fn mark_saved(&self) {
        let ids: Vec<String> = lock(&self.inner.unsaved).drain().collect();
        for id in ids {
            let shared = lock(&self.inner.servers).get(&id).map(|h| h.shared.clone());
            if let Some(s) = shared {
                lock(&s.view).saved = true;
                s.emit_view();
            }
        }
    }

    /// Keeps a joined entry whose vault write failed: in memory (so later
    /// writes include it) and marked unsaved, never dropped.
    fn adopt_unsaved(&self, entry: &ServerEntry) {
        let _w = lock(&self.inner.write);
        if let VaultState::Unlocked { data, .. } = &mut *lock(&self.inner.vault) {
            if !data.servers.iter().any(|e| e.server_id == entry.server_id) {
                data.servers.push(entry.clone());
            }
        }
        lock(&self.inner.unsaved).insert(entry.server_id.clone());
    }

    /// Test knob: the delay after `too-many-attempts` for servers started later.
    #[cfg(test)]
    fn set_throttled_retry(&self, d: Duration) {
        *lock(&self.inner.throttled_retry) = d;
    }

    /// Test knob: the voice fallback re-probe interval for servers started later.
    #[cfg(test)]
    fn set_voice_reprobe(&self, d: Duration) {
        *lock(&self.inner.voice_reprobe) = d;
    }

    /// Test knob: the voice-time WebSocket ping interval and silence limit
    /// for servers started later.
    #[cfg(test)]
    fn set_voice_liveness(&self, ping: Duration, silence: Duration) {
        *lock(&self.inner.voice_liveness) = (ping, silence);
    }

    /// Test knob: the server-name write interval.
    #[cfg(test)]
    fn set_name_every(&self, d: Duration) {
        *lock(&self.inner.name_every) = d;
    }

    /// `mutate` off the async threads (sealing runs Argon2).
    async fn mutate_async<R: Send + 'static>(&self, f: impl FnOnce(&mut VaultData) -> Result<R, SgError> + Send + 'static) -> Result<R, SgError> {
        let m = self.clone();
        tokio::task::spawn_blocking(move || m.mutate(f)).await.map_err(join_err)?
    }

    fn set_remember(&self, on: bool, pass: &str) -> bool {
        let ok = if on {
            self.inner.keystore.set(pass)
        } else {
            self.inner.keystore.clear();
            true
        };
        self.inner.remembered.store(on && ok, Ordering::SeqCst);
        ok
    }

    /// Asks the keystore whether it is available: keystore note in the module
    /// docs.
    pub fn vault_status(&self) -> VaultStatus {
        let (exists, unlocked) = match &*lock(&self.inner.vault) {
            VaultState::Absent => (false, false),
            VaultState::Locked | VaultState::Damaged(_) => (true, false),
            VaultState::Unlocked { .. } => (true, true),
        };
        VaultStatus {
            exists,
            unlocked,
            remember_available: self.inner.keystore.available(),
            remembered: self.inner.remembered.load(Ordering::SeqCst),
        }
    }

    /// Creates an empty vault. Refuses if a vault file exists (or existed
    /// when the manager started), whatever its state. With `remember` it
    /// writes the keystore: keystore note in the module docs.
    pub async fn vault_create(&self, passphrase: &str, remember: bool) -> Result<(), SgError> {
        if passphrase.is_empty() {
            return Err(other("passphrase must not be empty"));
        }
        let pass = Zeroizing::new(passphrase.to_string());
        let m = self.clone();
        tokio::task::spawn_blocking(move || m.create_blocking(pass)).await.map_err(join_err)??;
        self.set_remember(remember, passphrase);
        self.emit_vault();
        Ok(())
    }

    fn create_blocking(&self, pass: Zeroizing<String>) -> Result<(), SgError> {
        let _w = lock(&self.inner.write);
        if !matches!(*lock(&self.inner.vault), VaultState::Absent) {
            return Err(other("a vault already exists"));
        }
        if self.vault_path().try_exists().unwrap_or(true) {
            *lock(&self.inner.vault) = VaultState::Locked;
            return Err(other("a vault already exists"));
        }
        let data = VaultData::default();
        vault::write_atomic(&self.vault_path(), &vault::seal(&data, &pass))?;
        *lock(&self.inner.vault) = VaultState::Unlocked { pass, data };
        Ok(())
    }

    /// Opens the vault (`None`: with the remembered passphrase) and starts
    /// a connection per server. Reads/writes the keystore: keystore note in
    /// the module docs.
    pub async fn vault_unlock(&self, passphrase: Option<&str>, remember: bool) -> Result<(), SgError> {
        let pass = match passphrase {
            Some(p) => Zeroizing::new(p.to_string()),
            None => Zeroizing::new(self.inner.keystore.get().ok_or_else(|| other("no remembered passphrase"))?),
        };
        match &*lock(&self.inner.vault) {
            VaultState::Unlocked { .. } => return Ok(()),
            VaultState::Absent => return Err(other("no vault")),
            VaultState::Locked | VaultState::Damaged(_) => {}
        }
        let m = self.clone();
        let p2 = pass.clone();
        let data = tokio::task::spawn_blocking(move || m.open_blocking(&p2)).await.map_err(join_err)??;
        let entries = {
            let mut g = lock(&self.inner.vault);
            if matches!(*g, VaultState::Unlocked { .. }) {
                return Ok(()); // a concurrent unlock won
            }
            let entries = data.servers.clone();
            *g = VaultState::Unlocked { pass: pass.clone(), data };
            entries
        };
        if passphrase.is_some() || !remember {
            self.set_remember(remember, &pass);
        }
        self.emit_vault();
        for e in entries {
            if let Err(err) = self.start_server(e, None) {
                tracing::warn!("starting a connection: {err}");
            }
        }
        Ok(())
    }

    fn open_blocking(&self, pass: &str) -> Result<VaultData, SgError> {
        let _w = lock(&self.inner.write);
        let Some(bytes) = vault::read(&self.vault_path())? else {
            *lock(&self.inner.vault) = VaultState::Absent;
            return Err(other("no vault"));
        };
        match vault::open(&bytes, pass) {
            Ok(d) => Ok(d),
            Err(e) => {
                let damage = match e {
                    VaultError::Corrupt => Some(Damage::Corrupt),
                    VaultError::UnsupportedVersion => Some(Damage::Unsupported),
                    _ => None,
                };
                if let Some(d) = damage {
                    *lock(&self.inner.vault) = VaultState::Damaged(d);
                }
                Err(e.into())
            }
        }
    }

    /// Reseals under `new`; updates a remembered passphrase in the keystore:
    /// keystore note in the module docs.
    pub async fn vault_change_passphrase(&self, old: &str, new: &str) -> Result<(), SgError> {
        if new.is_empty() {
            return Err(other("passphrase must not be empty"));
        }
        let (old_p, new_p) = (Zeroizing::new(old.to_string()), Zeroizing::new(new.to_string()));
        let m = self.clone();
        tokio::task::spawn_blocking(move || {
            let _w = lock(&m.inner.write);
            let data = match &*lock(&m.inner.vault) {
                VaultState::Unlocked { pass, data } if pass.as_str() == old_p.as_str() => data.clone(),
                VaultState::Unlocked { .. } => return Err(SgError::Vault(VaultError::WrongPassphrase)),
                other => return Err(other.refusal()),
            };
            vault::write_atomic(&m.vault_path(), &vault::seal(&data, &new_p))?;
            *lock(&m.inner.vault) = VaultState::Unlocked { pass: new_p, data };
            m.mark_saved();
            Ok(())
        })
        .await
        .map_err(join_err)??;
        if self.inner.remembered.load(Ordering::SeqCst) {
            self.set_remember(true, new);
        }
        self.emit_vault();
        Ok(())
    }

    /// Writes or clears the keystore entry: keystore note in the module docs.
    pub fn vault_set_remember(&self, on: bool) -> Result<(), SgError> {
        let pass = match &*lock(&self.inner.vault) {
            VaultState::Unlocked { pass, .. } => pass.clone(),
            other => return Err(other.refusal()),
        };
        let ok = self.set_remember(on, &pass);
        self.emit_vault();
        if ok {
            Ok(())
        } else {
            Err(other("the keystore is not available"))
        }
    }

    /// Locks the vault again (server mode switched off): stops every server
    /// task (their waiting requests fail with `Offline`), drops and zeroizes
    /// the prepared joins, the in-memory passphrase and vault data, and goes
    /// back to `Locked` (`Absent` if there is no vault file). Emits `Removed`
    /// for every server, then one `Vault` event, so a UI folding the events
    /// ends with an empty server list and a locked vault. The keystore entry
    /// (a remembered passphrase) is left as it is.
    ///
    /// An identity held only in memory (`saved == false`) would be lost by
    /// locking: the vault is written first, and if that fails the error is
    /// returned and nothing is locked. Refused while a join is in flight (its
    /// identity is not in the vault yet). A vault that is not unlocked stays
    /// in its state; `Ok` either way.
    ///
    /// Blocking: may seal the vault (Argon2) and reads the keystore (keystore
    /// note in the module docs); call it on a blocking thread.
    pub fn lock(&self) -> Result<(), SgError> {
        if !lock(&self.inner.pending).joining.is_empty() {
            return Err(other("a join is in progress"));
        }
        let w = lock(&self.inner.write);
        if !lock(&self.inner.unsaved).is_empty() {
            let unlocked = match &*lock(&self.inner.vault) {
                VaultState::Unlocked { pass, data } => Some((pass.clone(), data.clone())),
                _ => None,
            };
            if let Some((pass, data)) = unlocked {
                vault::write_atomic(&self.vault_path(), &vault::seal(&data, &pass))?;
                self.mark_saved();
            }
        }
        let servers: Vec<(String, ServerHandle)> = std::mem::take(&mut *lock(&self.inner.servers)).into_iter().collect();
        let pending = std::mem::take(&mut lock(&self.inner.pending).entries);
        lock(&self.inner.names).clear();
        let old = {
            let mut g = lock(&self.inner.vault);
            if matches!(*g, VaultState::Unlocked { .. }) {
                let next = match self.vault_path().try_exists() {
                    Ok(false) => VaultState::Absent,
                    _ => VaultState::Locked,
                };
                Some(std::mem::replace(&mut *g, next))
            } else {
                None
            }
        };
        drop(w);
        // Zeroized on drop: the passphrase (Zeroizing), every stored entry's
        // keys (ServerEntry is ZeroizeOnDrop), the prepared identities.
        drop(old);
        drop(pending);
        for (id, h) in servers {
            self.retire(h);
            self.emit(ClientEvent::Removed { server_id: id });
        }
        self.emit_vault();
        Ok(())
    }

    pub fn state(&self) -> Vec<ServerView> {
        let mut v: Vec<ServerView> = lock(&self.inner.servers).values().map(|h| lock(&h.shared.view).clone()).collect();
        v.sort_by(|a, b| a.server_name.cmp(&b.server_name).then_with(|| a.server_id.cmp(&b.server_id)));
        v
    }

    fn has_server(&self, server_id: &str) -> bool {
        match &*lock(&self.inner.vault) {
            VaultState::Unlocked { data, .. } => data.servers.iter().any(|e| e.server_id == server_id),
            _ => false,
        }
    }

    /// Starts (or restarts) the task for `entry`; `first` hands over a socket
    /// that is already past `Welcome`.
    fn start_server(&self, entry: ServerEntry, first: Option<(Socket, Snapshot)>) -> Result<(), SgError> {
        // A locked manager runs no connections (`lock` may have raced a caller).
        self.check_unlocked()?;
        let view = ServerView {
            server_id: entry.server_id.clone(),
            url: entry.url.clone(),
            cert_sha256: entry.cert_sha256.clone(),
            server_name: display_name(&entry.server_name, &entry.url),
            user_id: entry.user_id.clone(),
            conn: ConnState::Connecting,
            snapshot: None,
            saved: !lock(&self.inner.unsaved).contains(&entry.server_id),
        };
        let shared = Arc::new(Shared {
            server_id: entry.server_id.clone(),
            view: Mutex::new(view),
            removed: AtomicBool::new(false),
            sink: self.inner.sink.clone(),
            mgr: Arc::downgrade(&self.inner),
            throttled_retry: *lock(&self.inner.throttled_retry),
            key_warned: Mutex::new(HashSet::new()),
            member_keys: Mutex::new(HashMap::new()),
            #[cfg(test)]
            voice_reprobe: *lock(&self.inner.voice_reprobe),
            #[cfg(test)]
            voice_liveness: *lock(&self.inner.voice_liveness),
        });
        let (tx, rx) = mpsc::channel(CMD_QUEUE);
        let (go_tx, go_rx) = oneshot::channel::<()>();
        let s2 = shared.clone();
        let task = self.spawn(async move {
            // Wait until the handle is registered, so `state()` sees the server
            // before its first event.
            if go_rx.await.is_ok() {
                run(entry, first, rx, s2).await;
            }
        })?;
        let old = lock(&self.inner.servers).insert(shared.server_id.clone(), ServerHandle { tx, shared, task });
        if let Some(old) = old {
            self.retire(old);
        }
        let _ = go_tx.send(());
        Ok(())
    }

    /// Removes the task (and its view) for `server_id`; emits `Removed`.
    fn drop_server(&self, server_id: &str) {
        let h = lock(&self.inner.servers).remove(server_id);
        if let Some(h) = h {
            self.retire(h);
        }
        self.emit(ClientEvent::Removed { server_id: server_id.to_string() });
    }

    /// Stops a server's task. Its voice session ends here: `Left` is emitted
    /// now, and the task (marked removed under the same lock) emits nothing
    /// more.
    fn retire(&self, h: ServerHandle) {
        {
            let _order = lock(&self.inner.voice_emit);
            let had_voice = {
                let mut g = lock(&self.inner.voice);
                h.shared.removed.store(true, Ordering::SeqCst);
                let had = g.as_ref().is_some_and(|(s, _)| *s == h.shared.server_id);
                if had {
                    *g = None;
                }
                had
            };
            if had_voice {
                self.emit(ClientEvent::Voice { server_id: h.shared.server_id.clone(), ev: VoiceEvent::Left { reason: VOICE_LEFT.into() } });
            }
        }
        stop(h);
    }

    fn sender(&self, server_id: &str) -> Result<mpsc::Sender<Cmd>, SgError> {
        lock(&self.inner.servers).get(server_id).map(|h| h.tx.clone()).ok_or_else(|| other("unknown server"))
    }

    /// Reads the server's `Challenge` (then closes the socket) and prepares
    /// a fresh identity under a pending id.
    pub async fn prepare_join(&self, url: &str, cert_sha256: Option<String>) -> Result<Prepared, SgError> {
        self.check_unlocked()?;
        let url = url.trim().to_string();
        if !server_url_ok(&url) {
            return Err(other("invalid server address: use wss://host or ws://127.0.0.1"));
        }
        let pin = match (url.starts_with("wss://"), cert_sha256) {
            (true, Some(p)) => Some(hex::encode(parse_pin(&p).ok_or_else(|| other("invalid certificate fingerprint"))?)),
            _ => None,
        };
        let (sock, ch) = open(&url, pin.as_deref()).await?;
        sock.close().await;
        if self.has_server(&ch.server_id) {
            return Err(SgError::AlreadyMember);
        }
        let identity = Identity::generate();
        let fingerprint = identity.fingerprint();
        let url_for_name = url.clone();
        let p = PendingJoin {
            url,
            pin: pin.clone(),
            server_id: ch.server_id.clone(),
            server_pub: ch.server_pub.clone(),
            identity,
            expires: Instant::now() + self.inner.pending_ttl,
            timer: None,
        };
        let pending = self.add_pending(p)?;
        Ok(Prepared {
            pending,
            fingerprint,
            server_id: ch.server_id,
            server_name: display_name(&ch.server_name, &url_for_name),
            cert_sha256: pin,
            has_owner: ch.has_owner,
            password_required: ch.password_required,
        })
    }

    fn add_pending(&self, mut p: PendingJoin) -> Result<u32, SgError> {
        let weak = Arc::downgrade(&self.inner);
        let ttl = self.inner.pending_ttl;
        let mut evicted = Vec::new();
        let id = {
            let mut g = lock(&self.inner.pending);
            // One identity per server: a second pending join would register a
            // second member whose keys the vault could not keep.
            if g.joining.contains(&p.server_id) || g.entries.values().any(|e| e.server_id == p.server_id) {
                return Err(other("a join for this server is already pending"));
            }
            g.next = g.next.wrapping_add(1).max(1);
            let id = g.next;
            // The timer's removal takes this lock, so it cannot run before the insert.
            p.timer = Some(self.spawn(async move {
                tokio::time::sleep(ttl).await;
                if let Some(inner) = weak.upgrade() {
                    let gone = lock(&inner.pending).entries.remove(&id);
                    drop(gone); // zeroizes the identity
                }
            })?);
            while g.entries.len() >= MAX_PENDING {
                if let Some(old) = g.entries.pop_first() {
                    evicted.push(old);
                }
            }
            g.entries.insert(id, p);
            id
        };
        drop(evicted);
        Ok(id)
    }

    /// Puts a pending join back after a retryable failure, unless it expired meanwhile.
    fn restore_pending(&self, id: u32, p: PendingJoin) {
        if Instant::now() >= p.expires {
            return;
        }
        let mut evicted = Vec::new();
        {
            let mut g = lock(&self.inner.pending);
            while g.entries.len() >= MAX_PENDING {
                if let Some(old) = g.entries.pop_first() {
                    evicted.push(old);
                }
            }
            g.entries.insert(id, p);
        }
        drop(evicted);
    }

    pub fn cancel_join(&self, pending: u32) {
        let gone = lock(&self.inner.pending).entries.remove(&pending);
        drop(gone);
    }

    #[cfg(test)]
    fn pending_count(&self) -> usize {
        lock(&self.inner.pending).entries.len()
    }

    /// Registers the prepared identity on a new connection; on `Welcome`
    /// stores it and keeps that socket as the server's live connection.
    ///
    /// If the vault write after `Welcome` fails, the identity (already
    /// registered on the server) is kept in memory, the connection runs, the
    /// view says `saved: false` and the write error is returned; the next
    /// successful vault write stores the entry.
    pub async fn join(&self, pending: u32, invite: &str, password: Option<String>, name: &str) -> Result<String, SgError> {
        self.check_unlocked()?;
        let p = {
            let mut g = lock(&self.inner.pending);
            let p = g.entries.remove(&pending).ok_or_else(|| other("join expired"))?;
            g.joining.insert(p.server_id.clone());
            p
        };
        let _joining = Joining { inner: self.inner.clone(), server_id: p.server_id.clone() };
        if self.has_server(&p.server_id) {
            return Err(SgError::AlreadyMember);
        }
        match register(&p, invite, password, name).await {
            Ok((sock, user_id, snapshot)) => {
                let (sign_sk, kem_sk) = p.identity.to_b64();
                let my_name = snapshot.members.iter().find(|m| m.user_id == user_id).map(|m| m.name.clone()).unwrap_or_else(|| name.trim().to_string());
                let entry = ServerEntry {
                    url: p.url.clone(),
                    cert_sha256: p.pin.clone(),
                    server_id: p.server_id.clone(),
                    server_pub: p.server_pub.clone(),
                    server_name: display_name(&snapshot.server_name, &p.url),
                    user_id,
                    name: my_name,
                    sign_sk: (*sign_sk).clone(),
                    kem_sk: (*kem_sk).clone(),
                };
                drop(p);
                let stored = entry.clone();
                let saved = self
                    .mutate_async(move |d| {
                        if !d.servers.iter().any(|e| e.server_id == stored.server_id) {
                            d.servers.push(stored);
                        }
                        Ok(())
                    })
                    .await;
                if saved.is_err() {
                    // Registered on the server: never throw these keys away.
                    self.adopt_unsaved(&entry);
                }
                let server_id = entry.server_id.clone();
                self.start_server(entry, Some((sock, snapshot)))?;
                saved.map(|()| server_id)
            }
            Err(JoinFail::Keep(e)) => {
                self.restore_pending(pending, p);
                Err(e)
            }
            Err(JoinFail::Drop(e)) => Err(e),
        }
    }

    /// Sends `msg` and waits for its reply. `Error` replies are `SgError::Server`.
    pub async fn request(&self, server_id: &str, msg: ClientMsg) -> Result<ServerMsg, SgError> {
        self.check_unlocked()?;
        // Voice messages belong to the voice driver and the `voice_*` calls;
        // `SetVoiceEncryption` is an ordinary channel setting.
        if matches!(
            msg,
            ClientMsg::Hello { .. }
                | ClientMsg::Register { .. }
                | ClientMsg::Login { .. }
                | ClientMsg::Leave
                | ClientMsg::VoiceJoin { .. }
                | ClientMsg::VoiceLeave
                | ClientMsg::VoiceSetState { .. }
                | ClientMsg::VoiceKeys { .. }
                | ClientMsg::VoiceKeyRequest { .. }
                | ClientMsg::VoiceTargetSet { .. }
                | ClientMsg::VoiceCommander { .. }
                | ClientMsg::SetWhisperBlock { .. }
                // Text has its own calls (`text_*`).
                | ClientMsg::MsgSend { .. }
                | ClientMsg::MsgEdit { .. }
                | ClientMsg::MsgDelete { .. }
                | ClientMsg::MsgHistory { .. }
                | ClientMsg::MsgSearch { .. }
                | ClientMsg::MsgReact { .. }
                | ClientMsg::MsgReactionRemove { .. }
                // Files have their own calls (`file_*`).
                | ClientMsg::FileBegin { .. }
                | ClientMsg::FileGet { .. }
        ) {
            return Err(other("not allowed"));
        }
        self.send_request(server_id, msg).await
    }

    async fn send_request(&self, server_id: &str, msg: ClientMsg) -> Result<ServerMsg, SgError> {
        let tx = self.sender(server_id)?;
        let (reply, rx) = oneshot::channel();
        let call = async {
            tx.send(Cmd::Request { msg, reply }).await.map_err(|_| SgError::Offline)?;
            rx.await.unwrap_or(Err(SgError::Offline))
        };
        tokio::time::timeout(REQUEST_TIMEOUT, call).await.unwrap_or(Err(SgError::Timeout))
    }

    /// Enters the voice channel `channel_id` of `server_id` with the audio
    /// side `io`. Resolves once the server accepted the session (it does not
    /// wait for UDP), or with the server's refusal as `SgError::Server`
    /// (`channel-full`, `forbidden`, `not-found`, `invalid`,
    /// `bad-kem-signature`); a refusal leaves the connection up.
    ///
    /// Voice runs on one server at a time: a session on another server is
    /// left first, one on this server is replaced. Every event of a previous
    /// session is emitted before this resolves; `Voice { Joined }` and the
    /// session's later events only after it resolved. `VoiceBusy` while
    /// another `voice_join` is in progress.
    pub async fn voice_join(&self, server_id: &str, channel_id: &str, io: VoiceIo) -> Result<(), SgError> {
        self.check_unlocked()?;
        let _op = self.inner.voice_op.try_lock().map_err(|_| SgError::VoiceBusy)?;
        let tx = self.sender(server_id)?;
        let other = lock(&self.inner.voice).as_ref().filter(|(s, _)| s != server_id).map(|(s, _)| s.clone());
        if let Some(other) = other {
            self.leave_voice_on(&other).await?;
        }
        let (reply, rx) = oneshot::channel();
        let call = async {
            tx.send(Cmd::VoiceJoin { channel_id: channel_id.to_string(), io, reply }).await.map_err(|_| SgError::Offline)?;
            rx.await.unwrap_or(Err(SgError::Offline))
        };
        let ack = tokio::time::timeout(REQUEST_TIMEOUT, call).await.unwrap_or(Err(SgError::Timeout))?;
        // Releases the session's events.
        drop(ack);
        Ok(())
    }

    /// Leaves voice on `server_id` (also an interrupted session that waits
    /// for a reconnect); emits `Voice { Left { "left" } }`. `Ok` if there is
    /// no voice session there.
    pub async fn voice_leave(&self, server_id: &str) -> Result<(), SgError> {
        self.check_unlocked()?;
        let _op = self.inner.voice_op.lock().await;
        self.leave_voice_on(server_id).await
    }

    async fn leave_voice_on(&self, server_id: &str) -> Result<(), SgError> {
        // A server without a task has no voice (`retire` ended it).
        let Ok(tx) = self.sender(server_id) else { return Ok(()) };
        let (reply, rx) = oneshot::channel();
        let call = async {
            tx.send(Cmd::VoiceLeave { reply }).await.map_err(|_| SgError::Offline)?;
            rx.await.unwrap_or(Err(SgError::Offline))
        };
        tokio::time::timeout(REQUEST_TIMEOUT, call).await.unwrap_or(Err(SgError::Timeout))
    }

    /// Mute / deafen in the voice session on `server_id`. Kept for the
    /// session: re-applied after a reconnect, and taken over while the
    /// session is interrupted. `NotInVoice` without a session, `VoiceBusy`
    /// if it is on another server.
    pub async fn voice_set_state(&self, server_id: &str, muted: bool, deafened: bool) -> Result<(), SgError> {
        self.check_unlocked()?;
        match lock(&self.inner.voice).as_ref() {
            None => return Err(SgError::NotInVoice),
            Some((s, _)) if s != server_id => return Err(SgError::VoiceBusy),
            Some(_) => {}
        }
        let tx = self.sender(server_id)?;
        let (reply, rx) = oneshot::channel();
        let call = async {
            tx.send(Cmd::VoiceSetState { muted, deafened, reply }).await.map_err(|_| SgError::Offline)?;
            rx.await.unwrap_or(Err(SgError::Offline))
        };
        tokio::time::timeout(REQUEST_TIMEOUT, call).await.unwrap_or(Err(SgError::Timeout))
    }

    /// Hands the voice session on `server_id` everything the user decided
    /// about whispering, in one step: all whisper lists (a slot 1..=8 that
    /// is not named is deleted) and the fingerprints the user expects.
    /// The client checks those against the member list it holds itself,
    /// now and whenever that list changes, and keeps every whisper key from
    /// a member that shows another fingerprint (reason `changed`). Until
    /// the first hand-over a session releases no whisper key at all
    /// (`no-trust`). Only the lists that changed are sent to the server;
    /// everything is kept for the session, across a reconnect and a channel
    /// switch on this server. The answer says what is in force; a change of
    /// the member list reports it again as `VoiceEvent::Trust`.
    ///
    /// Refused, and nothing changed: `rev` not newer than the one in force
    /// (`stale`). Refused, and every whisper key held back until a valid
    /// hand-over: an invalid spec. `NotInVoice` without a session,
    /// `VoiceBusy` if it is on another server.
    pub async fn voice_set_trust(&self, server_id: &str, spec: TrustSpec) -> Result<TrustAck, SgError> {
        self.check_unlocked()?;
        match lock(&self.inner.voice).as_ref() {
            None => return Err(SgError::NotInVoice),
            Some((s, _)) if s != server_id => return Err(SgError::VoiceBusy),
            Some(_) => {}
        }
        let tx = self.sender(server_id)?;
        let (reply, rx) = oneshot::channel();
        let call = async {
            tx.send(Cmd::VoiceSetTrust { spec, reply }).await.map_err(|_| SgError::Offline)?;
            rx.await.unwrap_or(Err(SgError::Offline))
        };
        tokio::time::timeout(REQUEST_TIMEOUT, call).await.unwrap_or(Err(SgError::Timeout))
    }

    /// Switches "send end-to-end only" for `server_id`. Kept by the client
    /// for as long as it runs, also without a voice session: every voice
    /// session on that server starts with it, so no channel frame leaves
    /// in the standard mode before the user agreed (`voice_allow_standard`).
    /// A running session takes it over at once.
    pub async fn voice_set_e2e_only(&self, server_id: &str, on: bool) -> Result<(), SgError> {
        self.check_unlocked()?;
        let tx = self.sender(server_id)?;
        {
            let mut set = lock(&self.inner.e2e_only);
            if on {
                set.insert(server_id.to_string());
            } else {
                set.remove(server_id);
            }
        }
        let (reply, rx) = oneshot::channel();
        let call = async {
            tx.send(Cmd::VoiceSetE2eOnly { on, reply }).await.map_err(|_| SgError::Offline)?;
            rx.await.unwrap_or(Err(SgError::Offline))
        };
        tokio::time::timeout(REQUEST_TIMEOUT, call).await.unwrap_or(Err(SgError::Timeout))
    }

    /// The user agrees to send into `channel_id` although it runs in the
    /// standard mode. Holds for the running voice session and its current
    /// mode only: a mode change, a reconnect and a channel switch all ask
    /// again. `NotInVoice` unless a joined session is in that channel.
    pub async fn voice_allow_standard(&self, server_id: &str, channel_id: &str) -> Result<(), SgError> {
        self.check_unlocked()?;
        match lock(&self.inner.voice).as_ref() {
            Some((s, c)) if s == server_id && c == channel_id => {}
            _ => return Err(SgError::NotInVoice),
        }
        let tx = self.sender(server_id)?;
        let (reply, rx) = oneshot::channel();
        let call = async {
            tx.send(Cmd::VoiceAllowStandard { channel_id: channel_id.to_string(), reply }).await.map_err(|_| SgError::Offline)?;
            rx.await.unwrap_or(Err(SgError::Offline))
        };
        tokio::time::timeout(REQUEST_TIMEOUT, call).await.unwrap_or(Err(SgError::Timeout))
    }

    /// Takes or gives up the commander status of my voice channel (my own
    /// id), or appoints or removes another member (needs
    /// `MANAGE_COMMANDERS`). The server's refusal comes back as
    /// `SgError::Server` (`not-in-voice`, `commander-taken`, `forbidden`).
    /// Who is commander is in the snapshot's voice states.
    pub async fn voice_commander(&self, server_id: &str, user_id: &str, on: bool) -> Result<(), SgError> {
        self.check_unlocked()?;
        self.send_request(server_id, ClientMsg::VoiceCommander { user_id: user_id.to_string(), on }).await.map(|_| ())
    }

    /// Blocks or allows the direct whisper of `user_id` to me. Stored by
    /// the server (`Snapshot.whisper_blocks`) and applied to the running
    /// voice session at once.
    pub async fn whisper_block(&self, server_id: &str, user_id: &str, on: bool) -> Result<(), SgError> {
        self.check_unlocked()?;
        self.send_request(server_id, ClientMsg::SetWhisperBlock { user_id: user_id.to_string(), on }).await.map(|_| ())
    }

    /// Searches the text of the messages I may read on `server_id`, in
    /// `channel_id` or in all channels: newest first, at most what the
    /// server returns per search. `more` in the answer: there are further
    /// matches, or older messages the server did not look at.
    pub async fn text_search(&self, server_id: &str, query: &str, channel_id: Option<&str>) -> Result<TextPage, SgError> {
        self.check_unlocked()?;
        let query = singularity_protocol::clean_query(query).ok_or_else(|| other("invalid query"))?;
        match self.send_request(server_id, ClientMsg::MsgSearch { query, channel_id: channel_id.map(String::from) }).await? {
            ServerMsg::MsgFound { messages, more, .. } => Ok(TextPage { messages, more }),
            m => Err(SgError::Other(format!("unexpected reply: {}", msg_kind(&m)))),
        }
    }

    /// A nonce for `text_send`: 16 random bytes as hex.
    pub fn new_text_nonce() -> String {
        use rand_core::RngCore;
        let mut b = [0u8; 16];
        rand_core::OsRng.fill_bytes(&mut b);
        hex::encode(b)
    }

    /// Writes `text` into a text channel or a voice channel's chat and
    /// returns the stored message. The server can read it. `nonce` (from
    /// `new_text_nonce`) names this attempt: after a timeout or a dropped
    /// connection the caller sends again **with the same nonce**, and the
    /// server answers with the message it stored the first time instead of
    /// a second one. The others get the message as a `Delta` (`MsgPosted`);
    /// the sender's own `Delta` is the `MsgSent` answer. `reply_to`: the id
    /// of a message of the same channel that this one answers. `files`:
    /// ids from `file_upload` into this channel; with at least one the
    /// text may be empty.
    pub async fn text_send(&self, server_id: &str, channel_id: &str, nonce: &str, text: &str, reply_to: Option<&str>, files: &[String]) -> Result<Message, SgError> {
        self.check_unlocked()?;
        let text = if files.is_empty() { clean_text(text) } else { singularity_protocol::clean_text_with_files(text) }.ok_or_else(|| other("invalid text"))?;
        if !valid_text_nonce(nonce) {
            return Err(other("invalid nonce"));
        }
        let msg = ClientMsg::MsgSend { channel_id: channel_id.to_string(), nonce: nonce.to_string(), text, reply_to: reply_to.map(String::from), files: files.to_vec(), gif: None };
        match self.send_request(server_id, msg).await? {
            ServerMsg::MsgSent { message, .. } => Ok(message),
            m => Err(SgError::Other(format!("unexpected reply: {}", msg_kind(&m)))),
        }
    }

    /// Sends a GIF picked from the provider's search as a message of its
    /// own: only the reference (`gif_ok`), never the picture. Every reader's
    /// client loads it from the provider itself. Refused with `invalid` by
    /// a server that offers no GIF search. The nonce works as in
    /// `text_send`.
    pub async fn gif_send(&self, server_id: &str, channel_id: &str, nonce: &str, gif: singularity_protocol::GifRef, reply_to: Option<&str>) -> Result<Message, SgError> {
        self.check_unlocked()?;
        if !valid_text_nonce(nonce) || !singularity_protocol::gif_ok(&gif) {
            return Err(other("invalid GIF"));
        }
        let msg = ClientMsg::MsgSend {
            channel_id: channel_id.to_string(),
            nonce: nonce.to_string(),
            text: String::new(),
            reply_to: reply_to.map(String::from),
            files: Vec::new(),
            gif: Some(gif),
        };
        match self.send_request(server_id, msg).await? {
            ServerMsg::MsgSent { message, .. } => Ok(message),
            m => Err(SgError::Other(format!("unexpected reply: {}", msg_kind(&m)))),
        }
    }

    /// The address and the certificate pin of `server_id`, for the file
    /// transfers (the same rule as its control connection).
    fn transfer_target(&self, server_id: &str) -> Result<(String, Option<String>), SgError> {
        self.state().into_iter().find(|v| v.server_id == server_id).map(|v| (v.url, v.cert_sha256)).ok_or_else(|| other("unknown server"))
    }

    /// Uploads `bytes` as a file named `name` into `channel_id` and returns
    /// its id, to be named in a `text_send` within a few minutes (the
    /// server removes what no message carries). The server can read the
    /// file. Refused by the server: `forbidden` (no right to attach),
    /// `limit` (too large, storage full, too many unfinished uploads),
    /// `invalid` (empty, or no usable name).
    pub async fn file_upload(&self, server_id: &str, channel_id: &str, name: &str, bytes: Vec<u8>) -> Result<String, SgError> {
        self.check_unlocked()?;
        if bytes.is_empty() || bytes.len() as u64 > crate::files::MAX_TRANSFER_BYTES {
            return Err(other("invalid file size"));
        }
        let (url, pin) = self.transfer_target(server_id)?;
        let begin = ClientMsg::FileBegin { channel_id: channel_id.to_string(), name: name.to_string(), size: bytes.len() as u64 };
        let (file_id, token) = match self.send_request(server_id, begin).await? {
            ServerMsg::FileTicket { file_id, token, .. } => (file_id, token),
            m => return Err(SgError::Other(format!("unexpected reply: {}", msg_kind(&m)))),
        };
        crate::files::put(&url, pin.as_deref(), &token, bytes).await.map_err(SgError::Other)?;
        Ok(file_id)
    }

    /// Fetches the content of a file of a message of `channel_id`. An
    /// answer longer than `max` bytes is an error.
    pub async fn file_download(&self, server_id: &str, channel_id: &str, file_id: &str, max: u64) -> Result<Vec<u8>, SgError> {
        self.check_unlocked()?;
        let (url, pin) = self.transfer_target(server_id)?;
        let get = ClientMsg::FileGet { channel_id: channel_id.to_string(), file_id: file_id.to_string() };
        let token = match self.send_request(server_id, get).await? {
            ServerMsg::FileTicket { token, .. } => token,
            m => return Err(SgError::Other(format!("unexpected reply: {}", msg_kind(&m)))),
        };
        crate::files::get(&url, pin.as_deref(), &token, max.min(crate::files::MAX_TRANSFER_BYTES)).await.map_err(SgError::Other)
    }

    /// Replaces the text of my own message. Everyone that may read the
    /// channel, me included, gets the result as a `Delta` (`MsgChanged`).
    pub async fn text_edit(&self, server_id: &str, channel_id: &str, id: &str, text: &str) -> Result<(), SgError> {
        self.check_unlocked()?;
        let text = clean_text(text).ok_or_else(|| other("invalid text"))?;
        self.send_request(server_id, ClientMsg::MsgEdit { channel_id: channel_id.to_string(), id: id.to_string(), text }).await.map(|_| ())
    }

    /// Deletes my own message, or anyone's with `MANAGE_MESSAGES`. The
    /// server erases the text; it cannot be taken back from devices that
    /// already loaded it.
    pub async fn text_delete(&self, server_id: &str, channel_id: &str, id: &str) -> Result<(), SgError> {
        self.check_unlocked()?;
        self.send_request(server_id, ClientMsg::MsgDelete { channel_id: channel_id.to_string(), id: id.to_string() }).await.map(|_| ())
    }

    /// Adds (`on`) or takes back my reaction `emoji` to a message. Who may
    /// write in the channel may react. Everyone that may read the channel,
    /// me included, gets the change as a `Delta` (`MsgReaction`); the same
    /// reaction twice is fine and tells nobody. What is no single emoji
    /// (`reaction_ok`) never leaves the client.
    pub async fn text_react(&self, server_id: &str, channel_id: &str, id: &str, emoji: &str, on: bool) -> Result<(), SgError> {
        self.check_unlocked()?;
        if !singularity_protocol::reaction_ok(emoji) {
            return Err(other("invalid reaction"));
        }
        self.send_request(server_id, ClientMsg::MsgReact { channel_id: channel_id.to_string(), id: id.to_string(), emoji: emoji.to_string(), on }).await.map(|_| ())
    }

    /// As a moderator (`MANAGE_MESSAGES`): removes the reactions `emoji`
    /// of the members that stand below me from a message. The server
    /// decides by right and rank; each removed reaction comes as a
    /// `Delta` (`MsgReaction`).
    pub async fn text_reaction_remove(&self, server_id: &str, channel_id: &str, id: &str, emoji: &str) -> Result<(), SgError> {
        self.check_unlocked()?;
        if !singularity_protocol::reaction_ok(emoji) {
            return Err(other("invalid reaction"));
        }
        self.send_request(server_id, ClientMsg::MsgReactionRemove { channel_id: channel_id.to_string(), id: id.to_string(), emoji: emoji.to_string() }).await.map(|_| ())
    }

    /// One page of a channel's history: the messages before sequence
    /// `before` (`None`: the newest), ascending, at most `limit` and what
    /// the server allows per page.
    pub async fn text_history(&self, server_id: &str, channel_id: &str, before: Option<u64>, limit: u32) -> Result<TextPage, SgError> {
        self.check_unlocked()?;
        match self.send_request(server_id, ClientMsg::MsgHistory { channel_id: channel_id.to_string(), before, limit }).await? {
            ServerMsg::MsgPage { messages, more, .. } => Ok(TextPage { messages, more }),
            m => Err(SgError::Other(format!("unexpected reply: {}", msg_kind(&m)))),
        }
    }

    /// (server_id, channel_id) of the voice session, from a successful join
    /// until it ended (also while it waits for a reconnect).
    pub fn voice_channel(&self) -> Option<(String, String)> {
        lock(&self.inner.voice).clone()
    }

    /// Leaves the server. Only the server's `Ok` removes the local entry.
    pub async fn leave(&self, server_id: &str) -> Result<(), SgError> {
        self.check_unlocked()?;
        let tx = self.sender(server_id)?;
        let (reply, rx) = oneshot::channel();
        let call = async {
            tx.send(Cmd::Leave { reply }).await.map_err(|_| SgError::Offline)?;
            rx.await.unwrap_or(Err(SgError::Offline))
        };
        tokio::time::timeout(REQUEST_TIMEOUT, call).await.unwrap_or(Err(SgError::Timeout))?;
        let id = server_id.to_string();
        self.mutate_async(move |d| {
            d.servers.retain(|e| e.server_id != id);
            Ok(())
        })
        .await?;
        self.drop_server(server_id);
        Ok(())
    }

    /// Forgets a server locally, without asking it.
    ///
    /// Blocking: seals the vault (Argon2) and writes it on the caller's thread;
    /// call it via `spawn_blocking` from async code.
    pub fn remove_local(&self, server_id: &str) -> Result<(), SgError> {
        self.mutate(|d| {
            let before = d.servers.len();
            d.servers.retain(|e| e.server_id != server_id);
            if d.servers.len() == before {
                return Err(other("unknown server"));
            }
            Ok(())
        })?;
        self.drop_server(server_id);
        Ok(())
    }

    /// Re-pins `server_id` to `sha256` after `CertChanged`, then restarts its
    /// connection with the new pin.
    ///
    /// Blocking: seals the vault (Argon2) and writes it on the caller's thread;
    /// call it via `spawn_blocking` from async code.
    pub fn accept_cert(&self, server_id: &str, sha256: &str) -> Result<(), SgError> {
        self.check_unlocked()?;
        let fp = hex::encode(parse_pin(sha256).ok_or_else(|| other("invalid certificate fingerprint"))?);
        let entry = self.mutate(|d| {
            let e = d.servers.iter_mut().find(|e| e.server_id == server_id).ok_or_else(|| other("unknown server"))?;
            e.cert_sha256 = Some(fp);
            Ok(e.clone())
        })?;
        self.start_server(entry, None)
    }

    /// Restarts the connection of a server that is `Stopped` (e.g. after
    /// `superseded`), `Offline` (including the wait after
    /// `too-many-attempts`) or `CertChanged`. No-op while
    /// `Connecting`/`Online`.
    ///
    /// For `CertChanged` this is "try again", never "accept": the task restarts
    /// with the UNCHANGED stored pin (or WebPKI), so a certificate that is fine
    /// again (a captive portal or TLS-inspecting proxy gone) comes back online,
    /// and one that is still wrong lands in `CertChanged` again. Trusting the
    /// new certificate is only ever `accept_cert`.
    ///
    /// Takes the manager's locks only (no vault write), but is sync like the
    /// other management calls; from async code prefer `spawn_blocking`.
    pub fn reconnect(&self, server_id: &str) -> Result<(), SgError> {
        let entry = match &*lock(&self.inner.vault) {
            VaultState::Unlocked { data, .. } => data.servers.iter().find(|e| e.server_id == server_id).cloned().ok_or_else(|| other("unknown server"))?,
            other => return Err(other.refusal()),
        };
        let conn = lock(&self.inner.servers).get(server_id).map(|h| lock(&h.shared.view).conn.clone());
        match conn {
            Some(ConnState::Connecting | ConnState::Online) => Ok(()),
            Some(ConnState::Offline | ConnState::Stopped { .. } | ConnState::CertChanged { .. }) | None => self.start_server(entry, None),
        }
    }

    /// Writes all entries (`None`) or exactly one, sealed under `passphrase`.
    ///
    /// Blocking: runs Argon2 and file I/O on the caller's thread; call it via
    /// `spawn_blocking` from async code.
    pub fn export(&self, path: &Path, passphrase: &str, server_id: Option<&str>) -> Result<(), SgError> {
        let data = match &*lock(&self.inner.vault) {
            VaultState::Unlocked { data, .. } => data.clone(),
            other => return Err(other.refusal()),
        };
        if passphrase.is_empty() {
            return Err(other("passphrase must not be empty"));
        }
        if self.is_vault_path(path) {
            return Err(other("refusing to overwrite the vault itself"));
        }
        let out = match server_id {
            None => data,
            Some(id) => VaultData { servers: data.servers.into_iter().filter(|e| e.server_id == id).collect() },
        };
        if server_id.is_some() && out.servers.is_empty() {
            return Err(other("unknown server"));
        }
        vault::write_atomic(path, &vault::seal(&out, passphrase))?;
        Ok(())
    }

    fn is_vault_path(&self, path: &Path) -> bool {
        let canon = |p: &Path| std::fs::canonicalize(if p.as_os_str().is_empty() { Path::new(".") } else { p }).ok();
        let (Some(dir), Some(name)) = (path.parent().and_then(canon), path.file_name()) else {
            return false;
        };
        Some(dir) == canon(self.inner.dir.as_path()) && name.to_string_lossy().eq_ignore_ascii_case(VAULT_FILE)
    }

    /// Adds the entries of an exported file. Existing server_ids are
    /// conflicts, unless `replace`.
    ///
    /// Blocking: opens the file and reseals the vault (Argon2 twice) and
    /// writes it on the caller's thread; call it via `spawn_blocking` from
    /// async code.
    pub fn import(&self, path: &Path, passphrase: &str, replace: bool) -> Result<ImportReport, SgError> {
        self.check_unlocked()?;
        let bytes = vault::read(path)?.ok_or_else(|| other("file not found"))?;
        let incoming = vault::open(&bytes, passphrase)?;
        if incoming.servers.iter().any(|e| Identity::from_b64(&e.sign_sk, &e.kem_sk).is_none()) {
            return Err(SgError::Vault(VaultError::Corrupt));
        }
        let (report, start) = self.mutate(|d| {
            let mut report = ImportReport { added: Vec::new(), conflicts: Vec::new() };
            let mut start = Vec::new();
            for e in &incoming.servers {
                match d.servers.iter_mut().find(|x| x.server_id == e.server_id) {
                    Some(_) if !replace => report.conflicts.push(e.server_id.clone()),
                    Some(x) => {
                        *x = e.clone();
                        report.added.push(e.server_id.clone());
                        start.push(e.clone());
                    }
                    None => {
                        d.servers.push(e.clone());
                        report.added.push(e.server_id.clone());
                        start.push(e.clone());
                    }
                }
            }
            Ok((report, start))
        })?;
        for e in start {
            self.start_server(e, None)?;
        }
        Ok(report)
    }
}

/// Releases the "join in flight" mark for a server_id, on every exit of `join`.
struct Joining {
    inner: Arc<Inner>,
    server_id: String,
}

impl Drop for Joining {
    fn drop(&mut self) {
        lock(&self.inner.pending).joining.remove(&self.server_id);
    }
}

fn stop(h: ServerHandle) {
    h.shared.removed.store(true, Ordering::SeqCst);
    if h.tx.try_send(Cmd::Stop).is_err() {
        h.task.abort();
    }
}

enum JoinFail {
    /// The pending join stays usable.
    Keep(SgError),
    /// The pending join is dropped.
    Drop(SgError),
}

async fn register(p: &PendingJoin, invite: &str, password: Option<String>, name: &str) -> Result<(Socket, String, Snapshot), JoinFail> {
    let (mut sock, ch) = open(&p.url, p.pin.as_deref()).await.map_err(|e| match e {
        ConnectError::Io(_) => JoinFail::Keep(e.into()),
        ConnectError::Refused { ref code, .. } if !is_terminal(code) => JoinFail::Keep(e.into()),
        _ => JoinFail::Drop(e.into()),
    })?;
    if ch.server_id != p.server_id {
        sock.close().await;
        return Err(JoinFail::Drop(ConnectError::ServerIdChanged.into()));
    }
    // Signed only after the server proved it is the one prepared against.
    let (sign_pub, kem_pub) = (p.identity.sign_pub(), p.identity.kem_pub());
    let sig = p.identity.sign(&register_payload(&ch.nonce, &ch.server_id, &sign_pub, &kem_pub));
    let msg = ClientMsg::Register {
        invite: invite.to_string(),
        password,
        name: name.to_string(),
        sign_pub: B64.encode(sign_pub),
        kem_pub: B64.encode(&kem_pub),
        sig: B64.encode(sig),
    };
    if let Err(e) = sock.send(&ClientFrame { req: 0, msg }).await {
        return Err(JoinFail::Keep(e.into()));
    }
    match sock.recv_timeout().await {
        Ok(ServerMsg::Welcome { user_id, snapshot }) => Ok((sock, user_id, snapshot)),
        Ok(ServerMsg::Error { code, text, .. }) => {
            sock.close().await;
            let terminal = is_terminal(&code);
            let e = SgError::Server { code, text };
            Err(if terminal { JoinFail::Drop(e) } else { JoinFail::Keep(e) })
        }
        Ok(other) => {
            sock.close().await;
            Err(JoinFail::Keep(SgError::Other(format!("unexpected reply: {}", msg_kind(&other)))))
        }
        Err(e) => Err(JoinFail::Keep(e.into())),
    }
}

impl Shared {
    fn emit_view(&self) {
        let v = {
            let g = lock(&self.view);
            if self.removed.load(Ordering::SeqCst) {
                return;
            }
            g.clone()
        };
        (self.sink)(ClientEvent::View { view: v });
    }

    /// Emits a voice event (nothing once the server was removed: the
    /// manager emitted its `Left` then). `Left` clears the manager's voice
    /// record.
    fn emit_voice(&self, ev: VoiceEvent) {
        let Some(inner) = self.mgr.upgrade() else { return };
        // Held across the sink call: voice events keep their order. The
        // record lock is taken only briefly, so the sink may read it.
        let _order = lock(&inner.voice_emit);
        {
            let mut g = lock(&inner.voice);
            if self.removed.load(Ordering::SeqCst) {
                return;
            }
            if matches!(ev, VoiceEvent::Left { .. }) && g.as_ref().is_some_and(|(s, _)| *s == self.server_id) {
                *g = None;
            }
        }
        (self.sink)(ClientEvent::Voice { server_id: self.server_id.clone(), ev });
    }

    /// Records the voice session in the manager (a join succeeded).
    fn set_voice(&self, channel_id: &str) {
        let Some(inner) = self.mgr.upgrade() else { return };
        let mut g = lock(&inner.voice);
        if !self.removed.load(Ordering::SeqCst) {
            *g = Some((self.server_id.clone(), channel_id.to_string()));
        }
    }

    /// Takes back [`Self::set_voice`] for a join nobody waits for any more;
    /// emits nothing.
    fn clear_voice(&self) {
        let Some(inner) = self.mgr.upgrade() else { return };
        let mut g = lock(&inner.voice);
        if g.as_ref().is_some_and(|(s, _)| *s == self.server_id) {
            *g = None;
        }
    }

    fn set_conn(&self, c: ConnState) {
        lock(&self.view).conn = c;
        self.emit_view();
    }

    fn online(&self, mut snapshot: Snapshot, stored_name: &str) {
        let name = {
            let mut v = lock(&self.view);
            let name = display_name(&snapshot.server_name, &v.url);
            snapshot.server_name = name.clone();
            v.conn = ConnState::Online;
            v.server_name = name.clone();
            let mut keys = lock(&self.member_keys);
            keys.clear();
            for m in &snapshot.members {
                keys.entry(m.user_id.clone()).or_insert_with(|| (m.sign_pub.clone(), m.kem_pub.clone()));
            }
            drop(keys);
            v.snapshot = Some(snapshot);
            name
        };
        self.emit_view();
        if name != stored_name {
            self.persist_name(name);
        }
    }

    /// A whole snapshot in the middle of a connection (the admission, or a
    /// second one right after `Welcome`): it takes the place of the stored
    /// one. The members' keys first seen on this connection stay, so it is
    /// no way around [`keep_member_keys`].
    fn replace_snapshot(&self, mut snapshot: Snapshot) {
        let renamed = {
            let mut v = lock(&self.view);
            let name = display_name(&snapshot.server_name, &v.url);
            snapshot.server_name = name.clone();
            let mut keys = lock(&self.member_keys);
            for member in &mut snapshot.members {
                if keep_member_keys(&mut keys, member) && lock(&self.key_warned).insert(member.user_id.clone()) {
                    tracing::warn!("server sent new identity keys for member {}: ignored", member.user_id);
                }
            }
            drop(keys);
            v.snapshot = Some(snapshot);
            (v.server_name != name).then(|| {
                v.server_name = name.clone();
                name
            })
        };
        self.emit_view();
        if let Some(name) = renamed {
            self.persist_name(name);
        }
    }

    fn apply(&self, mut msg: ServerMsg) {
        // Not a change to the snapshot but a new one: the UI gets it as a view.
        if let ServerMsg::Snapshot { snapshot } = msg {
            return self.replace_snapshot(snapshot);
        }
        // The server's name passes `clean_name` before it reaches the view,
        // the UI (the Delta carries the cleaned name) or the vault.
        if let ServerMsg::ServerRenamed { name } = &mut msg {
            let url = lock(&self.view).url.clone();
            *name = display_name(name, &url);
        }
        let renamed = match &msg {
            ServerMsg::ServerRenamed { name } => Some(name.clone()),
            _ => None,
        };
        {
            let mut v = lock(&self.view);
            if let ServerMsg::MemberUpserted { member } = &mut msg {
                if keep_member_keys(&mut lock(&self.member_keys), member) && lock(&self.key_warned).insert(member.user_id.clone()) {
                    tracing::warn!("server sent new identity keys for member {}: ignored", member.user_id);
                }
            }
            if let Some(s) = v.snapshot.as_mut() {
                s.apply(&msg);
            }
            if let Some(n) = &renamed {
                v.server_name = n.clone();
            }
        }
        if !self.removed.load(Ordering::SeqCst) {
            (self.sink)(ClientEvent::Delta { server_id: self.server_id.clone(), msg });
        }
        if let Some(n) = renamed {
            self.persist_name(n);
        }
    }

    /// Stores a new server name in the vault, in the background and
    /// debounced: at most one write per `NAME_WRITE_EVERY` per server, the
    /// latest name wins, and a name equal to the stored one writes nothing.
    fn persist_name(&self, name: String) {
        let Some(inner) = self.mgr.upgrade() else { return };
        let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
        let delay = {
            let every = *lock(&inner.name_every);
            let mut names = lock(&inner.names);
            let s = names.entry(self.server_id.clone()).or_default();
            s.latest = Some(name);
            if s.scheduled {
                return;
            }
            s.scheduled = true;
            s.last.map(|t| (t + every).saturating_duration_since(Instant::now())).unwrap_or(Duration::ZERO)
        };
        let weak = Arc::downgrade(&inner);
        drop(inner);
        let id = self.server_id.clone();
        rt.spawn(async move {
            tokio::time::sleep(delay).await;
            let Some(inner) = weak.upgrade() else { return };
            let name = {
                let mut names = lock(&inner.names);
                let Some(s) = names.get_mut(&id) else { return }; // cleared by `lock`
                s.scheduled = false;
                s.last = Some(Instant::now());
                s.latest.take()
            };
            let Some(name) = name else { return };
            let m = Manager { inner };
            let _ = tokio::task::spawn_blocking(move || {
                let r = m.mutate(|d| match d.servers.iter_mut().find(|e| e.server_id == id) {
                    Some(e) if e.server_name != name => {
                        e.server_name = name;
                        Ok(())
                    }
                    _ => Err(SgError::Other("unchanged".into())),
                });
                if let Err(e) = r {
                    tracing::debug!("server name not stored: {e}");
                }
            })
            .await;
        });
    }
}

/// A user id's identity keys never change within a connection (the server
/// has no operation that changes them, and ids are never reused): an update
/// that tries is applied with the first keys seen for the id, even after a
/// `MemberLeft`, so the server cannot swap the key a voice session is
/// checked against under a member's name. A not yet seen id is recorded.
/// True if it tried.
fn keep_member_keys(first: &mut HashMap<String, (String, String)>, member: &mut singularity_protocol::Member) -> bool {
    let Some((sign_pub, kem_pub)) = first.get(&member.user_id) else {
        first.insert(member.user_id.clone(), (member.sign_pub.clone(), member.kem_pub.clone()));
        return false;
    };
    if *sign_pub == member.sign_pub && *kem_pub == member.kem_pub {
        return false;
    }
    member.sign_pub.clone_from(sign_pub);
    member.kem_pub.clone_from(kem_pub);
    true
}

enum Fail {
    Retry,
    /// `too-many-attempts`: the server's throttle is temporary; retry later.
    Throttled,
    Terminal(String),
    CertChanged(String),
}

enum End {
    Dropped,
    Throttled,
    Terminal(String),
    Stop,
    /// The server confirmed `Leave`; the reply goes out once the state is set.
    Left(oneshot::Sender<Result<(), SgError>>),
}

/// How the client reacts to an error code that makes the server close the socket.
fn end_for(code: String) -> End {
    if code == ERR_TOO_MANY_ATTEMPTS {
        End::Throttled
    } else {
        End::Terminal(code)
    }
}

enum Waiter {
    Req(oneshot::Sender<Result<ServerMsg, SgError>>),
    Leave(oneshot::Sender<Result<(), SgError>>),
    /// `VoiceSetState`: on `Ok` the state is kept for a rejoin.
    SetState(oneshot::Sender<Result<(), SgError>>, VoiceState),
}

impl Waiter {
    fn fail(self, e: SgError) {
        match self {
            Waiter::Req(tx) => {
                let _ = tx.send(Err(e));
            }
            Waiter::Leave(tx) | Waiter::SetState(tx, _) => {
                let _ = tx.send(Err(e));
            }
        }
    }
}

/// (muted, deafened) as last set by the user in a voice session.
type VoiceState = (bool, bool);

/// This server's voice session, owned by its task.
#[derive(Default)]
enum Voice {
    #[default]
    None,
    /// Joining or joined on the current connection.
    Active(Box<ActiveVoice>),
    /// The connection dropped: joined again after the next login. `mode`
    /// is the last mode reported for the session.
    Interrupted { channel_id: String, io: VoiceIo, state: VoiceState, mode: Option<bool>, whisper: WhisperMemo },
}

/// What a voice session keeps across a reconnect about whispering.
#[derive(Default)]
struct WhisperMemo {
    /// The lists as last set, by slot: (channels, persons).
    lists: BTreeMap<u8, (Vec<String>, Vec<String>)>,
    /// The server showed me as my channel's commander.
    commander: bool,
    /// The hand-over in force: its revision and the expected
    /// fingerprints. `None`: nothing valid was handed over, the session
    /// releases no whisper key.
    trust: Option<(u64, Vec<(String, String)>)>,
    /// The highest revision seen, also of a refused hand-over.
    rev: u64,
    /// Who does not show an expected fingerprint, as last told the driver.
    distrusted: Vec<String>,
}

impl WhisperMemo {
    /// Takes over `lists` and tells `driver` every slot that changed.
    /// `Err` (nothing changed) for a slot outside 1..=8 or named twice.
    fn set(&mut self, lists: Vec<WhisperList>, driver: Option<&mut VoiceDriver>) -> Result<Vec<u8>, SgError> {
        let mut new = BTreeMap::new();
        for l in lists {
            if !(1..=8).contains(&l.slot) || new.contains_key(&l.slot) {
                return Err(other("invalid whisper lists"));
            }
            if !l.channels.is_empty() || !l.users.is_empty() {
                new.insert(l.slot, (l.channels, l.users));
            }
        }
        let changed: Vec<u8> = (1..=8u8).filter(|s| self.lists.get(s) != new.get(s)).collect();
        if let Some(driver) = driver {
            for slot in &changed {
                let (channels, users) = new.get(slot).cloned().unwrap_or_default();
                driver.set_list(*slot, channels, users);
            }
        }
        self.lists = new;
        Ok(changed)
    }

    /// Hands a new session's driver every list (it announces them once the
    /// server accepted the join).
    fn brief(&self, driver: &mut VoiceDriver) {
        // First who is not trusted, then the lists that could reach them.
        // Without a valid hand-over the driver is told nothing and holds
        // every whisper key back.
        if self.trust.is_some() {
            driver.set_distrusted(&self.distrusted);
        }
        for (slot, (channels, users)) in &self.lists {
            driver.set_list(*slot, channels.clone(), users.clone());
        }
    }

    /// Takes a hand-over: checks it, works out against `snapshot` who is
    /// not trusted, and tells `driver` first that and then every list that
    /// changed. Returns what is in force and the changed slots.
    fn take(&mut self, spec: TrustSpec, snapshot: Option<&Snapshot>, mut driver: Option<&mut VoiceDriver>) -> Result<(TrustAck, Vec<u8>), SgError> {
        if spec.rev <= self.rev {
            return Err(SgError::Server { code: ERR_STALE.into(), text: "a newer whisper setup is in force".into() });
        }
        self.rev = spec.rev;
        let bad_fp = |fp: &str| fp.is_empty() || fp.len() > 64 || !plain_fp(fp).chars().all(|c| c.is_ascii_hexdigit());
        if spec.expected.len() > MAX_EXPECTED || spec.expected.iter().any(|(user, fp)| user.is_empty() || bad_fp(fp)) {
            self.distrust_all(driver);
            return Err(other("invalid whisper setup"));
        }
        let distrusted = distrusted_in(&spec.expected, snapshot);
        if let Some(d) = driver.as_deref_mut() {
            d.set_distrusted(&distrusted);
        }
        self.distrusted = distrusted.clone();
        self.trust = Some((spec.rev, spec.expected));
        match self.set(spec.lists, driver.as_deref_mut()) {
            Ok(changed) => Ok((TrustAck { rev: spec.rev, distrusted }, changed)),
            Err(e) => {
                self.distrust_all(driver);
                Err(e)
            }
        }
    }

    /// Nothing valid is in force: no whisper key until the next hand-over.
    fn distrust_all(&mut self, driver: Option<&mut VoiceDriver>) {
        self.trust = None;
        self.distrusted.clear();
        if let Some(d) = driver {
            d.clear_trust();
        }
    }

    /// The member list may have changed: who is not trusted now. Tells the
    /// driver and returns the event to show if that set changed.
    fn recheck(&mut self, snapshot: Option<&Snapshot>, driver: Option<&mut VoiceDriver>) -> Option<VoiceEvent> {
        let (rev, expected) = self.trust.as_ref()?;
        let now = distrusted_in(expected, snapshot);
        if now == self.distrusted {
            return None;
        }
        if let Some(d) = driver {
            d.set_distrusted(&now);
        }
        self.distrusted = now.clone();
        Some(VoiceEvent::Trust { rev: *rev, distrusted: now })
    }
}

struct ActiveVoice {
    driver: VoiceDriver,
    channel_id: String,
    /// The `VoiceJoin` waiting for its reply: its request id and the caller
    /// (`None` for the automatic rejoin after a reconnect).
    join: Option<(u32, Option<JoinReply>)>,
    /// The session's events wait until the joining caller has its result.
    hold: Option<oneshot::Receiver<()>>,
    /// Re-applied after a rejoin (the server starts every session unmuted).
    state: VoiceState,
    /// The mode last reported for this voice session (`Joined`,
    /// `ModeChanged`), kept across a rejoin: a rejoin in the other mode is
    /// announced.
    mode: Option<bool>,
    whisper: WhisperMemo,
}

/// Messages that concern only a voice session: never shown to the UI
/// (some carry key material), dropped without one.
fn voice_only(m: &ServerMsg) -> bool {
    matches!(
        m,
        ServerMsg::VoiceJoined { .. }
            | ServerMsg::VoicePeerJoined { .. }
            | ServerMsg::VoicePeerLeft { .. }
            | ServerMsg::VoiceSecret { .. }
            | ServerMsg::VoiceKey { .. }
            | ServerMsg::VoiceKeyRequested { .. }
            | ServerMsg::VoiceModeChanged { .. }
            | ServerMsg::VoiceEnded { .. }
            // Whisper targets and sources: the UI gets the voice core's
            // `Target` and `Whisper` events instead, which say who is
            // actually released and heard.
            | ServerMsg::VoiceTarget { .. }
            | ServerMsg::VoiceTargetPeer { .. }
            | ServerMsg::VoiceTargetDropped { .. }
            | ServerMsg::VoiceSource { .. }
    )
}

/// Messages that can only belong to a session the server already accepted.
/// Before the current join's `VoiceJoined` they are an older session's
/// (a channel switch, or a leave and a new join on the same socket).
fn of_accepted_session(m: &ServerMsg) -> bool {
    matches!(
        m,
        ServerMsg::VoiceJoined { .. }
            | ServerMsg::VoicePeerJoined { .. }
            | ServerMsg::VoicePeerLeft { .. }
            | ServerMsg::VoiceSecret { .. }
            | ServerMsg::VoiceKey { .. }
            | ServerMsg::VoiceKeyRequested { .. }
            | ServerMsg::VoiceEnded { .. }
            | ServerMsg::VoiceTarget { .. }
            | ServerMsg::VoiceTargetPeer { .. }
            | ServerMsg::VoiceTargetDropped { .. }
            | ServerMsg::VoiceSource { .. }
    )
}

/// Hands a freshly joined voice session what the snapshot knows: the
/// channel list (who is where, who is commander, the categories) and the
/// member's own block list. Without the first no whisper recipient can be
/// explained, so none would get a key.
fn brief_voice(driver: &mut VoiceDriver, shared: &Shared) {
    let v = lock(&shared.view);
    let Some(s) = v.snapshot.as_ref() else { return };
    driver.set_view(&s.voice, &s.channels);
    for user in &s.whisper_blocks {
        driver.set_blocked(user, true);
    }
}

/// Ends the voice session for good: driver, core, identity and audio side
/// are dropped. A session the UI knows of (joined, or interrupted) gets
/// `Left { reason }`; a join still waiting for its caller fails `Offline`.
fn end_voice(voice: &mut Voice, shared: &Shared, reason: &str) {
    match std::mem::take(voice) {
        Voice::None => {}
        Voice::Active(a) => match a.join {
            Some((_, Some(reply))) => {
                let _ = reply.send(Err(SgError::Offline));
            }
            _ => shared.emit_voice(VoiceEvent::Left { reason: reason.into() }),
        },
        Voice::Interrupted { .. } => shared.emit_voice(VoiceEvent::Left { reason: reason.into() }),
    }
}

/// The connection dropped (not for good): a joined session keeps its audio
/// side and its mute state and is joined again after the next login.
fn interrupt_voice(voice: &mut Voice, shared: &Shared) {
    match std::mem::take(voice) {
        Voice::Active(a) => {
            let ActiveVoice { driver, channel_id, join, state, mode, whisper, .. } = *a;
            match join {
                Some((_, Some(reply))) => {
                    let _ = reply.send(Err(SgError::Offline));
                }
                Some((_, None)) => *voice = Voice::Interrupted { channel_id, io: driver.into_io(), state, mode, whisper },
                None => {
                    *voice = Voice::Interrupted { channel_id, io: driver.into_io(), state, mode, whisper };
                    shared.emit_voice(VoiceEvent::Interrupted);
                }
            }
        }
        other => *voice = other,
    }
}

/// While interrupted nothing sends: captured frames are read and dropped
/// so they neither pile up nor go out late. Never completes.
async fn discard_capture(voice: &mut Voice) {
    if let Voice::Interrupted { io, .. } = voice {
        while io.opus_rx.recv().await.is_some() {}
    }
    std::future::pending().await
}

/// After every call into the driver: a session the server ended is
/// finished here (its `Left` emitted, or the waiting join refused).
fn check_left(voice: &mut Voice, shared: &Shared) {
    let Voice::Active(a) = voice else { return };
    let Some(reason) = a.driver.left().map(str::to_string) else { return };
    let Voice::Active(a) = std::mem::take(voice) else { return };
    match a.join {
        Some((_, Some(reply))) => {
            let _ = reply.send(Err(SgError::Server { code: reason.clone(), text: reason }));
        }
        _ => shared.emit_voice(VoiceEvent::Left { reason }),
    }
}

/// A new driver for `channel_id` (from the current snapshot) with a freshly
/// loaded identity, and its `VoiceJoin`. On failure the audio side is
/// handed back.
fn start_voice(shared: &Shared, entry: &ServerEntry, channel_id: &str, io: VoiceIo) -> Result<(VoiceDriver, ClientMsg), (SgError, VoiceIo)> {
    let channel = lock(&shared.view).snapshot.as_ref().and_then(|s| s.channels.iter().find(|c| c.id == channel_id).cloned());
    let Some(channel) = channel else {
        return Err((SgError::Server { code: ERR_NOT_FOUND.into(), text: "unknown channel".into() }, io));
    };
    let Some(identity) = Identity::from_b64(&entry.sign_sk, &entry.kem_sk) else {
        return Err((other(ERR_BAD_IDENTITY), io));
    };
    let (mut driver, join) = VoiceDriver::start(identity, entry.user_id.clone(), &channel, &entry.url, io);
    // Before the first frame: "send end-to-end only" as the user left it.
    let e2e_only = shared.mgr.upgrade().is_some_and(|m| lock(&m.e2e_only).contains(&shared.server_id));
    driver.set_e2e_only(e2e_only);
    #[cfg(test)]
    let driver = driver.with_reprobe(shared.voice_reprobe);
    Ok((driver, join))
}

/// A current member's signing key as first seen on this connection, for
/// the voice core.
fn sign_pub_in(shared: &Shared, user_id: &str) -> Option<[u8; 32]> {
    let v = lock(&shared.view);
    v.snapshot.as_ref()?.members.iter().find(|m| m.user_id == user_id)?;
    let keys = lock(&shared.member_keys);
    B64.decode(&keys.get(user_id)?.0).ok()?.try_into().ok()
}

/// Voice's share of a server message. True if the message is consumed (it
/// must not reach the snapshot or the UI). Control messages the session
/// needs sent are pushed to `outbox`.
fn voice_message(msg: &ServerMsg, voice: &mut Voice, shared: &Shared, outbox: &mut Vec<ClientMsg>) -> bool {
    // A whole snapshot in the middle of a connection while in voice: a
    // waiting member is never in voice, so this one waits again (for the
    // rules). The server ended the session before; should that word be
    // missing, it ends here all the same. The snapshot goes on to the view.
    if matches!(msg, ServerMsg::Snapshot { .. }) {
        end_voice(voice, shared, VOICE_RULES);
        return false;
    }
    let only = voice_only(msg);
    let Voice::Active(a) = voice else { return only };
    let Some((join_req, _)) = &a.join else {
        // Joined: everything in socket order.
        a.driver.on_server(msg, &|u| sign_pub_in(shared, u));
        check_left(voice, shared);
        return only;
    };
    let join_req = *join_req;
    match msg {
        ServerMsg::Error { req: Some(r), code, text } if *r == join_req => {
            // Refused: the session never started, its audio side is dropped.
            let Voice::Active(a) = std::mem::take(voice) else { return false };
            match a.join {
                Some((_, Some(reply))) => {
                    let _ = reply.send(Err(SgError::Server { code: code.clone(), text: text.clone() }));
                }
                _ => shared.emit_voice(VoiceEvent::Left { reason: code.clone() }),
            }
            false
        }
        ServerMsg::VoiceJoined { req, .. } if *req == join_req => {
            a.driver.on_server(msg, &|u| sign_pub_in(shared, u));
            if !a.driver.joined() {
                // Not our session (cannot happen with a sane server), or the
                // core refused it (`mode-changed`). The server may hold a
                // session for us now: leave it, and end ours visibly.
                let Voice::Active(a) = std::mem::take(voice) else { return true };
                outbox.push(ClientMsg::VoiceLeave);
                let refused = a.driver.left().map(str::to_string);
                match a.join {
                    Some((_, Some(reply))) => {
                        let e = match refused {
                            Some(code) => SgError::Server { text: code.clone(), code },
                            None => SgError::Other("unexpected voice session".into()),
                        };
                        let _ = reply.send(Err(e));
                    }
                    _ => shared.emit_voice(VoiceEvent::Left { reason: refused.unwrap_or_else(|| LEFT_RESET.into()) }),
                }
                return true;
            }
            brief_voice(&mut a.driver, shared);
            // An automatic rejoin (the connection had dropped) of someone
            // the server showed as commander: one attempt to take the
            // status again. The server's `VoiceState` says how it ended.
            if matches!(a.join, Some((_, None))) && std::mem::take(&mut a.whisper.commander) {
                let me = lock(&shared.view).snapshot.as_ref().map(|s| s.me.clone());
                if let Some(me) = me {
                    outbox.push(ClientMsg::VoiceCommander { user_id: me, on: true });
                }
            }
            // Before the caller's `Ok`: it may use the session at once.
            shared.set_voice(&a.channel_id);
            if let Some((_, Some(reply))) = a.join.take() {
                let (ack, wait) = oneshot::channel();
                if reply.send(Ok(ack)).is_err() {
                    // The caller gave up meanwhile: no zombie session.
                    shared.clear_voice();
                    outbox.push(ClientMsg::VoiceLeave);
                    *voice = Voice::None;
                    return true;
                }
                a.hold = Some(wait);
            }
            if a.state != (false, false) {
                outbox.push(ClientMsg::VoiceSetState { muted: a.state.0, deafened: a.state.1 });
            }
            check_left(voice, shared);
            true
        }
        // An older session's: the server only talks about this one after
        // its `VoiceJoined`.
        m if of_accepted_session(m) => true,
        // Mode changes of the target channel: the core handles them while joining.
        _ => {
            a.driver.on_server(msg, &|u| sign_pub_in(shared, u));
            check_left(voice, shared);
            only
        }
    }
}

/// Keeps the mode last reported for the voice session. A `Joined` of a
/// rejoin in another mode than reported before the interruption returns the
/// `ModeChanged` (no name: the switch happened while we were away) to emit
/// right after it, so a mode change across a reconnect is never silent.
fn note_mode(ev: &VoiceEvent, voice: &mut Voice) -> Option<VoiceEvent> {
    let Voice::Active(a) = voice else { return None };
    match ev {
        VoiceEvent::Joined { channel_id, e2e } => {
            let before = a.mode.replace(*e2e);
            before.filter(|m| m != e2e).map(|_| VoiceEvent::ModeChanged { channel_id: channel_id.clone(), e2e: *e2e, by: String::new() })
        }
        VoiceEvent::ModeChanged { e2e, .. } => {
            a.mode = Some(*e2e);
            None
        }
        _ => None,
    }
}

/// The driver's next output, once the joining caller has its result.
async fn voice_next(voice: &mut Voice) -> DriverOut {
    match voice {
        Voice::Active(a) => {
            if let Some(h) = a.hold.as_mut() {
                let _ = h.await;
                a.hold = None;
            }
            a.driver.next().await
        }
        _ => std::future::pending().await,
    }
}

/// Answers a command while there is no authenticated socket. Returns false on Stop.
fn idle_cmd(c: Option<Cmd>, voice: &mut Voice, shared: &Shared) -> bool {
    match c {
        None | Some(Cmd::Stop) => false,
        Some(Cmd::Request { reply, .. }) => {
            let _ = reply.send(Err(SgError::Offline));
            true
        }
        Some(Cmd::Leave { reply }) => {
            let _ = reply.send(Err(SgError::Offline));
            true
        }
        Some(Cmd::VoiceSetState { muted, deafened, reply }) => {
            // An interrupted session takes it over into the rejoin.
            let r = match voice {
                Voice::Interrupted { state, .. } => {
                    *state = (muted, deafened);
                    Ok(())
                }
                _ => Err(SgError::Offline),
            };
            let _ = reply.send(r);
            true
        }
        Some(Cmd::VoiceSetTrust { spec, reply }) => {
            // An interrupted session takes it over into the rejoin, which
            // checks it against the member list of the new connection.
            let r = match voice {
                Voice::Interrupted { whisper, .. } => {
                    let v = lock(&shared.view);
                    whisper.take(spec, v.snapshot.as_ref(), None).map(|(ack, _)| ack)
                }
                _ => Err(SgError::Offline),
            };
            let _ = reply.send(r);
            true
        }
        Some(Cmd::VoiceSetE2eOnly { reply, .. }) => {
            // The manager keeps the switch; the next session starts with it.
            let _ = reply.send(Ok(()));
            true
        }
        Some(Cmd::VoiceAllowStandard { reply, .. }) => {
            let _ = reply.send(Err(SgError::NotInVoice));
            true
        }
        Some(Cmd::VoiceJoin { reply, .. }) => {
            let _ = reply.send(Err(SgError::Offline));
            true
        }
        Some(Cmd::VoiceLeave { reply }) => {
            end_voice(voice, shared, VOICE_LEFT);
            let _ = reply.send(Ok(()));
            true
        }
    }
}

/// Sleeps `d` while answering commands. False on Stop.
async fn wait_backoff(rx: &mut mpsc::Receiver<Cmd>, d: Duration, voice: &mut Voice, shared: &Shared) -> bool {
    let until = Instant::now() + d;
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(until) => return true,
            c = rx.recv() => if !idle_cmd(c, voice, shared) { return false },
            _ = discard_capture(voice) => {},
        }
    }
}

/// Parked (Stopped or CertChanged): answer commands until Stop. The manager
/// restarts the task (`reconnect`, `accept_cert`) to leave this state.
async fn park(rx: &mut mpsc::Receiver<Cmd>, shared: &Shared) {
    let mut none = Voice::None;
    while idle_cmd(rx.recv().await, &mut none, shared) {}
}

/// Opens, checks the server's identity, logs in.
async fn connect_login(url: String, pin: Option<String>, server_id: String, user_id: String, identity: Option<Identity>) -> Result<(Socket, Snapshot), Fail> {
    let Some(identity) = identity else {
        return Err(Fail::Terminal(ERR_BAD_IDENTITY.into()));
    };
    let (mut sock, ch) = match open(&url, pin.as_deref()).await {
        Ok(x) => x,
        Err(ConnectError::CertChanged { sha256 } | ConnectError::UntrustedCert { sha256 }) => return Err(Fail::CertChanged(sha256)),
        Err(ConnectError::ServerIdChanged) => return Err(Fail::Terminal(ERR_SERVER_ID_CHANGED.into())),
        Err(ConnectError::Refused { code, .. }) if code == ERR_TOO_MANY_ATTEMPTS => return Err(Fail::Throttled),
        Err(ConnectError::Refused { code, .. }) if is_terminal(&code) => return Err(Fail::Terminal(code)),
        Err(e) => {
            tracing::debug!("connect {url}: {e}");
            return Err(Fail::Retry);
        }
    };
    // The login signature is bound to server_id: sign only for the server we joined.
    if ch.server_id != server_id {
        sock.close().await;
        return Err(Fail::Terminal(ERR_SERVER_ID_CHANGED.into()));
    }
    let sig = identity.sign(&login_payload(&ch.nonce, &ch.server_id, &user_id));
    drop(identity);
    if sock.send(&ClientFrame { req: 0, msg: ClientMsg::Login { user_id, sig: B64.encode(sig) } }).await.is_err() {
        return Err(Fail::Retry);
    }
    match sock.recv_timeout().await {
        Ok(ServerMsg::Welcome { snapshot, .. }) => Ok((sock, snapshot)),
        Ok(ServerMsg::Error { code, .. }) if code == ERR_TOO_MANY_ATTEMPTS => {
            sock.close().await;
            Err(Fail::Throttled)
        }
        Ok(ServerMsg::Error { code, .. }) if is_terminal(&code) => {
            sock.close().await;
            Err(Fail::Terminal(code))
        }
        _ => {
            sock.close().await;
            Err(Fail::Retry)
        }
    }
}

/// The single owner of one server's socket.
async fn run(entry: ServerEntry, first: Option<(Socket, Snapshot)>, mut rx: mpsc::Receiver<Cmd>, shared: Arc<Shared>) {
    let mut voice = Voice::None;
    run_conn(&entry, first, &mut rx, &shared, &mut voice).await;
    // Stopped: a voice session still alive ends with the task.
    end_voice(&mut voice, &shared, VOICE_LEFT);
}

/// The connection loop, until Stop or a parked end.
async fn run_conn(entry: &ServerEntry, first: Option<(Socket, Snapshot)>, rx: &mut mpsc::Receiver<Cmd>, shared: &Shared, voice: &mut Voice) {
    let mut first = first;
    // Failed attempts since the last connection that stayed up for PING_EVERY.
    let mut attempt: u32 = 0;
    loop {
        let (sock, snapshot) = match first.take() {
            Some(f) => f,
            None => {
                shared.set_conn(ConnState::Connecting);
                let fut = connect_login(
                    entry.url.clone(),
                    entry.cert_sha256.clone(),
                    entry.server_id.clone(),
                    entry.user_id.clone(),
                    Identity::from_b64(&entry.sign_sk, &entry.kem_sk),
                );
                tokio::pin!(fut);
                let res = loop {
                    tokio::select! {
                        r = &mut fut => break Some(r),
                        c = rx.recv() => if !idle_cmd(c, voice, shared) { break None },
                        _ = discard_capture(voice) => {},
                    }
                };
                match res {
                    None => return,
                    Some(Ok(x)) => x,
                    Some(Err(Fail::Terminal(code))) => {
                        end_voice(voice, shared, &code);
                        shared.set_conn(ConnState::Stopped { code });
                        park(rx, shared).await;
                        return;
                    }
                    Some(Err(Fail::CertChanged(presented))) => {
                        end_voice(voice, shared, VOICE_CERT_CHANGED);
                        shared.set_conn(ConnState::CertChanged { expected: entry.cert_sha256.clone().unwrap_or_default(), presented });
                        park(rx, shared).await;
                        return;
                    }
                    Some(Err(Fail::Throttled)) => {
                        shared.set_conn(ConnState::Offline);
                        if !wait_backoff(rx, shared.throttled_retry, voice, shared).await {
                            return;
                        }
                        continue;
                    }
                    Some(Err(Fail::Retry)) => {
                        shared.set_conn(ConnState::Offline);
                        if !wait_backoff(rx, backoff(attempt), voice, shared).await {
                            return;
                        }
                        attempt = attempt.saturating_add(1);
                        continue;
                    }
                }
            }
        };
        shared.online(snapshot, &entry.server_name);
        let up = Instant::now();
        match connected(sock, rx, shared, entry, voice).await {
            End::Stop => return,
            End::Left(reply) => {
                end_voice(voice, shared, VOICE_LEFT);
                // State first, so a failed vault write in `leave` leaves no
                // "Online" view behind a finished task.
                shared.set_conn(ConnState::Stopped { code: ERR_LEFT.into() });
                let _ = reply.send(Ok(()));
                park(rx, shared).await;
                return;
            }
            End::Terminal(code) => {
                end_voice(voice, shared, &code);
                shared.set_conn(ConnState::Stopped { code });
                park(rx, shared).await;
                return;
            }
            End::Throttled => {
                interrupt_voice(voice, shared);
                shared.set_conn(ConnState::Offline);
                if !wait_backoff(rx, shared.throttled_retry, voice, shared).await {
                    return;
                }
            }
            End::Dropped => {
                interrupt_voice(voice, shared);
                shared.set_conn(ConnState::Offline);
                // Only a connection that stayed up resets the backoff, so a
                // server that welcomes and drops at once is not hammered.
                if up.elapsed() >= PING_EVERY {
                    attempt = 0;
                }
                if !wait_backoff(rx, backoff(attempt), voice, shared).await {
                    return;
                }
                attempt = attempt.saturating_add(1);
            }
        }
    }
}

/// Sleeps until the earliest of the instants; forever if there is none.
async fn sleep_until_first(at: &BTreeMap<u8, Instant>) {
    match at.values().min() {
        Some(t) => tokio::time::sleep_until(*t).await,
        None => std::future::pending().await,
    }
}

/// The ID of the request a reply answers, if it is a reply.
fn reply_req(m: &ServerMsg) -> Option<u32> {
    match m {
        ServerMsg::Ok { req }
        | ServerMsg::InviteCreated { req, .. }
        | ServerMsg::Invites { req, .. }
        | ServerMsg::Bans { req, .. }
        | ServerMsg::Audit { req, .. }
        | ServerMsg::Access { req, .. }
        | ServerMsg::Questions { req, .. }
        | ServerMsg::RoleOpens { req, .. }
        | ServerMsg::Rules { req, .. }
        | ServerMsg::Onboarding { req, .. }
        | ServerMsg::Consents { req, .. }
        | ServerMsg::Pong { req }
        | ServerMsg::WhisperBlock { req, .. }
        | ServerMsg::MsgSent { req, .. }
        | ServerMsg::MsgPage { req, .. }
        | ServerMsg::MsgFound { req, .. }
        | ServerMsg::Viewers { req, .. }
        | ServerMsg::FileTicket { req, .. } => Some(*req),
        ServerMsg::Error { req, .. } => *req,
        _ => None,
    }
}

fn next_req(req: &mut u32) -> u32 {
    *req = req.wrapping_add(1).max(1);
    *req
}

/// Serves an authenticated socket until it ends.
async fn connected(mut sock: Socket, rx: &mut mpsc::Receiver<Cmd>, shared: &Shared, entry: &ServerEntry, voice: &mut Voice) -> End {
    let mut req: u32 = 0;
    let mut waiters: HashMap<u32, Waiter> = HashMap::new();
    // `VoiceTargetSet` requests of the voice session that wait for their
    // answer (request id -> slot), the slots to send once more after a
    // `limit` answer, and the slots that had their one retry.
    let mut list_reqs: HashMap<u32, u8> = HashMap::new();
    let mut list_retry: BTreeMap<u8, Instant> = BTreeMap::new();
    let mut list_retried: HashSet<u8> = HashSet::new();
    // The `VoiceCommander` that tries to take the status again after a rejoin.
    let mut restore_req: Option<u32> = None;
    let mut ping = tokio::time::interval_at(Instant::now() + PING_EVERY, PING_EVERY);
    let mut last_rx = Instant::now();
    #[cfg(test)]
    let (voice_ping_every, voice_silence) = shared.voice_liveness;
    #[cfg(not(test))]
    let (voice_ping_every, voice_silence) = (VOICE_PING_EVERY, VOICE_SILENCE_DROP);
    let mut voice_ping = tokio::time::interval_at(Instant::now() + voice_ping_every, voice_ping_every);
    voice_ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // When this stretch of voice activity was first seen by `voice_ping`:
    // silence before it does not count.
    let mut voice_since: Option<Instant> = None;
    // A session interrupted by the last drop joins its channel again, with
    // a fresh session (new sid and keys).
    let mut end = None;
    let mut outbox: Vec<ClientMsg> = Vec::new();
    if let Voice::Interrupted { channel_id, io, state, mode, whisper } = std::mem::take(voice) {
        match start_voice(shared, entry, &channel_id, io) {
            Err((e, _)) => {
                let reason = match e {
                    SgError::Server { code, .. } => code,
                    _ => ERR_BAD_IDENTITY.into(),
                };
                shared.emit_voice(VoiceEvent::Left { reason });
            }
            Ok((mut driver, join)) => {
                let r = next_req(&mut req);
                // The new session announces the lists again once it is joined,
                // with who is not trusted worked out on this connection's
                // member list.
                let mut whisper = whisper;
                let _ = whisper.recheck(lock(&shared.view).snapshot.as_ref(), None);
                whisper.brief(&mut driver);
                *voice = Voice::Active(Box::new(ActiveVoice { driver, channel_id, join: Some((r, None)), hold: None, state, mode, whisper }));
                if sock.send(&ClientFrame { req: r, msg: join }).await.is_err() {
                    end = Some(End::Dropped);
                }
            }
        }
    }
    let end = match end {
        Some(e) => e,
        None => loop {
            tokio::select! {
                m = sock.recv_any() => match m {
                    Err(_) => break End::Dropped,
                    Ok(Incoming::Voice(body)) => {
                        last_rx = Instant::now();
                        if let Voice::Active(a) = voice {
                            a.driver.on_ws_body(&body);
                        }
                    }
                    Ok(Incoming::Msg(msg)) => {
                        let msg = *msg;
                        last_rx = Instant::now();
                        // Answers to what the voice session sent on its own.
                        match &msg {
                            ServerMsg::Error { req: Some(r), code, .. } if list_reqs.contains_key(r) => {
                                if let Some(slot) = list_reqs.remove(r) {
                                    if code == ERR_LIMIT && list_retried.insert(slot) {
                                        list_retry.insert(slot, Instant::now() + LIST_RETRY_AFTER);
                                    }
                                }
                                continue;
                            }
                            ServerMsg::VoiceTarget { req: Some(r), slot, .. } => {
                                list_reqs.remove(r);
                                list_retried.remove(slot);
                            }
                            ServerMsg::Error { req: Some(r), code, .. } if restore_req == Some(*r) => {
                                restore_req = None;
                                shared.emit_voice(VoiceEvent::CommanderLost { taken: code == ERR_COMMANDER_TAKEN });
                                continue;
                            }
                            ServerMsg::Ok { req: r } if restore_req == Some(*r) => {
                                restore_req = None;
                                continue;
                            }
                            // What the server shows for me is what a rejoin restores.
                            ServerMsg::VoiceState { user_id, state } if *user_id == entry.user_id => {
                                if let Voice::Active(a) = voice {
                                    if a.join.is_none() {
                                        a.whisper.commander = state.as_ref().is_some_and(|s| s.commander);
                                    }
                                }
                            }
                            _ => {}
                        }
                        let consumed = voice_message(&msg, voice, shared, &mut outbox);
                        let mut sent = true;
                        for m in outbox.drain(..) {
                            let r = next_req(&mut req);
                            if matches!(m, ClientMsg::VoiceCommander { .. }) {
                                restore_req = Some(r);
                            }
                            sent &= sock.send(&ClientFrame { req: r, msg: m }).await.is_ok();
                        }
                        if !sent {
                            break End::Dropped;
                        }
                        if consumed {
                            continue;
                        }
                        // A confirmed mute/deafen is kept for a rejoin.
                        if let (ServerMsg::Ok { req: r }, Voice::Active(a)) = (&msg, &mut *voice) {
                            if let Some(Waiter::SetState(_, st)) = waiters.get(r) {
                                a.state = *st;
                            }
                        }
                        if let Some(end) = on_message(msg, &mut waiters, shared) {
                            break end;
                        }
                        // The member list may show other keys now.
                        if let Voice::Active(a) = voice {
                            let ActiveVoice { whisper, driver, .. } = &mut **a;
                            let ev = whisper.recheck(lock(&shared.view).snapshot.as_ref(), Some(driver));
                            if let Some(ev) = ev {
                                shared.emit_voice(ev);
                            }
                        }
                    }
                },
                out = voice_next(voice) => {
                    let sent = match out {
                        DriverOut::Send(msg) => {
                            let r = next_req(&mut req);
                            if let ClientMsg::VoiceTargetSet { slot, .. } = &msg {
                                list_reqs.insert(r, *slot);
                            }
                            sock.send(&ClientFrame { req: r, msg }).await.is_ok()
                        }
                        DriverOut::SendBody(body) => sock.send_voice(&body).await.is_ok(),
                        DriverOut::Event(ev) => {
                            if !matches!(ev, VoiceEvent::Left { .. }) {
                                let after = note_mode(&ev, voice);
                                shared.emit_voice(ev);
                                if let Some(after) = after {
                                    shared.emit_voice(after);
                                }
                            }
                            true
                        }
                    };
                    check_left(voice, shared);
                    if !sent {
                        break End::Dropped;
                    }
                },
                c = rx.recv() => {
                    let (msg, waiter) = match c {
                        None | Some(Cmd::Stop) => break End::Stop,
                        Some(Cmd::Request { msg, reply }) => (msg, Waiter::Req(reply)),
                        Some(Cmd::Leave { reply }) => (ClientMsg::Leave, Waiter::Leave(reply)),
                        Some(Cmd::VoiceJoin { channel_id, io, reply }) => {
                            // Out of the old channel first, so a refused join leaves
                            // the server as the client sees it: in no channel.
                            let left_ok = match voice {
                                Voice::Active(_) => sock.send(&ClientFrame { req: next_req(&mut req), msg: ClientMsg::VoiceLeave }).await.is_ok(),
                                _ => true,
                            };
                            // The lists are the user's and go along into the
                            // next channel of this server; the commander
                            // status ends with the channel.
                            let mut whisper = match voice {
                                Voice::Active(a) => std::mem::take(&mut a.whisper),
                                Voice::Interrupted { whisper, .. } => std::mem::take(whisper),
                                Voice::None => WhisperMemo::default(),
                            };
                            whisper.commander = false;
                            let _ = whisper.recheck(lock(&shared.view).snapshot.as_ref(), None);
                            list_reqs.clear();
                            list_retry.clear();
                            list_retried.clear();
                            end_voice(voice, shared, VOICE_LEFT);
                            if !left_ok {
                                let _ = reply.send(Err(SgError::Offline));
                                break End::Dropped;
                            }
                            match start_voice(shared, entry, &channel_id, io) {
                                Err((e, _)) => {
                                    let _ = reply.send(Err(e));
                                }
                                Ok((mut driver, join)) => {
                                    whisper.brief(&mut driver);
                                    let r = next_req(&mut req);
                                    if sock.send(&ClientFrame { req: r, msg: join }).await.is_err() {
                                        let _ = reply.send(Err(SgError::Offline));
                                        break End::Dropped;
                                    }
                                    *voice = Voice::Active(Box::new(ActiveVoice {
                                        driver,
                                        channel_id,
                                        join: Some((r, Some(reply))),
                                        hold: None,
                                        state: (false, false),
                                        mode: None,
                                        whisper,
                                    }));
                                }
                            }
                            continue;
                        }
                        Some(Cmd::VoiceLeave { reply }) => {
                            let ok = match voice {
                                Voice::Active(_) => sock.send(&ClientFrame { req: next_req(&mut req), msg: ClientMsg::VoiceLeave }).await.is_ok(),
                                _ => true,
                            };
                            end_voice(voice, shared, VOICE_LEFT);
                            let _ = reply.send(Ok(()));
                            if !ok {
                                break End::Dropped;
                            }
                            continue;
                        }
                        Some(Cmd::VoiceSetTrust { spec, reply }) => {
                            let res = {
                                let v = lock(&shared.view);
                                match voice {
                                    Voice::Active(a) => {
                                        let ActiveVoice { whisper, driver, .. } = &mut **a;
                                        whisper.take(spec, v.snapshot.as_ref(), Some(driver))
                                    }
                                    // Announced by the session that joins again.
                                    Voice::Interrupted { whisper, .. } => whisper.take(spec, v.snapshot.as_ref(), None),
                                    Voice::None => Err(SgError::NotInVoice),
                                }
                            };
                            // A new spec is a new attempt: it may be retried once again.
                            let _ = reply.send(res.map(|(ack, changed)| {
                                for slot in changed {
                                    list_retried.remove(&slot);
                                    list_retry.remove(&slot);
                                }
                                ack
                            }));
                            continue;
                        }
                        Some(Cmd::VoiceSetE2eOnly { on, reply }) => {
                            if let Voice::Active(a) = voice {
                                a.driver.set_e2e_only(on);
                            }
                            let _ = reply.send(Ok(()));
                            continue;
                        }
                        Some(Cmd::VoiceAllowStandard { channel_id, reply }) => {
                            let res = match voice {
                                Voice::Active(a) if a.join.is_none() && a.channel_id == channel_id => {
                                    a.driver.allow_standard();
                                    Ok(())
                                }
                                _ => Err(SgError::NotInVoice),
                            };
                            let _ = reply.send(res);
                            continue;
                        }
                        Some(Cmd::VoiceSetState { muted, deafened, reply }) => match voice {
                            Voice::Active(a) if a.join.is_some() => {
                                // Applied once the join is accepted.
                                a.state = (muted, deafened);
                                let _ = reply.send(Ok(()));
                                continue;
                            }
                            Voice::Active(_) => (ClientMsg::VoiceSetState { muted, deafened }, Waiter::SetState(reply, (muted, deafened))),
                            _ => {
                                let _ = reply.send(Err(SgError::NotInVoice));
                                continue;
                            }
                        },
                    };
                    let r = next_req(&mut req);
                    if sock.send(&ClientFrame { req: r, msg }).await.is_err() {
                        waiter.fail(SgError::Offline);
                        break End::Dropped;
                    }
                    waiters.insert(r, waiter);
                },
                // A list change the server rate-limited: its newest spec once more.
                _ = sleep_until_first(&list_retry) => {
                    let now = Instant::now();
                    let due: Vec<u8> = list_retry.iter().filter(|(_, at)| **at <= now).map(|(s, _)| *s).collect();
                    for slot in due {
                        list_retry.remove(&slot);
                        if let Voice::Active(a) = voice {
                            let (channels, users) = a.whisper.lists.get(&slot).cloned().unwrap_or_default();
                            a.driver.set_list(slot, channels, users);
                        }
                    }
                },
                _ = ping.tick() => {
                    if last_rx.elapsed() > PING_EVERY * 3 {
                        break End::Dropped;
                    }
                    if sock.send(&ClientFrame { req: next_req(&mut req), msg: ClientMsg::Ping }).await.is_err() {
                        break End::Dropped;
                    }
                },
                // With voice, a silently dead connection is noticed within
                // seconds: the session is interrupted and joined again.
                _ = voice_ping.tick() => {
                    if !matches!(voice, Voice::Active(_)) {
                        voice_since = None;
                        continue;
                    }
                    let now = Instant::now();
                    let since = *voice_since.get_or_insert(now);
                    if now.saturating_duration_since(last_rx.max(since)) > voice_silence {
                        break End::Dropped;
                    }
                    if sock.send(&ClientFrame { req: next_req(&mut req), msg: ClientMsg::Ping }).await.is_err() {
                        break End::Dropped;
                    }
                },
            }
        },
    };
    for (_, w) in waiters.drain() {
        w.fail(SgError::Offline);
    }
    // Voice ends (driver, core, keys and identity dropped) before the
    // socket's close, which may take `CLOSE_GRACE`. The callers' own calls
    // find nothing left to do.
    match &end {
        End::Stop | End::Left(_) => end_voice(voice, shared, VOICE_LEFT),
        End::Terminal(code) => end_voice(voice, shared, code),
        End::Dropped | End::Throttled => interrupt_voice(voice, shared),
    }
    let _ = tokio::time::timeout(CLOSE_GRACE, sock.close()).await;
    end
}

/// Handles one frame on an authenticated socket; `Some` ends the connection.
fn on_message(msg: ServerMsg, waiters: &mut HashMap<u32, Waiter>, shared: &Shared) -> Option<End> {
    // The answer to my own block change is also the change itself; so is
    // the answer to my own message (the others get it as `MsgPosted`).
    if matches!(msg, ServerMsg::WhisperBlock { .. } | ServerMsg::MsgSent { .. }) {
        shared.apply(msg.clone());
    }
    if let Some(r) = reply_req(&msg) {
        let closing = match &msg {
            ServerMsg::Error { code, .. } if is_terminal(code) => Some(code.clone()),
            _ => None,
        };
        match (waiters.remove(&r), msg) {
            (Some(Waiter::Req(tx)), ServerMsg::Error { code, text, .. }) => {
                let _ = tx.send(Err(SgError::Server { code, text }));
            }
            (Some(Waiter::Req(tx)), m) => {
                let _ = tx.send(Ok(m));
            }
            (Some(Waiter::Leave(tx) | Waiter::SetState(tx, _)), ServerMsg::Error { code, text, .. }) => {
                let _ = tx.send(Err(SgError::Server { code, text }));
            }
            (Some(Waiter::Leave(tx)), ServerMsg::Ok { .. }) => return Some(End::Left(tx)),
            (Some(Waiter::SetState(tx, _)), ServerMsg::Ok { .. }) => {
                let _ = tx.send(Ok(()));
            }
            (Some(Waiter::Leave(tx) | Waiter::SetState(tx, _)), m) => {
                let _ = tx.send(Err(SgError::Other(format!("unexpected reply: {}", msg_kind(&m)))));
            }
            (None, _) => {} // a keepalive Pong, or a reply nobody waits for any more
        }
        return closing.map(end_for);
    }
    match msg {
        ServerMsg::Error { code, text, .. } => {
            if is_terminal(&code) {
                return Some(end_for(code));
            }
            tracing::debug!("server error without request: {code}: {text}");
        }
        ServerMsg::Challenge { .. } | ServerMsg::Welcome { .. } => {}
        ev => shared.apply(ev),
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keystore::MemKeystore;
    use crate::test_util::{free_port, server, server_at, wait_unauth};
    use crate::vault::{self, VaultError, VAULT_FILE};
    use base64::engine::general_purpose::STANDARD as B64;
    use base64::Engine;
    use singularity_protocol::{member_fingerprint, ChannelKind, ClientMsg, ServerMsg};
    use subraum_singularity::Running;
    use tokio::sync::mpsc;

    type Rx = mpsc::UnboundedReceiver<ClientEvent>;

    struct T {
        m: Manager,
        rx: Rx,
        ks: Arc<MemKeystore>,
        dir: tempfile::TempDir,
    }

    fn manager_in(dir: tempfile::TempDir, ttl: Duration) -> T {
        let (tx, rx) = mpsc::unbounded_channel();
        let ks = Arc::new(MemKeystore::new(true));
        let sink: Sink = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        let m = Manager::new_with(dir.path().to_path_buf(), ks.clone(), sink, ttl);
        T { m, rx, ks, dir }
    }

    fn manager() -> T {
        manager_in(tempfile::tempdir().unwrap(), PENDING_TTL)
    }

    async fn unlocked() -> T {
        let t = manager();
        t.m.vault_create("pw", false).await.unwrap();
        t
    }

    /// The first event matching `pred` within `secs`; panics otherwise.
    async fn wait_for(rx: &mut Rx, secs: u64, pred: impl Fn(&ClientEvent) -> bool) -> ClientEvent {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        loop {
            match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Some(ev)) if pred(&ev) => return ev,
                Ok(Some(_)) => continue,
                Ok(None) => panic!("sink closed"),
                Err(_) => panic!("no matching event within {secs} s"),
            }
        }
    }

    /// True if no event matching `pred` arrives within `ms`.
    async fn none_within(rx: &mut Rx, ms: u64, pred: impl Fn(&ClientEvent) -> bool) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
        loop {
            match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Some(ev)) if pred(&ev) => return false,
                Ok(Some(_)) => continue,
                Ok(None) | Err(_) => return true,
            }
        }
    }

    fn is_conn(ev: &ClientEvent, want: impl Fn(&ConnState) -> bool) -> bool {
        matches!(ev, ClientEvent::View { view } if want(&view.conn))
    }
    fn online(ev: &ClientEvent) -> bool {
        is_conn(ev, |c| *c == ConnState::Online)
    }
    fn offline(ev: &ClientEvent) -> bool {
        is_conn(ev, |c| *c == ConnState::Offline)
    }

    /// prepare + join with a fresh invite; waits for Online.
    async fn join(t: &mut T, run: &Running, name: &str) -> String {
        join_pinned(t, run, name, None).await
    }

    async fn join_pinned(t: &mut T, run: &Running, name: &str, pin: Option<String>) -> String {
        let p = t.m.prepare_join(&run.local_url(), pin).await.unwrap();
        let invite = run.mint_invite().await.unwrap();
        let id = t.m.join(p.pending, &invite, None, name).await.unwrap();
        wait_for(&mut t.rx, 5, online).await;
        id
    }

    fn vault_entries(dir: &Path, pass: &str) -> Vec<String> {
        let bytes = vault::read(&dir.join(VAULT_FILE)).unwrap().unwrap();
        vault::open(&bytes, pass).unwrap().servers.iter().map(|e| e.server_id.clone()).collect()
    }

    fn snapshot_of(m: &Manager, id: &str) -> Snapshot {
        m.state().into_iter().find(|v| v.server_id == id).unwrap().snapshot.unwrap()
    }

    #[tokio::test]
    async fn create_unlock_and_remember() {
        let t = manager();
        assert_eq!(t.m.vault_status(), VaultStatus { exists: false, unlocked: false, remember_available: true, remembered: false });
        t.m.vault_create("pw", true).await.unwrap();
        assert_eq!(t.m.vault_status(), VaultStatus { exists: true, unlocked: true, remember_available: true, remembered: true });
        assert_eq!(t.ks.get(), Some("pw".to_string()));

        let (tx, _rx) = mpsc::unbounded_channel();
        let sink: Sink = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        let m2 = Manager::new(t.dir.path().to_path_buf(), t.ks.clone(), sink);
        let s = m2.vault_status();
        assert!(s.exists && !s.unlocked && s.remembered);
        m2.vault_unlock(None, true).await.unwrap();
        assert!(m2.vault_status().unlocked);
        m2.vault_set_remember(false).unwrap();
        assert_eq!(t.ks.get(), None);
        assert!(!m2.vault_status().remembered);
    }

    #[tokio::test]
    async fn wrong_passphrase_does_not_unlock() {
        let t = unlocked().await;
        let (tx, _rx) = mpsc::unbounded_channel();
        let sink: Sink = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        let m = Manager::new(t.dir.path().to_path_buf(), t.ks.clone(), sink);
        assert!(matches!(m.vault_unlock(Some("nope"), false).await, Err(SgError::Vault(VaultError::WrongPassphrase))));
        assert!(!m.vault_status().unlocked);
        m.vault_unlock(Some("pw"), false).await.unwrap();
        assert!(m.vault_status().unlocked);
    }

    #[tokio::test]
    async fn unlock_from_keystore_without_entry_fails() {
        let t = unlocked().await;
        let (tx, _rx) = mpsc::unbounded_channel();
        let sink: Sink = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        let m = Manager::new(t.dir.path().to_path_buf(), t.ks.clone(), sink);
        assert_eq!(t.ks.get(), None);
        assert!(m.vault_unlock(None, false).await.is_err());
        assert!(!m.vault_status().unlocked);
        // And with no vault at all.
        let fresh = manager();
        assert!(fresh.m.vault_unlock(Some("pw"), false).await.is_err());
        assert!(!fresh.m.vault_status().exists);
    }

    #[tokio::test]
    async fn damaged_vault_is_never_overwritten() {
        for (bytes, want) in [
            ((0..200u32).map(|i| (i * 7 + 3) as u8).collect::<Vec<u8>>(), VaultError::Corrupt),
            ([b"SRVAULT2".as_slice(), &[9u8; 120]].concat(), VaultError::UnsupportedVersion),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(VAULT_FILE);
            std::fs::write(&path, &bytes).unwrap();
            let export = tempfile::tempdir().unwrap();
            let exp_path = export.path().join("x.vault");
            {
                // A valid export file to try importing.
                let other = unlocked().await;
                other.m.export(&exp_path, "x", None).unwrap();
            }
            let t = manager_in(dir, PENDING_TTL);
            assert!(t.m.vault_status().exists);
            match t.m.vault_unlock(Some("pw"), false).await {
                Err(SgError::Vault(e)) => assert_eq!(e, want),
                other => panic!("expected {want:?}, got {other:?}"),
            }
            assert!(t.m.vault_status().exists && !t.m.vault_status().unlocked);
            assert!(t.m.vault_create("pw", false).await.is_err());
            assert!(t.m.import(&exp_path, "x", false).is_err());
            assert!(t.m.import(&exp_path, "x", true).is_err());
            assert!(t.m.vault_set_remember(true).is_err());
            assert!(t.m.vault_change_passphrase("pw", "new").await.is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes, "the damaged file is untouched");
        }
    }

    #[tokio::test]
    async fn join_writes_the_vault_and_goes_online() {
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        let p = t.m.prepare_join(&run.local_url(), None).await.unwrap();
        assert!(!p.fingerprint.is_empty());
        assert!(!p.has_owner && !p.password_required);
        assert_eq!(p.server_id, run.server_id);
        let invite = run.mint_invite().await.unwrap();
        let id = t.m.join(p.pending, &invite, None, "Deimos").await.unwrap();
        assert_eq!(id, run.server_id);
        let ev = wait_for(&mut t.rx, 5, online).await;
        let ClientEvent::View { view } = ev else { unreachable!() };
        let snap = view.snapshot.unwrap();
        assert_eq!(snap.members.len(), 1);
        let me = &snap.members[0];
        assert_eq!(me.name, "Deimos");
        assert_eq!(view.user_id, me.user_id);
        assert_eq!(p.fingerprint, member_fingerprint(&B64.decode(&me.sign_pub).unwrap(), &B64.decode(&me.kem_pub).unwrap()));
        assert_eq!(t.m.state().len(), 1);
        assert_eq!(t.m.state()[0].conn, ConnState::Online);
        assert!(t.m.state()[0].saved);
        assert_eq!(vault_entries(t.dir.path(), "pw"), vec![id]);
        run.shutdown().await;
    }

    #[tokio::test]
    async fn bad_invite_keeps_the_pending_join_alive() {
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        let p = t.m.prepare_join(&run.local_url(), None).await.unwrap();
        match t.m.join(p.pending, "nope", None, "Deimos").await {
            Err(SgError::Server { code, .. }) => assert_eq!(code, "bad-invite"),
            other => panic!("{other:?}"),
        }
        assert!(t.m.state().is_empty());
        let invite = run.mint_invite().await.unwrap();
        t.m.join(p.pending, &invite, None, "Deimos").await.unwrap();
        wait_for(&mut t.rx, 5, online).await;
        // A used pending id is gone.
        assert!(matches!(t.m.join(p.pending, &invite, None, "Deimos").await, Err(SgError::Other(s)) if s == "join expired"));
        run.shutdown().await;
    }

    #[tokio::test]
    async fn joining_twice_is_already_member() {
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        join(&mut t, &run, "Deimos").await;
        assert!(matches!(t.m.prepare_join(&run.local_url(), None).await, Err(SgError::AlreadyMember)));
        run.shutdown().await;
    }

    #[tokio::test]
    async fn questions_and_answers_round_trip() {
        use singularity_protocol::{AnswerDraft, QuestionDraft};
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        let id = join(&mut t, &run, "Deimos").await;
        let code = run.new_owner_code().await.unwrap();
        t.m.request(&id, ClientMsg::ClaimOwner { code }).await.unwrap();
        t.m.request(&id, ClientMsg::CreateRole { name: "PvP".into(), perms: 0, rank: 0 }).await.unwrap();
        let ev = wait_for(&mut t.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::RoleUpserted { role }, .. } if role.name == "PvP")).await;
        let ClientEvent::Delta { msg: ServerMsg::RoleUpserted { role }, .. } = ev else { unreachable!() };
        t.m.request(&id, ClientMsg::SetRoleSelfAssign { id: role.id.clone(), on: true }).await.unwrap();
        assert!(matches!(t.m.request(&id, ClientMsg::RoleOpens { id: role.id.clone() }).await, Ok(ServerMsg::RoleOpens { .. })));

        let answer = AnswerDraft { id: None, title: "PvP".into(), hint: "".into(), roles: vec![role.id.clone()] };
        let question = QuestionDraft { id: None, title: "Was spielst du?".into(), hint: "".into(), multi: true, at_join: true, required: false, answers: vec![answer] };
        assert!(matches!(t.m.request(&id, ClientMsg::SetQuestions { rev: 0, questions: vec![question] }).await, Ok(ServerMsg::Ok { .. })));
        let Ok(ServerMsg::Questions { questions, chosen, .. }) = t.m.request(&id, ClientMsg::GetQuestions).await else { panic!("no questions") };
        assert!(chosen.is_empty());
        let picked = vec![questions[0].answers[0].id.clone()];
        assert!(matches!(t.m.request(&id, ClientMsg::SetAnswers { answers: picked.clone() }).await, Ok(ServerMsg::Ok { .. })));
        let Ok(ServerMsg::Questions { chosen, .. }) = t.m.request(&id, ClientMsg::GetQuestions).await else { panic!("no questions") };
        assert_eq!(chosen, picked);
        run.shutdown().await;
    }

    #[tokio::test]
    async fn admission_replaces_the_snapshot_and_the_rules_commands_answer() {
        let (run, _sd) = server(false).await;
        let mut a = unlocked().await;
        let id = join(&mut a, &run, "A").await;
        a.m.request(&id, ClientMsg::ClaimOwner { code: run.new_owner_code().await.unwrap() }).await.unwrap();
        a.m.request(&id, ClientMsg::CreateCategory { name: "Einsatz".into() }).await.unwrap();
        assert!(matches!(a.m.request(&id, ClientMsg::PublishRules { text: "Sei nett.".into(), ask: singularity_protocol::RulesAsk::NewMembers }).await, Ok(ServerMsg::Ok { .. })));
        let mut b = unlocked().await;
        join(&mut b, &run, "B").await;
        assert!(snapshot_of(&b.m, &id).categories.is_empty(), "a waiting member sees no tree");
        let Ok(ServerMsg::Rules { rules: Some(rules), mine, .. }) = b.m.request(&id, ClientMsg::GetRules).await else { panic!("no rules") };
        assert!(mine.is_empty());
        assert!(matches!(b.m.request(&id, ClientMsg::AcceptRules { version: rules.version }).await, Ok(ServerMsg::Ok { .. })));
        let ev = wait_for(&mut b.rx, 5, |e| matches!(e, ClientEvent::View { view } if view.snapshot.as_ref().is_some_and(|s| !s.categories.is_empty()))).await;
        let ClientEvent::View { view } = ev else { unreachable!() };
        assert_eq!(view.conn, ConnState::Online);
        let snap = view.snapshot.unwrap();
        assert!(snap.members.iter().all(|m| !m.pending));
        assert_eq!(snap, snapshot_of(&b.m, &id));
        // The admin's side of the same commands.
        let Ok(ServerMsg::Onboarding { versions, members, .. }) = a.m.request(&id, ClientMsg::GetOnboarding).await else { panic!("no onboarding") };
        assert_eq!((versions.len(), members), (1, 2));
        let Ok(ServerMsg::Consents { fingerprint, consents, .. }) = a.m.request(&id, ClientMsg::GetConsents { user_id: snap.me.clone() }).await else { panic!("no consents") };
        assert_eq!(consents.len(), 1);
        let Ok(ServerMsg::Consents { consents: found, .. }) = a.m.request(&id, ClientMsg::FindConsents { fingerprint }).await else { panic!("no consents") };
        assert_eq!(found, consents);
        run.shutdown().await;
    }

    #[tokio::test]
    async fn requests_and_deltas() {
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        let id = join(&mut t, &run, "Deimos").await;
        let code = run.new_owner_code().await.unwrap();
        assert!(matches!(t.m.request(&id, ClientMsg::ClaimOwner { code }).await, Ok(ServerMsg::Ok { .. })));
        assert!(matches!(t.m.request(&id, ClientMsg::CreateCategory { name: "Einsatz".into() }).await, Ok(ServerMsg::Ok { .. })));
        let ev = wait_for(&mut t.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::CategoryUpserted { .. }, .. })).await;
        let ClientEvent::Delta { server_id, msg: ServerMsg::CategoryUpserted { category } } = ev else { unreachable!() };
        assert_eq!(server_id, id);
        assert_eq!(category.name, "Einsatz");
        assert!(snapshot_of(&t.m, &id).categories.iter().any(|c| c.name == "Einsatz"));
        // A reply that is not Ok comes back as the message itself.
        assert!(matches!(t.m.request(&id, ClientMsg::ListInvites).await, Ok(ServerMsg::Invites { .. })));
        // Renaming the server updates the view and the vault.
        t.m.request(&id, ClientMsg::SetServerName { name: "Basis".into() }).await.unwrap();
        wait_for(&mut t.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::ServerRenamed { .. }, .. })).await;
        assert_eq!(t.m.state()[0].server_name, "Basis");
        let t0 = std::time::Instant::now();
        loop {
            let bytes = vault::read(&t.dir.path().join(VAULT_FILE)).unwrap().unwrap();
            if vault::open(&bytes, "pw").unwrap().servers[0].server_name == "Basis" {
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(5), "vault never got the new name");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        run.shutdown().await;
    }

    #[tokio::test]
    async fn forbidden_reply_becomes_an_error() {
        let (run, _sd) = server(false).await;
        let mut a = unlocked().await;
        let id = join(&mut a, &run, "A").await;
        a.m.request(&id, ClientMsg::ClaimOwner { code: run.new_owner_code().await.unwrap() }).await.unwrap();
        let mut b = unlocked().await;
        join(&mut b, &run, "B").await;
        match b.m.request(&id, ClientMsg::CreateCategory { name: "X".into() }).await {
            Err(SgError::Server { code, .. }) => assert_eq!(code, "forbidden"),
            other => panic!("{other:?}"),
        }
        match b.m.request(&id, ClientMsg::CreateChannel { category_id: "nope".into(), kind: ChannelKind::Voice, name: "X".into(), access: singularity_protocol::Access::Inherit }).await {
            Err(SgError::Server { code, .. }) => assert_eq!(code, "forbidden"),
            other => panic!("{other:?}"),
        }
        run.shutdown().await;
    }

    #[tokio::test]
    async fn auth_messages_are_not_allowed_through_request() {
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        let id = join(&mut t, &run, "Deimos").await;
        for msg in [
            ClientMsg::Hello { proto: 1 },
            ClientMsg::Register { invite: "i".into(), password: None, name: "n".into(), sign_pub: "s".into(), kem_pub: "k".into(), sig: "g".into() },
            ClientMsg::Login { user_id: "u".into(), sig: "g".into() },
            ClientMsg::Leave,
            // Voice belongs to the driver and the voice_* calls.
            ClientMsg::VoiceJoin { channel_id: "c".into(), sid: "00112233aabbccdd".into(), kem_pub: "k".into(), kem_sig: "s".into() },
            ClientMsg::VoiceLeave,
            ClientMsg::VoiceSetState { muted: true, deafened: false },
            ClientMsg::VoiceKeys { keys: vec![] },
            ClientMsg::VoiceKeyRequest { from: "u".into(), slot: 0 },
        ] {
            assert!(matches!(t.m.request(&id, msg).await, Err(SgError::Other(s)) if s == "not allowed"));
        }
        // Still connected and usable.
        assert!(matches!(t.m.request(&id, ClientMsg::Ping).await, Ok(ServerMsg::Pong { .. })));
        assert_eq!(t.m.state()[0].conn, ConnState::Online);
        run.shutdown().await;
    }

    #[tokio::test]
    async fn reconnects_after_a_server_restart() {
        let port = free_port();
        let sd = tempfile::tempdir().unwrap();
        let run = server_at(sd.path(), port, false).await;
        let mut t = unlocked().await;
        let id = join(&mut t, &run, "Deimos").await;
        t.m.request(&id, ClientMsg::ClaimOwner { code: run.new_owner_code().await.unwrap() }).await.unwrap();
        t.m.request(&id, ClientMsg::CreateCategory { name: "Bleibt".into() }).await.unwrap();
        run.shutdown().await;
        wait_for(&mut t.rx, 5, offline).await;
        assert!(matches!(t.m.request(&id, ClientMsg::Ping).await, Err(SgError::Offline)));
        let run = server_at(sd.path(), port, false).await;
        let ev = wait_for(&mut t.rx, 10, online).await;
        let ClientEvent::View { view } = ev else { unreachable!() };
        assert!(view.snapshot.unwrap().categories.iter().any(|c| c.name == "Bleibt"));
        assert!(matches!(t.m.request(&id, ClientMsg::Ping).await, Ok(ServerMsg::Pong { .. })));
        run.shutdown().await;
    }

    #[tokio::test]
    async fn superseded_stops_without_reconnecting() {
        let (run, _sd) = server(false).await;
        let mut a = unlocked().await;
        let id = join(&mut a, &run, "Deimos").await;
        let exp = tempfile::tempdir().unwrap();
        let path = exp.path().join("me.vault");
        a.m.export(&path, "x", Some(&id)).unwrap();

        let mut b = unlocked().await;
        let rep = b.m.import(&path, "x", false).unwrap();
        assert_eq!(rep, ImportReport { added: vec![id.clone()], conflicts: vec![] });
        wait_for(&mut b.rx, 5, online).await;
        wait_for(&mut a.rx, 5, |e| is_conn(e, |c| *c == ConnState::Stopped { code: "superseded".into() })).await;
        assert!(none_within(&mut a.rx, 3000, |e| is_conn(e, |c| matches!(c, ConnState::Connecting | ConnState::Online))).await);
        assert!(none_within(&mut b.rx, 10, |e| is_conn(e, |c| *c != ConnState::Online)).await);
        assert_eq!(b.m.state()[0].conn, ConnState::Online);
        assert!(matches!(a.m.request(&id, ClientMsg::Ping).await, Err(SgError::Offline)));
        // The user takes it back on this device: reconnect restarts a stopped server.
        a.m.reconnect(&id).unwrap();
        wait_for(&mut a.rx, 5, online).await;
        wait_for(&mut b.rx, 5, |e| is_conn(e, |c| *c == ConnState::Stopped { code: "superseded".into() })).await;
        run.shutdown().await;
    }

    #[tokio::test]
    async fn changed_certificate_stops_until_accepted() {
        let port = free_port();
        let sd = tempfile::tempdir().unwrap();
        let run = server_at(sd.path(), port, true).await;
        let old = run.cert_sha256.clone().unwrap();
        let mut t = unlocked().await;
        let id = join_pinned(&mut t, &run, "Deimos", Some(old.clone())).await;
        run.shutdown().await;
        std::fs::remove_file(sd.path().join("tls-cert.pem")).unwrap();
        std::fs::remove_file(sd.path().join("tls-key.pem")).unwrap();
        let run = server_at(sd.path(), port, true).await;
        let new = run.cert_sha256.clone().unwrap();
        assert_ne!(old, new);
        let want = ConnState::CertChanged { expected: old.clone(), presented: new.clone() };
        wait_for(&mut t.rx, 10, |e| is_conn(e, |c| *c == want)).await;
        assert!(none_within(&mut t.rx, 2500, |e| is_conn(e, |c| matches!(c, ConnState::Connecting | ConnState::Online))).await, "no retry");
        t.m.accept_cert(&id, &new).unwrap();
        wait_for(&mut t.rx, 5, online).await;
        assert_eq!(t.m.state()[0].cert_sha256, Some(new.clone()));
        let bytes = vault::read(&t.dir.path().join(VAULT_FILE)).unwrap().unwrap();
        assert_eq!(vault::open(&bytes, "pw").unwrap().servers[0].cert_sha256, Some(new));
        run.shutdown().await;
    }

    /// "Erneut versuchen" on a certificate change retries with the stored pin
    /// and never trusts anything: a still-wrong certificate stays a change,
    /// the original one brings the server back.
    #[tokio::test]
    async fn reconnect_after_a_certificate_change_keeps_the_pin() {
        let port = free_port();
        let sd = tempfile::tempdir().unwrap();
        let run = server_at(sd.path(), port, true).await;
        let old = run.cert_sha256.clone().unwrap();
        let mut t = unlocked().await;
        let id = join_pinned(&mut t, &run, "Deimos", Some(old.clone())).await;
        run.shutdown().await;
        // Keep the original certificate aside, serve a new one.
        let (cert, key) = (sd.path().join("tls-cert.pem"), sd.path().join("tls-key.pem"));
        let (cert_pem, key_pem) = (std::fs::read(&cert).unwrap(), std::fs::read(&key).unwrap());
        std::fs::remove_file(&cert).unwrap();
        std::fs::remove_file(&key).unwrap();
        let run = server_at(sd.path(), port, true).await;
        let new = run.cert_sha256.clone().unwrap();
        let want = ConnState::CertChanged { expected: old.clone(), presented: new.clone() };
        wait_for(&mut t.rx, 10, |e| is_conn(e, |c| *c == want)).await;
        // Retry while the certificate is still the new one: a change again, nothing pinned.
        t.m.reconnect(&id).unwrap();
        wait_for(&mut t.rx, 5, |e| is_conn(e, |c| *c == ConnState::Connecting)).await;
        wait_for(&mut t.rx, 10, |e| is_conn(e, |c| *c == want)).await;
        assert_eq!(t.m.state()[0].cert_sha256, Some(old.clone()), "the stored pin is unchanged");
        let bytes = vault::read(&t.dir.path().join(VAULT_FILE)).unwrap().unwrap();
        assert_eq!(vault::open(&bytes, "pw").unwrap().servers[0].cert_sha256, Some(old.clone()));
        // The original certificate is back: retry comes online.
        run.shutdown().await;
        std::fs::write(&cert, &cert_pem).unwrap();
        std::fs::write(&key, &key_pem).unwrap();
        let run = server_at(sd.path(), port, true).await;
        assert_eq!(run.cert_sha256.clone().unwrap(), old);
        t.m.reconnect(&id).unwrap();
        wait_for(&mut t.rx, 10, online).await;
        assert_eq!(t.m.state()[0].cert_sha256, Some(old));
        run.shutdown().await;
    }

    #[tokio::test]
    async fn different_server_on_the_same_address_is_refused() {
        let port = free_port();
        let sd = tempfile::tempdir().unwrap();
        let run = server_at(sd.path(), port, false).await;
        let mut t = unlocked().await;
        join(&mut t, &run, "Deimos").await;
        run.shutdown().await;
        let other = tempfile::tempdir().unwrap();
        let run = server_at(other.path(), port, false).await;
        wait_for(&mut t.rx, 10, |e| is_conn(e, |c| *c == ConnState::Stopped { code: "server-id-changed".into() })).await;
        assert!(none_within(&mut t.rx, 2500, |e| is_conn(e, |c| matches!(c, ConnState::Connecting | ConnState::Online))).await);
        run.shutdown().await;
    }

    #[tokio::test]
    async fn leave_removes_entry_and_emits_removed() {
        let (run, _sd) = server(false).await;
        let mut owner = unlocked().await;
        let id = join(&mut owner, &run, "Owner").await;
        owner.m.request(&id, ClientMsg::ClaimOwner { code: run.new_owner_code().await.unwrap() }).await.unwrap();
        let mut t = unlocked().await;
        join(&mut t, &run, "Leaver").await;
        let me = t.m.state()[0].user_id.clone();
        t.m.leave(&id).await.unwrap();
        wait_for(&mut t.rx, 5, |e| matches!(e, ClientEvent::Removed { server_id } if *server_id == id)).await;
        assert!(t.m.state().is_empty());
        assert!(vault_entries(t.dir.path(), "pw").is_empty());
        wait_for(&mut owner.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::MemberLeft { user_id }, .. } if *user_id == me)).await;
        assert!(none_within(&mut t.rx, 1500, |e| matches!(e, ClientEvent::View { .. })).await, "no reconnect after leaving");
        run.shutdown().await;
    }

    #[tokio::test]
    async fn sole_owner_leave_keeps_the_entry() {
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        let id = join(&mut t, &run, "Owner").await;
        t.m.request(&id, ClientMsg::ClaimOwner { code: run.new_owner_code().await.unwrap() }).await.unwrap();
        match t.m.leave(&id).await {
            Err(SgError::Server { code, .. }) => assert_eq!(code, "last-owner"),
            other => panic!("{other:?}"),
        }
        assert_eq!(vault_entries(t.dir.path(), "pw"), vec![id.clone()]);
        assert_eq!(t.m.state()[0].conn, ConnState::Online);
        assert!(matches!(t.m.request(&id, ClientMsg::Ping).await, Ok(ServerMsg::Pong { .. })));
        run.shutdown().await;
    }

    #[tokio::test]
    async fn leave_while_unreachable_removes_nothing() {
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        let id = join(&mut t, &run, "Deimos").await;
        run.shutdown().await;
        wait_for(&mut t.rx, 5, offline).await;
        assert!(matches!(t.m.leave(&id).await, Err(SgError::Offline)));
        assert_eq!(vault_entries(t.dir.path(), "pw"), vec![id.clone()]);
        assert!(none_within(&mut t.rx, 300, |e| matches!(e, ClientEvent::Removed { .. })).await);
        assert_eq!(t.m.state().len(), 1);
        t.m.remove_local(&id).unwrap();
        wait_for(&mut t.rx, 5, |e| matches!(e, ClientEvent::Removed { server_id } if *server_id == id)).await;
        assert!(vault_entries(t.dir.path(), "pw").is_empty());
        assert!(t.m.state().is_empty());
        assert!(t.m.remove_local(&id).is_err());
    }

    #[tokio::test]
    async fn prepare_join_holds_no_socket() {
        let (run, _sd) = server(false).await;
        let t = unlocked().await;
        t.m.prepare_join(&run.local_url(), None).await.unwrap();
        wait_unauth(&run, 0).await;
        run.shutdown().await;
    }

    #[tokio::test]
    async fn pending_join_expires_on_its_own() {
        let (run, _sd) = server(false).await;
        let t = manager_in(tempfile::tempdir().unwrap(), Duration::from_millis(200));
        t.m.vault_create("pw", false).await.unwrap();
        let p = t.m.prepare_join(&run.local_url(), None).await.unwrap();
        assert_eq!(t.m.pending_count(), 1);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(t.m.pending_count(), 0, "removed by its own timer");
        let invite = run.mint_invite().await.unwrap();
        assert!(matches!(t.m.join(p.pending, &invite, None, "x").await, Err(SgError::Other(s)) if s == "join expired"));
        run.shutdown().await;
    }

    #[tokio::test]
    async fn cancel_join_removes_the_pending_entry() {
        let (run, _sd) = server(false).await;
        let t = unlocked().await;
        let p = t.m.prepare_join(&run.local_url(), None).await.unwrap();
        t.m.cancel_join(p.pending);
        assert_eq!(t.m.pending_count(), 0);
        let invite = run.mint_invite().await.unwrap();
        assert!(matches!(t.m.join(p.pending, &invite, None, "x").await, Err(SgError::Other(s)) if s == "join expired"));
        run.shutdown().await;
    }

    #[tokio::test]
    async fn ninth_pending_join_evicts_the_oldest() {
        // One pending join per server, so nine servers.
        let mut runs = Vec::new();
        for _ in 0..9 {
            runs.push(server(false).await);
        }
        let mut t = unlocked().await;
        let mut ids = Vec::new();
        for (run, _) in &runs {
            ids.push(t.m.prepare_join(&run.local_url(), None).await.unwrap().pending);
        }
        assert_eq!(t.m.pending_count(), 8);
        let invite = runs[0].0.mint_invite().await.unwrap();
        assert!(matches!(t.m.join(ids[0], &invite, None, "x").await, Err(SgError::Other(s)) if s == "join expired"));
        let invite = runs[8].0.mint_invite().await.unwrap();
        t.m.join(ids[8], &invite, None, "x").await.unwrap();
        wait_for(&mut t.rx, 5, online).await;
        assert_eq!(t.m.pending_count(), 7);
        for (run, _) in runs {
            run.shutdown().await;
        }
    }

    #[tokio::test]
    async fn one_pending_join_per_server() {
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        let p = t.m.prepare_join(&run.local_url(), None).await.unwrap();
        // A second prepare for the same server would register a second identity.
        assert!(matches!(t.m.prepare_join(&run.local_url(), None).await, Err(SgError::Other(s)) if s.contains("already pending")));
        assert_eq!(t.m.pending_count(), 1);
        // Also while the first one is out on a join.
        let invite = run.mint_invite().await.unwrap();
        let (m, url) = (t.m.clone(), run.local_url());
        let joining = tokio::spawn(async move { m.join(p.pending, &invite, None, "A").await });
        let second = t.m.prepare_join(&url, None).await;
        assert!(matches!(second, Err(SgError::Other(_)) | Err(SgError::AlreadyMember)), "{second:?}");
        let id = joining.await.unwrap().unwrap();
        wait_for(&mut t.rx, 5, online).await;
        assert!(matches!(t.m.prepare_join(&run.local_url(), None).await, Err(SgError::AlreadyMember)));
        // The server knows exactly one member.
        assert_eq!(snapshot_of(&t.m, &id).members.len(), 1);
        // Cancelling frees the slot for a server we are not a member of.
        let (run2, _sd2) = server(false).await;
        let p2 = t.m.prepare_join(&run2.local_url(), None).await.unwrap();
        t.m.cancel_join(p2.pending);
        t.m.prepare_join(&run2.local_url(), None).await.unwrap();
        run.shutdown().await;
        run2.shutdown().await;
    }

    #[tokio::test]
    async fn a_failed_vault_write_after_welcome_keeps_the_identity() {
        let (run, _sd) = server(false).await;
        let (run2, _sd2) = server(false).await;
        let mut t = unlocked().await;
        let vault_path = t.dir.path().join(VAULT_FILE);
        let p = t.m.prepare_join(&run.local_url(), None).await.unwrap();
        // Make the write fail deterministically (also as root): a non-empty
        // directory where the vault file is, so the final rename fails.
        std::fs::remove_file(&vault_path).unwrap();
        std::fs::create_dir(&vault_path).unwrap();
        std::fs::write(vault_path.join("blocker"), b"x").unwrap();
        let invite = run.mint_invite().await.unwrap();
        let r = t.m.join(p.pending, &invite, None, "Deimos").await;
        assert!(matches!(r, Err(SgError::Vault(VaultError::Io(_)))), "{r:?}");
        // The connection runs and the view says it is not stored yet.
        let ev = wait_for(&mut t.rx, 5, online).await;
        let ClientEvent::View { view } = ev else { unreachable!() };
        assert!(!view.saved);
        let id = view.server_id.clone();
        assert_eq!(id, run.server_id);
        assert!(matches!(t.m.request(&id, ClientMsg::Ping).await, Ok(ServerMsg::Pong { .. })));
        // A second join attempt for it is refused: the identity is kept, not doubled.
        assert!(matches!(t.m.prepare_join(&run.local_url(), None).await, Err(SgError::AlreadyMember)));

        // Disk works again: the next successful write stores both.
        std::fs::remove_dir_all(&vault_path).unwrap();
        let p2 = t.m.prepare_join(&run2.local_url(), None).await.unwrap();
        let invite2 = run2.mint_invite().await.unwrap();
        t.m.join(p2.pending, &invite2, None, "Deimos").await.unwrap();
        // The write announces that the kept entry is stored now.
        wait_for(&mut t.rx, 5, |e| matches!(e, ClientEvent::View { view } if view.server_id == id && view.saved)).await;
        let mut stored = vault_entries(t.dir.path(), "pw");
        stored.sort();
        let mut want = vec![id.clone(), run2.server_id.clone()];
        want.sort();
        assert_eq!(stored, want);
        assert!(t.m.state().iter().all(|v| v.saved));
        run.shutdown().await;
        run2.shutdown().await;
    }

    #[tokio::test]
    async fn too_many_attempts_goes_offline_not_stopped_and_reconnect_recovers() {
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        let id = join(&mut t, &run, "Deimos").await;
        for (i, want) in ["bad-owner-code", "bad-owner-code", "too-many-attempts"].iter().enumerate() {
            match t.m.request(&id, ClientMsg::ClaimOwner { code: "WRONG-CODE-0000".into() }).await {
                Err(SgError::Server { code, .. }) => assert_eq!(code, *want, "attempt {i}"),
                other => panic!("attempt {i}: {other:?}"),
            }
        }
        wait_for(&mut t.rx, 5, offline).await;
        assert!(none_within(&mut t.rx, 500, |e| is_conn(e, |c| matches!(c, ConnState::Stopped { .. }))).await);
        assert_eq!(t.m.state()[0].conn, ConnState::Offline);
        // Waiting THROTTLED_RETRY (60 s) is not needed: reconnect restarts it.
        t.m.reconnect(&id).unwrap();
        wait_for(&mut t.rx, 5, online).await;
        assert_eq!(vault_entries(t.dir.path(), "pw"), vec![id.clone()]);
        // Online: reconnect is a no-op.
        t.m.reconnect(&id).unwrap();
        assert!(none_within(&mut t.rx, 300, |e| is_conn(e, |c| *c == ConnState::Connecting)).await);
        assert!(t.m.reconnect("unknown").is_err());
        run.shutdown().await;
    }

    #[tokio::test]
    async fn too_many_attempts_retries_on_its_own_after_the_delay() {
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        t.m.set_throttled_retry(Duration::from_millis(300));
        let id = join(&mut t, &run, "Deimos").await;
        for _ in 0..3 {
            let _ = t.m.request(&id, ClientMsg::ClaimOwner { code: "WRONG-CODE-0000".into() }).await;
        }
        wait_for(&mut t.rx, 5, offline).await;
        wait_for(&mut t.rx, 5, online).await;
        run.shutdown().await;
    }

    #[tokio::test]
    async fn waiting_requests_fail_when_the_socket_drops() {
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        let id = join(&mut t, &run, "Deimos").await;
        let mut calls = Vec::new();
        for _ in 0..30 {
            let (m, id) = (t.m.clone(), id.clone());
            calls.push(tokio::spawn(async move { m.request(&id, ClientMsg::ListInvites).await }));
        }
        run.shutdown().await;
        for c in calls {
            let r = tokio::time::timeout(REQUEST_TIMEOUT + Duration::from_secs(1), c).await.expect("request hung").unwrap();
            assert!(matches!(r, Ok(ServerMsg::Invites { .. }) | Err(SgError::Offline) | Err(SgError::Timeout)), "{r:?}");
        }
        // And once offline, a request fails at once.
        wait_for(&mut t.rx, 5, offline).await;
        let t0 = std::time::Instant::now();
        assert!(matches!(t.m.request(&id, ClientMsg::Ping).await, Err(SgError::Offline)));
        assert!(t0.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test]
    async fn view_carries_the_stored_pin() {
        let port = free_port();
        let sd = tempfile::tempdir().unwrap();
        let run = server_at(sd.path(), port, true).await;
        let old = run.cert_sha256.clone().unwrap();
        let mut t = unlocked().await;
        // Without a pin the self-signed certificate is reported, not trusted.
        match t.m.prepare_join(&run.local_url(), None).await {
            Err(SgError::Connect(ConnectError::UntrustedCert { sha256 })) => assert_eq!(sha256, old),
            other => panic!("{other:?}"),
        }
        join_pinned(&mut t, &run, "Deimos", Some(old.clone())).await;
        assert_eq!(t.m.state()[0].cert_sha256, Some(old.clone()));
        run.shutdown().await;
        std::fs::remove_file(sd.path().join("tls-cert.pem")).unwrap();
        std::fs::remove_file(sd.path().join("tls-key.pem")).unwrap();
        let run = server_at(sd.path(), port, true).await;
        let new = run.cert_sha256.clone().unwrap();
        let want = ConnState::CertChanged { expected: old.clone(), presented: new };
        wait_for(&mut t.rx, 10, |e| is_conn(e, |c| *c == want)).await;
        let v = &t.m.state()[0];
        assert_eq!(v.conn, want);
        assert_eq!(v.cert_sha256, Some(old), "the stored pin is unchanged until accepted");
        run.shutdown().await;
    }

    #[tokio::test]
    async fn export_one_and_import_with_conflict() {
        let (run, _sd) = server(false).await;
        let mut a = unlocked().await;
        let id = join(&mut a, &run, "Deimos").await;
        let exp = tempfile::tempdir().unwrap();
        let path = exp.path().join("one.vault");
        a.m.export(&path, "x", Some(&id)).unwrap();
        assert!(a.m.export(&exp.path().join("nope.vault"), "x", Some("unknown")).is_err());
        let all = exp.path().join("all.vault");
        a.m.export(&all, "x", None).unwrap();
        assert_eq!(vault_entries_at(&all, "x"), vec![id.clone()]);
        assert_eq!(vault_entries_at(&path, "x"), vec![id.clone()]);

        let b = unlocked().await;
        assert!(matches!(b.m.import(&path, "wrong", false), Err(SgError::Vault(VaultError::WrongPassphrase))));
        assert_eq!(b.m.import(&path, "x", false).unwrap(), ImportReport { added: vec![id.clone()], conflicts: vec![] });
        assert_eq!(b.m.import(&path, "x", false).unwrap(), ImportReport { added: vec![], conflicts: vec![id.clone()] });
        assert_eq!(b.m.import(&path, "x", true).unwrap(), ImportReport { added: vec![id.clone()], conflicts: vec![] });
        assert_eq!(vault_entries(b.dir.path(), "pw"), vec![id.clone()]);
        assert_eq!(b.m.state().len(), 1);
        run.shutdown().await;
    }

    fn vault_entries_at(path: &Path, pass: &str) -> Vec<String> {
        let bytes = vault::read(path).unwrap().unwrap();
        vault::open(&bytes, pass).unwrap().servers.iter().map(|e| e.server_id.clone()).collect()
    }

    #[tokio::test]
    async fn export_refuses_to_overwrite_the_vault_itself() {
        let t = unlocked().await;
        let before = std::fs::read(t.dir.path().join(VAULT_FILE)).unwrap();
        assert!(t.m.export(&t.dir.path().join(VAULT_FILE), "x", None).is_err());
        assert_eq!(std::fs::read(t.dir.path().join(VAULT_FILE)).unwrap(), before);
    }

    #[tokio::test]
    async fn locked_manager_refuses_everything_but_unlock() {
        let (run, _sd) = server(false).await;
        let t = unlocked().await;
        let (tx, _rx) = mpsc::unbounded_channel();
        let sink: Sink = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        let fresh = manager();
        for m in [Manager::new(t.dir.path().to_path_buf(), t.ks.clone(), sink), fresh.m.clone()] {
            assert!(matches!(m.prepare_join(&run.local_url(), None).await, Err(SgError::Locked)));
            assert!(matches!(m.request("x", ClientMsg::Ping).await, Err(SgError::Locked)));
            assert!(matches!(m.export(&t.dir.path().join("e.vault"), "x", None), Err(SgError::Locked)));
            assert!(matches!(m.import(&t.dir.path().join("e.vault"), "x", false), Err(SgError::Locked)));
            assert!(matches!(m.leave("x").await, Err(SgError::Locked)));
            assert!(matches!(m.remove_local("x"), Err(SgError::Locked)));
            assert!(matches!(m.accept_cert("x", &"ab".repeat(32)), Err(SgError::Locked)));
            assert!(matches!(m.join(1, "i", None, "n").await, Err(SgError::Locked)));
            assert!(m.state().is_empty());
        }
        assert!(!t.dir.path().join("e.vault").exists());
        run.shutdown().await;
    }

    #[tokio::test]
    async fn change_passphrase_reseals() {
        let t = manager();
        t.m.vault_create("old", true).await.unwrap();
        assert!(t.m.vault_change_passphrase("wrong", "new").await.is_err());
        t.m.vault_change_passphrase("old", "new").await.unwrap();
        let bytes = vault::read(&t.dir.path().join(VAULT_FILE)).unwrap().unwrap();
        assert_eq!(vault::open(&bytes, "old"), Err(VaultError::WrongPassphrase));
        assert!(vault::open(&bytes, "new").is_ok());
        assert_eq!(t.ks.get(), Some("new".to_string()));

        // Not remembered: the keystore stays empty.
        let u = manager();
        u.m.vault_create("old", false).await.unwrap();
        u.m.vault_change_passphrase("old", "new").await.unwrap();
        assert_eq!(u.ks.get(), None);
    }

    fn is_presence(ev: &ClientEvent, who: &str, on: bool) -> bool {
        matches!(ev, ClientEvent::Delta { msg: ServerMsg::Presence { user_id, online }, .. } if user_id == who && *online == on)
    }

    /// Switching server mode off: every connection ends (the server sees the
    /// member go offline), nothing is left in `state()`, the vault is locked;
    /// unlocking brings everything back.
    #[tokio::test]
    async fn lock_disconnects_and_unlock_restores() {
        let (run, _sd) = server(false).await;
        let mut w = unlocked().await;
        let id = join(&mut w, &run, "Watcher").await;
        let mut t = unlocked().await;
        join(&mut t, &run, "Deimos").await;
        let me = t.m.state()[0].user_id.clone();
        // A prepared join of another server is dropped too.
        let (run2, _sd2) = server(false).await;
        t.m.prepare_join(&run2.local_url(), None).await.unwrap();
        assert_eq!(t.m.pending_count(), 1);
        let m = t.m.clone();
        tokio::task::spawn_blocking(move || m.lock()).await.unwrap().unwrap();
        wait_for(&mut t.rx, 5, |e| matches!(e, ClientEvent::Removed { server_id } if *server_id == id)).await;
        wait_for(&mut t.rx, 5, |e| matches!(e, ClientEvent::Vault { status } if !status.unlocked && status.exists)).await;
        assert!(t.m.state().is_empty());
        assert_eq!(t.m.pending_count(), 0);
        assert!(!t.m.vault_status().unlocked);
        assert!(matches!(t.m.request(&id, ClientMsg::Ping).await, Err(SgError::Locked)));
        wait_for(&mut w.rx, 5, |e| is_presence(e, &me, false)).await;
        assert!(none_within(&mut t.rx, 500, |e| matches!(e, ClientEvent::View { .. })).await, "no task is left running");
        // Locking again is harmless.
        t.m.lock().unwrap();
        t.m.vault_unlock(Some("pw"), false).await.unwrap();
        wait_for(&mut t.rx, 5, online).await;
        wait_for(&mut w.rx, 5, |e| is_presence(e, &me, true)).await;
        assert_eq!(t.m.state().len(), 1);
        run.shutdown().await;
        run2.shutdown().await;
    }

    /// An identity only held in memory is written before locking; if that
    /// write fails, nothing is locked.
    #[tokio::test]
    async fn lock_with_an_unsaved_entry_and_a_failing_write_refuses() {
        let (run, _sd) = server(false).await;
        let mut t = unlocked().await;
        let vault_path = t.dir.path().join(VAULT_FILE);
        let p = t.m.prepare_join(&run.local_url(), None).await.unwrap();
        std::fs::remove_file(&vault_path).unwrap();
        std::fs::create_dir(&vault_path).unwrap();
        std::fs::write(vault_path.join("blocker"), b"x").unwrap();
        let invite = run.mint_invite().await.unwrap();
        assert!(t.m.join(p.pending, &invite, None, "Deimos").await.is_err());
        wait_for(&mut t.rx, 5, online).await;
        assert!(!t.m.state()[0].saved);
        assert!(matches!(t.m.lock(), Err(SgError::Vault(VaultError::Io(_)))));
        assert!(t.m.vault_status().unlocked, "still unlocked");
        assert_eq!(t.m.state().len(), 1);
        assert_eq!(t.m.state()[0].conn, ConnState::Online);
        // The disk works again: the lock writes the entry first.
        std::fs::remove_dir_all(&vault_path).unwrap();
        t.m.lock().unwrap();
        assert!(t.m.state().is_empty());
        assert_eq!(vault_entries(t.dir.path(), "pw"), vec![run.server_id.clone()]);
        run.shutdown().await;
    }

    #[test]
    fn server_names_are_cleaned_with_the_host_as_fallback() {
        assert_eq!(display_name(" Basis ", "wss://a.example/ws"), "Basis");
        assert_eq!(display_name("", "wss://a.example:8443/ws"), "a.example");
        assert_eq!(display_name("x\u{202E}y", "wss://a.example/ws"), "a.example");
        assert_eq!(display_name(&"x".repeat(5000), "ws://127.0.0.1:9/ws"), "127.0.0.1");
        assert_eq!(display_name("a\nb", "not a url"), FALLBACK_NAME);
    }

    /// Many `ServerRenamed` events: the view follows each (cleaned), the vault
    /// is written at most once per interval with the latest name, and a name
    /// equal to the stored one writes nothing.
    #[tokio::test]
    async fn server_renames_are_cleaned_and_debounced() {
        let t = unlocked().await;
        t.m.set_name_every(Duration::from_millis(500));
        let entry = ServerEntry {
            url: "wss://basis.example/ws".into(),
            cert_sha256: None,
            server_id: "sid".into(),
            server_pub: String::new(),
            server_name: "Alt".into(),
            user_id: "u".into(),
            name: "n".into(),
            sign_sk: String::new(),
            kem_sk: String::new(),
        };
        let stored = entry.clone();
        let m = t.m.clone();
        tokio::task::spawn_blocking(move || m.mutate(|d| {
            d.servers.push(stored);
            Ok(())
        })).await.unwrap().unwrap();
        let (tx, mut deltas) = mpsc::unbounded_channel();
        let sink: Sink = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        let shared = Shared {
            server_id: "sid".into(),
            view: Mutex::new(ServerView {
                server_id: "sid".into(),
                url: entry.url.clone(),
                cert_sha256: None,
                server_name: "Alt".into(),
                user_id: "u".into(),
                conn: ConnState::Online,
                snapshot: None,
                saved: true,
            }),
            removed: AtomicBool::new(false),
            sink,
            mgr: Arc::downgrade(&t.m.inner),
            throttled_retry: THROTTLED_RETRY,
            key_warned: Mutex::new(HashSet::new()),
            member_keys: Mutex::new(HashMap::new()),
            voice_reprobe: crate::voice::driver::REPROBE_EVERY,
            voice_liveness: (VOICE_PING_EVERY, VOICE_SILENCE_DROP),
        };
        let stored_name = |dir: &Path| {
            let bytes = vault::read(&dir.join(VAULT_FILE)).unwrap().unwrap();
            vault::open(&bytes, "pw").unwrap().servers[0].server_name.clone()
        };
        let before = t.m.inner.writes.load(Ordering::SeqCst);
        for i in 0..30 {
            shared.apply(ServerMsg::ServerRenamed { name: format!("Name {i}") });
        }
        assert_eq!(lock(&shared.view).server_name, "Name 29");
        let t0 = std::time::Instant::now();
        while stored_name(t.dir.path()) != "Name 29" {
            assert!(t0.elapsed() < Duration::from_secs(15), "the latest name never reached the vault");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(800)).await;
        let writes = t.m.inner.writes.load(Ordering::SeqCst) - before;
        assert!((1..=2).contains(&writes), "{writes} writes for 30 renames");
        // The same name again: no write.
        shared.apply(ServerMsg::ServerRenamed { name: "Name 29".into() });
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(t.m.inner.writes.load(Ordering::SeqCst) - before, writes);
        // A hostile name never reaches the view, the UI or the vault as is.
        shared.apply(ServerMsg::ServerRenamed { name: "\u{202E}evil".into() });
        assert_eq!(lock(&shared.view).server_name, "basis.example");
        let mut last = None;
        while let Ok(ev) = deltas.try_recv() {
            last = Some(ev);
        }
        assert!(matches!(last, Some(ClientEvent::Delta { msg: ServerMsg::ServerRenamed { name }, .. }) if name == "basis.example"));
        let t0 = std::time::Instant::now();
        while stored_name(t.dir.path()) != "basis.example" {
            assert!(t0.elapsed() < Duration::from_secs(15), "the fallback name never reached the vault");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    #[test]
    fn serialized_types_carry_no_key_material() {
        let v = ServerView {
            server_id: "sid".into(),
            url: "wss://a.example/ws".into(),
            cert_sha256: Some("ab".repeat(32)),
            server_name: "S".into(),
            user_id: "u".into(),
            conn: ConnState::CertChanged { expected: "a".into(), presented: "b".into() },
            snapshot: None,
            saved: true,
        };
        let j = serde_json::to_value(ClientEvent::View { view: v }).unwrap();
        assert_eq!(j["t"], "view");
        assert_eq!(j["view"]["conn"]["state"], "cert_changed");
        assert_eq!(j["view"]["saved"], true);
        let j = serde_json::to_value(ConnState::Stopped { code: "left".into() }).unwrap();
        assert_eq!(j, serde_json::json!({"state": "stopped", "code": "left"}));
        let fields: Vec<String> = serde_json::to_value(VaultStatus { exists: true, unlocked: true, remember_available: true, remembered: false })
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(fields.len(), 4);
    }

    // ------------------------------------------------------------------ voice

    use crate::voice::VoiceEvent;
    use bytes::Bytes;
    use std::sync::atomic::{AtomicU32, AtomicUsize};

    /// The application's audio side in a test: push captured frames, read
    /// played ones.
    struct Audio {
        opus_tx: mpsc::UnboundedSender<Bytes>,
        played: mpsc::UnboundedReceiver<(String, Bytes)>,
        bitrate: Arc<AtomicU32>,
    }

    fn audio() -> (VoiceIo, Audio) {
        let (opus_tx, opus_rx) = mpsc::unbounded_channel();
        let (play_tx, played) = mpsc::unbounded_channel();
        let bitrate = Arc::new(AtomicU32::new(0));
        (VoiceIo { opus_rx, play_tx, bitrate: bitrate.clone() }, Audio { opus_tx, played, bitrate })
    }

    /// A captured frame for the own channel: `slot 0 ‖ opus`.
    fn opus() -> Bytes {
        let mut v = vec![0u8];
        v.extend_from_slice(&[7u8; 60]);
        Bytes::from(v)
    }

    fn is_voice(e: &ClientEvent, pred: impl Fn(&VoiceEvent) -> bool) -> bool {
        matches!(e, ClientEvent::Voice { ev, .. } if pred(ev))
    }

    /// The next voice event of `server_id` matching `pred` within `secs`.
    async fn wait_voice(rx: &mut Rx, secs: u64, server_id: &str, pred: impl Fn(&VoiceEvent) -> bool) -> VoiceEvent {
        match wait_for(rx, secs, |e| matches!(e, ClientEvent::Voice { server_id: s, ev } if s == server_id && pred(ev))).await {
            ClientEvent::Voice { ev, .. } => ev,
            _ => unreachable!(),
        }
    }

    fn transport(udp: bool) -> impl Fn(&VoiceEvent) -> bool {
        move |e| *e == VoiceEvent::Transport { udp }
    }

    fn joined(e: &VoiceEvent) -> bool {
        matches!(e, VoiceEvent::Joined { .. })
    }

    /// `from` sends a frame every 20 ms until `to` played `n` non-empty
    /// frames of `from_id`.
    async fn hear(from: &Audio, to: &mut Audio, from_id: &str, n: usize) -> Vec<Bytes> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        let mut got = 0;
        let mut frames = Vec::new();
        while got < n {
            tokio::select! {
                _ = tick.tick() => {
                    assert!(tokio::time::Instant::now() < deadline, "heard {got} of {n} frames");
                    from.opus_tx.send(opus()).unwrap();
                }
                p = to.played.recv() => {
                    let (u, o) = p.unwrap();
                    if u == from_id && !o.is_empty() {
                        got += 1;
                        frames.push(o);
                    }
                }
            }
        }
        frames
    }

    /// Claims the owner role on `id` (first member) and creates one voice
    /// channel per name; returns their ids.
    async fn voice_channels(t: &mut T, run: &Running, id: &str, names: &[&str]) -> Vec<String> {
        t.m.request(id, ClientMsg::ClaimOwner { code: run.new_owner_code().await.unwrap() }).await.unwrap();
        t.m.request(id, ClientMsg::CreateCategory { name: "Funk".into() }).await.unwrap();
        let ev = wait_for(&mut t.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::CategoryUpserted { .. }, .. })).await;
        let ClientEvent::Delta { msg: ServerMsg::CategoryUpserted { category }, .. } = ev else { unreachable!() };
        let mut out = Vec::new();
        for name in names {
            t.m.request(id, ClientMsg::CreateChannel { category_id: category.id.clone(), kind: ChannelKind::Voice, name: name.to_string(), access: singularity_protocol::Access::Inherit }).await.unwrap();
            let ev = wait_for(&mut t.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::ChannelUpserted { channel }, .. } if channel.name == *name)).await;
            let ClientEvent::Delta { msg: ServerMsg::ChannelUpserted { channel }, .. } = ev else { unreachable!() };
            out.push(channel.id);
        }
        out
    }

    /// Two members on one server; `a` owns it and made the channels.
    struct Funk {
        run: Running,
        id: String,
        chans: Vec<String>,
        a: T,
        b: T,
        a_id: String,
        b_id: String,
    }

    async fn funk_with(run: Running, reprobe: Option<Duration>) -> Funk {
        let mut a = unlocked().await;
        let mut b = unlocked().await;
        if let Some(d) = reprobe {
            a.m.set_voice_reprobe(d);
            b.m.set_voice_reprobe(d);
        }
        let id = join(&mut a, &run, "A").await;
        let chans = voice_channels(&mut a, &run, &id, &["Lagezentrum", "Stab"]).await;
        join(&mut b, &run, "B").await;
        let (a_id, b_id) = (a.m.state()[0].user_id.clone(), b.m.state()[0].user_id.clone());
        Funk { run, id, chans, a, b, a_id, b_id }
    }

    async fn funk() -> (Funk, tempfile::TempDir) {
        let (run, sd) = server(false).await;
        (funk_with(run, None).await, sd)
    }

    #[tokio::test]
    async fn two_members_hear_each_other_over_udp() {
        let (mut f, _sd) = funk().await;
        let (io_a, mut au_a) = audio();
        let (io_b, mut au_b) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io_a).await.unwrap();
        f.b.m.voice_join(&f.id, &f.chans[0], io_b).await.unwrap();
        assert_eq!(f.a.m.voice_channel(), Some((f.id.clone(), f.chans[0].clone())));
        assert_eq!(au_a.bitrate.load(Ordering::SeqCst), 32_000);
        wait_voice(&mut f.a.rx, 5, &f.id, transport(true)).await;
        wait_voice(&mut f.b.rx, 5, &f.id, transport(true)).await;
        // Warm up (b must know a's key), then exactly ten frames.
        hear(&au_a, &mut au_b, &f.a_id, 1).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        while au_b.played.try_recv().is_ok() {}
        for _ in 0..10 {
            au_a.opus_tx.send(opus()).unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let mut got = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while got.len() < 10 {
            let (u, o) = tokio::time::timeout_at(deadline, au_b.played.recv()).await.expect("frames missing").unwrap();
            assert_eq!(u, f.a_id);
            assert!(!o.is_empty(), "no frame was lost on loopback");
            got.push(o);
        }
        assert!(got.iter().all(|o| o[..] == opus()[1..]), "played without the slot byte");
        hear(&au_b, &mut au_a, &f.b_id, 3).await;
        assert!(none_within(&mut f.a.rx, 300, |e| is_voice(e, |v| matches!(v, VoiceEvent::Transport { udp: false }))).await);
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn losing_sight_of_the_channel_ends_the_voice_session() {
        use singularity_protocol::{Access, AccessTarget};
        let (mut f, _sd) = funk().await;
        let (io_b, _au_b) = audio();
        f.b.m.voice_join(&f.id, &f.chans[0], io_b).await.unwrap();
        wait_voice(&mut f.b.rx, 5, &f.id, joined).await;
        // The owner makes the channel its own: `Access` travels like any command.
        let target = AccessTarget::Channel { id: f.chans[0].clone() };
        let only_a = Access::Only { roles: vec![], users: vec![f.a_id.clone()] };
        f.a.m.request(&f.id, ClientMsg::SetAccess { target: target.clone(), access: only_a.clone() }).await.unwrap();
        // B: the session ends with the reason, and the channel is gone like a deleted one.
        let (mut left, mut hidden) = (None, false);
        while left.is_none() || !hidden {
            match wait_for(&mut f.b.rx, 5, |e| matches!(e, ClientEvent::Voice { ev: VoiceEvent::Left { .. }, .. } | ClientEvent::Delta { msg: ServerMsg::ChannelDeleted { .. }, .. })).await {
                ClientEvent::Voice { ev: VoiceEvent::Left { reason }, .. } => left = Some(reason),
                ClientEvent::Delta { msg: ServerMsg::ChannelDeleted { id }, .. } => hidden |= id == f.chans[0],
                _ => unreachable!(),
            }
        }
        assert_eq!(left.as_deref(), Some("no-access"));
        assert_eq!(f.b.m.voice_channel(), None);
        let snapshot = f.b.m.state()[0].snapshot.clone().unwrap();
        assert!(snapshot.channels.iter().all(|c| c.id != f.chans[0]) && snapshot.voice.is_empty());
        let (io, _au) = audio();
        assert!(f.b.m.voice_join(&f.id, &f.chans[0], io).await.is_err(), "there is no such channel for B");
        // The answer to `GetAccess` is a reply the manager hands back.
        match f.a.m.request(&f.id, ClientMsg::GetAccess { target: target.clone() }).await.unwrap() {
            ServerMsg::Access { target: t, access, .. } => assert_eq!((t, access), (target.clone(), only_a)),
            other => panic!("{other:?}"),
        }
        assert!(matches!(f.b.m.request(&f.id, ClientMsg::GetAccess { target }).await, Err(SgError::Server { code, .. }) if code == "forbidden"));
        // The owner still has the channel, with its lock.
        assert!(f.a.m.state()[0].snapshot.as_ref().unwrap().channels.iter().any(|c| c.id == f.chans[0] && c.restricted));
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn rules_for_everyone_set_a_deadline_and_end_the_voice_session() {
        use singularity_protocol::RulesAsk;
        let (mut f, _sd) = funk().await;
        let publish = |text: &str, days| ClientMsg::PublishRules { text: text.into(), ask: RulesAsk::Everyone { days } };
        // With a deadline: B is told until when, and its consent clears it.
        f.a.m.request(&f.id, publish("Erste Fassung.", 14)).await.unwrap();
        wait_for(&mut f.b.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::ConsentDue { due_at: Some(_), .. }, .. })).await;
        assert!(f.b.m.state()[0].snapshot.as_ref().unwrap().consent_due.is_some());
        f.b.m.request(&f.id, ClientMsg::AcceptRules { version: 1 }).await.unwrap();
        wait_for(&mut f.b.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::ConsentDue { due_at: None, .. }, .. })).await;
        assert_eq!(f.b.m.state()[0].snapshot.as_ref().unwrap().consent_due, None);

        // At once: B, in voice, leaves it for the rules and waits.
        let (io_b, _au_b) = audio();
        f.b.m.voice_join(&f.id, &f.chans[0], io_b).await.unwrap();
        wait_voice(&mut f.b.rx, 5, &f.id, joined).await;
        f.a.m.request(&f.id, publish("Zweite Fassung.", 0)).await.unwrap();
        match wait_for(&mut f.b.rx, 5, |e| matches!(e, ClientEvent::Voice { ev: VoiceEvent::Left { .. }, .. })).await {
            ClientEvent::Voice { ev: VoiceEvent::Left { reason }, .. } => assert_eq!(reason, VOICE_RULES),
            _ => unreachable!(),
        }
        assert_eq!(f.b.m.voice_channel(), None);
        wait_for(&mut f.b.rx, 5, |e| matches!(e, ClientEvent::View { view } if view.snapshot.as_ref().is_some_and(|s| s.channels.is_empty()))).await;
        let snapshot = f.b.m.state()[0].snapshot.clone().unwrap();
        assert!(snapshot.members.iter().all(|m| m.user_id == f.b_id) && snapshot.members.iter().all(|m| m.pending), "{snapshot:?}");
        // Its consent lets it in again.
        f.b.m.request(&f.id, ClientMsg::AcceptRules { version: 2 }).await.unwrap();
        wait_for(&mut f.b.rx, 5, |e| matches!(e, ClientEvent::View { view } if view.snapshot.as_ref().is_some_and(|s| !s.channels.is_empty()))).await;
        let (io, _au) = audio();
        f.b.m.voice_join(&f.id, &f.chans[0], io).await.unwrap();
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn a_new_snapshot_ends_a_live_voice_session() {
        let t = unlocked().await;
        let (shared, mut events) = bare_shared(&t);
        let (mut voice, joined) = pending_session(None, (false, false));
        let mut outbox = Vec::new();
        assert!(voice_message(&joined, &mut voice, &shared, &mut outbox));
        while events.try_recv().is_ok() {}
        // The server's own `VoiceEnded` was lost or is still to come: the
        // snapshot of a member that waits again ends the session all the same.
        let mut bare = lock(&shared.view).snapshot.clone().unwrap();
        bare.channels.clear();
        let snapshot = ServerMsg::Snapshot { snapshot: bare };
        assert!(!voice_message(&snapshot, &mut voice, &shared, &mut outbox), "the snapshot itself reaches the view");
        assert!(matches!(voice, Voice::None));
        let got: Vec<ClientEvent> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        assert!(got.iter().any(|e| matches!(e, ClientEvent::Voice { ev: VoiceEvent::Left { reason }, .. } if reason == VOICE_RULES)), "{got:?}");
        assert!(outbox.is_empty());
        // Without a session it is just a snapshot.
        assert!(!voice_message(&snapshot, &mut voice, &shared, &mut outbox));
        assert!(events.try_recv().is_err());
    }

    #[tokio::test]
    async fn e2e_channel_works_end_to_end() {
        let (mut f, _sd) = funk().await;
        f.a.m.request(&f.id, ClientMsg::SetVoiceEncryption { channel_id: f.chans[0].clone(), on: true }).await.unwrap();
        for t in [&mut f.a, &mut f.b] {
            wait_for(&mut t.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::ChannelUpserted { channel }, .. } if channel.e2e)).await;
        }
        let (io_a, mut au_a) = audio();
        let (io_b, mut au_b) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io_a).await.unwrap();
        f.b.m.voice_join(&f.id, &f.chans[0], io_b).await.unwrap();
        for t in [&mut f.a, &mut f.b] {
            let ev = wait_voice(&mut t.rx, 5, &f.id, joined).await;
            assert!(matches!(ev, VoiceEvent::Joined { e2e: true, .. }), "{ev:?}");
            wait_voice(&mut t.rx, 5, &f.id, transport(true)).await;
        }
        hear(&au_a, &mut au_b, &f.a_id, 10).await;
        hear(&au_b, &mut au_a, &f.b_id, 10).await;
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn blocked_udp_falls_back_to_the_websocket() {
        let (mut f, _sd) = funk().await;
        f.run.voice_hooks().set_udp_paused(true);
        let (io_a, mut au_a) = audio();
        let (io_b, mut au_b) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io_a).await.unwrap();
        f.b.m.voice_join(&f.id, &f.chans[0], io_b).await.unwrap();
        for t in [&mut f.a, &mut f.b] {
            wait_voice(&mut t.rx, 3, &f.id, transport(false)).await;
        }
        hear(&au_a, &mut au_b, &f.a_id, 10).await;
        hear(&au_b, &mut au_a, &f.b_id, 10).await;
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn path_loss_falls_back_and_recovers() {
        let (run, _sd) = server(false).await;
        let mut f = funk_with(run, Some(Duration::from_secs(1))).await;
        let hooks = f.run.voice_hooks();
        let (io_a, mut au_a) = audio();
        let (io_b, mut au_b) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io_a).await.unwrap();
        f.b.m.voice_join(&f.id, &f.chans[0], io_b).await.unwrap();
        for t in [&mut f.a, &mut f.b] {
            wait_voice(&mut t.rx, 5, &f.id, transport(true)).await;
        }
        hear(&au_a, &mut au_b, &f.a_id, 3).await;
        // The server's UDP path dies: both fall back after 3 s of silence.
        hooks.set_udp_paused(true);
        for t in [&mut f.a, &mut f.b] {
            wait_voice(&mut t.rx, 5, &f.id, transport(false)).await;
        }
        hear(&au_a, &mut au_b, &f.a_id, 10).await;
        hear(&au_b, &mut au_a, &f.b_id, 10).await;
        // It comes back: the next probe round finds it.
        hooks.set_udp_paused(false);
        for t in [&mut f.a, &mut f.b] {
            wait_voice(&mut t.rx, 5, &f.id, transport(true)).await;
        }
        hear(&au_a, &mut au_b, &f.a_id, 10).await;
        hear(&au_b, &mut au_a, &f.b_id, 10).await;
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn reconnect_rejoins_with_a_fresh_session() {
        let port = free_port();
        let sd = tempfile::tempdir().unwrap();
        let run = server_at(sd.path(), port, false).await;
        let mut f = funk_with(run, None).await;
        let (io_a, mut au_a) = audio();
        let (io_b, mut au_b) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io_a).await.unwrap();
        f.b.m.voice_join(&f.id, &f.chans[0], io_b).await.unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, joined).await;
        hear(&au_a, &mut au_b, &f.a_id, 3).await;
        f.a.m.voice_set_state(&f.id, true, false).await.unwrap();
        let first: Vec<[u8; 8]> = f.run.voice_hooks().joins().into_iter().filter(|(u, _)| *u == f.a_id).map(|(_, s)| s).collect();
        assert_eq!(first.len(), 1);
        f.run.shutdown().await;
        wait_voice(&mut f.a.rx, 5, &f.id, |e| *e == VoiceEvent::Interrupted).await;
        // Still in voice for the UI while it waits; a state change is taken over.
        assert_eq!(f.a.m.voice_channel(), Some((f.id.clone(), f.chans[0].clone())));
        f.a.m.voice_set_state(&f.id, true, true).await.unwrap();
        // Frames captured during the outage are never sent, and they are
        // consumed (dropped) while the server is still down: nothing piles up.
        struct Counted(Arc<AtomicUsize>);
        impl AsRef<[u8]> for Counted {
            fn as_ref(&self) -> &[u8] {
                &[0x55; 60]
            }
        }
        impl Drop for Counted {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicUsize::new(0));
        for _ in 0..50 {
            au_a.opus_tx.send(Bytes::from_owner(Counted(dropped.clone()))).unwrap();
        }
        let t0 = std::time::Instant::now();
        while dropped.load(Ordering::SeqCst) < 50 {
            assert!(t0.elapsed() < Duration::from_secs(5), "only {} of 50 outage frames consumed while interrupted", dropped.load(Ordering::SeqCst));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let run = server_at(sd.path(), port, false).await;
        wait_voice(&mut f.a.rx, 15, &f.id, joined).await;
        wait_voice(&mut f.b.rx, 15, &f.id, joined).await;
        let second: Vec<[u8; 8]> = run.voice_hooks().joins().into_iter().filter(|(u, _)| *u == f.a_id).map(|(_, s)| s).collect();
        assert_eq!(second.len(), 1);
        assert_ne!(first[0], second[0], "a fresh session id after the reconnect");
        let played = hear(&au_a, &mut au_b, &f.a_id, 5).await;
        assert!(played.iter().all(|o| o[0] != 0x55), "a frame from the outage was sent late");
        hear(&au_b, &mut au_a, &f.b_id, 5).await;
        // The rejoined session carries the mute state, for everyone to see.
        let t0 = std::time::Instant::now();
        loop {
            let st = snapshot_of(&f.b.m, &f.id).voice.into_iter().find(|v| v.user_id == f.a_id);
            if st.as_ref().is_some_and(|v| v.muted && v.deafened) {
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(5), "a is shown as {st:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        run.shutdown().await;
    }

    #[tokio::test]
    async fn a_mode_change_across_a_reconnect_is_announced() {
        let port = free_port();
        let sd = tempfile::tempdir().unwrap();
        let run = server_at(sd.path(), port, false).await;
        let mut f = funk_with(run, None).await;
        let (io_a, _au_a) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io_a).await.unwrap();
        let ev = wait_voice(&mut f.a.rx, 5, &f.id, joined).await;
        assert_eq!(ev, VoiceEvent::Joined { channel_id: f.chans[0].clone(), e2e: false });
        f.run.shutdown().await;
        wait_voice(&mut f.a.rx, 5, &f.id, |e| *e == VoiceEvent::Interrupted).await;
        // The channel's mode flips while a is away: a never sees it change.
        let (dir, ch) = (sd.path().to_path_buf(), f.chans[0].clone());
        tokio::task::spawn_blocking(move || {
            let db = subraum_singularity::db::Db::open(&dir, Some(crate::test_util::DATA_KEY)).unwrap();
            let set = db.call_blocking(move |c| Ok(subraum_singularity::store::set_channel_e2e(c, &ch, true).is_ok())).unwrap();
            assert!(set);
        })
        .await
        .unwrap();
        let run = server_at(sd.path(), port, false).await;
        let ev = wait_voice(&mut f.a.rx, 15, &f.id, joined).await;
        assert_eq!(ev, VoiceEvent::Joined { channel_id: f.chans[0].clone(), e2e: true });
        // Right after the rejoin's `Joined`: the name-less notice.
        let next = wait_for(&mut f.a.rx, 5, |e| matches!(e, ClientEvent::Voice { .. })).await;
        let want = VoiceEvent::ModeChanged { channel_id: f.chans[0].clone(), e2e: true, by: String::new() };
        assert!(is_voice(&next, |v| *v == want), "{next:?}");
        assert!(none_within(&mut f.a.rx, 500, |e| is_voice(e, |v| matches!(v, VoiceEvent::ModeChanged { .. }))).await, "announced once");
        // b (in no voice) needs no notice; a rejoin in the same mode announces nothing.
        run.shutdown().await;
        wait_voice(&mut f.a.rx, 5, &f.id, |e| *e == VoiceEvent::Interrupted).await;
        let run = server_at(sd.path(), port, false).await;
        wait_voice(&mut f.a.rx, 15, &f.id, joined).await;
        assert!(none_within(&mut f.a.rx, 500, |e| is_voice(e, |v| matches!(v, VoiceEvent::ModeChanged { .. }))).await);
        run.shutdown().await;
    }

    /// A TCP relay in front of a server. `freeze` stalls every connection
    /// it relays at that moment (nothing more is read or forwarded either
    /// way, the sockets stay open); later connections pass.
    struct Relay {
        port: u16,
        generation: Arc<AtomicUsize>,
    }

    impl Relay {
        async fn start(port: u16) -> Relay {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let relay = Relay { port: l.local_addr().unwrap().port(), generation: Arc::new(AtomicUsize::new(0)) };
            let g = relay.generation.clone();
            tokio::spawn(async move {
                while let Ok((client, _)) = l.accept().await {
                    let Ok(server) = tokio::net::TcpStream::connect(("127.0.0.1", port)).await else { continue };
                    let mine = g.load(Ordering::SeqCst);
                    let ((cr, cw), (sr, sw)) = (client.into_split(), server.into_split());
                    for (mut r, mut w) in [(cr, sw), (sr, cw)] {
                        let g = g.clone();
                        tokio::spawn(async move {
                            let mut buf = vec![0u8; 16 * 1024];
                            loop {
                                let n = match r.read(&mut buf).await {
                                    Ok(0) | Err(_) => return,
                                    Ok(n) => n,
                                };
                                if g.load(Ordering::SeqCst) != mine {
                                    std::future::pending::<()>().await;
                                }
                                if w.write_all(&buf[..n]).await.is_err() {
                                    return;
                                }
                            }
                        });
                    }
                }
            });
            relay
        }

        fn url(&self) -> String {
            format!("ws://127.0.0.1:{}/ws", self.port)
        }

        fn freeze(&self) {
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn a_silently_dead_connection_interrupts_voice_within_seconds() {
        let (run, _sd) = server(false).await;
        let relay = Relay::start(run.addr.port()).await;
        let (mut a, mut b) = (unlocked().await, unlocked().await);
        for t in [&a, &b] {
            t.m.set_voice_liveness(Duration::from_millis(200), Duration::from_millis(800));
        }
        let join_via = async |t: &mut T, name: &str| {
            let p = t.m.prepare_join(&relay.url(), None).await.unwrap();
            let id = t.m.join(p.pending, &run.mint_invite().await.unwrap(), None, name).await.unwrap();
            wait_for(&mut t.rx, 5, online).await;
            id
        };
        let id = join_via(&mut a, "A").await;
        join_via(&mut b, "B").await;
        let ch = voice_channels(&mut a, &run, &id, &["Eins"]).await.remove(0);
        let (io, _au) = audio();
        a.m.voice_join(&id, &ch, io).await.unwrap();
        wait_voice(&mut a.rx, 5, &id, joined).await;
        // Both TCP paths die silently: no error, no close, nothing arrives.
        relay.freeze();
        let t0 = std::time::Instant::now();
        wait_voice(&mut a.rx, 5, &id, |e| *e == VoiceEvent::Interrupted).await;
        assert!(t0.elapsed() < Duration::from_secs(3), "took {:?}", t0.elapsed());
        // A fresh connection, and the session is joined again.
        wait_voice(&mut a.rx, 15, &id, joined).await;
        // Without voice the usual keepalive rule applies: b is still online.
        assert!(none_within(&mut b.rx, 300, offline).await);
        assert_eq!(b.m.state()[0].conn, ConnState::Online);
        run.shutdown().await;
    }

    #[tokio::test]
    async fn joining_voice_on_another_server_leaves_the_first() {
        let (run1, _sd1) = server(false).await;
        let (run2, _sd2) = server(false).await;
        let mut a = unlocked().await;
        let s1 = join(&mut a, &run1, "A").await;
        let c1 = voice_channels(&mut a, &run1, &s1, &["Eins"]).await.remove(0);
        let s2 = join(&mut a, &run2, "A").await;
        let c2 = voice_channels(&mut a, &run2, &s2, &["Zwei"]).await.remove(0);
        let (io1, _au1) = audio();
        a.m.voice_join(&s1, &c1, io1).await.unwrap();
        wait_voice(&mut a.rx, 5, &s1, joined).await;
        let (io2, _au2) = audio();
        a.m.voice_join(&s2, &c2, io2).await.unwrap();
        // The first session's Left is already out when the join resolved.
        let mut left = false;
        while let Ok(e) = a.rx.try_recv() {
            if let ClientEvent::Voice { server_id, ev } = &e {
                assert_ne!(server_id, &s2, "s2 events before its join resolved: {e:?}");
                left |= *ev == VoiceEvent::Left { reason: "left".into() };
            }
        }
        assert!(left, "no Left for the first server");
        assert_eq!(a.m.voice_channel(), Some((s2.clone(), c2.clone())));
        wait_voice(&mut a.rx, 5, &s2, joined).await;
        // The first server took a out of voice.
        let me1 = a.m.state().into_iter().find(|v| v.server_id == s1).unwrap().user_id;
        let t0 = std::time::Instant::now();
        while snapshot_of(&a.m, &s1).voice.iter().any(|v| v.user_id == me1) {
            assert!(t0.elapsed() < Duration::from_secs(5), "still in voice on the first server");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        run1.shutdown().await;
        run2.shutdown().await;
    }

    #[tokio::test]
    async fn locking_ends_voice() {
        let (mut f, _sd) = funk().await;
        let (io, _au) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io).await.unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, joined).await;
        let m = f.a.m.clone();
        tokio::task::spawn_blocking(move || m.lock()).await.unwrap().unwrap();
        let ev = wait_for(&mut f.a.rx, 5, |e| is_voice(e, |v| matches!(v, VoiceEvent::Left { .. })) || matches!(e, ClientEvent::Removed { .. })).await;
        assert!(is_voice(&ev, |v| *v == VoiceEvent::Left { reason: "left".into() }), "Left comes before Removed: {ev:?}");
        assert_eq!(f.a.m.voice_channel(), None);
        assert!(none_within(&mut f.a.rx, 300, |e| matches!(e, ClientEvent::Voice { .. })).await);
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn join_errors_surface_as_codes() {
        let (run, _sd) = crate::test_util::server_with_voice_max(1).await;
        let mut f = funk_with(run, None).await;
        let (io_a, _au_a) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io_a).await.unwrap();
        let (io_b, _au_b) = audio();
        match f.b.m.voice_join(&f.id, &f.chans[0], io_b).await {
            Err(SgError::Server { code, .. }) => assert_eq!(code, "channel-full"),
            other => panic!("{other:?}"),
        }
        let (io_b, _au_b) = audio();
        match f.b.m.voice_join(&f.id, "no-such-channel", io_b).await {
            Err(SgError::Server { code, .. }) => assert_eq!(code, "not-found"),
            other => panic!("{other:?}"),
        }
        assert!(none_within(&mut f.b.rx, 300, |e| matches!(e, ClientEvent::Voice { .. })).await, "no voice events for refused joins");
        assert_eq!(f.b.m.voice_channel(), None);
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn a_refused_join_keeps_the_connection() {
        let (run, _sd) = crate::test_util::server_with_voice_max(1).await;
        let mut f = funk_with(run, None).await;
        let (io_a, _au_a) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io_a).await.unwrap();
        let (io_b, _au_b) = audio();
        assert!(matches!(f.b.m.voice_join(&f.id, &f.chans[0], io_b).await, Err(SgError::Server { .. })));
        // Not in voice: state changes are refused, nothing else changes.
        assert!(f.b.m.voice_set_state(&f.id, true, false).await.is_err());
        assert!(none_within(&mut f.b.rx, 300, |e| is_conn(e, |c| *c != ConnState::Online)).await);
        assert_eq!(f.b.m.state()[0].conn, ConnState::Online);
        assert!(matches!(f.b.m.request(&f.id, ClientMsg::Ping).await, Ok(ServerMsg::Pong { .. })));
        f.a.m.voice_leave(&f.id).await.unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, |e| *e == VoiceEvent::Left { reason: "left".into() }).await;
        let (io_b, _au_b) = audio();
        f.b.m.voice_join(&f.id, &f.chans[0], io_b).await.unwrap();
        wait_voice(&mut f.b.rx, 5, &f.id, joined).await;
        f.b.m.voice_set_state(&f.id, true, false).await.unwrap();
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn voice_events_come_after_the_join_resolves() {
        let (mut f, _sd) = funk().await;
        let (io, _au) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io).await.unwrap();
        // Nothing of the session was emitted while the call was in flight.
        while let Ok(e) = f.a.rx.try_recv() {
            assert!(!matches!(e, ClientEvent::Voice { .. }), "voice event before the join resolved: {e:?}");
        }
        let first = wait_for(&mut f.a.rx, 5, |e| matches!(e, ClientEvent::Voice { .. })).await;
        assert!(is_voice(&first, joined), "Joined comes first: {first:?}");
        let next = wait_for(&mut f.a.rx, 5, |e| matches!(e, ClientEvent::Voice { .. })).await;
        assert!(is_voice(&next, |v| matches!(v, VoiceEvent::Transport { .. })), "then Transport: {next:?}");
        // Switching channels: the old session's Left is out before the new join resolves.
        let (io, _au) = audio();
        f.a.m.voice_join(&f.id, &f.chans[1], io).await.unwrap();
        let mut saw_left = false;
        while let Ok(e) = f.a.rx.try_recv() {
            if let ClientEvent::Voice { ev, .. } = e {
                assert_eq!(ev, VoiceEvent::Left { reason: "left".into() });
                saw_left = true;
            }
        }
        assert!(saw_left);
        wait_voice(&mut f.a.rx, 5, &f.id, joined).await;
        assert_eq!(f.a.m.voice_channel(), Some((f.id.clone(), f.chans[1].clone())));
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn superseded_ends_voice_with_its_reason() {
        let (mut f, _sd) = funk().await;
        let (io, _au) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io).await.unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, joined).await;
        let exp = tempfile::tempdir().unwrap();
        let path = exp.path().join("me.vault");
        f.a.m.export(&path, "x", Some(&f.id)).unwrap();
        let c = unlocked().await;
        c.m.import(&path, "x", false).unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, |e| *e == VoiceEvent::Left { reason: "superseded".into() }).await;
        wait_for(&mut f.a.rx, 5, |e| is_conn(e, |c| *c == ConnState::Stopped { code: "superseded".into() })).await;
        assert_eq!(f.a.m.voice_channel(), None);
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn stray_voice_messages_without_a_session_are_ignored() {
        let t = unlocked().await;
        let (tx, mut events) = mpsc::unbounded_channel();
        let sink: Sink = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        let shared = Shared {
            server_id: "sid".into(),
            view: Mutex::new(ServerView {
                server_id: "sid".into(),
                url: "ws://127.0.0.1:1/ws".into(),
                cert_sha256: None,
                server_name: "S".into(),
                user_id: "u".into(),
                conn: ConnState::Online,
                snapshot: None,
                saved: true,
            }),
            removed: AtomicBool::new(false),
            sink,
            mgr: Arc::downgrade(&t.m.inner),
            throttled_retry: THROTTLED_RETRY,
            key_warned: Mutex::new(HashSet::new()),
            member_keys: Mutex::new(HashMap::new()),
            voice_reprobe: crate::voice::driver::REPROBE_EVERY,
            voice_liveness: (VOICE_PING_EVERY, VOICE_SILENCE_DROP),
        };
        use singularity_protocol::{VoicePeerInfo, VoiceSecretInfo, VoiceSession};
        let session = VoiceSession { sid: "00112233aabbccdd".into(), key_c2s: B64.encode([1u8; 32]), key_s2c: B64.encode([2u8; 32]), udp_port: 1, index: 1 };
        let secret = VoiceSecretInfo { epoch: 1, secret: B64.encode([3u8; 32]) };
        let peer = VoicePeerInfo { user_id: "p".into(), index: 2, sid: "0011223344556677".into(), kem_pub: "k".into(), kem_sig: "s".into() };
        let stray = [
            ServerMsg::VoiceJoined { req: 1, channel_id: "c".into(), session, peers: vec![peer.clone()], secret: Some(secret.clone()) },
            ServerMsg::VoicePeerJoined { peer },
            ServerMsg::VoicePeerLeft { user_id: "p".into() },
            ServerMsg::VoiceSecret { secret },
            ServerMsg::VoiceKey { from: "p".into(), slot: 0, epoch: 1, kem: None, wrapped: "w".into(), sig: "s".into() },
            ServerMsg::VoiceKeyRequested { by: "p".into(), slot: 0 },
            ServerMsg::VoiceModeChanged { channel_id: "c".into(), e2e: true, by: "p".into() },
            ServerMsg::VoiceEnded { reason: "superseded".into() },
        ];
        let mut voice = Voice::None;
        let mut waiters = HashMap::new();
        let mut outbox = Vec::new();
        for m in stray {
            assert!(voice_message(&m, &mut voice, &shared, &mut outbox), "{m:?} must not reach the UI");
        }
        // Ordinary messages still pass, and nothing ended the connection.
        let plain = ServerMsg::Presence { user_id: "p".into(), online: true };
        assert!(!voice_message(&plain, &mut voice, &shared, &mut outbox));
        assert!(outbox.is_empty());
        assert!(on_message(plain, &mut waiters, &shared).is_none());
        let got: Vec<ClientEvent> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        assert_eq!(got.len(), 1, "only the Presence delta: {got:?}");
        assert!(matches!(&got[0], ClientEvent::Delta { msg: ServerMsg::Presence { .. }, .. }));
        assert!(matches!(voice, Voice::None));
    }

    /// A task-less `Shared` on `t`'s manager, with its own event stream.
    fn bare_shared(t: &T) -> (Shared, Rx) {
        let (tx, events) = mpsc::unbounded_channel();
        let sink: Sink = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        let channel = singularity_protocol::Channel {
            id: "ch".into(),
            category_id: "cat".into(),
            kind: ChannelKind::Voice,
            name: "Funk".into(),
            position: 0,
            e2e: false,
            restricted: false,
        };
        let snapshot = Snapshot {
            onboarding: singularity_protocol::OnboardingInfo { questions_rev: 0, has_questions: false, rules_version: None, start_channel: None },
            server_id: "sid".into(),
            server_name: "S".into(),
            me: "u".into(),
            categories: vec![],
            channels: vec![channel],
            roles: vec![],
            members: vec![],
            voice: vec![],
            whisper_blocks: vec![],
            text_heads: vec![],
            mentions: vec![],
            gif_key: None,
            password_set: false,
            consent_due: None,
        };
        let shared = Shared {
            server_id: "sid".into(),
            view: Mutex::new(ServerView {
                server_id: "sid".into(),
                url: "ws://127.0.0.1:1/ws".into(),
                cert_sha256: None,
                server_name: "S".into(),
                user_id: "u".into(),
                conn: ConnState::Online,
                snapshot: Some(snapshot),
                saved: true,
            }),
            removed: AtomicBool::new(false),
            sink,
            mgr: Arc::downgrade(&t.m.inner),
            throttled_retry: THROTTLED_RETRY,
            key_warned: Mutex::new(HashSet::new()),
            member_keys: Mutex::new(HashMap::new()),
            voice_reprobe: crate::voice::driver::REPROBE_EVERY,
            voice_liveness: (VOICE_PING_EVERY, VOICE_SILENCE_DROP),
        };
        (shared, events)
    }

    #[tokio::test]
    async fn a_replaced_snapshot_takes_the_place_of_the_stored_one() {
        use singularity_protocol::{Category, Member};
        let t = unlocked().await;
        let (shared, mut events) = bare_shared(&t);
        let member = |id: &Identity| Member {
            user_id: "kira".into(),
            name: "Kira".into(),
            sign_pub: B64.encode(id.sign_pub()),
            kem_pub: B64.encode(id.kem_pub()),
            online: true,
            roles: vec![],
            server_muted: false,
            pending: false,
        };
        let kira = Identity::generate();
        shared.apply(ServerMsg::MemberUpserted { member: member(&kira) });
        let _ = events.try_recv();
        let mut next = lock(&shared.view).snapshot.clone().unwrap();
        next.channels.clear();
        next.categories = vec![Category { id: "new".into(), name: "Neu".into(), position: 0, restricted: false }];
        // Kira with swapped keys, and a server name that does not pass.
        next.members = vec![member(&Identity::generate())];
        next.server_name = "a\nb".into();
        for _ in 0..2 {
            shared.apply(ServerMsg::Snapshot { snapshot: next.clone() });
            let ev = events.try_recv().unwrap();
            let ClientEvent::View { view } = ev else { panic!("{ev:?}") };
            let stored = view.snapshot.clone().unwrap();
            assert!(stored.channels.is_empty());
            assert_eq!(stored.categories, next.categories);
            assert_eq!(stored.members, vec![member(&kira)], "a member's keys never change within a connection");
            assert_eq!((stored.server_name.as_str(), view.server_name.as_str()), ("127.0.0.1", "127.0.0.1"));
            assert_eq!(view.conn, ConnState::Online);
            assert!(events.try_recv().is_err(), "one view and no delta");
        }
        assert_eq!(sign_pub_in(&shared, "kira"), Some(kira.sign_pub()));
    }

    #[tokio::test]
    async fn a_known_members_keys_never_change_within_a_connection() {
        use crate::voice::core::{Out, VoiceCore};
        use singularity_protocol::voice::kem_sig_payload;
        use singularity_protocol::{Member, VoicePeerInfo, VoiceSession};
        let t = unlocked().await;
        let (shared, mut events) = bare_shared(&t);
        let kira = Identity::generate();
        let member = |id: &Identity, name: &str| Member {
            user_id: "kira".into(),
            name: name.into(),
            sign_pub: B64.encode(id.sign_pub()),
            kem_pub: B64.encode(id.kem_pub()),
            online: true,
            roles: vec![],
            server_muted: false,
            pending: false,
        };
        shared.apply(ServerMsg::MemberUpserted { member: member(&kira, "Kira") });
        // The server swaps her identity keys under her name.
        let fake = Identity::generate();
        shared.apply(ServerMsg::MemberUpserted { member: member(&fake, "Kira R.") });
        let stored = lock(&shared.view).snapshot.as_ref().unwrap().members.iter().find(|m| m.user_id == "kira").cloned().unwrap();
        assert_eq!(stored, Member { name: "Kira R.".into(), ..member(&kira, "Kira") }, "the name changes, the keys do not");
        let deltas: Vec<ClientEvent> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        assert!(matches!(&deltas[1], ClientEvent::Delta { msg: ServerMsg::MemberUpserted { member }, .. } if member.sign_pub == stored.sign_pub && member.kem_pub == stored.kem_pub), "{deltas:?}");
        assert_eq!(sign_pub_in(&shared, "kira"), Some(kira.sign_pub()));
        // A voice session signed with the swapped key gets no keys of mine;
        // her genuine one does.
        let channel = singularity_protocol::Channel { e2e: true, ..lock(&shared.view).snapshot.as_ref().unwrap().channels[0].clone() };
        let me = Identity::generate();
        let now = std::time::Instant::now();
        let (mut core, join) = VoiceCore::start(&me, "u".into(), &channel, now);
        let ClientMsg::VoiceJoin { sid, .. } = join else { panic!() };
        let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let sign_pub_of = |u: &str| sign_pub_in(&shared, u);
        core.on_joined(&me, &session, &[], None, &sign_pub_of, now);
        let announce = |id: &Identity, sid: [u8; 8]| {
            let kem = crate::kem::SessionKem::generate().public();
            let sig = id.sign(&kem_sig_payload(&channel.id, &sid, &kem));
            ServerMsg::VoicePeerJoined {
                peer: VoicePeerInfo { user_id: "kira".into(), index: 2, sid: hex::encode(sid), kem_pub: B64.encode(&kem), kem_sig: B64.encode(sig) },
            }
        };
        let keys_to_kira = |out: &[Out]| out.iter().any(|o| matches!(o, Out::Control(ClientMsg::VoiceKeys { keys }) if keys.iter().any(|k| k.to == "kira")));
        let out = core.on_server(&me, &announce(&fake, [1; 8]), &sign_pub_of, now);
        assert!(!keys_to_kira(&out), "a key went to the swapped identity");
        assert!(out.contains(&Out::Event(VoiceEvent::KeyMissing { user_id: "kira".into(), missing: true })), "{out:?}");
        let out = core.on_server(&me, &announce(&kira, [2; 8]), &sign_pub_of, now);
        assert!(keys_to_kira(&out), "her genuine session is keyed: {out:?}");
    }

    #[tokio::test]
    async fn a_member_left_and_reupserted_keeps_the_first_keys() {
        use crate::voice::core::{Out, VoiceCore};
        use singularity_protocol::voice::kem_sig_payload;
        use singularity_protocol::{Member, VoicePeerInfo, VoiceSession};
        let t = unlocked().await;
        let (shared, mut events) = bare_shared(&t);
        let kira = Identity::generate();
        let member = |user: &str, id: &Identity, name: &str| Member {
            user_id: user.into(),
            name: name.into(),
            sign_pub: B64.encode(id.sign_pub()),
            kem_pub: B64.encode(id.kem_pub()),
            online: true,
            roles: vec![],
            server_muted: false,
            pending: false,
        };
        // Kira comes with the Welcome snapshot.
        let mut welcome = lock(&shared.view).snapshot.clone().unwrap();
        let bob = Identity::generate();
        welcome.members.push(member("kira", &kira, "Kira"));
        welcome.members.push(member("bob", &bob, "Bob"));
        shared.online(welcome, "S");
        let channel = singularity_protocol::Channel { e2e: true, ..lock(&shared.view).snapshot.as_ref().unwrap().channels[0].clone() };
        let me = Identity::generate();
        let mut now = std::time::Instant::now();
        let (mut core, join) = VoiceCore::start(&me, "u".into(), &channel, now);
        let ClientMsg::VoiceJoin { sid, .. } = join else { panic!() };
        let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let sign_pub_of = |u: &str| sign_pub_in(&shared, u);
        core.on_joined(&me, &session, &[], None, &sign_pub_of, now);
        let announce = |user: &str, id: &Identity, index: u16, sid: [u8; 8]| {
            let kem = crate::kem::SessionKem::generate().public();
            let sig = id.sign(&kem_sig_payload(&channel.id, &sid, &kem));
            ServerMsg::VoicePeerJoined {
                peer: VoicePeerInfo { user_id: user.into(), index, sid: hex::encode(sid), kem_pub: B64.encode(&kem), kem_sig: B64.encode(sig) },
            }
        };
        let keys_to = |out: &[Out], user: &str| out.iter().any(|o| matches!(o, Out::Control(ClientMsg::VoiceKeys { keys }) if keys.iter().any(|k| k.to == user)));
        let out = core.on_server(&me, &announce("kira", &kira, 2, [2; 8]), &sign_pub_of, now);
        assert!(keys_to(&out, "kira"), "her genuine session is keyed: {out:?}");
        let out = core.on_server(&me, &announce("bob", &bob, 3, [4; 8]), &sign_pub_of, now);
        assert!(keys_to(&out, "bob"), "{out:?}");
        // The bypass: drop her from the member list, re-add her with the
        // server's keys, announce a session signed with them.
        let left = ServerMsg::MemberLeft { user_id: "kira".into() };
        let out = core.on_server(&me, &left, &sign_pub_of, now);
        assert!(out.contains(&Out::Event(VoiceEvent::Peer { user_id: "kira".into(), on: false })), "the leave ends her session: {out:?}");
        shared.apply(left);
        let fake = Identity::generate();
        shared.apply(ServerMsg::MemberUpserted { member: member("kira", &fake, "Kira") });
        let stored = lock(&shared.view).snapshot.as_ref().unwrap().members.iter().find(|m| m.user_id == "kira").cloned().unwrap();
        assert_eq!(stored, member("kira", &kira, "Kira"), "the first keys stay");
        assert_eq!(sign_pub_in(&shared, "kira"), Some(kira.sign_pub()));
        let deltas: Vec<ClientEvent> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        assert!(
            deltas.iter().any(|d| matches!(d, ClientEvent::Delta { msg: ServerMsg::MemberUpserted { member }, .. } if member.sign_pub == stored.sign_pub)),
            "{deltas:?}"
        );
        let mut out = core.on_server(&me, &announce("kira", &fake, 2, [3; 8]), &sign_pub_of, now);
        assert!(out.contains(&Out::Event(VoiceEvent::KeyMissing { user_id: "kira".into(), missing: true })), "{out:?}");
        // The fresh rotation after her leave follows: Bob gets it, the fake session does not.
        now += Duration::from_secs(3);
        out.extend(core.tick(&me, now));
        assert!(keys_to(&out, "bob"), "a rotation: {out:?}");
        assert!(!keys_to(&out, "kira"), "a key went to the server's identity: {out:?}");
        // A brand-new user id is still taken at first sight; a known member's name still changes.
        let nova = Identity::generate();
        shared.apply(ServerMsg::MemberUpserted { member: member("nova", &nova, "Nova") });
        assert_eq!(sign_pub_in(&shared, "nova"), Some(nova.sign_pub()));
        shared.apply(ServerMsg::MemberUpserted { member: member("kira", &fake, "Kira R.") });
        let stored = lock(&shared.view).snapshot.as_ref().unwrap().members.iter().find(|m| m.user_id == "kira").cloned().unwrap();
        assert_eq!(stored, member("kira", &kira, "Kira R."));
    }

    /// A session of `shared`'s channel "ch" whose `VoiceJoin` (request 5)
    /// waits for its reply; and the `VoiceJoined` that accepts it.
    fn pending_session(caller: Option<JoinReply>, state: VoiceState) -> (Voice, ServerMsg) {
        let channel = singularity_protocol::Channel {
            id: "ch".into(),
            category_id: "cat".into(),
            kind: ChannelKind::Voice,
            name: "Funk".into(),
            position: 0,
            e2e: false,
            restricted: false,
        };
        let (io, _au) = audio();
        let (driver, _join) = VoiceDriver::start(Identity::generate(), "u".into(), &channel, "ws://127.0.0.1:1/ws", io);
        let session = singularity_protocol::VoiceSession {
            sid: hex::encode(driver.sid().unwrap()),
            key_c2s: B64.encode([1u8; 32]),
            key_s2c: B64.encode([2u8; 32]),
            udp_port: 9,
            index: 1,
        };
        let joined = ServerMsg::VoiceJoined { req: 5, channel_id: "ch".into(), session, peers: vec![], secret: None };
        let voice = Voice::Active(Box::new(ActiveVoice { driver, channel_id: "ch".into(), join: Some((5, caller)), hold: None, state, mode: None, whisper: WhisperMemo::default() }));
        (voice, joined)
    }

    #[tokio::test]
    async fn an_old_sessions_messages_do_not_touch_the_pending_join() {
        let t = unlocked().await;
        let (shared, _events) = bare_shared(&t);
        let (reply, mut res) = oneshot::channel();
        let (mut voice, joined) = pending_session(Some(reply), (false, false));
        let mut outbox = Vec::new();
        // Queued by the server before it read our VoiceLeave + VoiceJoin.
        let stale = [
            ServerMsg::VoiceEnded { reason: "channel-deleted".into() },
            ServerMsg::VoicePeerLeft { user_id: "p".into() },
            ServerMsg::VoiceSecret { secret: singularity_protocol::VoiceSecretInfo { epoch: 9, secret: B64.encode([3u8; 32]) } },
            ServerMsg::VoiceKeyRequested { by: "p".into(), slot: 0 },
        ];
        for m in &stale {
            assert!(voice_message(m, &mut voice, &shared, &mut outbox), "{m:?}");
            assert!(matches!(&voice, Voice::Active(a) if a.join.is_some()), "the pending join survives {m:?}");
        }
        assert!(res.try_recv().is_err(), "the caller has no answer yet");
        assert!(voice_message(&joined, &mut voice, &shared, &mut outbox));
        assert!(matches!(res.try_recv(), Ok(Ok(_))), "the join succeeds");
        assert!(matches!(&voice, Voice::Active(a) if a.join.is_none() && a.driver.joined()), "and the session is live");
        assert_eq!(t.m.voice_channel(), Some(("sid".into(), "ch".into())));
        assert!(outbox.is_empty());
    }

    #[tokio::test]
    async fn a_join_whose_caller_is_gone_leaves_again() {
        let t = unlocked().await;
        let (shared, mut events) = bare_shared(&t);
        let (reply, res) = oneshot::channel();
        drop(res);
        let (mut voice, joined) = pending_session(Some(reply), (true, false));
        let mut outbox = Vec::new();
        assert!(voice_message(&joined, &mut voice, &shared, &mut outbox));
        assert!(matches!(voice, Voice::None), "no zombie session");
        assert_eq!(outbox, vec![ClientMsg::VoiceLeave]);
        assert_eq!(t.m.voice_channel(), None);
        assert!(events.try_recv().is_err(), "nothing shown for a join nobody waits for");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_caller_is_answered_only_after_the_record_is_set() {
        let t = unlocked().await;
        let (shared, _events) = bare_shared(&t);
        let (reply, mut res) = oneshot::channel();
        let (mut voice, joined) = pending_session(Some(reply), (false, false));
        let rt = tokio::runtime::Handle::current();
        // While the record cannot be written, the caller must not have its `Ok`.
        let record = lock(&t.m.inner.voice);
        std::thread::scope(|s| {
            let worker = s.spawn(|| {
                let _rt = rt.enter();
                voice_message(&joined, &mut voice, &shared, &mut Vec::new())
            });
            std::thread::sleep(Duration::from_millis(300));
            assert!(res.try_recv().is_err(), "the caller was answered before the voice record was set");
            drop(record);
            assert!(worker.join().unwrap());
        });
        assert!(matches!(res.try_recv(), Ok(Ok(_))), "the join succeeds");
        assert_eq!(t.m.voice_channel(), Some(("sid".into(), "ch".into())));
    }

    #[tokio::test]
    async fn a_rejoin_sends_the_kept_mute_state() {
        let t = unlocked().await;
        let (shared, _events) = bare_shared(&t);
        let (mut voice, joined) = pending_session(None, (true, true));
        let mut outbox = Vec::new();
        assert!(voice_message(&joined, &mut voice, &shared, &mut outbox));
        assert_eq!(outbox, vec![ClientMsg::VoiceSetState { muted: true, deafened: true }]);
        // Without a state there is nothing to send.
        let (mut voice, joined) = pending_session(None, (false, false));
        let mut outbox = Vec::new();
        voice_message(&joined, &mut voice, &shared, &mut outbox);
        assert!(outbox.is_empty());
    }

    #[tokio::test]
    async fn an_unexpected_join_reply_ends_the_session_and_leaves() {
        let t = unlocked().await;
        let (shared, mut events) = bare_shared(&t);
        let wrong = |joined: ServerMsg| {
            let ServerMsg::VoiceJoined { req, channel_id, mut session, peers, secret } = joined else { panic!() };
            session.sid = "0000000000000000".into();
            ServerMsg::VoiceJoined { req, channel_id, session, peers, secret }
        };
        // The automatic rejoin: the record of the interrupted session is set.
        shared.set_voice("ch");
        let (mut voice, joined) = pending_session(None, (false, false));
        let mut outbox = Vec::new();
        assert!(voice_message(&wrong(joined), &mut voice, &shared, &mut outbox));
        assert!(matches!(voice, Voice::None));
        assert_eq!(outbox, vec![ClientMsg::VoiceLeave], "the server's session is left");
        assert!(matches!(events.try_recv(), Ok(ClientEvent::Voice { ev: VoiceEvent::Left { .. }, .. })), "the UI's session ends");
        assert_eq!(t.m.voice_channel(), None);
        // A join a caller waits for: refused, and left the same way.
        let (reply, mut res) = oneshot::channel();
        let (mut voice, joined) = pending_session(Some(reply), (false, false));
        let mut outbox = Vec::new();
        assert!(voice_message(&wrong(joined), &mut voice, &shared, &mut outbox));
        assert_eq!(outbox, vec![ClientMsg::VoiceLeave]);
        assert!(matches!(res.try_recv(), Ok(Err(_))));
        assert!(events.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_secret_for_an_e2e_join_is_refused_and_left() {
        let t = unlocked().await;
        let (shared, _events) = bare_shared(&t);
        let channel = singularity_protocol::Channel { e2e: true, ..lock(&shared.view).snapshot.as_ref().unwrap().channels[0].clone() };
        let (io, _au) = audio();
        let (driver, _join) = VoiceDriver::start(Identity::generate(), "u".into(), &channel, "ws://127.0.0.1:1/ws", io);
        let session = singularity_protocol::VoiceSession {
            sid: hex::encode(driver.sid().unwrap()),
            key_c2s: B64.encode([1u8; 32]),
            key_s2c: B64.encode([2u8; 32]),
            udp_port: 9,
            index: 1,
        };
        let secret = singularity_protocol::VoiceSecretInfo { epoch: 1, secret: B64.encode([3u8; 32]) };
        let joined = ServerMsg::VoiceJoined { req: 5, channel_id: "ch".into(), session, peers: vec![], secret: Some(secret) };
        let (reply, mut res) = oneshot::channel();
        let mut voice = Voice::Active(Box::new(ActiveVoice { driver, channel_id: "ch".into(), join: Some((5, Some(reply))), hold: None, state: (false, false), mode: None, whisper: WhisperMemo::default() }));
        let mut outbox = Vec::new();
        assert!(voice_message(&joined, &mut voice, &shared, &mut outbox));
        assert!(matches!(voice, Voice::None));
        assert_eq!(outbox, vec![ClientMsg::VoiceLeave]);
        assert!(matches!(res.try_recv(), Ok(Err(SgError::Server { code, .. })) if code == "mode-changed"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_session_is_usable_as_soon_as_the_join_returns() {
        let (f, _sd) = funk().await;
        for i in 0..8 {
            let (io, _au) = audio();
            f.a.m.voice_join(&f.id, &f.chans[i % 2], io).await.unwrap();
            assert_eq!(f.a.m.voice_channel(), Some((f.id.clone(), f.chans[i % 2].clone())), "round {i}");
            f.a.m.voice_set_state(&f.id, true, false).await.unwrap_or_else(|e| panic!("round {i}: {e:?}"));
        }
        f.a.m.voice_leave(&f.id).await.unwrap();
        f.run.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sink_may_read_the_voice_record() {
        let (run, _sd) = server(false).await;
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let me: Arc<std::sync::OnceLock<Manager>> = Arc::default();
        let me2 = me.clone();
        let sink: Sink = Arc::new(move |e| {
            if let (ClientEvent::Voice { .. }, Some(m)) = (&e, me2.get()) {
                let _ = m.voice_channel();
            }
            let _ = tx.send(e);
        });
        let m = Manager::new_with(dir.path().to_path_buf(), Arc::new(MemKeystore::new(true)), sink, PENDING_TTL);
        let _ = me.set(m.clone());
        m.vault_create("pw", false).await.unwrap();
        let mut t = T { m, rx, ks: Arc::new(MemKeystore::new(true)), dir };
        let id = join(&mut t, &run, "A").await;
        let ch = voice_channels(&mut t, &run, &id, &["Eins"]).await.remove(0);
        let run_it = async {
            let (io, _au) = audio();
            t.m.voice_join(&id, &ch, io).await.unwrap();
            wait_voice(&mut t.rx, 5, &id, joined).await;
            t.m.voice_leave(&id).await.unwrap();
            wait_voice(&mut t.rx, 5, &id, |e| matches!(e, VoiceEvent::Left { .. })).await;
        };
        tokio::time::timeout(Duration::from_secs(15), run_it).await.expect("deadlock: a sink reading the voice record");
        run.shutdown().await;
    }

    // ------------------------------------------------- whisper, commander

    use crate::voice::TargetRecipient;
    use singularity_protocol::WhisperKind;

    fn list(slot: u8, channels: &[&str], users: &[&str]) -> WhisperList {
        WhisperList { slot, channels: channels.iter().map(|s| s.to_string()).collect(), users: users.iter().map(|s| s.to_string()).collect() }
    }

    /// A captured frame for a whisper slot.
    fn opus_to(slot: u8) -> Bytes {
        let mut v = vec![slot];
        v.extend_from_slice(&[8u8; 60]);
        Bytes::from(v)
    }

    /// Waits for a `Target` event of `slot` whose released recipients are exactly `want`.
    async fn wait_target(rx: &mut Rx, server_id: &str, slot: u8, want: &[&str]) -> Vec<TargetRecipient> {
        let ev = wait_voice(rx, 10, server_id, |e| match e {
            VoiceEvent::Target { slot: s, recipients, .. } if *s == slot => {
                let mut got: Vec<&str> = recipients.iter().filter(|r| r.held.is_none()).map(|r| r.user_id.as_str()).collect();
                got.sort_unstable();
                let mut want = want.to_vec();
                want.sort_unstable();
                got == want
            }
            _ => false,
        })
        .await;
        match ev {
            VoiceEvent::Target { recipients, .. } => recipients,
            _ => unreachable!(),
        }
    }

    fn is_target(slot: u8) -> impl Fn(&ClientEvent) -> bool {
        move |e| is_voice(e, |v| matches!(v, VoiceEvent::Target { slot: s, .. } if *s == slot))
    }

    /// `from` whispers on `slot` every 20 ms until `to` played `n` frames of it.
    async fn hear_whisper(from: &Audio, slot: u8, to: &mut Audio, from_id: &str, n: usize) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        let mut got = 0;
        while got < n {
            tokio::select! {
                _ = tick.tick() => {
                    assert!(tokio::time::Instant::now() < deadline, "heard {got} of {n} whisper frames");
                    from.opus_tx.send(opus_to(slot)).unwrap();
                }
                p = to.played.recv() => {
                    let (u, o) = p.unwrap();
                    if u == from_id && !o.is_empty() {
                        got += 1;
                    }
                }
            }
        }
    }

    /// A in the first voice channel, B in the second, both joined.
    async fn two_channels(f: &mut Funk) -> (Audio, Audio) {
        let (io_a, au_a) = audio();
        let (io_b, au_b) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io_a).await.unwrap();
        f.b.m.voice_join(&f.id, &f.chans[1], io_b).await.unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, joined).await;
        wait_voice(&mut f.b.rx, 5, &f.id, joined).await;
        (au_a, au_b)
    }

    fn next_rev() -> u64 {
        static REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        REV.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The fingerprint `m` sees for `user` on its first server.
    fn fp_of(m: &Manager, user: &str) -> String {
        let state = m.state();
        let x = state[0].snapshot.as_ref().unwrap().members.iter().find(|x| x.user_id == user).unwrap().clone();
        member_fingerprint(&B64.decode(&x.sign_pub).unwrap(), &B64.decode(&x.kem_pub).unwrap())
    }

    impl Manager {
        /// Lists without any expected fingerprint, as a new hand-over.
        async fn voice_set_lists(&self, server_id: &str, lists: Vec<WhisperList>) -> Result<(), SgError> {
            self.voice_set_trust(server_id, TrustSpec { rev: next_rev(), lists, expected: Vec::new() }).await.map(|_| ())
        }
    }

    #[test]
    fn whisper_memo_names_the_changed_slots() {
        let mut memo = WhisperMemo::default();
        assert_eq!(memo.set(vec![list(1, &[], &["b"]), list(3, &["h"], &[])], None).unwrap(), vec![1, 3]);
        // The same again changes nothing; one slot changed, one dropped, one new.
        assert!(memo.set(vec![list(3, &["h"], &[]), list(1, &[], &["b"])], None).unwrap().is_empty());
        assert_eq!(memo.set(vec![list(1, &[], &["c"]), list(8, &[], &["b"])], None).unwrap(), vec![1, 3, 8]);
        // An empty list is no list.
        assert_eq!(memo.set(vec![list(1, &[], &["c"]), list(8, &[], &[])], None).unwrap(), vec![8]);
        assert_eq!(memo.lists.keys().copied().collect::<Vec<_>>(), vec![1]);
        // A bad slot or a slot named twice changes nothing.
        for bad in [vec![list(0, &[], &["b"])], vec![list(9, &[], &["b"])], vec![list(2, &[], &["b"]), list(2, &[], &["c"])]] {
            assert!(memo.set(bad, None).is_err());
        }
        assert_eq!(memo.lists.keys().copied().collect::<Vec<_>>(), vec![1]);
    }

    #[tokio::test]
    async fn a_whisper_crosses_channels_and_the_server_cannot_open_it() {
        let (mut f, _sd) = funk().await;
        let hooks = f.run.voice_hooks();
        let (au_a, mut au_b) = two_channels(&mut f).await;
        assert!(matches!(f.a.m.voice_set_lists("nope", vec![]).await, Err(SgError::VoiceBusy)));
        f.a.m.voice_set_lists(&f.id, vec![list(1, &[], &[&f.b_id])]).await.unwrap();
        let target = wait_target(&mut f.a.rx, &f.id, 1, &[&f.b_id]).await;
        assert_eq!(target, vec![TargetRecipient { user_id: f.b_id.clone(), kind: WhisperKind::Direct, held: None }]);
        // Both sit in standard channels; the whisper still gets through,
        // and the listener is told who whispers and how.
        hooks.take_frames();
        hear_whisper(&au_a, 1, &mut au_b, &f.a_id, 5).await;
        wait_voice(&mut f.b.rx, 5, &f.id, |e| *e == VoiceEvent::Whisper { user_id: f.a_id.clone(), kind: WhisperKind::Direct, on: true }).await;
        // What the server routed is an end-to-end frame of slot 1 that
        // none of the secrets it ever issued opens.
        let tapped: Vec<_> = hooks.take_frames().into_iter().filter(|t| t.speaker == f.a_id).collect();
        assert!(!tapped.is_empty());
        let sid = hooks.joins().into_iter().rev().find(|(u, _)| *u == f.a_id).unwrap().1;
        let secrets = hooks.secrets();
        assert!(secrets.len() >= 2, "each standard channel has a server secret");
        for t in &tapped {
            assert_eq!(t.slot, 1);
            let inner = singularity_protocol::voice::parse_inner(&t.inner).unwrap();
            assert!(inner.e2e);
            for (channel, epoch, secret) in &secrets {
                assert!(!crate::voice::keys::secret_opens_whisper(secret, *epoch, channel, &f.a_id, &sid, 1, &inner), "a server secret opened a whisper");
            }
        }
        // A's own channel heard nothing of it, and a slot without a list sends nothing.
        hooks.take_frames();
        for _ in 0..5 {
            au_a.opus_tx.send(opus_to(2)).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(hooks.take_frames().is_empty());
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn only_changed_lists_are_sent() {
        let (mut f, _sd) = funk().await;
        let (_au_a, _au_b) = two_channels(&mut f).await;
        f.a.m.voice_set_lists(&f.id, vec![list(1, &[], &[&f.b_id]), list(2, &[&f.chans[1]], &[])]).await.unwrap();
        wait_target(&mut f.a.rx, &f.id, 1, &[&f.b_id]).await;
        // Until the channel list shows B there, the announcement holds it back; then it is released.
        wait_target(&mut f.a.rx, &f.id, 2, &[&f.b_id]).await;
        while !none_within(&mut f.a.rx, 300, |e| is_target(1)(e) || is_target(2)(e)).await {}
        // Slot 1 unchanged, slot 2 changed: one answer, for slot 2 only.
        f.a.m.voice_set_lists(&f.id, vec![list(1, &[], &[&f.b_id]), list(2, &[], &[&f.b_id])]).await.unwrap();
        let mut seen = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_millis(800);
        while let Ok(Some(e)) = tokio::time::timeout_at(deadline, f.a.rx.recv()).await {
            if let ClientEvent::Voice { ev: VoiceEvent::Target { slot, .. }, .. } = e {
                seen.push(slot);
            }
        }
        assert!(!seen.is_empty() && seen.iter().all(|s| *s == 2), "{seen:?}");
        // A slot that is no longer named is deleted on the server too.
        f.a.m.voice_set_lists(&f.id, vec![list(1, &[], &[&f.b_id])]).await.unwrap();
        let gone = wait_voice(&mut f.a.rx, 5, &f.id, |e| matches!(e, VoiceEvent::Target { slot: 2, recipients, .. } if recipients.is_empty())).await;
        assert!(matches!(gone, VoiceEvent::Target { .. }));
        assert!(f.run.voice_hooks().joins().len() >= 2);
        // Without a voice session there is nothing to set lists on.
        f.a.m.voice_leave(&f.id).await.unwrap();
        assert!(matches!(f.a.m.voice_set_lists(&f.id, vec![]).await, Err(SgError::NotInVoice)));
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn a_limit_answer_is_retried_once() {
        let (mut f, _sd) = funk().await;
        let (_au_a, _au_b) = two_channels(&mut f).await;
        // Eight list changes use up the server's burst.
        let eight: Vec<WhisperList> = (1..=8).map(|s| list(s, &[], &["nobody"])).collect();
        f.a.m.voice_set_lists(&f.id, eight.clone()).await.unwrap();
        for slot in 1..=8 {
            wait_voice(&mut f.a.rx, 5, &f.id, |e| matches!(e, VoiceEvent::Target { slot: s, .. } if *s == slot)).await;
        }
        // The ninth is refused with `limit`; the caller is not bothered,
        // and the newest list of that slot goes out again by itself.
        let mut ninth = eight;
        ninth[0] = list(1, &[], &[&f.b_id]);
        let t0 = std::time::Instant::now();
        f.a.m.voice_set_lists(&f.id, ninth).await.unwrap();
        wait_target(&mut f.a.rx, &f.id, 1, &[&f.b_id]).await;
        assert!(t0.elapsed() >= LIST_RETRY_AFTER - Duration::from_millis(200), "it took the retry: {:?}", t0.elapsed());
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn rejoin_announces_targets_again() {
        let port = free_port();
        let sd = tempfile::tempdir().unwrap();
        let run = server_at(sd.path(), port, false).await;
        let mut f = funk_with(run, None).await;
        let (au_a, mut au_b) = two_channels(&mut f).await;
        f.a.m.voice_set_lists(&f.id, vec![list(1, &[], &[&f.b_id])]).await.unwrap();
        wait_target(&mut f.a.rx, &f.id, 1, &[&f.b_id]).await;
        hear_whisper(&au_a, 1, &mut au_b, &f.a_id, 3).await;
        // A takes the commander status of its channel (it is the owner).
        f.a.m.voice_commander(&f.id, &f.a_id, true).await.unwrap();
        wait_for(&mut f.a.rx, 5, |_| f.a.m.state()[0].snapshot.as_ref().is_some_and(|s| s.voice.iter().any(|v| v.user_id == f.a_id && v.commander))).await;
        // The server restarts: nobody is in voice there, no list, no commander.
        f.run.shutdown().await;
        wait_voice(&mut f.a.rx, 5, &f.id, |e| *e == VoiceEvent::Interrupted).await;
        // A list change during the outage is taken over into the rejoin.
        f.a.m.voice_set_lists(&f.id, vec![list(1, &[], &[&f.b_id]), list(2, &[], &["nobody"])]).await.unwrap();
        f.run = server_at(sd.path(), port, false).await;
        wait_voice(&mut f.a.rx, 20, &f.id, joined).await;
        // The new session announced both lists without being asked ...
        wait_target(&mut f.a.rx, &f.id, 1, &[&f.b_id]).await;
        assert!(f.run.voice_hooks().joins().iter().any(|(u, _)| *u == f.b_id), "B is back as well");
        // ... the whisper works again with fresh keys ...
        hear_whisper(&au_a, 1, &mut au_b, &f.a_id, 3).await;
        // ... and A asked for the commander status again, once.
        let t0 = std::time::Instant::now();
        while !f.a.m.state()[0].snapshot.as_ref().is_some_and(|s| s.voice.iter().any(|v| v.user_id == f.a_id && v.commander)) {
            assert!(t0.elapsed() < Duration::from_secs(5), "the commander status was not restored");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(none_within(&mut f.a.rx, 300, |e| is_voice(e, |v| matches!(v, VoiceEvent::CommanderLost { .. }))).await);
        f.run.shutdown().await;
    }

    /// Ten frames of `from` on `slot` (0: the channel), and `to` plays none
    /// of them. The frames carry a mark of this call: a frame of an earlier
    /// phase in which `to` was a rightful listener may still be on its way
    /// (the server's tick, the reorder buffer) and is no leak, while a frame
    /// made here that gets played is one, whenever it arrives.
    async fn silent(from: &Audio, slot: u8, to: &mut Audio, from_id: &str) {
        static CALLS: AtomicU32 = AtomicU32::new(0);
        let mut payload = CALLS.fetch_add(1, Ordering::Relaxed).to_be_bytes().to_vec();
        payload.extend_from_slice(&[9u8; 56]);
        let mut frame = vec![slot];
        frame.extend_from_slice(&payload);
        let frame = Bytes::from(frame);
        for _ in 0..10 {
            from.opus_tx.send(frame.clone()).unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let deadline = tokio::time::Instant::now() + Duration::from_millis(400);
        while let Ok(p) = tokio::time::timeout_at(deadline, to.played.recv()).await {
            let (u, o) = p.unwrap();
            assert!(u != from_id || o[..] != payload[..], "a frame of {from_id} sent while it had to stay silent was played");
        }
    }

    fn lock_is(on: bool) -> impl Fn(&VoiceEvent) -> bool {
        move |e| *e == VoiceEvent::ChannelLock { locked: on }
    }

    /// SG-05: the lock sits in the client core. Nothing here plays the part
    /// of a UI that stops the transmission: frames keep coming in.
    #[tokio::test]
    async fn e2e_only_holds_the_channel_until_agreed_and_asks_again() {
        let port = free_port();
        let sd = tempfile::tempdir().unwrap();
        let run = server_at(sd.path(), port, false).await;
        let mut f = funk_with(run, None).await;
        // Set before any voice session exists.
        f.a.m.voice_set_e2e_only(&f.id, true).await.unwrap();
        let (io_a, mut au_a) = audio();
        let (io_b, mut au_b) = audio();
        f.a.m.voice_join(&f.id, &f.chans[0], io_a).await.unwrap();
        f.b.m.voice_join(&f.id, &f.chans[0], io_b).await.unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, lock_is(true)).await;
        wait_voice(&mut f.b.rx, 5, &f.id, joined).await;
        silent(&au_a, 0, &mut au_b, &f.a_id).await;
        // Receiving goes on.
        hear(&au_b, &mut au_a, &f.b_id, 3).await;
        // An agreement names the channel of the session.
        assert!(matches!(f.a.m.voice_allow_standard(&f.id, &f.chans[1]).await, Err(SgError::NotInVoice)));
        silent(&au_a, 0, &mut au_b, &f.a_id).await;
        f.a.m.voice_allow_standard(&f.id, &f.chans[0]).await.unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, lock_is(false)).await;
        hear(&au_a, &mut au_b, &f.a_id, 3).await;
        // A reconnect is a new session: locked again, without anyone asking.
        f.run.shutdown().await;
        wait_voice(&mut f.a.rx, 5, &f.id, |e| *e == VoiceEvent::Interrupted).await;
        f.run = server_at(sd.path(), port, false).await;
        wait_voice(&mut f.a.rx, 20, &f.id, lock_is(true)).await;
        wait_voice(&mut f.b.rx, 20, &f.id, joined).await;
        hear(&au_b, &mut au_a, &f.b_id, 3).await;
        silent(&au_a, 0, &mut au_b, &f.a_id).await;
        f.a.m.voice_allow_standard(&f.id, &f.chans[0]).await.unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, lock_is(false)).await;
        hear(&au_a, &mut au_b, &f.a_id, 3).await;
        // To end-to-end and back to standard: the agreement does not carry over.
        f.a.m.request(&f.id, ClientMsg::SetVoiceEncryption { channel_id: f.chans[0].clone(), on: true }).await.unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, |e| matches!(e, VoiceEvent::ModeChanged { e2e: true, .. })).await;
        hear(&au_a, &mut au_b, &f.a_id, 3).await;
        f.a.m.request(&f.id, ClientMsg::SetVoiceEncryption { channel_id: f.chans[0].clone(), on: false }).await.unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, lock_is(true)).await;
        silent(&au_a, 0, &mut au_b, &f.a_id).await;
        // Switched off: free at once.
        f.a.m.voice_set_e2e_only(&f.id, false).await.unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, lock_is(false)).await;
        hear(&au_a, &mut au_b, &f.a_id, 3).await;
        f.run.shutdown().await;
    }

    fn held_as<'a>(user: &'a str, why: &'static str) -> impl Fn(&VoiceEvent) -> bool + 'a {
        move |e| matches!(e, VoiceEvent::Target { slot: 1, recipients, .. } if recipients.iter().any(|r| r.user_id == user && r.held.as_deref() == Some(why)))
    }

    /// SG-06: lists and expected fingerprints arrive together, the client
    /// checks them against its own member list, and an outdated or broken
    /// hand-over never widens what is released.
    #[tokio::test]
    async fn the_whisper_setup_is_taken_as_one_and_checked_by_the_client() {
        let port = free_port();
        let sd = tempfile::tempdir().unwrap();
        let run = server_at(sd.path(), port, false).await;
        let mut f = funk_with(run, None).await;
        let (au_a, mut au_b) = two_channels(&mut f).await;
        let b_fp = fp_of(&f.a.m, &f.b_id);
        let spec = |rev: u64, fp: &str| TrustSpec { rev, lists: vec![list(1, &[], &[&f.b_id])], expected: vec![(f.b_id.clone(), fp.to_string())] };
        let base = next_rev() + 1000;
        assert!(matches!(f.a.m.voice_set_trust("nope", spec(base, &b_fp)).await, Err(SgError::VoiceBusy)));
        let ack = f.a.m.voice_set_trust(&f.id, spec(base, &b_fp)).await.unwrap();
        assert_eq!(ack, TrustAck { rev: base, distrusted: vec![] });
        wait_target(&mut f.a.rx, &f.id, 1, &[&f.b_id]).await;
        hear_whisper(&au_a, 1, &mut au_b, &f.a_id, 3).await;
        // An older hand-over that arrives late changes nothing, also the same one again.
        for old in [base - 1, base] {
            let wrong = TrustSpec { rev: old, lists: vec![], expected: vec![] };
            assert!(matches!(f.a.m.voice_set_trust(&f.id, wrong).await, Err(SgError::Server { code, .. }) if code == ERR_STALE));
        }
        hear_whisper(&au_a, 1, &mut au_b, &f.a_id, 3).await;
        // A broken hand-over: refused, and nothing is released until a valid one.
        let broken = TrustSpec { rev: base + 1, lists: vec![list(1, &[], &[&f.b_id])], expected: vec![(f.b_id.clone(), "not a fingerprint".into())] };
        assert!(f.a.m.voice_set_trust(&f.id, broken).await.is_err());
        wait_voice(&mut f.a.rx, 5, &f.id, held_as(&f.b_id, "no-trust")).await;
        silent(&au_a, 1, &mut au_b, &f.a_id).await;
        let ack = f.a.m.voice_set_trust(&f.id, spec(base + 2, &b_fp)).await.unwrap();
        assert!(ack.distrusted.is_empty());
        wait_target(&mut f.a.rx, &f.id, 1, &[&f.b_id]).await;
        hear_whisper(&au_a, 1, &mut au_b, &f.a_id, 3).await;
        // The server restarts. While it is away the user's expectation
        // changes to a fingerprint B does not show: the new session starts
        // with that, B is never released, not even for a moment.
        f.run.shutdown().await;
        wait_voice(&mut f.a.rx, 5, &f.id, |e| *e == VoiceEvent::Interrupted).await;
        let ack = f.a.m.voice_set_trust(&f.id, spec(base + 3, "1111 2222 3333 4444 5555")).await.unwrap();
        assert_eq!(ack.distrusted, vec![f.b_id.clone()]);
        f.run = server_at(sd.path(), port, false).await;
        wait_voice(&mut f.a.rx, 20, &f.id, joined).await;
        let seen = wait_voice(&mut f.a.rx, 10, &f.id, |e| matches!(e, VoiceEvent::Target { slot: 1, recipients, .. } if !recipients.is_empty())).await;
        assert!(held_as(&f.b_id, "changed")(&seen), "the first target of the new session already holds B back: {seen:?}");
        assert!(none_within(&mut f.a.rx, 500, |e| is_voice(e, |v| matches!(v, VoiceEvent::Target { slot: 1, recipients, .. } if recipients.iter().any(|r| r.held.is_none())))).await);
        silent(&au_a, 1, &mut au_b, &f.a_id).await;
        // Confirmed again with what B shows: released.
        f.a.m.voice_set_trust(&f.id, spec(base + 4, &b_fp)).await.unwrap();
        wait_target(&mut f.a.rx, &f.id, 1, &[&f.b_id]).await;
        hear_whisper(&au_a, 1, &mut au_b, &f.a_id, 3).await;
        f.run.shutdown().await;
    }

    #[test]
    fn a_hand_over_is_checked_against_the_member_list() {
        let x = Identity::generate();
        let y = Identity::generate();
        let fp = |i: &Identity| member_fingerprint(&i.sign_pub(), &i.kem_pub());
        let m = |id: &str, i: &Identity| singularity_protocol::Member { user_id: id.into(), name: "same name".into(), sign_pub: B64.encode(i.sign_pub()), kem_pub: B64.encode(i.kem_pub()), online: true, roles: vec![], server_muted: false, pending: false };
        let mut snap = Snapshot {
            onboarding: singularity_protocol::OnboardingInfo { questions_rev: 0, has_questions: false, rules_version: None, start_channel: None },
            server_id: "sid".into(),
            server_name: "S".into(),
            me: "u".into(),
            categories: vec![],
            channels: vec![],
            roles: vec![],
            members: vec![m("x", &x), m("y", &y)],
            voice: vec![],
            whisper_blocks: vec![],
            text_heads: vec![],
            mentions: vec![],
            gif_key: None,
            password_set: false,
            consent_due: None,
        };
        let exp = |v: &[(&str, &str)]| v.iter().map(|(u, f)| (u.to_string(), f.to_string())).collect::<Vec<_>>();
        // Right, wrong, gone, and one member named twice with one wrong entry.
        assert!(distrusted_in(&exp(&[("x", &fp(&x)), ("y", &fp(&y))]), Some(&snap)).is_empty());
        assert_eq!(distrusted_in(&exp(&[("x", &fp(&y)), ("y", &fp(&y))]), Some(&snap)), vec!["x"]);
        assert_eq!(distrusted_in(&exp(&[("gone", &fp(&x))]), Some(&snap)), vec!["gone"]);
        assert_eq!(distrusted_in(&exp(&[("y", &fp(&y)), ("y", &fp(&x))]), Some(&snap)), vec!["y"]);
        // Without a member list nobody shows anything.
        assert_eq!(distrusted_in(&exp(&[("x", &fp(&x))]), None), vec!["x"]);

        let mut memo = WhisperMemo::default();
        let spec = |rev, fpx: &str| TrustSpec { rev, lists: vec![list(1, &[], &["x"])], expected: exp(&[("x", fpx)]) };
        let (ack, changed) = memo.take(spec(5, &fp(&x)), Some(&snap), None).unwrap();
        assert_eq!((ack, changed), (TrustAck { rev: 5, distrusted: vec![] }, vec![1]));
        assert!(memo.take(spec(5, &fp(&x)), Some(&snap), None).is_err() && memo.take(spec(4, &fp(&x)), Some(&snap), None).is_err());
        assert!(memo.trust.is_some(), "a stale hand-over changes nothing");
        // The member shows other keys now: found on the next look, reported once.
        snap.members[0] = m("x", &y);
        assert_eq!(memo.recheck(Some(&snap), None), Some(VoiceEvent::Trust { rev: 5, distrusted: vec!["x".into()] }));
        assert_eq!(memo.recheck(Some(&snap), None), None);
        // A broken hand-over leaves nothing in force; a later valid one does.
        for bad in [exp(&[("x", "")]), exp(&[("", "AB")]), exp(&[("x", "zz")]), vec![("x".to_string(), "AB".to_string()); MAX_EXPECTED + 1]] {
            let rev = memo.rev + 1;
            assert!(memo.take(TrustSpec { rev, lists: vec![], expected: bad }, Some(&snap), None).is_err());
            assert!(memo.trust.is_none());
            assert_eq!(memo.recheck(Some(&snap), None), None);
        }
        let rev = memo.rev + 1;
        assert!(memo.take(TrustSpec { rev, lists: vec![list(9, &[], &["x"])], expected: vec![] }, Some(&snap), None).is_err());
        assert!(memo.trust.is_none(), "invalid lists leave nothing in force either");
        let rev = memo.rev + 1;
        assert_eq!(memo.take(spec(rev, &fp(&y)), Some(&snap), None).unwrap().0.distrusted, Vec::<String>::new());
    }

    fn delta_text(e: &ClientEvent) -> Option<&ServerMsg> {
        match e {
            ClientEvent::Delta { msg, .. } if matches!(msg, ServerMsg::MsgPosted { .. } | ServerMsg::MsgChanged { .. } | ServerMsg::MsgSent { .. }) => Some(msg),
            _ => None,
        }
    }

    #[tokio::test]
    async fn text_is_sent_read_edited_and_deleted() {
        let port = free_port();
        let sd = tempfile::tempdir().unwrap();
        let run = server_at(sd.path(), port, false).await;
        let mut f = funk_with(run, None).await;
        // The chat of a voice channel: nobody is in voice.
        let ch = f.chans[0].clone();
        let nonce = Manager::new_text_nonce();
        assert!(valid_text_nonce(&nonce) && nonce != Manager::new_text_nonce());
        let m = f.a.m.text_send(&f.id, &ch, &nonce, "  Lage ruhig  ", None, &[]).await.unwrap();
        assert_eq!(m.reply, None);
        assert_eq!((m.seq, m.text.as_deref(), m.author.as_str()), (1, Some("Lage ruhig"), f.a_id.as_str()));
        // B is told, A gets its own answer as the delta, and both snapshots know the head.
        let got = wait_for(&mut f.b.rx, 5, |e| delta_text(e).is_some()).await;
        assert!(matches!(delta_text(&got), Some(ServerMsg::MsgPosted { message }) if *message == m));
        let own = wait_for(&mut f.a.rx, 5, |e| delta_text(e).is_some()).await;
        assert!(matches!(delta_text(&own), Some(ServerMsg::MsgSent { message, .. }) if *message == m));
        for mgr in [&f.a.m, &f.b.m] {
            let heads = mgr.state()[0].snapshot.as_ref().unwrap().text_heads.clone();
            assert_eq!(heads, vec![singularity_protocol::TextHead { channel_id: ch.clone(), last_seq: 1 }]);
        }
        // The same nonce again is the same message.
        assert_eq!(f.a.m.text_send(&f.id, &ch, &nonce, "noch mal", None, &[]).await.unwrap(), m);
        // B answers that message: everyone gets the answer with what it answers.
        let answer = f.b.m.text_send(&f.id, &ch, &Manager::new_text_nonce(), "verstanden", Some(&m.id), &[]).await.unwrap();
        let reply = answer.reply.clone().unwrap();
        assert_eq!((reply.id.as_str(), reply.seq, reply.author.as_str(), reply.excerpt.as_deref()), (m.id.as_str(), 1, f.a_id.as_str(), Some("Lage ruhig")));
        let got = wait_for(&mut f.a.rx, 5, |e| matches!(delta_text(e), Some(ServerMsg::MsgPosted { .. }))).await;
        assert!(matches!(delta_text(&got), Some(ServerMsg::MsgPosted { message }) if *message == answer));
        assert!(matches!(f.b.m.text_send(&f.id, &ch, &Manager::new_text_nonce(), "x", Some("nope"), &[]).await, Err(SgError::Server { code, .. }) if code == "not-found"));
        f.b.m.text_delete(&f.id, &ch, &answer.id).await.unwrap();
        // A GIF: this server offers no search (no key), so it takes none; a
        // reference that points elsewhere never leaves the client.
        let gif = singularity_protocol::GifRef { provider: "klipy".into(), id: "1".into(), title: "x".into(), url: "https://static.klipy.com/a/b.gif".into(), width: 10, height: 10 };
        assert!(matches!(f.a.m.gif_send(&f.id, &ch, &Manager::new_text_nonce(), gif.clone(), None).await, Err(SgError::Server { code, .. }) if code == "invalid"));
        let evil = singularity_protocol::GifRef { url: "https://evil.example/b.gif".into(), ..gif };
        assert!(matches!(f.a.m.gif_send(&f.id, &ch, &Manager::new_text_nonce(), evil, None).await, Err(SgError::Other(_))));
        // Search: without case, newest first; local checks first.
        let found = f.a.m.text_search(&f.id, "LAGE", None).await.unwrap();
        assert_eq!(found.messages.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![m.id.as_str()]);
        assert!(!found.more);
        assert!(f.a.m.text_search(&f.id, "lage", Some(&f.chans[1])).await.unwrap().messages.is_empty());
        assert!(f.a.m.text_search(&f.id, "x", None).await.is_err());
        assert!(f.a.m.request(&f.id, ClientMsg::MsgSearch { query: "lage".into(), channel_id: None }).await.is_err());
        // A file: B uploads, attaches it to a message without text, A fetches the same bytes.
        let content = b"\x89PNG\r\n\x1a\n and the rest of a picture".to_vec();
        let file = f.b.m.file_upload(&f.id, &ch, "/home/b/Lage.png", content.clone()).await.unwrap();
        let carrier = f.b.m.text_send(&f.id, &ch, &Manager::new_text_nonce(), "", None, std::slice::from_ref(&file)).await.unwrap();
        assert_eq!(carrier.files.len(), 1);
        assert_eq!((carrier.files[0].name.as_str(), carrier.files[0].size, carrier.files[0].image.as_deref()), ("Lage.png", content.len() as u64, Some("image/png")));
        assert_eq!(f.a.m.file_download(&f.id, &ch, &file, 1 << 20).await.unwrap(), content);
        // A bound below the file's size is an error, not half a file.
        assert!(f.a.m.file_download(&f.id, &ch, &file, 10).await.is_err());
        assert!(matches!(f.a.m.file_download(&f.id, &ch, "nope", 1 << 20).await, Err(SgError::Server { code, .. }) if code == "not-found"));
        assert!(f.a.m.file_upload(&f.id, &ch, "leer", Vec::new()).await.is_err());
        assert!(f.a.m.request(&f.id, ClientMsg::FileGet { channel_id: ch.clone(), file_id: file.clone() }).await.is_err());
        f.b.m.text_delete(&f.id, &ch, &carrier.id).await.unwrap();
        assert!(matches!(f.a.m.file_download(&f.id, &ch, &file, 1 << 20).await, Err(SgError::Server { code, .. }) if code == "not-found"));
        let page = f.b.m.text_history(&f.id, &ch, None, 50).await.unwrap();
        assert_eq!((page.messages[0].clone(), page.messages.len(), page.more), (m.clone(), 3, false));
        // Local checks answer before anything is sent.
        assert!(f.a.m.text_send(&f.id, &ch, &nonce, "   ", None, &[]).await.is_err());
        assert!(f.a.m.text_send(&f.id, &ch, "kurz", "x", None, &[]).await.is_err());
        assert!(f.a.m.text_edit(&f.id, &ch, &m.id, "").await.is_err());
        // The plain request path does not carry text.
        assert!(f.a.m.request(&f.id, ClientMsg::MsgHistory { channel_id: ch.clone(), before: None, limit: 1 }).await.is_err());
        // Edit: everyone gets the change, the author too.
        f.a.m.text_edit(&f.id, &ch, &m.id, "Lage unruhig").await.unwrap();
        for rx in [&mut f.a.rx, &mut f.b.rx] {
            // (The deletion of B's answer is announced before it.)
            let ev = wait_for(rx, 5, |e| matches!(delta_text(e), Some(ServerMsg::MsgChanged { message }) if message.id == m.id)).await;
            assert!(matches!(delta_text(&ev), Some(ServerMsg::MsgChanged { message }) if message.text.as_deref() == Some("Lage unruhig") && message.edited_at.is_some()));
        }
        assert!(matches!(f.b.m.text_edit(&f.id, &ch, &m.id, "x").await, Err(SgError::Server { code, .. }) if code == "forbidden"));
        // The history is still there after the server restarted.
        f.run.shutdown().await;
        f.run = server_at(sd.path(), port, false).await;
        wait_for(&mut f.b.rx, 20, |_| f.b.m.state()[0].conn == ConnState::Online).await;
        let page = f.b.m.text_history(&f.id, &ch, None, 50).await.unwrap();
        assert_eq!(page.messages.iter().map(|m| m.text.as_deref()).collect::<Vec<_>>(), vec![Some("Lage unruhig"), None, None]);
        // Delete: the text is gone for everyone.
        wait_for(&mut f.a.rx, 20, |_| f.a.m.state()[0].conn == ConnState::Online).await;
        f.a.m.text_delete(&f.id, &ch, &m.id).await.unwrap();
        let ev = wait_for(&mut f.b.rx, 5, |e| matches!(delta_text(e), Some(ServerMsg::MsgChanged { message }) if message.id == m.id)).await;
        assert!(matches!(delta_text(&ev), Some(ServerMsg::MsgChanged { message }) if message.text.is_none()));
        assert_eq!(f.b.m.text_history(&f.id, &ch, None, 50).await.unwrap().messages[0].text, None);
        f.run.shutdown().await;
    }

    fn reaction_of(e: &ClientEvent) -> Option<(&str, &str, &str, bool)> {
        match e {
            ClientEvent::Delta { msg: ServerMsg::MsgReaction { id, emoji, user_id, on, .. }, .. } => Some((id.as_str(), emoji.as_str(), user_id.as_str(), *on)),
            _ => None,
        }
    }

    fn mention_heads(mgr: &Manager) -> Vec<(String, u32, u32)> {
        mgr.state()[0].snapshot.as_ref().unwrap().mentions.iter().map(|h| (h.channel_id.clone(), h.direct, h.broad)).collect()
    }

    #[tokio::test]
    async fn reactions_reach_the_other_client_as_deltas() {
        let (mut f, _sd) = funk().await;
        let ch = f.chans[0].clone();
        let m = f.a.m.text_send(&f.id, &ch, &Manager::new_text_nonce(), "wer kommt?", None, &[]).await.unwrap();
        assert!(m.reactions.is_empty() && m.mentions.is_empty());
        // B reacts: both hear it, B after its own `Ok`.
        f.b.m.text_react(&f.id, &ch, &m.id, "👍", true).await.unwrap();
        for rx in [&mut f.a.rx, &mut f.b.rx] {
            let ev = wait_for(rx, 5, |e| reaction_of(e).is_some()).await;
            assert_eq!(reaction_of(&ev), Some((m.id.as_str(), "👍", f.b_id.as_str(), true)));
        }
        // The same again is fine and tells nobody; the history carries it.
        f.b.m.text_react(&f.id, &ch, &m.id, "👍", true).await.unwrap();
        f.a.m.text_react(&f.id, &ch, &m.id, "🎉", true).await.unwrap();
        let ev = wait_for(&mut f.b.rx, 5, |e| reaction_of(e).is_some()).await;
        assert_eq!(reaction_of(&ev), Some((m.id.as_str(), "🎉", f.a_id.as_str(), true)), "no second event for the repeated reaction");
        let page = f.a.m.text_history(&f.id, &ch, None, 10).await.unwrap();
        let shown: Vec<(&str, Vec<&str>)> = page.messages[0].reactions.iter().map(|r| (r.emoji.as_str(), r.users.iter().map(String::as_str).collect())).collect();
        assert_eq!(shown, vec![("👍", vec![f.b_id.as_str()]), ("🎉", vec![f.a_id.as_str()])]);
        // A (the owner) removes B's as a moderator; B cannot remove A's.
        assert!(matches!(f.b.m.text_reaction_remove(&f.id, &ch, &m.id, "🎉").await, Err(SgError::Server { code, .. }) if code == "forbidden"));
        f.a.m.text_reaction_remove(&f.id, &ch, &m.id, "👍").await.unwrap();
        let ev = wait_for(&mut f.b.rx, 5, |e| matches!(reaction_of(e), Some((_, _, _, false)))).await;
        assert_eq!(reaction_of(&ev), Some((m.id.as_str(), "👍", f.b_id.as_str(), false)));
        // Taking one's own back.
        f.a.m.text_react(&f.id, &ch, &m.id, "🎉", false).await.unwrap();
        wait_for(&mut f.b.rx, 5, |e| reaction_of(e) == Some((m.id.as_str(), "🎉", f.a_id.as_str(), false))).await;
        assert!(f.b.m.text_history(&f.id, &ch, None, 10).await.unwrap().messages[0].reactions.is_empty());
        // What is no emoji never leaves the client; the plain request path carries no reaction.
        for bad in ["", "ok", "👍👍", " "] {
            assert!(matches!(f.a.m.text_react(&f.id, &ch, &m.id, bad, true).await, Err(SgError::Other(_))), "{bad:?}");
            assert!(matches!(f.a.m.text_reaction_remove(&f.id, &ch, &m.id, bad).await, Err(SgError::Other(_))), "{bad:?}");
        }
        assert!(f.a.m.request(&f.id, ClientMsg::MsgReact { channel_id: ch.clone(), id: m.id.clone(), emoji: "👍".into(), on: true }).await.is_err());
        assert!(f.a.m.request(&f.id, ClientMsg::MsgReactionRemove { channel_id: ch.clone(), id: m.id.clone(), emoji: "👍".into() }).await.is_err());
        assert!(matches!(f.b.m.text_react(&f.id, &ch, "nope", "👍", true).await, Err(SgError::Server { code, .. }) if code == "not-found"));
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn a_mention_raises_the_head_in_the_view_until_it_is_read() {
        let (mut f, _sd) = funk().await;
        let ch = f.chans[0].clone();
        assert!(mention_heads(&f.b.m).is_empty());
        let m = f.a.m.text_send(&f.id, &ch, &Manager::new_text_nonce(), &format!("<@{}> kommst du?", f.b_id), None, &[]).await.unwrap();
        // The mention is a delta, and the view counts it.
        let ev = wait_for(&mut f.b.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::Mentioned { .. }, .. })).await;
        assert!(matches!(&ev, ClientEvent::Delta { msg: ServerMsg::Mentioned { id, author, broad: false, head, .. }, .. } if *id == m.id && *author == f.a_id && (head.direct, head.broad) == (1, 0)));
        assert_eq!(mention_heads(&f.b.m), vec![(ch.clone(), 1, 0)]);
        assert!(mention_heads(&f.a.m).is_empty(), "the author has none");
        // Everyone, by the owner: honoured, and a broad one for B.
        let all = f.a.m.text_send(&f.id, &ch, &Manager::new_text_nonce(), "<@everyone> antreten", None, &[]).await.unwrap();
        assert!(all.mentions.everyone);
        wait_for(&mut f.b.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::Mentioned { broad: true, .. }, .. })).await;
        assert_eq!(mention_heads(&f.b.m), vec![(ch.clone(), 1, 1)]);
        // Read up to the first: a plain request; the answer is `Ok`, the new count a delta.
        assert!(matches!(f.b.m.request(&f.id, ClientMsg::MentionsRead { channel_id: ch.clone(), upto: m.seq }).await, Ok(ServerMsg::Ok { .. })));
        wait_for(&mut f.b.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::MentionsChanged { .. }, .. })).await;
        assert_eq!(mention_heads(&f.b.m), vec![(ch.clone(), 0, 1)]);
        f.b.m.request(&f.id, ClientMsg::MentionsRead { channel_id: ch.clone(), upto: all.seq }).await.unwrap();
        wait_for(&mut f.b.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::MentionsChanged { head }, .. } if head.broad == 0)).await;
        assert!(mention_heads(&f.b.m).is_empty(), "a head without a count is gone from the view");
        assert!(matches!(f.b.m.request(&f.id, ClientMsg::MentionsRead { channel_id: "nope".into(), upto: 1 }).await, Err(SgError::Server { code, .. }) if code == "not-found"));
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn viewers_are_asked_through_a_plain_request() {
        let (mut f, _sd) = funk().await;
        let ch = f.chans[0].clone();
        let mut both = vec![f.a_id.clone(), f.b_id.clone()];
        both.sort();
        match f.b.m.request(&f.id, ClientMsg::GetViewers { channel_id: ch.clone() }).await.unwrap() {
            ServerMsg::Viewers { channel_id, users, .. } => assert_eq!((channel_id, users), (ch.clone(), both)),
            other => panic!("{other:?}"),
        }
        // The owner restricts the channel to itself: B loses it, and asking answers like for no channel.
        let only_me = singularity_protocol::Access::Only { roles: vec![], users: vec![f.a_id.clone()] };
        f.a.m.request(&f.id, ClientMsg::SetAccess { target: singularity_protocol::AccessTarget::Channel { id: ch.clone() }, access: only_me }).await.unwrap();
        wait_for(&mut f.b.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::ChannelDeleted { id }, .. } if *id == ch)).await;
        assert!(matches!(f.b.m.request(&f.id, ClientMsg::GetViewers { channel_id: ch.clone() }).await, Err(SgError::Server { code, .. }) if code == "not-found"));
        // B is let in again: the owner, who saw the channel all along, is
        // told that the set changed, as a delta.
        let with_b = singularity_protocol::Access::Only { roles: vec![], users: vec![f.a_id.clone(), f.b_id.clone()] };
        f.a.m.request(&f.id, ClientMsg::SetAccess { target: singularity_protocol::AccessTarget::Channel { id: ch.clone() }, access: with_b }).await.unwrap();
        wait_for(&mut f.a.rx, 5, |e| matches!(e, ClientEvent::Delta { msg: ServerMsg::ViewersChanged { channel_id }, .. } if *channel_id == ch)).await;
        match f.a.m.request(&f.id, ClientMsg::GetViewers { channel_id: ch.clone() }).await.unwrap() {
            ServerMsg::Viewers { users, .. } => assert_eq!(users.len(), 2),
            other => panic!("{other:?}"),
        }
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn commander_can_be_taken_again_after_a_channel_switch() {
        let (mut f, _dir) = funk().await;
        let (_au_a, _au_b) = two_channels(&mut f).await;
        let commander = |f: &Funk| f.a.m.state()[0].snapshot.as_ref().is_some_and(|s| s.voice.iter().any(|v| v.user_id == f.a_id && v.commander));
        f.a.m.voice_commander(&f.id, &f.a_id, true).await.unwrap();
        let t0 = std::time::Instant::now();
        while !commander(&f) {
            assert!(t0.elapsed() < Duration::from_secs(5), "the status was not taken");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // The app switches channels by leaving and joining.
        f.a.m.voice_leave(&f.id).await.unwrap();
        let (io, _au) = audio();
        f.a.m.voice_join(&f.id, &f.chans[1], io).await.unwrap();
        wait_voice(&mut f.a.rx, 5, &f.id, joined).await;
        // The status belongs to the channel it was taken in: gone, without a notice.
        let t0 = std::time::Instant::now();
        while commander(&f) {
            assert!(t0.elapsed() < Duration::from_secs(5), "the snapshot still shows the old status");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // Taking it in the new channel works at once.
        f.a.m.voice_commander(&f.id, &f.a_id, true).await.unwrap();
        let t0 = std::time::Instant::now();
        while !commander(&f) {
            assert!(t0.elapsed() < Duration::from_secs(5), "the status was not taken in the new channel");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn a_refused_restore_is_reported() {
        let port = free_port();
        let sd = tempfile::tempdir().unwrap();
        let run = server_at(sd.path(), port, false).await;
        let mut f = funk_with(run, None).await;
        let (_au_a, _au_b) = two_channels(&mut f).await;
        // B is appointed by the owner; it has no right to take the status itself.
        assert!(matches!(f.b.m.voice_commander(&f.id, &f.b_id, true).await, Err(SgError::Server { code, .. }) if code == "forbidden"));
        f.a.m.voice_commander(&f.id, &f.b_id, true).await.unwrap();
        let t0 = std::time::Instant::now();
        while !f.b.m.state()[0].snapshot.as_ref().is_some_and(|s| s.voice.iter().any(|v| v.user_id == f.b_id && v.commander)) {
            assert!(t0.elapsed() < Duration::from_secs(5), "B never saw itself as commander");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        f.run.shutdown().await;
        wait_voice(&mut f.b.rx, 5, &f.id, |e| *e == VoiceEvent::Interrupted).await;
        f.run = server_at(sd.path(), port, false).await;
        // B tries once after the rejoin and is told that it did not work.
        let lost = wait_voice(&mut f.b.rx, 20, &f.id, |e| matches!(e, VoiceEvent::CommanderLost { .. })).await;
        assert_eq!(lost, VoiceEvent::CommanderLost { taken: false });
        assert!(none_within(&mut f.b.rx, 500, |e| is_voice(e, |v| matches!(v, VoiceEvent::CommanderLost { .. }))).await, "reported once");
        f.run.shutdown().await;
    }

    #[tokio::test]
    async fn block_round_trips_into_the_snapshot_and_the_core() {
        let (mut f, _sd) = funk().await;
        let (au_a, mut au_b) = two_channels(&mut f).await;
        f.a.m.voice_set_lists(&f.id, vec![list(1, &[], &[&f.b_id])]).await.unwrap();
        wait_target(&mut f.a.rx, &f.id, 1, &[&f.b_id]).await;
        hear_whisper(&au_a, 1, &mut au_b, &f.a_id, 3).await;
        // B blocks A: stored in B's snapshot, and A's target loses B.
        f.b.m.whisper_block(&f.id, &f.a_id, true).await.unwrap();
        assert_eq!(f.b.m.state()[0].snapshot.as_ref().unwrap().whisper_blocks, vec![f.a_id.clone()]);
        wait_target(&mut f.a.rx, &f.id, 1, &[]).await;
        while au_b.played.try_recv().is_ok() {}
        for _ in 0..10 {
            au_a.opus_tx.send(opus_to(1)).unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(tokio::time::timeout(Duration::from_millis(300), au_b.played.recv()).await.is_err(), "nothing of A reaches B");
        // Oneself and a stranger cannot be blocked.
        assert!(matches!(f.b.m.whisper_block(&f.id, &f.b_id, true).await, Err(SgError::Server { code, .. }) if code == "invalid"));
        // Allowed again: A's target has B back and the whisper returns.
        f.b.m.whisper_block(&f.id, &f.a_id, false).await.unwrap();
        assert!(f.b.m.state()[0].snapshot.as_ref().unwrap().whisper_blocks.is_empty());
        wait_target(&mut f.a.rx, &f.id, 1, &[&f.b_id]).await;
        hear_whisper(&au_a, 1, &mut au_b, &f.a_id, 3).await;
        // A contact whose confirmed identity changed gets no key: held back
        // with the reason, and released again once the set is cleared.
        // The fingerprint is checked by the client itself, against its own
        // member list: handed over together with the list.
        let b_fp = fp_of(&f.a.m, &f.b_id);
        let spec = |expected: &str| TrustSpec { rev: next_rev(), lists: vec![list(1, &[], &[&f.b_id])], expected: vec![(f.b_id.clone(), expected.to_string())] };
        let ack = f.a.m.voice_set_trust(&f.id, spec("0000 0000 0000 0000 0000")).await.unwrap();
        assert_eq!(ack.distrusted, vec![f.b_id.clone()]);
        wait_voice(&mut f.a.rx, 5, &f.id, |e| matches!(e, VoiceEvent::Target { slot: 1, recipients, .. } if recipients.iter().any(|r| r.user_id == f.b_id && r.held.as_deref() == Some("changed")))).await;
        // Spaces and case do not matter.
        let ack = f.a.m.voice_set_trust(&f.id, spec(&b_fp.replace(' ', "").to_lowercase())).await.unwrap();
        assert!(ack.distrusted.is_empty());
        wait_target(&mut f.a.rx, &f.id, 1, &[&f.b_id]).await;
        hear_whisper(&au_a, 1, &mut au_b, &f.a_id, 3).await;
        // The plain request path does not take these messages.
        assert!(f.a.m.request(&f.id, ClientMsg::SetWhisperBlock { user_id: f.b_id.clone(), on: true }).await.is_err());
        assert!(f.a.m.request(&f.id, ClientMsg::VoiceCommander { user_id: f.a_id.clone(), on: true }).await.is_err());
        assert!(f.a.m.request(&f.id, ClientMsg::VoiceTargetSet { slot: 1, channels: vec![], users: vec![] }).await.is_err());
        f.run.shutdown().await;
    }
}
