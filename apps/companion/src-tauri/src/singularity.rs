//! Tauri bridge for the Singularity client manager: `sg_*` commands with
//! validation at the IPC boundary, and the `"singularity"` event stream.
//! No feature logic lives here.
//!
//! Secrets never cross IPC: no command returns key material or the
//! passphrase, and the event stream carries only `ClientEvent`. The webview
//! never supplies a filesystem path; the file dialogs for export/import are
//! opened from Rust and the chosen import path stays in Rust state.
//!
//! Threading: every command is `async` (Tauri runs sync commands on the main
//! thread). Anything that can reach the OS keystore or run Argon2 runs on
//! Tauri's blocking pool (`spawn_blocking`); async manager methods that touch
//! the keystore are driven there by `pooled` (see its note on why not
//! `Handle::block_on`). The manager itself
//! is built on the blocking pool, off the main thread, and a failure to build
//! it is not fatal: every `sg_*` command then answers `"unavailable"`.
//!
//! Desktop only: `lib.rs` calls [`install`] (and registers the dialog plugin)
//! under `cfg(desktop)`. The commands are registered on every target; they
//! reach the state through `try_state`, so where it was never installed
//! (mobile) they answer `"unavailable"` instead of failing extraction, and the
//! two file dialogs compile to an `"unavailable"` stub there.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use singularity_client::conn::ConnectError;
use singularity_client::keystore::{Keystore, OsKeystore};
use singularity_client::manager::{
    ClientEvent, ConnState, ImportReport, Manager as SgManager, Prepared, ServerView, SgError, Sink, VaultStatus,
};
use singularity_client::tls::server_url_ok;
use singularity_client::vault::VaultError;
use singularity_client::voice::{VoiceEvent, VoiceIo};
use singularity_protocol::{clean_name, ClientMsg, ServerMsg};
use tauri::{AppHandle, Emitter, Manager, State};
#[cfg(desktop)]
use tauri_plugin_dialog::DialogExt;
use tokio::sync::watch;

/// Event name the webview listens on; the payload is a `ClientEvent`.
pub const EVENT: &str = "singularity";
const MAX_URL: usize = 300;
const MAX_INVITE_SECS: u64 = 365 * 24 * 60 * 60;
const MAX_ID: usize = 64;
const UNAVAILABLE: &str = "unavailable";
const BUSY: &str = "busy";

/// Lifecycle of the manager, which is built asynchronously after start-up.
enum Init {
    Pending,
    Ready(SgManager),
    Failed,
}

/// Managed state: the manager (once built), the import file chosen in the last
/// `sg_import_pick` (a path that never leaves Rust) and the KDF single-flight.
pub struct Sg {
    init: watch::Receiver<Init>,
    import_path: Mutex<Option<PathBuf>>,
    kdf: Arc<Flight>,
    /// Files for the next messages, by a random handle: what the user
    /// chose in `sg_file_pick` (the paths never leave Rust: the webview
    /// can only name a handle, so it cannot make the shell read a file the
    /// user did not pick) and what was dropped or pasted into the webview
    /// (`sg_file_take`, held in memory).
    picked: Mutex<Picks>,
}

impl Sg {
    /// The manager, waiting for start-up to finish; `"unavailable"` if it
    /// could not be built.
    async fn mgr(&self) -> Result<SgManager, String> {
        let mut rx = self.init.clone();
        let st = rx.wait_for(|s| !matches!(s, Init::Pending)).await.map_err(|_| UNAVAILABLE.to_string())?;
        match &*st {
            Init::Ready(m) => Ok(m.clone()),
            _ => Err(UNAVAILABLE.to_string()),
        }
    }
}

/// Single-flight guard: at most one KDF-bearing command at a time, so a
/// script cannot pile up Argon2 runs on the blocking pool.
#[derive(Default)]
struct Flight(AtomicBool);

struct FlightGuard(Arc<Flight>);

impl Flight {
    fn try_enter(self: &Arc<Self>) -> Option<FlightGuard> {
        self.0.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).ok().map(|_| FlightGuard(self.clone()))
    }
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        self.0 .0.store(false, Ordering::SeqCst);
    }
}

/// The managed state; `"unavailable"` where it was never installed (mobile).
fn state(app: &AppHandle) -> Result<State<'_, Sg>, String> {
    app.try_state::<Sg>().ok_or_else(|| UNAVAILABLE.to_string())
}

/// The manager of `sg`, or `"unavailable"` (no state, or the build failed).
async fn mgr_of(sg: Option<&Sg>) -> Result<SgManager, String> {
    match sg {
        Some(sg) => sg.mgr().await,
        None => Err(UNAVAILABLE.to_string()),
    }
}

async fn mgr(app: &AppHandle) -> Result<SgManager, String> {
    mgr_of(app.try_state::<Sg>().as_deref()).await
}

/// Builds the manager. Runs on the blocking pool (it reads the keystore).
#[cfg_attr(mobile, allow(dead_code))]
fn build_manager(dir: PathBuf, keystore: Arc<dyn Keystore>, sink: Sink) -> Result<SgManager, String> {
    std::fs::create_dir_all(&dir).map_err(|e| format!("config dir {}: {e}", dir.display()))?;
    Ok(SgManager::new(dir, keystore, sink))
}

/// Registers the managed state and builds the manager on the blocking pool.
/// Never fails: if the manager cannot be built, the app runs without
/// Singularity and every `sg_*` command answers `"unavailable"`.
#[cfg_attr(mobile, allow(dead_code))]
pub fn install(app: &AppHandle) {
    let (tx, rx) = watch::channel(Init::Pending);
    app.manage(Sg { init: rx, import_path: Mutex::new(None), kdf: Arc::new(Flight::default()), picked: Mutex::new(Picks::new()) });
    let app = app.clone();
    // Voice events also feed the Funk teardown task (funk.rs, "Session
    // lifecycle"). The sink runs under the Manager's voice lock, so it only
    // stamps and hands off; the task does the work.
    let (notes_tx, notes_rx) = tokio::sync::mpsc::unbounded_channel();
    {
        let app = app.clone();
        tauri::async_runtime::spawn(crate::funk::run_teardown(notes_rx, move |note| {
            if let Some(st) = app.try_state::<crate::AppState>() {
                crate::funk::on_voice(&st, note);
            }
        }));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let built = app.path().app_config_dir().map_err(|e| e.to_string()).and_then(|dir| {
            let handle = app.clone();
            let sink: Sink = Arc::new(move |ev| {
                if let ClientEvent::Voice { server_id, ev: v } = &ev {
                    if let Some(st) = handle.try_state::<crate::AppState>() {
                        let _ = notes_tx.send(crate::funk::note_voice(&st, server_id, v));
                    }
                }
                let _ = handle.emit(EVENT, ev);
            });
            build_manager(dir, Arc::new(OsKeystore::for_service(crate::channel::KEYSTORE_SERVICE)), sink)
        });
        match built {
            Ok(m) => {
                let _ = tx.send(Init::Ready(m));
            }
            Err(e) => {
                eprintln!("singularity: disabled: {e}");
                let _ = tx.send(Init::Failed);
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Pure validators (IPC boundary)
// ---------------------------------------------------------------------------

fn valid_passphrase(s: &str) -> bool {
    (8..=256).contains(&s.chars().count())
}

/// An existing passphrase being typed in: only bounded, so a wrong short one
/// still reports `wrong-passphrase` instead of a validation error.
fn passphrase_entry_ok(s: &str) -> bool {
    (1..=256).contains(&s.chars().count())
}

fn valid_server_url(s: &str) -> bool {
    if s.len() > MAX_URL || s != s.trim() || !server_url_ok(s) {
        return false;
    }
    let Some((_, rest)) = s.split_once("://") else { return false };
    // Split authority from the rest exactly like `url_host` does.
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    !authority.contains('@') && tail == "/ws"
}

fn valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn valid_server_id(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_invite(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn valid_password(s: &str) -> bool {
    (1..=256).contains(&s.chars().count()) && !s.chars().any(|c| c.is_control())
}

fn valid_invite_request(expires_in_secs: Option<u64>, max_uses: Option<u32>) -> bool {
    expires_in_secs.is_none_or(|s| s <= MAX_INVITE_SECS) && max_uses != Some(0)
}

fn valid_id(s: &str) -> bool {
    (1..=MAX_ID).contains(&s.len())
}

fn name_ok(s: &str) -> bool {
    clean_name(s).is_some()
}

/// Vets a request coming from the webview. The handshake and `Leave` frames
/// are the manager's own business (it rejects them too).
fn valid_request(msg: &ClientMsg) -> bool {
    use ClientMsg::*;
    match msg {
        Hello { .. } | Register { .. } | Login { .. } | Leave => false,
        // The voice session is the manager's (`sg_voice_*`); only the
        // channel's mode switch is a plain request.
        VoiceJoin { .. } | VoiceLeave | VoiceSetState { .. } | VoiceKeys { .. } | VoiceKeyRequest { .. } => false,
        // Whisper lists, the commander status and the block list go through
        // their own commands (the voice core must see them), never as a
        // plain request.
        VoiceTargetSet { .. } | VoiceCommander { .. } | SetWhisperBlock { .. } => false,
        // Text goes through `sg_text_*`: the manager makes the nonce and
        // keeps the history.
        MsgSend { .. } | MsgEdit { .. } | MsgDelete { .. } | MsgHistory { .. } => false,
        // Reactions are text commands as well.
        MsgReact { .. } | MsgReactionRemove { .. } => false,
        // "Read up to here" for the unread mentions: a plain request.
        MentionsRead { channel_id, .. } => valid_id(channel_id),
        MsgSearch { .. } => false,
        // Files go through `sg_file_*` (a ticket is of no use to the webview).
        FileBegin { .. } | FileGet { .. } => false,
        SetVoiceEncryption { channel_id, .. } => valid_id(channel_id),
        Ping | ListInvites => true,
        ClaimOwner { code } => (1..=128).contains(&code.len()),
        SetName { name } | SetServerName { name } | CreateCategory { name } => name_ok(name),
        RenameCategory { id, name } | RenameChannel { id, name } => valid_id(id) && name_ok(name),
        MoveCategory { id, .. } | DeleteCategory { id } | DeleteChannel { id } | RevokeInvite { id } => valid_id(id),
        CreateChannel { category_id, name, access, .. } => valid_id(category_id) && name_ok(name) && access_ok(access, true),
        // Who sees a category or a channel: the server decides by right;
        // here the shape, and that a category never inherits.
        SetAccess { target, access } => target_ok(target) && access_ok(access, matches!(target, singularity_protocol::AccessTarget::Channel { .. })),
        GetAccess { target } => target_ok(target),
        // Who else sees a channel: the server answers only to who sees it.
        GetViewers { channel_id } => valid_id(channel_id),
        MoveChannel { id, category_id, .. } => valid_id(id) && valid_id(category_id),
        CreateInvite { expires_in_secs, max_uses } => valid_invite_request(*expires_in_secs, *max_uses),
        // Moderation: the server decides by right and rank; here only the shape.
        ListBans | ListAudit => true,
        SetServerPassword { password } => password.as_deref().is_none_or(singularity_protocol::password_ok),
        CreateRole { name, perms, rank } => name_ok(name) && role_shape_ok(*perms, *rank),
        UpdateRole { id, name, perms, rank } => valid_id(id) && name_ok(name) && role_shape_ok(*perms, *rank),
        DeleteRole { id } | Unban { id } => valid_id(id),
        SetMemberRoles { user_id, roles } => valid_id(user_id) && roles.len() <= singularity_protocol::MAX_ROLES && roles.iter().all(|r| valid_id(r)),
        Kick { user_id, reason } | Ban { user_id, reason, .. } => valid_id(user_id) && singularity_protocol::clean_reason(reason).is_some(),
        VoiceMove { user_id, channel_id } => valid_id(user_id) && valid_id(channel_id),
        // A moderator's mute of another member and the hand-over of the
        // owner role: plain requests, the voice core has no part in them.
        VoiceServerMute { user_id, .. } | TransferOwner { user_id } => valid_id(user_id),
        // Self-assignable roles and questions: the server decides who may;
        // here only the shape.
        SetRoleSelfAssign { id, .. } | RoleOpens { id } => valid_id(id),
        DropSelfRole { role_id } => valid_id(role_id),
        GetQuestions => true,
        SetQuestions { questions, .. } => questions_ok(questions),
        SetAnswers { answers } => answers.len() <= singularity_protocol::MAX_QUESTIONS * singularity_protocol::MAX_ANSWERS && ids_ok(answers),
        // Rules and the admission settings: the server decides who may;
        // here only the shape. Versions of the rules start at 1.
        GetRules | RetireRules | GetOnboarding => true,
        AcceptRules { version } => *version > 0,
        PublishRules { text, ask } => {
            singularity_protocol::clean_rules(text).is_some()
                && match ask {
                    singularity_protocol::RulesAsk::NewMembers => true,
                    singularity_protocol::RulesAsk::Everyone { days } => *days <= singularity_protocol::MAX_CONSENT_DAYS,
                }
        }
        SetOnboarding { welcome, start_channel, pending_days } => {
            singularity_protocol::clean_welcome(welcome).is_some()
                && start_channel.as_deref().is_none_or(valid_id)
                && *pending_days <= singularity_protocol::MAX_PENDING_DAYS
        }
        GetConsents { user_id } => valid_id(user_id),
        FindConsents { fingerprint } => fingerprint_ok(fingerprint),
    }
}

/// A fingerprint as `member_fingerprint` writes it (five groups of four hex
/// digits, one space between), in either case and with space around it, as
/// the server takes it.
fn fingerprint_ok(s: &str) -> bool {
    let groups: Vec<&str> = s.trim().split(' ').collect();
    s.len() <= 128 && groups.len() == 5 && groups.iter().all(|g| g.len() == 4 && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn target_ok(target: &singularity_protocol::AccessTarget) -> bool {
    use singularity_protocol::AccessTarget::*;
    match target {
        Category { id } | Channel { id } => valid_id(id),
    }
}

/// An access as the webview may send it: `Inherit` only where there is
/// something to inherit from (`channel`), the lists within the protocol's
/// limits, every id of a plausible length and named once.
fn access_ok(access: &singularity_protocol::Access, channel: bool) -> bool {
    use singularity_protocol::{Access::*, MAX_ACCESS_USERS, MAX_ROLES};
    match access {
        Everyone => true,
        Inherit => channel,
        Only { roles, users } => roles.len() <= MAX_ROLES && users.len() <= MAX_ACCESS_USERS && ids_ok(roles) && ids_ok(users),
    }
}

/// Every id of a plausible length and named once.
fn ids_ok(ids: &[String]) -> bool {
    ids.iter().all(|id| valid_id(id)) && ids.iter().collect::<std::collections::HashSet<_>>().len() == ids.len()
}

/// The draft of the questions as the webview may send it: within the
/// protocol's limits, titles and hints as the server takes them, and no
/// question or answer kept twice.
fn questions_ok(questions: &[singularity_protocol::QuestionDraft]) -> bool {
    use singularity_protocol::{clean_hint, MAX_ANSWERS, MAX_ANSWER_ROLES, MAX_QUESTIONS};
    let text_ok = |title: &str, hint: &str| name_ok(title) && clean_hint(hint).is_some();
    if questions.len() > MAX_QUESTIONS {
        return false;
    }
    let mut question_ids = std::collections::HashSet::new();
    let mut answer_ids = std::collections::HashSet::new();
    questions.iter().all(|q| {
        text_ok(&q.title, &q.hint)
            && q.id.as_deref().is_none_or(|id| valid_id(id) && question_ids.insert(id))
            && q.answers.len() <= MAX_ANSWERS
            && q.answers.iter().all(|a| {
                text_ok(&a.title, &a.hint)
                    && a.id.as_deref().is_none_or(|id| valid_id(id) && answer_ids.insert(id))
                    && a.roles.len() <= MAX_ANSWER_ROLES
                    && ids_ok(&a.roles)
            })
    })
}

fn role_shape_ok(perms: u64, rank: u32) -> bool {
    perms & !singularity_protocol::perm::ALL == 0 && rank <= singularity_protocol::RANK_OWNER
}

/// True only if `server_id` is currently stopped on a certificate change and
/// `sha256` is exactly the certificate it presented: re-pinning is only ever
/// the answer to a change the user is being shown.
fn cert_change_matches(views: &[ServerView], server_id: &str, sha256: &str) -> bool {
    views.iter().any(|v| {
        v.server_id == server_id
            && matches!(&v.conn, ConnState::CertChanged { presented, .. } if presented.eq_ignore_ascii_case(sha256))
    })
}

/// Last path component only, lossy UTF-8: all the webview ever learns about
/// the chosen import file.
fn file_name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Error codes the UI maps to text. Exhaustive on purpose (no wildcard): a new
/// client-crate variant must be given a code here.
fn err_string(e: &SgError) -> String {
    match e {
        SgError::Locked => "locked".into(),
        SgError::Vault(v) => match v {
            VaultError::WrongPassphrase => "wrong-passphrase".into(),
            VaultError::Corrupt => "vault-corrupt".into(),
            VaultError::UnsupportedVersion => "vault-newer".into(),
            VaultError::Io(_) => "vault-io".into(),
        },
        SgError::Connect(c) => match c {
            ConnectError::UntrustedCert { sha256 } => format!("cert-untrusted:{sha256}"),
            ConnectError::CertChanged { sha256 } => format!("cert-changed:{sha256}"),
            ConnectError::Refused { code, .. } => code.clone(),
            ConnectError::ServerIdChanged => "server-id-changed".into(),
            ConnectError::Io(text) => format!("error:{text}"),
        },
        SgError::Server { code, .. } => code.clone(),
        SgError::AlreadyMember => "already-member".into(),
        SgError::Offline => "offline".into(),
        SgError::Timeout => "timeout".into(),
        SgError::VoiceBusy => "voice-busy".into(),
        SgError::NotInVoice => "not-in-voice".into(),
        SgError::Other(text) if text == "join expired" => "join-expired".into(),
        SgError::Other(text) => format!("error:{text}"),
    }
}

fn bad(what: &str) -> String {
    format!("invalid-{what}")
}

/// Runs a synchronous manager call on Tauri's blocking pool.
async fn blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, SgError> + Send + 'static,
{
    match tauri::async_runtime::spawn_blocking(f).await {
        Ok(r) => r.map_err(|e| err_string(&e)),
        Err(e) => Err(format!("error:{e}")),
    }
}

/// Runs an async manager call on the blocking pool, for methods that reach the
/// OS keystore or run Argon2 outside their own `spawn_blocking`.
///
/// The future is driven by `futures::executor::block_on` with only the tokio
/// handle entered (so the manager's `spawn_blocking` and timers still work).
/// Not `Handle::block_on`: that marks the thread as inside a runtime, and the
/// Linux keystore (zbus) then panics with "Cannot start a runtime from within
/// a runtime" (verified in the test image).
async fn pooled<T, Fut, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    Fut: Future<Output = Result<T, SgError>>,
    F: FnOnce() -> Fut + Send + 'static,
{
    let handle = tokio::runtime::Handle::current();
    blocking(move || {
        let _entered = handle.enter();
        futures::executor::block_on(f())
    })
    .await
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn sg_supported() -> bool {
    cfg!(desktop)
}

/// Pool: the first call probes the OS keystore.
#[tauri::command]
pub async fn sg_vault_status(app: AppHandle) -> Result<VaultStatus, String> {
    let m = mgr(&app).await?;
    blocking(move || Ok(m.vault_status())).await
}

/// Pool + single-flight: Argon2 and the keystore.
#[tauri::command]
pub async fn sg_vault_create(app: AppHandle, passphrase: String, remember: bool) -> Result<(), String> {
    if !valid_passphrase(&passphrase) {
        return Err(bad("passphrase"));
    }
    let m = mgr(&app).await?;
    let _g = state(&app)?.kdf.try_enter().ok_or(BUSY)?;
    pooled(move || async move { m.vault_create(&passphrase, remember).await }).await
}

/// Pool + single-flight: Argon2 and the keystore (`None` reads it).
#[tauri::command]
pub async fn sg_vault_unlock(app: AppHandle, passphrase: Option<String>, remember: bool) -> Result<(), String> {
    if passphrase.as_deref().is_some_and(|p| !passphrase_entry_ok(p)) {
        return Err(bad("passphrase"));
    }
    let m = mgr(&app).await?;
    let _g = state(&app)?.kdf.try_enter().ok_or(BUSY)?;
    pooled(move || async move { m.vault_unlock(passphrase.as_deref(), remember).await }).await
}

/// Pool + single-flight: Argon2 and the keystore.
#[tauri::command]
pub async fn sg_vault_change_passphrase(app: AppHandle, old: String, new: String) -> Result<(), String> {
    if !passphrase_entry_ok(&old) || !valid_passphrase(&new) {
        return Err(bad("passphrase"));
    }
    let m = mgr(&app).await?;
    let _g = state(&app)?.kdf.try_enter().ok_or(BUSY)?;
    pooled(move || async move { m.vault_change_passphrase(&old, &new).await }).await
}

/// Pool: keystore write.
#[tauri::command]
pub async fn sg_vault_set_remember(app: AppHandle, on: bool) -> Result<(), String> {
    let m = mgr(&app).await?;
    blocking(move || m.vault_set_remember(on)).await
}

/// Async worker: only takes short in-memory locks.
#[tauri::command]
pub async fn sg_state(app: AppHandle) -> Result<Vec<ServerView>, String> {
    Ok(mgr(&app).await?.state())
}

/// Async worker: network and key generation only.
#[tauri::command]
pub async fn sg_prepare_join(app: AppHandle, url: String, cert_sha256: Option<String>) -> Result<Prepared, String> {
    if !valid_server_url(&url) {
        return Err(bad("url"));
    }
    if cert_sha256.as_deref().is_some_and(|c| !valid_sha256(c)) {
        return Err(bad("fingerprint"));
    }
    mgr(&app).await?.prepare_join(&url, cert_sha256).await.map_err(|e| err_string(&e))
}

/// Async worker: network; the vault seal inside the manager is offloaded by it.
#[tauri::command]
pub async fn sg_join(
    app: AppHandle,
    pending: u32,
    invite: String,
    password: Option<String>,
    name: String,
) -> Result<String, String> {
    if !valid_invite(&invite) {
        return Err(bad("invite"));
    }
    if password.as_deref().is_some_and(|p| !valid_password(p)) {
        return Err(bad("password"));
    }
    let name = clean_name(&name).ok_or_else(|| bad("name"))?;
    mgr(&app).await?.join(pending, &invite, password, &name).await.map_err(|e| err_string(&e))
}

/// Pool.
#[tauri::command]
pub async fn sg_cancel_join(app: AppHandle, pending: u32) -> Result<(), String> {
    let m = mgr(&app).await?;
    blocking(move || {
        m.cancel_join(pending);
        Ok(())
    })
    .await
}

/// Async worker: network.
#[tauri::command]
pub async fn sg_request(app: AppHandle, server_id: String, msg: ClientMsg) -> Result<ServerMsg, String> {
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    if !valid_request(&msg) {
        return Err(bad("request"));
    }
    mgr(&app).await?.request(&server_id, msg).await.map_err(|e| err_string(&e))
}

/// Async worker: network; the vault seal inside the manager is offloaded by it.
#[tauri::command]
pub async fn sg_leave(app: AppHandle, server_id: String) -> Result<(), String> {
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    let m = mgr(&app).await?;
    end_voice(&app, &m, Some(&server_id)).await;
    m.leave(&server_id).await.map_err(|e| err_string(&e))
}

/// Ends the voice session (only if it is on `only`, when given) on both
/// sides before an operation that takes the server or the vault away:
/// `Manager::voice_leave` (emits `Left`, errors ignored), then the audio.
/// Done first, so whatever the operation's result, UI, Manager and shell
/// agree that voice ended.
async fn end_voice(app: &AppHandle, m: &SgManager, only: Option<&str>) {
    let Some(st) = app.try_state::<crate::AppState>() else { return };
    let server = crate::funk::current(&st).or_else(|| m.voice_channel()).map(|(s, _)| s);
    let Some(server) = server.filter(|s| only.is_none_or(|o| o == s)) else { return };
    let _ = m.voice_leave(&server).await;
    crate::funk::end_funk(&st);
}

/// Pool: vault seal.
#[tauri::command]
pub async fn sg_remove_local(app: AppHandle, server_id: String) -> Result<(), String> {
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    let m = mgr(&app).await?;
    end_voice(&app, &m, Some(&server_id)).await;
    blocking(move || m.remove_local(&server_id)).await
}

/// Pool: vault seal. Only accepted for a server that is stopped on a changed
/// certificate and only for the fingerprint it presented.
#[tauri::command]
pub async fn sg_accept_cert(app: AppHandle, server_id: String, sha256: String) -> Result<(), String> {
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    if !valid_sha256(&sha256) {
        return Err(bad("fingerprint"));
    }
    let m = mgr(&app).await?;
    if !cert_change_matches(&m.state(), &server_id, &sha256) {
        return Err(bad("fingerprint"));
    }
    blocking(move || m.accept_cert(&server_id, &sha256)).await
}

/// Pool.
#[tauri::command]
pub async fn sg_reconnect(app: AppHandle, server_id: String) -> Result<(), String> {
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    let m = mgr(&app).await?;
    blocking(move || m.reconnect(&server_id)).await
}

/// Pool: server mode was switched off. Disconnects every server and locks the
/// vault (`Manager::lock`); refused (and nothing locked) if an identity held
/// only in memory cannot be written first. Takes the KDF single-flight: an
/// unlock still running would otherwise finish after the lock and reconnect
/// every server with the mode off, so that case is refused as `"busy"`.
/// Once past the single-flight, voice ends first (`end_voice`): with server
/// mode off the microphone closes, and the Manager leaves the channel too,
/// even if the lock itself is then refused. A `"busy"` refusal returns before
/// that and changes nothing, voice included; the UI keeps the switch on and
/// says why.
#[tauri::command]
pub async fn sg_lock(app: AppHandle) -> Result<(), String> {
    let m = mgr(&app).await?;
    let _g = state(&app)?.kdf.try_enter().ok_or(BUSY)?;
    end_voice(&app, &m, None).await;
    blocking(move || m.lock()).await
}

// ---------------------------------------------------------------------------
// Server voice ("Funk")
// ---------------------------------------------------------------------------

/// How long after a successful `sg_voice_join` the shell re-sends what the
/// UI may have dropped while its join was in flight (`funk::after_join`).
const AFTER_JOIN: std::time::Duration = std::time::Duration::from_millis(200);

/// The shell's app state (audio ownership, Funk); `"unavailable"` if absent.
fn app_state(app: &AppHandle) -> Result<State<'_, crate::AppState>, String> {
    app.try_state::<crate::AppState>().ok_or_else(|| UNAVAILABLE.to_string())
}

/// Validated `sg_voice_join` arguments: ids and the two device names (the
/// mesh `connect` rule: trimmed, empty = default, at most 256 bytes).
type VoiceJoinArgs = (Option<String>, Option<String>);

fn voice_join_args(
    server_id: &str,
    channel_id: &str,
    input_device: Option<String>,
    output_device: Option<String>,
) -> Result<VoiceJoinArgs, String> {
    if !valid_server_id(server_id) {
        return Err(bad("server-id"));
    }
    if !valid_id(channel_id) {
        return Err(bad("channel-id"));
    }
    let input = crate::clean_device(input_device).map_err(|_| bad("device"))?;
    let output = crate::clean_device(output_device).map_err(|_| bad("device"))?;
    Ok((input, output))
}

/// Whether a failed `Manager::voice_join` is followed by `voice_leave`: a
/// join that timed out may still be activated by a late `VoiceJoined`, which
/// would leave the user listed in the channel with no audio. Not for
/// `VoiceBusy` (another voice operation owns the session) or `Locked` (no
/// voice at all).
fn leave_after_failed_join(e: &SgError) -> bool {
    !matches!(e, SgError::VoiceBusy | SgError::Locked)
}

/// Async worker: enters the voice channel `channel_id` of `server_id`.
/// Refused with `"mesh-active"` while a mesh/serverless session runs,
/// `"audio"` if the devices cannot be opened, otherwise the manager's code
/// (`"voice-busy"`, `"channel-full"`, `"forbidden"`, `"timeout"`, …), or the
/// `Left` reason (else `"offline"`) of a session that ended before this
/// returned. A Funk session that already runs is left first: switching
/// channels is one call. Resolves as soon as the server accepted the session.
/// `e2e_only` is the UI's "Nur E2E senden" for this server: the session
/// starts with it (see `sg_voice_set_e2e_only`).
///
/// Contract with the UI: while this call is in flight the UI drops every
/// voice event except `joined` / `mode_changed` of the target channel and
/// `peer`. So
/// every outcome is carried by the result itself (an error means "not in
/// voice"), and ~200 ms after a success the shell re-sends what may have been
/// dropped: the session's `Left` if it already ended, else its last
/// `transport` (`funk::after_join`).
#[tauri::command]
pub async fn sg_voice_join(
    app: AppHandle,
    server_id: String,
    channel_id: String,
    input_device: Option<String>,
    output_device: Option<String>,
    e2e_only: bool,
) -> Result<(), String> {
    let (input, output) = voice_join_args(&server_id, &channel_id, input_device, output_device)?;
    let m = mgr(&app).await?;
    // Before the session exists: it starts with the switch as the UI has
    // it. A join that asks for the lock does not go on without it.
    if let Err(e) = m.voice_set_e2e_only(&server_id, e2e_only).await {
        if e2e_only {
            return Err(err_string(&e));
        }
    }
    let st = app_state(&app)?;
    // Held until the Funk is stored (lock rule in funk.rs).
    let _owner = st.audio_owner.lock().await;
    crate::funk::may_join_funk(&crate::funk::busy(&st))?;
    let joining = crate::funk::begin_join(&st);
    // A commander that switches channels on the same server stays one: the
    // status is asked for again in the new channel (below).
    let keep_commander = match crate::funk::current(&st) {
        Some((old, _)) if old == server_id => commander_of(&m.state(), &server_id),
        _ => None,
    };
    if let Some((old, _)) = crate::funk::current(&st) {
        // Leaving must succeed locally whatever the server says.
        let _ = m.voice_leave(&old).await;
        crate::funk::end_funk(&st);
    }
    joining.old_session_left();
    let (sid, cid, m2) = (server_id.clone(), channel_id.clone(), m.clone());
    let funk = crate::funk::join_with(
        server_id.clone(),
        channel_id.clone(),
        move || companion_core::AudioRig::open(input, output),
        |io| async move {
            let io = VoiceIo { opus_rx: io.opus_rx, play_tx: io.decode_tx, bitrate: io.bitrate };
            match m2.voice_join(&sid, &cid, io).await {
                Ok(()) => Ok(()),
                Err(e) => {
                    if leave_after_failed_join(&e) {
                        let _ = m2.voice_leave(&sid).await;
                    }
                    Err(err_string(&e))
                }
            }
        },
    )
    .await?;
    let joins = joining.joins();
    let want = Some((server_id.clone(), channel_id));
    let session = joining.store_confirmed(funk, || m.voice_channel() == want)?;
    if let Some(me) = keep_commander {
        let (m3, sid, handle) = (m.clone(), server_id.clone(), app.clone());
        tauri::async_runtime::spawn(async move {
            // Refused (the new channel has a commander, or the right is
            // gone): the bar says so; an offline server says nothing.
            if let Err(singularity_client::manager::SgError::Server { code, .. }) = m3.voice_commander(&sid, &me, true).await {
                let ev = VoiceEvent::CommanderLost { taken: code == singularity_protocol::ERR_COMMANDER_TAKEN };
                let _ = handle.emit(EVENT, ClientEvent::Voice { server_id: sid, ev });
            }
        });
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(AFTER_JOIN).await;
        let Some(st) = handle.try_state::<crate::AppState>() else { return };
        let ev = match crate::funk::after_join(&st, joins, session, &server_id) {
            crate::funk::AfterJoin::Nothing => return,
            crate::funk::AfterJoin::Transport(udp) => VoiceEvent::Transport { udp },
            crate::funk::AfterJoin::Left(reason) => VoiceEvent::Left { reason },
        };
        let _ = handle.emit(EVENT, ClientEvent::Voice { server_id, ev });
    });
    Ok(())
}

/// My user id on `server_id` if the server shows me as a commander there.
fn commander_of(views: &[singularity_client::manager::ServerView], server_id: &str) -> Option<String> {
    let v = views.iter().find(|v| v.server_id == server_id)?;
    let s = v.snapshot.as_ref()?;
    s.voice.iter().any(|x| x.user_id == v.user_id && x.commander).then(|| v.user_id.clone())
}

/// Async worker: leaves server voice. Always ends the audio locally; a
/// refusal or an offline server is ignored.
///
/// Contract with the UI: a leave that arrives while a `sg_voice_join` has not
/// yet reached the Manager finds no session there and is a no-op; the UI
/// undoes that join itself once its result arrives (it calls this again).
#[tauri::command]
pub async fn sg_voice_leave(app: AppHandle) -> Result<(), String> {
    let st = app_state(&app)?;
    let m = match mgr(&app).await {
        Ok(m) => m,
        Err(e) => {
            crate::funk::end_funk(&st);
            return Err(e);
        }
    };
    let server = crate::funk::current(&st).or_else(|| m.voice_channel()).map(|(s, _)| s);
    if let Some(server) = server {
        let _ = m.voice_leave(&server).await;
    }
    crate::funk::end_funk(&st);
    Ok(())
}

/// Async worker: mute / deafen in the running voice session; nothing to do
/// without one.
#[tauri::command]
pub async fn sg_voice_set_state(app: AppHandle, muted: bool, deafened: bool) -> Result<(), String> {
    state(&app)?;
    let st = app_state(&app)?;
    let Some((server, _)) = crate::funk::current(&st) else { return Ok(()) };
    mgr(&app).await?.voice_set_state(&server, muted, deafened).await.map_err(|e| err_string(&e))
}

/// One whisper list as the webview sends it.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct WhisperListIn {
    pub slot: u8,
    pub channels: Vec<String>,
    pub users: Vec<String>,
}

/// At most one list per slot 1..=8, each with at most 32 channels and 64
/// persons, every id well-formed and named once.
fn valid_whisper_lists(lists: &[WhisperListIn]) -> bool {
    let ids_ok = |ids: &[String], max: usize| {
        let mut seen = std::collections::HashSet::new();
        ids.len() <= max && ids.iter().all(|id| valid_id(id) && seen.insert(id))
    };
    let mut slots = std::collections::HashSet::new();
    lists.len() <= singularity_protocol::MAX_WHISPER_LISTS
        && lists.iter().all(|l| {
            (1..=8).contains(&l.slot)
                && slots.insert(l.slot)
                && ids_ok(&l.channels, singularity_protocol::MAX_LIST_CHANNELS)
                && ids_ok(&l.users, singularity_protocol::MAX_LIST_USERS)
        })
}

/// One expected fingerprint of a hand-over: the member and the
/// fingerprint the user chose or confirmed it with.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ExpectedIn {
    pub user: String,
    pub fingerprint: String,
}

/// At most `MAX_EXPECTED` entries, each a well-formed id and a fingerprint
/// of hex digits and spaces (at most 64 characters, at least one digit).
fn valid_expected(expected: &[ExpectedIn]) -> bool {
    let fp_ok = |f: &str| f.len() <= 64 && f.chars().all(|c| c.is_ascii_hexdigit() || c == ' ') && f.chars().any(|c| c.is_ascii_hexdigit());
    expected.len() <= singularity_client::manager::MAX_EXPECTED && expected.iter().all(|e| valid_id(&e.user) && fp_ok(&e.fingerprint))
}

/// `None` (stop), 0 (own channel), 1..=8 (whisper list), 9 (command circle).
fn valid_transmit_slot(slot: Option<u8>) -> bool {
    slot.is_none_or(|s| s <= 9)
}

/// Async worker: hands the voice session on `server_id` the user's whole
/// whisper setup in one step: all lists (a slot that is not named is
/// deleted) and the fingerprints the user expects of the persons in them
/// and of its confirmed contacts. The client core checks those against its
/// own member list and answers with what is in force (`rev`, and the
/// members held back as `distrusted`).
///
/// Errors: `"not-in-voice"` unless the running Funk session is on
/// `server_id`; `"stale"` for a `rev` that is not newer than the one in
/// force (nothing changes); `"invalid"` for a setup that does not validate.
/// After `"invalid"` the session releases no whisper key until a valid
/// hand-over: what the UI shows and what is in force never drift apart
/// silently.
#[tauri::command]
pub async fn sg_voice_set_trust(
    app: AppHandle,
    server_id: String,
    rev: u64,
    lists: Vec<WhisperListIn>,
    expected: Vec<ExpectedIn>,
) -> Result<singularity_client::manager::TrustAck, String> {
    use singularity_client::manager::{TrustSpec, WhisperList};
    state(&app)?;
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    let st = app_state(&app)?;
    if crate::funk::current(&st).is_none_or(|(server, _)| server != server_id) {
        return Err("not-in-voice".into());
    }
    let m = mgr(&app).await?;
    if !valid_whisper_lists(&lists) || !valid_expected(&expected) {
        // Refused by the core as well, which then holds everything back.
        let _ = m.voice_set_trust(&server_id, TrustSpec::unreadable(rev)).await;
        return Err("invalid".into());
    }
    let spec = TrustSpec {
        rev,
        lists: lists.into_iter().map(|l| WhisperList { slot: l.slot, channels: l.channels, users: l.users }).collect(),
        expected: expected.into_iter().map(|e| (e.user, e.fingerprint)).collect(),
    };
    m.voice_set_trust(&server_id, spec).await.map_err(|e| match e {
        SgError::Server { code, .. } => code,
        SgError::Other(_) => "invalid".into(),
        e => err_string(&e),
    })
}

/// Async worker: switches "send end-to-end only" for `server_id`. The
/// client core keeps it (also without a voice session) and enforces it
/// itself: with it on, nothing is sent into a channel in the standard mode
/// until `sg_voice_allow_standard`. The lock is reported as the voice event
/// `channel_lock`.
#[tauri::command]
pub async fn sg_voice_set_e2e_only(app: AppHandle, server_id: String, on: bool) -> Result<(), String> {
    state(&app)?;
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    mgr(&app).await?.voice_set_e2e_only(&server_id, on).await.map_err(|e| err_string(&e))
}

/// Async worker: the user agrees to send into `channel_id` of `server_id`
/// although it runs in the standard mode. Holds for the running voice
/// session and its current mode only. `"not-in-voice"` unless the running
/// Funk session is in exactly that channel.
#[tauri::command]
pub async fn sg_voice_allow_standard(app: AppHandle, server_id: String, channel_id: String) -> Result<(), String> {
    state(&app)?;
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    if !valid_id(&channel_id) {
        return Err(bad("channel-id"));
    }
    let st = app_state(&app)?;
    if crate::funk::current(&st) != Some((server_id.clone(), channel_id.clone())) {
        return Err("not-in-voice".into());
    }
    mgr(&app).await?.voice_allow_standard(&server_id, &channel_id).await.map_err(|e| err_string(&e))
}

/// Sync, no lock but the session's own: which target the captured voice
/// goes to in the running Funk session, or stop. Never takes
/// `AppState.audio_owner`, like every transmit command. Nothing to do
/// without a session.
#[tauri::command]
pub fn sg_voice_transmit_slot(app: AppHandle, slot: Option<u8>) -> Result<(), String> {
    state(&app)?;
    if !valid_transmit_slot(slot) {
        return Err("invalid".into());
    }
    let st = app_state(&app)?;
    if let Some(f) = st.funk.lock().unwrap().as_ref() {
        f.set_transmit_slot(slot);
    }
    Ok(())
}

/// Async worker: on `server_id`, take or give up the commander status of
/// my voice channel (my own id), or appoint or remove another member (that
/// needs no voice session of my own, only the right). The server's refusal
/// comes back as its code (`not-in-voice`, `commander-taken`, `forbidden`).
#[tauri::command]
pub async fn sg_voice_commander(app: AppHandle, server_id: String, user_id: String, on: bool) -> Result<(), String> {
    state(&app)?;
    if !valid_id(&server_id) || !valid_id(&user_id) {
        return Err("invalid".into());
    }
    mgr(&app).await?.voice_commander(&server_id, &user_id, on).await.map_err(|e| err_string(&e))
}

/// Async worker: block or allow `user_id`'s direct whisper to me on
/// `server_id`. Works without a voice session (the server stores it).
#[tauri::command]
pub async fn sg_whisper_block(app: AppHandle, server_id: String, user_id: String, on: bool) -> Result<(), String> {
    state(&app)?;
    if !valid_id(&server_id) || !valid_id(&user_id) {
        return Err("invalid".into());
    }
    mgr(&app).await?.whisper_block(&server_id, &user_id, on).await.map_err(|e| err_string(&e))
}

/// What the webview may send as a message text: what the server would
/// store (`clean_text`: 1..=4000 characters after trimming, no control
/// characters but line break and tab). Checked here so a refusal costs no
/// round trip and nothing oversized crosses into the manager.
fn valid_text(text: &str) -> bool {
    // Bytes first: a cheap bound before the text is walked.
    text.len() <= singularity_protocol::MAX_TEXT_CHARS * 4 + 64 && singularity_protocol::clean_text(text).is_some()
}

/// Ids of a text command: the server and the channel.
fn valid_text_target(server_id: &str, channel_id: &str) -> bool {
    valid_server_id(server_id) && valid_id(channel_id)
}

/// A fresh nonce for `sg_text_send`. The UI keeps it with the pending
/// message and sends it again on a retry, so a message is never doubled.
#[tauri::command]
pub fn sg_text_nonce() -> String {
    singularity_client::manager::Manager::new_text_nonce()
}

/// Async worker: writes `text` into a text channel or the chat of a voice
/// channel and returns the stored message. The server can read it.
/// `"invalid"` for a text, nonce or id that does not validate; otherwise
/// the manager's code (`"forbidden"`, `"limit"`, `"not-found"`,
/// `"offline"`, `"timeout"`). After `"offline"` or `"timeout"` the UI
/// retries with the same nonce. `reply_to`: the id of the message of the
/// same channel this one answers (`"not-found"` if it is gone).
#[tauri::command]
pub async fn sg_text_send(
    app: AppHandle,
    server_id: String,
    channel_id: String,
    nonce: String,
    text: String,
    reply_to: Option<String>,
    files: Vec<String>,
) -> Result<singularity_protocol::Message, String> {
    state(&app)?;
    // With files the text may be empty; otherwise it must be a message.
    let text_ok = if files.is_empty() { valid_text(&text) } else { text.trim().is_empty() || valid_text(&text) };
    if !valid_text_target(&server_id, &channel_id)
        || !singularity_protocol::valid_text_nonce(&nonce)
        || !text_ok
        || reply_to.as_deref().is_some_and(|r| !valid_id(r))
        || !valid_file_ids(&files)
    {
        return Err("invalid".into());
    }
    mgr(&app).await?.text_send(&server_id, &channel_id, &nonce, &text, reply_to.as_deref(), &files).await.map_err(|e| err_string(&e))
}

/// Async worker: searches the messages I may read on `server_id`, in
/// `channel_id` or (`null`) in all channels: `{ messages, more }`, newest
/// first. `"invalid"` for a query below two or above 100 characters.
#[tauri::command]
pub async fn sg_text_search(app: AppHandle, server_id: String, query: String, channel_id: Option<String>) -> Result<singularity_client::manager::TextPage, String> {
    state(&app)?;
    if !valid_server_id(&server_id) || query.len() > 1024 || singularity_protocol::clean_query(&query).is_none() || channel_id.as_deref().is_some_and(|c| !valid_id(c)) {
        return Err("invalid".into());
    }
    mgr(&app).await?.text_search(&server_id, &query, channel_id.as_deref()).await.map_err(|e| err_string(&e))
}

/// Async worker: sends a GIF from KLIPY's search as a message: the
/// reference only. `"invalid"` unless it is a well-formed reference to
/// KLIPY's media hosts (`gif_ok`): the webview picked it, but what goes out
/// is checked here.
#[tauri::command]
pub async fn sg_gif_send(
    app: AppHandle,
    server_id: String,
    channel_id: String,
    nonce: String,
    gif: singularity_protocol::GifRef,
    reply_to: Option<String>,
) -> Result<singularity_protocol::Message, String> {
    state(&app)?;
    if !valid_text_target(&server_id, &channel_id)
        || !singularity_protocol::valid_text_nonce(&nonce)
        || !singularity_protocol::gif_ok(&gif)
        || reply_to.as_deref().is_some_and(|r| !valid_id(r))
    {
        return Err("invalid".into());
    }
    mgr(&app).await?.gif_send(&server_id, &channel_id, &nonce, gif, reply_to.as_deref()).await.map_err(|e| match e {
        SgError::Other(_) => "invalid".to_string(),
        e => err_string(&e),
    })
}

/// At most ten file ids, each well-formed and named once.
fn valid_file_ids(files: &[String]) -> bool {
    files.len() <= singularity_protocol::MAX_MESSAGE_FILES && files.iter().enumerate().all(|(i, f)| valid_id(f) && !files[..i].contains(f))
}

/// One file the user picked: the handle to name it by, and what the UI
/// shows. Never its path.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PickedFile {
    pub handle: String,
    pub name: String,
    pub size: u64,
}

/// Files picked and not yet uploaded that the shell remembers at most.
const MAX_PICKED: usize = 64;

/// A file waiting for its upload.
enum Picked {
    /// Chosen in the file dialog: read when it is uploaded.
    Path(PathBuf),
    /// Dropped or pasted into the webview, which never learns a path: the
    /// cleaned name and the content.
    Taken { name: String, bytes: Arc<Vec<u8>> },
}

type Picks = std::collections::HashMap<String, Picked>;

/// The largest file `sg_file_take` accepts. Far below the client core's
/// `MAX_TRANSFER_BYTES` (512 MB) on purpose: such a file exists in the
/// webview, in the IPC request and here at the same time, and where the
/// IPC falls back to JSON every byte becomes a number. The file dialog has
/// no such cost and stays the way for anything larger. The webview checks
/// the same number first (`TAKE_MAX_BYTES` in `sgtext.ts`).
const MAX_TAKEN_BYTES: u64 = 64 * 1024 * 1024;
/// All taken files that wait for their upload, together.
const MAX_TAKEN_HELD: u64 = 256 * 1024 * 1024;
// The ceiling never exceeds what the client core transfers.
const _: () = assert!(MAX_TAKEN_BYTES <= singularity_client::files::MAX_TRANSFER_BYTES);
/// Request header of `sg_file_take` with the percent-encoded file name.
const TAKE_NAME_HEADER: &str = "sg-file-name";
/// Longest value of that header (120 characters of four bytes, encoded,
/// would be 1440).
const MAX_TAKE_NAME_HEADER: usize = 2048;

/// Decodes `%XX` escapes into UTF-8 text. `None` for a broken escape or
/// bytes that are no UTF-8.
fn percent_decode(raw: &str) -> Option<String> {
    let b = raw.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The name of a taken file from its header: decoded and cleaned like
/// every file name (last path component, no control characters, bounded).
/// `None` without a usable name.
fn taken_name(header: Option<&str>) -> Option<String> {
    let raw = header?;
    if raw.len() > MAX_TAKE_NAME_HEADER {
        return None;
    }
    singularity_protocol::clean_file_name(&percent_decode(raw)?)
}

/// Whether a taken file of `len` bytes is accepted while `held` bytes of
/// earlier ones still wait: `"file-empty"`, or `"take-limit"`.
fn taken_size_ok(len: u64, held: u64) -> Result<(), &'static str> {
    if len == 0 {
        return Err("file-empty");
    }
    if len > MAX_TAKEN_BYTES || held.saturating_add(len) > MAX_TAKEN_HELD {
        return Err("take-limit");
    }
    Ok(())
}

/// The content of an `sg_file_take` request: the raw body, or, where the
/// webview had to fall back to the JSON channel, an array of byte values.
/// The length is checked before anything is copied.
fn taken_bytes(body: &tauri::ipc::InvokeBody) -> Result<Vec<u8>, &'static str> {
    match body {
        tauri::ipc::InvokeBody::Raw(b) => {
            taken_size_ok(b.len() as u64, 0)?;
            Ok(b.clone())
        }
        tauri::ipc::InvokeBody::Json(serde_json::Value::Array(xs)) => {
            taken_size_ok(xs.len() as u64, 0)?;
            xs.iter().map(|x| x.as_u64().and_then(|n| u8::try_from(n).ok()).ok_or("invalid")).collect()
        }
        _ => Err("invalid"),
    }
}

/// Bytes of taken files that wait in `picks`.
fn taken_held(picks: &Picks) -> u64 {
    picks.values().map(|p| if let Picked::Taken { bytes, .. } = p { bytes.len() as u64 } else { 0 }).sum()
}

/// Remembers a taken file under `handle`, within the same bounds as picked
/// ones plus the memory budget.
fn store_taken(picks: &mut Picks, handle: String, name: String, bytes: Vec<u8>) -> Result<PickedFile, &'static str> {
    if picks.len() >= MAX_PICKED {
        picks.clear();
    }
    let size = bytes.len() as u64;
    taken_size_ok(size, taken_held(picks))?;
    picks.insert(handle.clone(), Picked::Taken { name: name.clone(), bytes: Arc::new(bytes) });
    Ok(PickedFile { handle, name, size })
}

#[cfg(desktop)]
fn pick_files(app: &AppHandle) -> Result<Vec<PathBuf>, String> {
    let picked = app.dialog().file().set_title("subraum").blocking_pick_files().unwrap_or_default();
    picked.into_iter().map(|p| p.into_path().map_err(|e| format!("error:{e}"))).collect()
}

#[cfg(not(desktop))]
fn pick_files(_app: &AppHandle) -> Result<Vec<PathBuf>, String> {
    Err(UNAVAILABLE.to_string())
}

#[cfg(desktop)]
fn pick_save_as(app: &AppHandle, name: &str) -> Result<Option<PathBuf>, String> {
    let picked = app.dialog().file().set_title("subraum").set_file_name(name).blocking_save_file();
    picked.map(|p| p.into_path().map_err(|e| format!("error:{e}"))).transpose()
}

#[cfg(not(desktop))]
fn pick_save_as(_app: &AppHandle, _name: &str) -> Result<Option<PathBuf>, String> {
    Err(UNAVAILABLE.to_string())
}

/// Opens the native file dialog and remembers what the user chose. Returns
/// at most ten files as `{ handle, name, size }`; an empty list = cancelled.
/// Directories and files that cannot be read are left out.
#[tauri::command]
pub async fn sg_file_pick(app: AppHandle) -> Result<Vec<PickedFile>, String> {
    mgr(&app).await?;
    let a2 = app.clone();
    let paths = tauri::async_runtime::spawn_blocking(move || pick_files(&a2)).await.map_err(|e| format!("error:{e}"))??;
    let sg = state(&app)?;
    let mut out = Vec::new();
    let mut picked = sg.picked.lock().unwrap_or_else(|e| e.into_inner());
    for path in paths.into_iter().take(singularity_protocol::MAX_MESSAGE_FILES) {
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if !meta.is_file() {
            continue;
        }
        if picked.len() >= MAX_PICKED {
            picked.clear();
        }
        let handle = singularity_client::manager::Manager::new_text_nonce();
        out.push(PickedFile { handle: handle.clone(), name: file_name_of(&path), size: meta.len() });
        picked.insert(handle, Picked::Path(path));
    }
    Ok(out)
}

/// Takes a file the user dropped onto or pasted into the webview, which
/// has its content but no path: the request body is the content (raw, not
/// JSON), the header `sg-file-name` its percent-encoded name. Returns the
/// same `{ handle, name, size }` as `sg_file_pick`, with the cleaned name;
/// the content waits in memory until `sg_file_upload` or `sg_file_forget`.
/// `"invalid"` without a usable name or content, `"file-empty"`,
/// `"take-limit"` beyond 64 MB (or 256 MB waiting in all).
#[tauri::command]
pub async fn sg_file_take(app: AppHandle, request: tauri::ipc::Request<'_>) -> Result<PickedFile, String> {
    let sg = state(&app)?;
    let name = taken_name(request.headers().get(TAKE_NAME_HEADER).and_then(|v| v.to_str().ok())).ok_or("invalid")?;
    let bytes = taken_bytes(request.body())?;
    mgr(&app).await?;
    let handle = singularity_client::manager::Manager::new_text_nonce();
    let mut picked = sg.picked.lock().unwrap_or_else(|e| e.into_inner());
    Ok(store_taken(&mut picked, handle, name, bytes)?)
}

/// Forgets a picked or taken file (the user removed it from the message).
#[tauri::command]
pub fn sg_file_forget(app: AppHandle, handle: String) -> Result<(), String> {
    state(&app)?.picked.lock().unwrap_or_else(|e| e.into_inner()).remove(&handle);
    Ok(())
}

/// Async worker: uploads the picked file `handle` into `channel_id` and
/// returns its file id, to be named in `sg_text_send` within a few minutes.
/// `"invalid"` for an unknown handle (each uploads once) or bad ids,
/// `"file-read"` if the file cannot be read any more, otherwise the
/// manager's code (`"forbidden"`, `"limit"`, `"offline"`, …).
#[tauri::command]
pub async fn sg_file_upload(app: AppHandle, server_id: String, channel_id: String, handle: String) -> Result<String, String> {
    let sg = state(&app)?;
    if !valid_text_target(&server_id, &channel_id) {
        return Err("invalid".into());
    }
    // The handle is forgotten only once the upload succeeded, so a failed
    // one can be tried again without picking the file a second time.
    enum Source {
        Path(PathBuf),
        Taken(String, Arc<Vec<u8>>),
    }
    let source = match sg.picked.lock().unwrap_or_else(|e| e.into_inner()).get(&handle) {
        Some(Picked::Path(p)) => Source::Path(p.clone()),
        Some(Picked::Taken { name, bytes }) => Source::Taken(name.clone(), bytes.clone()),
        None => return Err("invalid".into()),
    };
    let m = mgr(&app).await?;
    let (name, bytes) = match source {
        Source::Path(path) => {
            let name = file_name_of(&path);
            let bytes = tauri::async_runtime::spawn_blocking(move || {
                let size = std::fs::metadata(&path).map_err(|_| "file-read".to_string())?.len();
                if size == 0 || size > singularity_client::files::MAX_TRANSFER_BYTES {
                    return Err("limit".to_string());
                }
                std::fs::read(&path).map_err(|_| "file-read".to_string())
            })
            .await
            .map_err(|e| format!("error:{e}"))??;
            (name, bytes)
        }
        // The upload consumes its bytes; the copy here stays for a retry.
        Source::Taken(name, bytes) => (name, bytes.as_ref().clone()),
    };
    let id = m.file_upload(&server_id, &channel_id, &name, bytes).await.map_err(|e| match e {
        SgError::Other(_) => "transfer".to_string(),
        e => err_string(&e),
    })?;
    state(&app)?.picked.lock().unwrap_or_else(|e| e.into_inner()).remove(&handle);
    Ok(id)
}

/// Async worker: the bytes of an image attached to a message, for the
/// history view (the webview cannot reach a server itself). Only what this
/// client itself recognises as PNG, JPEG, GIF or WebP by its first bytes,
/// and at most `MAX_INLINE_IMAGE_BYTES`: what a server claims about a file
/// is not believed. `"invalid"` otherwise.
#[tauri::command]
pub async fn sg_file_image(app: AppHandle, server_id: String, channel_id: String, file_id: String) -> Result<tauri::ipc::Response, String> {
    state(&app)?;
    if !valid_text_target(&server_id, &channel_id) || !valid_id(&file_id) {
        return Err("invalid".into());
    }
    let bytes = mgr(&app)
        .await?
        .file_download(&server_id, &channel_id, &file_id, singularity_protocol::MAX_INLINE_IMAGE_BYTES)
        .await
        .map_err(|e| match e {
            SgError::Other(_) => "transfer".to_string(),
            e => err_string(&e),
        })?;
    if singularity_protocol::sniff_image(&bytes[..bytes.len().min(16)]).is_none() {
        return Err("invalid".into());
    }
    Ok(tauri::ipc::Response::new(bytes))
}

/// Async worker: saves a file of a message where the user says. Asks with
/// the native save dialog (the cleaned `name` as the suggestion); the shell
/// never opens or runs what it wrote. `false` = cancelled.
#[tauri::command]
pub async fn sg_file_save(app: AppHandle, server_id: String, channel_id: String, file_id: String, name: String) -> Result<bool, String> {
    state(&app)?;
    if !valid_text_target(&server_id, &channel_id) || !valid_id(&file_id) || name.len() > 1024 {
        return Err("invalid".into());
    }
    let suggested = singularity_protocol::clean_file_name(&name).unwrap_or_else(|| "datei".to_string());
    let m = mgr(&app).await?;
    let a2 = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || pick_save_as(&a2, &suggested)).await.map_err(|e| format!("error:{e}"))??;
    let Some(path) = picked else { return Ok(false) };
    let bytes = m.file_download(&server_id, &channel_id, &file_id, singularity_client::files::MAX_TRANSFER_BYTES).await.map_err(|e| match e {
        SgError::Other(_) => "transfer".to_string(),
        e => err_string(&e),
    })?;
    tauri::async_runtime::spawn_blocking(move || std::fs::write(&path, bytes).map_err(|_| "file-write".to_string()))
        .await
        .map_err(|e| format!("error:{e}"))??;
    Ok(true)
}

/// Async worker: replaces the text of my own message.
#[tauri::command]
pub async fn sg_text_edit(app: AppHandle, server_id: String, channel_id: String, id: String, text: String) -> Result<(), String> {
    state(&app)?;
    if !valid_text_target(&server_id, &channel_id) || !valid_id(&id) || !valid_text(&text) {
        return Err("invalid".into());
    }
    mgr(&app).await?.text_edit(&server_id, &channel_id, &id, &text).await.map_err(|e| err_string(&e))
}

/// Async worker: deletes a message (my own, or any with the right).
#[tauri::command]
pub async fn sg_text_delete(app: AppHandle, server_id: String, channel_id: String, id: String) -> Result<(), String> {
    state(&app)?;
    if !valid_text_target(&server_id, &channel_id) || !valid_id(&id) {
        return Err("invalid".into());
    }
    mgr(&app).await?.text_delete(&server_id, &channel_id, &id).await.map_err(|e| err_string(&e))
}

/// What `sg_text_react` and `sg_text_reaction_remove` accept: ids of a
/// plausible length and an emoji that passes the protocol's shape check
/// (one emoji, at most `REACTION_MAX_BYTES`). The server checks again.
fn react_args_ok(server_id: &str, channel_id: &str, id: &str, emoji: &str) -> bool {
    valid_text_target(server_id, channel_id) && valid_id(id) && singularity_protocol::reaction_ok(emoji)
}

/// Async worker: adds (`on`) or takes back my reaction to a message. The
/// view changes with the server's event, not with this call.
#[tauri::command]
pub async fn sg_text_react(app: AppHandle, server_id: String, channel_id: String, id: String, emoji: String, on: bool) -> Result<(), String> {
    state(&app)?;
    if !react_args_ok(&server_id, &channel_id, &id, &emoji) {
        return Err("invalid".into());
    }
    mgr(&app).await?.text_react(&server_id, &channel_id, &id, &emoji, on).await.map_err(|e| err_string(&e))
}

/// Async worker: a moderator removes the reactions of members below its
/// rank with one emoji from a message. Right and rank are the server's.
#[tauri::command]
pub async fn sg_text_reaction_remove(app: AppHandle, server_id: String, channel_id: String, id: String, emoji: String) -> Result<(), String> {
    state(&app)?;
    if !react_args_ok(&server_id, &channel_id, &id, &emoji) {
        return Err("invalid".into());
    }
    mgr(&app).await?.text_reaction_remove(&server_id, &channel_id, &id, &emoji).await.map_err(|e| err_string(&e))
}

/// Async worker: one page of a channel's history, `{ messages, more }`,
/// ascending: the messages before sequence `before` (`null`: the newest).
#[tauri::command]
pub async fn sg_text_history(
    app: AppHandle,
    server_id: String,
    channel_id: String,
    before: Option<u64>,
    limit: u32,
) -> Result<singularity_client::manager::TextPage, String> {
    state(&app)?;
    if !valid_text_target(&server_id, &channel_id) || limit as usize > singularity_protocol::MAX_PAGE_MESSAGES {
        return Err("invalid".into());
    }
    mgr(&app).await?.text_history(&server_id, &channel_id, before, limit).await.map_err(|e| err_string(&e))
}

/// The running Funk session (the shell's truth, not the manager's):
/// `{ server_id, channel_id, e2e, udp }`, where `e2e` / `udp` are the mode
/// and path its events last reported (`null` = not yet, or interrupted).
/// `null` without a session.
#[tauri::command]
pub async fn sg_voice_current(app: AppHandle) -> Result<Option<crate::funk::VoiceCurrent>, String> {
    state(&app)?;
    Ok(crate::funk::current_voice(&*app_state(&app)?))
}

/// Pool + single-flight. Opens a native save dialog, then writes the export
/// there. `false` = the user cancelled.
#[tauri::command]
pub async fn sg_export(
    app: AppHandle,
    passphrase: String,
    server_id: Option<String>,
) -> Result<bool, String> {
    if !valid_passphrase(&passphrase) {
        return Err(bad("passphrase"));
    }
    if server_id.as_deref().is_some_and(|s| !valid_server_id(s)) {
        return Err(bad("server-id"));
    }
    let m = mgr(&app).await?;
    let _g = state(&app)?.kdf.try_enter().ok_or(BUSY)?;
    // Do not ask for a file when there is nothing to export yet.
    let m2 = m.clone();
    if !blocking(move || Ok(m2.vault_status().unlocked)).await? {
        return Err(err_string(&SgError::Locked));
    }
    let a2 = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || pick_save(&a2)).await.map_err(|e| format!("error:{e}"))??;
    let Some(path) = picked else { return Ok(false) };
    blocking(move || m.export(&path, &passphrase, server_id.as_deref())).await?;
    Ok(true)
}

/// Native save dialog for an export; `None` = cancelled.
#[cfg(desktop)]
fn pick_save(app: &AppHandle) -> Result<Option<PathBuf>, String> {
    let picked = app
        .dialog()
        .file()
        .set_title("subraum")
        .set_file_name("subraum-identitaet.vault")
        .add_filter("subraum", &["vault"])
        .blocking_save_file();
    picked.map(|p| p.into_path().map_err(|e| format!("error:{e}"))).transpose()
}

/// Native open dialog for an import; `None` = cancelled.
#[cfg(desktop)]
fn pick_open(app: &AppHandle) -> Result<Option<PathBuf>, String> {
    let picked = app.dialog().file().set_title("subraum").add_filter("subraum", &["vault"]).blocking_pick_file();
    picked.map(|p| p.into_path().map_err(|e| format!("error:{e}"))).transpose()
}

/// No file dialogs off the desktop (the dialog plugin is not registered there).
#[cfg(not(desktop))]
fn pick_save(_app: &AppHandle) -> Result<Option<PathBuf>, String> {
    Err(UNAVAILABLE.to_string())
}

#[cfg(not(desktop))]
fn pick_open(_app: &AppHandle) -> Result<Option<PathBuf>, String> {
    Err(UNAVAILABLE.to_string())
}

/// Opens a native open dialog and remembers the choice in Rust. Returns the
/// file NAME only; `None` = cancelled (which also forgets an earlier pick).
#[tauri::command]
pub async fn sg_import_pick(app: AppHandle) -> Result<Option<String>, String> {
    mgr(&app).await?;
    let a2 = app.clone();
    let path = tauri::async_runtime::spawn_blocking(move || pick_open(&a2)).await.map_err(|e| format!("error:{e}"))??;
    let name = path.as_deref().map(file_name_of);
    let sg = state(&app)?;
    *sg.import_path.lock().unwrap_or_else(|e| e.into_inner()) = path;
    Ok(name)
}

/// What the remembered import path becomes after an import of `used`
/// succeeded. It is kept while conflicts wait for the user's "replace?"
/// answer (so the replace call imports exactly the file that was reviewed),
/// and forgotten once there was nothing to ask or the replace call ran. A
/// newer pick (`stored != used`) is never touched.
fn import_path_after(stored: Option<PathBuf>, used: &Path, replace: bool, had_conflicts: bool) -> Option<PathBuf> {
    match stored {
        Some(p) if p == used && (replace || !had_conflicts) => None,
        other => other,
    }
}

/// Forgets the file chosen by `sg_import_pick` (the user declined to replace
/// conflicting identities, or left the import).
#[tauri::command]
pub async fn sg_import_cancel(app: AppHandle) -> Result<(), String> {
    let sg = state(&app)?;
    *sg.import_path.lock().unwrap_or_else(|e| e.into_inner()) = None;
    Ok(())
}

/// Pool + single-flight. Imports the file chosen by `sg_import_pick`. The
/// path is kept while the report has conflicts (the follow-up `replace: true`
/// call reuses it) and forgotten otherwise; a newer pick is left alone.
#[tauri::command]
pub async fn sg_import(app: AppHandle, passphrase: String, replace: bool) -> Result<ImportReport, String> {
    if !passphrase_entry_ok(&passphrase) {
        return Err(bad("passphrase"));
    }
    let m = mgr(&app).await?;
    let sg = state(&app)?;
    let path = sg.import_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let path = path.ok_or_else(|| "error:no file chosen".to_string())?;
    let _g = sg.kdf.try_enter().ok_or(BUSY)?;
    let used = path.clone();
    let report = blocking(move || m.import(&path, &passphrase, replace)).await?;
    let mut slot = sg.import_path.lock().unwrap_or_else(|e| e.into_inner());
    *slot = import_path_after(slot.take(), &used, replace, !report.conflicts.is_empty());
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use singularity_client::manager::{ClientEvent, ConnState};
    use singularity_protocol::ClientMsg;

    #[test]
    fn passphrase_bounds() {
        assert!(!valid_passphrase("1234567"));
        assert!(valid_passphrase("12345678"));
        assert!(valid_passphrase(&"x".repeat(256)));
        assert!(!valid_passphrase(&"x".repeat(257)));
    }

    #[test]
    fn server_url_rules() {
        assert!(valid_server_url("wss://a.example/ws"));
        assert!(valid_server_url("wss://a.example:8443/ws"));
        assert!(valid_server_url("ws://127.0.0.1:9/ws"));
        assert!(!valid_server_url("ws://a.example/ws"));
        assert!(!valid_server_url("wss://a.example/other"));
        assert!(!valid_server_url("wss://a.example"));
        assert!(!valid_server_url("wss://a.example/ws?x=1"));
        assert!(!valid_server_url(" wss://a.example/ws"));
        assert!(!valid_server_url("wss://a.example?x/ws"));
        assert!(!valid_server_url("wss://a.example#/ws"));
        assert!(!valid_server_url("wss://a.example/ws?x"));
        assert!(!valid_server_url("wss://a.example/ws#x"));
        assert!(!valid_server_url("wss://user:pw@a.example/ws"));
        assert!(!valid_server_url("wss://a.example/ws/"));
        assert!(!valid_server_url(&format!("wss://{}/ws", "a".repeat(400))));
    }

    #[test]
    fn sha256_and_server_id_shape() {
        let h = "ab".repeat(32);
        assert!(valid_sha256(&h));
        assert!(valid_sha256(&h.to_uppercase()));
        assert!(!valid_sha256(&h[..63]));
        assert!(!valid_sha256(&format!("{h}a")));
        assert!(!valid_sha256(&format!("{}g", &h[..63])));
        assert!(valid_server_id(&h));
        assert!(!valid_server_id(&h.to_uppercase()));
        assert!(!valid_server_id(&h[..63]));
        assert!(!valid_server_id(&format!("{}g", &h[..63])));
    }

    #[test]
    fn invite_charset() {
        assert!(valid_invite("abc234-xyz"));
        assert!(!valid_invite(""));
        assert!(!valid_invite("a b"));
        assert!(!valid_invite("a_b"));
        assert!(valid_invite(&"a".repeat(64)));
        assert!(!valid_invite(&"a".repeat(65)));
    }

    #[test]
    fn password_rules() {
        assert!(valid_password("x"));
        assert!(!valid_password(""));
        assert!(!valid_password("a\nb"));
        assert!(!valid_password(&"x".repeat(257)));
    }

    #[test]
    fn error_strings() {
        assert_eq!(err_string(&SgError::Locked), "locked");
        assert_eq!(err_string(&SgError::Vault(VaultError::WrongPassphrase)), "wrong-passphrase");
        assert_eq!(err_string(&SgError::Vault(VaultError::Corrupt)), "vault-corrupt");
        assert_eq!(err_string(&SgError::Vault(VaultError::UnsupportedVersion)), "vault-newer");
        assert_eq!(err_string(&SgError::Vault(VaultError::Io("disk".into()))), "vault-io");
        assert_eq!(err_string(&SgError::Server { code: "forbidden".into(), text: "x".into() }), "forbidden");
        assert_eq!(err_string(&SgError::Connect(ConnectError::UntrustedCert { sha256: "ab".into() })), "cert-untrusted:ab");
        assert_eq!(err_string(&SgError::Connect(ConnectError::CertChanged { sha256: "ab".into() })), "cert-changed:ab");
        assert_eq!(err_string(&SgError::Connect(ConnectError::Refused { code: "bad-invite".into(), text: "t".into() })), "bad-invite");
        assert_eq!(err_string(&SgError::Connect(ConnectError::ServerIdChanged)), "server-id-changed");
        assert_eq!(err_string(&SgError::Connect(ConnectError::Io("refused".into()))), "error:refused");
        assert_eq!(err_string(&SgError::AlreadyMember), "already-member");
        assert_eq!(err_string(&SgError::Offline), "offline");
        assert_eq!(err_string(&SgError::Timeout), "timeout");
        assert_eq!(err_string(&SgError::VoiceBusy), "voice-busy");
        assert_eq!(err_string(&SgError::NotInVoice), "not-in-voice");
        assert_eq!(err_string(&SgError::Other("join expired".into())), "join-expired");
        assert_eq!(err_string(&SgError::Other("unknown server".into())), "error:unknown server");
    }

    #[test]
    fn secrets_do_not_serialize() {
        let view = ServerView {
            server_id: "s".into(),
            url: "wss://a/ws".into(),
            cert_sha256: None,
            server_name: "n".into(),
            user_id: "u".into(),
            conn: ConnState::Online,
            snapshot: None,
            saved: true,
        };
        let prepared = Prepared {
            pending: 1,
            fingerprint: "AAAA".into(),
            server_id: "s".into(),
            server_name: "n".into(),
            cert_sha256: None,
            has_owner: true,
            password_required: false,
        };
        let events = [
            ClientEvent::Vault { status: VaultStatus { exists: true, unlocked: true, remember_available: false, remembered: false } },
            ClientEvent::View { view: view.clone() },
            ClientEvent::Delta { server_id: "s".into(), msg: ServerMsg::Ok { req: 1 } },
            ClientEvent::Removed { server_id: "s".into() },
            ClientEvent::Voice { server_id: "s".into(), ev: singularity_client::voice::VoiceEvent::Left { reason: "left".into() } },
        ];
        let mut all: Vec<String> = events.iter().map(|e| serde_json::to_string(e).unwrap()).collect();
        all.push(serde_json::to_string(&view).unwrap());
        all.push(serde_json::to_string(&prepared).unwrap());
        for s in all {
            for needle in ["sign_sk", "kem_sk", "passphrase"] {
                assert!(!s.contains(needle), "{needle} leaked in {s}");
            }
        }
    }

    #[test]
    fn invite_request_bounds() {
        assert!(valid_invite_request(None, None));
        assert!(valid_invite_request(Some(31_536_000), Some(1)));
        assert!(!valid_invite_request(Some(31_536_001), None));
        assert!(!valid_invite_request(Some(u64::MAX), None));
        assert!(!valid_invite_request(None, Some(0)));
    }

    #[test]
    fn import_pick_exposes_only_the_file_name() {
        assert_eq!(file_name_of(std::path::Path::new("/home/u/secret dir/id.vault")), "id.vault");
        assert_eq!(file_name_of(std::path::Path::new("/")), "");
    }

    #[test]
    fn no_command_takes_a_path() {
        // The needle is built at runtime so this test does not match itself.
        let needle = ["path", ": String"].concat();
        assert!(!include_str!("singularity.rs").contains(&needle));
    }

    #[test]
    fn request_validation() {
        let ok = |m: ClientMsg| valid_request(&m);
        assert!(ok(ClientMsg::Ping));
        assert!(ok(ClientMsg::ListInvites));
        assert!(ok(ClientMsg::CreateCategory { name: "Einsatz".into() }));
        assert!(!ok(ClientMsg::CreateCategory { name: "  ".into() }));
        assert!(!ok(ClientMsg::SetName { name: "a\nb".into() }));
        assert!(!ok(ClientMsg::SetServerName { name: "x".repeat(65) }));
        assert!(!ok(ClientMsg::RenameChannel { id: "c".into(), name: "".into() }));
        assert!(ok(ClientMsg::CreateInvite { expires_in_secs: Some(60), max_uses: Some(3) }));
        assert!(!ok(ClientMsg::CreateInvite { expires_in_secs: None, max_uses: Some(0) }));
        assert!(!ok(ClientMsg::CreateInvite { expires_in_secs: Some(u64::MAX), max_uses: None }));
        assert!(!ok(ClientMsg::Hello { proto: 1 }));
        assert!(!ok(ClientMsg::Leave));
        assert!(!ok(ClientMsg::Login { user_id: "u".into(), sig: "s".into() }));
        assert!(!ok(ClientMsg::Register {
            invite: "i".into(),
            password: None,
            name: "n".into(),
            sign_pub: "a".into(),
            kem_pub: "b".into(),
            sig: "c".into()
        }));
        assert!(!ok(ClientMsg::DeleteChannel { id: "x".repeat(65) }));
    }

    #[test]
    fn reactions_mentions_and_viewers_at_the_boundary() {
        let ok = |m: ClientMsg| valid_request(&m);
        // Reactions never pass as a plain request: they have their commands.
        assert!(!ok(ClientMsg::MsgReact { channel_id: "c".into(), id: "m".into(), emoji: "👍".into(), on: true }));
        assert!(!ok(ClientMsg::MsgReactionRemove { channel_id: "c".into(), id: "m".into(), emoji: "👍".into() }));
        // The read mark of the mentions and the viewers of a channel do.
        assert!(ok(ClientMsg::MentionsRead { channel_id: "c".into(), upto: 0 }));
        assert!(ok(ClientMsg::MentionsRead { channel_id: "c".into(), upto: u64::MAX }));
        assert!(!ok(ClientMsg::MentionsRead { channel_id: "".into(), upto: 1 }));
        assert!(!ok(ClientMsg::MentionsRead { channel_id: "x".repeat(65), upto: 1 }));
        assert!(ok(ClientMsg::GetViewers { channel_id: "c".into() }));
        assert!(!ok(ClientMsg::GetViewers { channel_id: "".into() }));
        assert!(!ok(ClientMsg::GetViewers { channel_id: "x".repeat(65) }));
    }

    #[test]
    fn react_args() {
        let server = "a".repeat(64);
        assert!(react_args_ok(&server, "c", "m", "👍"));
        assert!(react_args_ok(&server, "c", "m", "👍🏽"));
        assert!(react_args_ok(&server, "c", "m", "👨‍👩‍👧"));
        assert!(react_args_ok(&server, "c", "m", "🇩🇪"));
        // Not an emoji, more than one, or nothing.
        for emoji in ["", "a", "1", " ", "👍👍", "👍 ", "<b>", "\u{202e}"] {
            assert!(!react_args_ok(&server, "c", "m", emoji), "{emoji:?}");
        }
        assert!(!react_args_ok(&server, "c", "m", &"👍".repeat(17)));
        // The ids.
        assert!(!react_args_ok("nope", "c", "m", "👍"));
        assert!(!react_args_ok(&server, "", "m", "👍"));
        assert!(!react_args_ok(&server, "c", "", "👍"));
        assert!(!react_args_ok(&server, "c", &"x".repeat(65), "👍"));
    }

    #[test]
    fn access_request_validation() {
        use singularity_protocol::{Access, AccessTarget, ChannelKind, MAX_ACCESS_USERS, MAX_ROLES};
        let ok = |m: ClientMsg| valid_request(&m);
        let only = |roles: &[&str], users: &[&str]| Access::Only { roles: roles.iter().map(|s| s.to_string()).collect(), users: users.iter().map(|s| s.to_string()).collect() };
        let (channel, category) = (AccessTarget::Channel { id: "c".into() }, AccessTarget::Category { id: "k".into() });
        let create = |access: Access| ClientMsg::CreateChannel { category_id: "k".into(), kind: ChannelKind::Text, name: "Stab".into(), access };
        // Creating a channel carries its access.
        assert!(ok(create(Access::Inherit)) && ok(create(Access::Everyone)) && ok(create(only(&["r"], &["u"]))) && ok(create(only(&[], &[]))));
        assert!(!ok(create(only(&[""], &[]))));
        assert!(!ok(create(only(&[], &[&"x".repeat(65)]))));
        // Setting it: a category never inherits.
        for access in [Access::Everyone, Access::Inherit, only(&["r1", "r2"], &["u"])] {
            assert!(ok(ClientMsg::SetAccess { target: channel.clone(), access }));
        }
        assert!(ok(ClientMsg::SetAccess { target: category.clone(), access: Access::Everyone }));
        assert!(ok(ClientMsg::SetAccess { target: category.clone(), access: only(&["r"], &[]) }));
        assert!(!ok(ClientMsg::SetAccess { target: category.clone(), access: Access::Inherit }));
        // The lists: bounded, no id twice, no empty or oversized id.
        let many = |n: usize| (0..n).map(|i| format!("id{i}")).collect::<Vec<_>>();
        assert!(ok(ClientMsg::SetAccess { target: channel.clone(), access: Access::Only { roles: many(MAX_ROLES), users: many(MAX_ACCESS_USERS) } }));
        assert!(!ok(ClientMsg::SetAccess { target: channel.clone(), access: Access::Only { roles: many(MAX_ROLES + 1), users: vec![] } }));
        assert!(!ok(ClientMsg::SetAccess { target: channel.clone(), access: Access::Only { roles: vec![], users: many(MAX_ACCESS_USERS + 1) } }));
        assert!(!ok(ClientMsg::SetAccess { target: channel.clone(), access: only(&["r", "r"], &[]) }));
        assert!(!ok(ClientMsg::SetAccess { target: channel.clone(), access: only(&[], &["u", "u"]) }));
        assert!(!ok(ClientMsg::SetAccess { target: AccessTarget::Channel { id: "".into() }, access: Access::Everyone }));
        assert!(!ok(ClientMsg::SetAccess { target: AccessTarget::Category { id: "x".repeat(65) }, access: Access::Everyone }));
        // Reading it.
        assert!(ok(ClientMsg::GetAccess { target: channel }) && ok(ClientMsg::GetAccess { target: category }));
        assert!(!ok(ClientMsg::GetAccess { target: AccessTarget::Channel { id: "".into() } }));
        assert!(!ok(ClientMsg::GetAccess { target: AccessTarget::Category { id: "x".repeat(65) } }));
    }

    #[test]
    fn voice_request_validation() {
        // Moderation: shape only, the server decides by right and rank.
        assert!(valid_request(&ClientMsg::Kick { user_id: "u".into(), reason: "".into() }));
        assert!(!valid_request(&ClientMsg::Ban { user_id: "u".into(), reason: "a\nb".into(), ip: false }));
        for ip in [false, true] {
            assert!(valid_request(&ClientMsg::Ban { user_id: "u".into(), reason: "Spam".into(), ip }));
            assert!(!valid_request(&ClientMsg::Ban { user_id: "".into(), reason: "".into(), ip }));
        }
        for on in [false, true] {
            assert!(valid_request(&ClientMsg::VoiceServerMute { user_id: "u".into(), on }));
            assert!(!valid_request(&ClientMsg::VoiceServerMute { user_id: "".into(), on }));
            assert!(!valid_request(&ClientMsg::VoiceServerMute { user_id: "x".repeat(65), on }));
        }
        assert!(valid_request(&ClientMsg::TransferOwner { user_id: "u".into() }));
        assert!(!valid_request(&ClientMsg::TransferOwner { user_id: "".into() }));
        assert!(!valid_request(&ClientMsg::TransferOwner { user_id: "x".repeat(65) }));
        assert!(!valid_request(&ClientMsg::Kick { user_id: "".into(), reason: "".into() }));
        assert!(valid_request(&ClientMsg::CreateRole { name: "R".into(), perms: 3, rank: 10 }));
        assert!(!valid_request(&ClientMsg::CreateRole { name: "R".into(), perms: 1 << 40, rank: 10 }));
        assert!(!valid_request(&ClientMsg::CreateRole { name: " ".into(), perms: 0, rank: 10 }));
        assert!(!valid_request(&ClientMsg::UpdateRole { id: "r".into(), name: "R".into(), perms: 0, rank: 5000 }));
        assert!(valid_request(&ClientMsg::SetMemberRoles { user_id: "u".into(), roles: vec!["moderator".into()] }));
        assert!(!valid_request(&ClientMsg::SetMemberRoles { user_id: "u".into(), roles: vec!["".into()] }));
        assert!(valid_request(&ClientMsg::VoiceMove { user_id: "u".into(), channel_id: "c".into() }));
        assert!(valid_request(&ClientMsg::ListBans) && valid_request(&ClientMsg::ListAudit));
        assert!(valid_request(&ClientMsg::SetServerPassword { password: None }));
        assert!(valid_request(&ClientMsg::SetServerPassword { password: Some("geheim".into()) }));
        assert!(!valid_request(&ClientMsg::SetServerPassword { password: Some("abc".into()) }));
        assert!(valid_request(&ClientMsg::SetVoiceEncryption { channel_id: "c".into(), on: true }));
        assert!(!valid_request(&ClientMsg::SetVoiceEncryption { channel_id: "".into(), on: true }));
        assert!(!valid_request(&ClientMsg::SetVoiceEncryption { channel_id: "x".repeat(65), on: false }));
        assert!(!valid_request(&ClientMsg::VoiceLeave));
        assert!(!valid_request(&ClientMsg::VoiceKeys { keys: vec![] }));
        assert!(!valid_request(&ClientMsg::VoiceJoin { channel_id: "c".into(), sid: "00112233aabbccdd".into(), kem_pub: "k".into(), kem_sig: "s".into() }));
        assert!(!valid_request(&ClientMsg::VoiceSetState { muted: true, deafened: false }));
        assert!(!valid_request(&ClientMsg::VoiceKeyRequest { from: "u".into(), slot: 0 }));
        assert!(!valid_request(&ClientMsg::VoiceTargetSet { slot: 1, channels: vec![], users: vec!["u".into()] }));
        assert!(!valid_request(&ClientMsg::VoiceCommander { user_id: "u".into(), on: true }));
        assert!(!valid_request(&ClientMsg::SetWhisperBlock { user_id: "u".into(), on: true }));
    }

    #[test]
    fn onboarding_request_validation() {
        use singularity_protocol::{perm, AnswerDraft, QuestionDraft, HINT_MAX, MAX_ANSWERS, MAX_ANSWER_ROLES, MAX_QUESTIONS};
        let ok = |m: ClientMsg| valid_request(&m);
        let long = "x".repeat(65);
        // The single-id commands.
        for on in [false, true] {
            assert!(ok(ClientMsg::SetRoleSelfAssign { id: "r".into(), on }));
            assert!(!ok(ClientMsg::SetRoleSelfAssign { id: "".into(), on }));
            assert!(!ok(ClientMsg::SetRoleSelfAssign { id: long.clone(), on }));
        }
        assert!(ok(ClientMsg::RoleOpens { id: "r".into() }));
        assert!(!ok(ClientMsg::RoleOpens { id: "".into() }) && !ok(ClientMsg::RoleOpens { id: long.clone() }));
        assert!(ok(ClientMsg::DropSelfRole { role_id: "r".into() }));
        assert!(!ok(ClientMsg::DropSelfRole { role_id: "".into() }) && !ok(ClientMsg::DropSelfRole { role_id: long.clone() }));
        assert!(ok(ClientMsg::GetQuestions));
        // The choice: ids, none twice, no longer than there are answers.
        let ids = |n: usize| (0..n).map(|i| format!("id{i}")).collect::<Vec<_>>();
        let choose = |answers: Vec<String>| ok(ClientMsg::SetAnswers { answers });
        assert!(choose(vec![]) && choose(ids(2)) && choose(ids(MAX_QUESTIONS * MAX_ANSWERS)));
        assert!(!choose(ids(MAX_QUESTIONS * MAX_ANSWERS + 1)));
        assert!(!choose(vec!["a".into(), "a".into()]));
        assert!(!choose(vec!["".into()]) && !choose(vec![long.clone()]));
        // The draft of the questions.
        let answer = |id: Option<&str>| AnswerDraft { id: id.map(str::to_string), title: "PvP".into(), hint: "".into(), roles: vec!["r".into()] };
        let question = |id: Option<&str>| QuestionDraft { id: id.map(str::to_string), title: "Was spielst du?".into(), hint: "".into(), multi: true, at_join: true, required: false, answers: vec![answer(None)] };
        let set = |questions: Vec<QuestionDraft>| ok(ClientMsg::SetQuestions { rev: 0, questions });
        let one = |f: &dyn Fn(&mut QuestionDraft)| {
            let mut q = question(None);
            f(&mut q);
            set(vec![q])
        };
        assert!(set(vec![]));
        assert!(set(vec![question(None), question(None)]), "new ones have no id to repeat");
        assert!(set(vec![question(Some("q1")), question(Some("q2"))]));
        assert!(set(vec![question(None); MAX_QUESTIONS]));
        assert!(!set(vec![question(None); MAX_QUESTIONS + 1]));
        assert!(one(&|q| q.answers = vec![answer(None); MAX_ANSWERS]));
        assert!(!one(&|q| q.answers = vec![answer(None); MAX_ANSWERS + 1]));
        assert!(one(&|q| q.answers[0].roles = ids(MAX_ANSWER_ROLES)));
        assert!(!one(&|q| q.answers[0].roles = ids(MAX_ANSWER_ROLES + 1)));
        assert!(!one(&|q| q.answers[0].roles = vec!["r".into(), "r".into()]));
        assert!(!one(&|q| q.answers[0].roles = vec!["".into()]));
        // Titles are names, hints may be empty.
        assert!(!one(&|q| q.title = " ".into()));
        assert!(!one(&|q| q.title = long.clone()));
        assert!(!one(&|q| q.answers[0].title = "a\nb".into()));
        assert!(one(&|q| q.hint = "x".repeat(HINT_MAX)));
        assert!(one(&|q| q.answers[0].hint = "x".repeat(HINT_MAX)));
        assert!(!one(&|q| q.hint = "x".repeat(HINT_MAX + 1)));
        assert!(!one(&|q| q.answers[0].hint = "x".repeat(HINT_MAX + 1)));
        // Ids.
        assert!(!set(vec![question(Some(""))]) && !set(vec![question(Some(&long))]));
        assert!(!one(&|q| q.answers = vec![answer(Some(""))]));
        assert!(!set(vec![question(Some("q")), question(Some("q"))]));
        assert!(!one(&|q| q.answers = vec![answer(Some("a")), answer(Some("a"))]));
        let with = |a: &str| {
            let mut q = question(None);
            q.answers = vec![answer(Some(a))];
            q
        };
        assert!(set(vec![with("a1"), with("a2")]));
        assert!(!set(vec![with("a"), with("a")]), "an answer id is unique across the draft");
        // A role may carry the onboarding right.
        assert!(ok(ClientMsg::CreateRole { name: "R".into(), perms: perm::MANAGE_ONBOARDING, rank: 10 }));
    }

    #[test]
    fn admission_request_validation() {
        use singularity_protocol::{member_fingerprint, MAX_PENDING_DAYS, MAX_RULES_CHARS, MAX_WELCOME_CHARS};
        let ok = |m: ClientMsg| valid_request(&m);
        let long = "x".repeat(65);
        assert!(ok(ClientMsg::GetRules) && ok(ClientMsg::RetireRules) && ok(ClientMsg::GetOnboarding));
        assert!(ok(ClientMsg::AcceptRules { version: 1 }) && ok(ClientMsg::AcceptRules { version: u32::MAX }));
        assert!(!ok(ClientMsg::AcceptRules { version: 0 }));
        let publish = |text: String| ok(ClientMsg::PublishRules { text, ask: singularity_protocol::RulesAsk::NewMembers });
        let ask = |days: u32| ok(ClientMsg::PublishRules { text: "R".into(), ask: singularity_protocol::RulesAsk::Everyone { days } });
        assert!(ask(0) && ask(14) && ask(singularity_protocol::MAX_CONSENT_DAYS));
        assert!(!ask(singularity_protocol::MAX_CONSENT_DAYS + 1));
        assert!(publish("Sei nett.\n\nWirklich.".into()) && publish("ä".repeat(MAX_RULES_CHARS)));
        assert!(!publish("".into()) && !publish("  \n ".into()));
        assert!(!publish("x".repeat(MAX_RULES_CHARS + 1)));
        assert!(!publish("a\0b".into()));
        let set = |welcome: String, start_channel: Option<&str>, pending_days: u32| ok(ClientMsg::SetOnboarding { welcome, start_channel: start_channel.map(str::to_string), pending_days });
        assert!(set("".into(), None, 0) && set("Hallo\nihr".into(), Some("c"), MAX_PENDING_DAYS));
        assert!(set("ä".repeat(MAX_WELCOME_CHARS), None, 0));
        assert!(!set("x".repeat(MAX_WELCOME_CHARS + 1), None, 0));
        assert!(!set("a\0b".into(), None, 0));
        assert!(!set("".into(), Some(""), 0) && !set("".into(), Some(&long), 0));
        assert!(!set("".into(), None, MAX_PENDING_DAYS + 1));
        assert!(ok(ClientMsg::GetConsents { user_id: "u".into() }));
        assert!(!ok(ClientMsg::GetConsents { user_id: "".into() }) && !ok(ClientMsg::GetConsents { user_id: long.clone() }));
        let find = |f: &str| ok(ClientMsg::FindConsents { fingerprint: f.into() });
        let real = member_fingerprint(b"sign", b"kem");
        assert!(find(&real) && find(&real.to_lowercase()) && find(&format!(" {real}\n")), "as the server takes it");
        assert!(find("4F2A 91C0 77DE B318 0A5C"));
        for bad in ["", "4F2A", "4F2A91C077DEB3180A5C", "4F2A 91C0 77DE B318", "4F2A 91C0 77DE B318 0A5C 0000", "4F2A  91C0 77DE B318 0A5C", "4F2A-91C0-77DE-B318-0A5C", "4F2G 91C0 77DE B318 0A5C", "4F2A9 1C0 77DE B318 0A5C"] {
            assert!(!find(bad), "{bad:?}");
        }
        assert!(!find(&format!("{}{real}", " ".repeat(200))), "the server's length limit");
    }

    fn wl(slot: u8, channels: usize, users: usize) -> WhisperListIn {
        WhisperListIn { slot, channels: (0..channels).map(|i| format!("c{i}")).collect(), users: (0..users).map(|i| format!("u{i}")).collect() }
    }

    #[test]
    fn whisper_lists_are_validated() {
        assert!(valid_whisper_lists(&[]), "no lists deletes them all");
        assert!(valid_whisper_lists(&[wl(1, 0, 1), wl(8, 32, 64)]));
        assert!(valid_whisper_lists(&(1..=8).map(|s| wl(s, 1, 1)).collect::<Vec<_>>()));
        assert!(valid_whisper_lists(&[wl(3, 0, 0)]), "an empty list deletes its slot");
        // Slots.
        for bad in [0u8, 9, 10, 255] {
            assert!(!valid_whisper_lists(&[wl(bad, 0, 1)]), "slot {bad}");
        }
        assert!(!valid_whisper_lists(&[wl(2, 0, 1), wl(2, 1, 0)]), "a slot twice");
        assert!(!valid_whisper_lists(&(1..=9).map(|s| wl(s.min(8), 0, 1)).collect::<Vec<_>>()), "nine lists");
        // Sizes.
        assert!(!valid_whisper_lists(&[wl(1, 33, 0)]));
        assert!(!valid_whisper_lists(&[wl(1, 0, 65)]));
        // Ids.
        let with = |channels: Vec<&str>, users: Vec<&str>| {
            vec![WhisperListIn { slot: 1, channels: channels.into_iter().map(String::from).collect(), users: users.into_iter().map(String::from).collect() }]
        };
        assert!(!valid_whisper_lists(&with(vec![""], vec![])));
        assert!(!valid_whisper_lists(&with(vec![], vec![&"x".repeat(MAX_ID + 1)])));
        assert!(!valid_whisper_lists(&with(vec!["c", "c"], vec![])), "a channel twice");
        assert!(!valid_whisper_lists(&with(vec![], vec!["u", "u"])), "a person twice");
        assert!(valid_whisper_lists(&with(vec!["x"], vec!["x"])), "a channel and a person may share an id string");
    }

    #[test]
    fn expected_fingerprints_are_validated() {
        let e = |user: &str, fp: &str| ExpectedIn { user: user.into(), fingerprint: fp.into() };
        assert!(valid_expected(&[]));
        assert!(valid_expected(&[e("u", "4F2A 91C0 77DE B318 0A5C"), e("u", "4f2a91c077deb3180a5c"), e("v", "0")]), "a member may be named twice");
        for bad in ["", " ", "4F2G", "4F2A-91C0", &"A".repeat(65), "4F2A\n"] {
            assert!(!valid_expected(&[e("u", bad)]), "{bad:?}");
        }
        assert!(!valid_expected(&[e("", "AB")]));
        assert!(!valid_expected(&[e(&"x".repeat(MAX_ID + 1), "AB")]));
        let many = |n: usize| (0..n).map(|i| e(&format!("u{i}"), "AB")).collect::<Vec<_>>();
        assert!(valid_expected(&many(singularity_client::manager::MAX_EXPECTED)));
        assert!(!valid_expected(&many(singularity_client::manager::MAX_EXPECTED + 1)));
    }

    #[test]
    fn taken_file_names_are_decoded_and_cleaned() {
        assert_eq!(percent_decode("Einf%C3%BCgung%201.png").as_deref(), Some("Einfügung 1.png"));
        assert_eq!(percent_decode("plain.txt").as_deref(), Some("plain.txt"));
        assert_eq!(percent_decode("").as_deref(), Some(""));
        for bad in ["%", "%4", "a%zz", "%+1x", "%C3", "%FF%FE", "x%"] {
            assert_eq!(percent_decode(bad), None, "{bad:?}");
        }
        assert_eq!(taken_name(Some("Einf%C3%BCgung-2026-12-24-090507.png")).as_deref(), Some("Einfügung-2026-12-24-090507.png"));
        // A path in the name does not survive, nor control characters.
        assert_eq!(taken_name(Some("..%2F..%2Fetc%2Fpasswd")).as_deref(), Some("passwd"));
        assert_eq!(taken_name(Some("C%3A%5CUsers%5Cx%5Ca%0Ab.txt")).as_deref(), Some("ab.txt"));
        assert_eq!(taken_name(Some("%E2%80%AEgnp.exe")).as_deref(), Some("gnp.exe"));
        for bad in [None, Some(""), Some("%20%20"), Some("..."), Some("a%2F"), Some("%zz")] {
            assert_eq!(taken_name(bad), None, "{bad:?}");
        }
        assert_eq!(taken_name(Some(&"a".repeat(MAX_TAKE_NAME_HEADER))).map(|n| n.len()), Some(singularity_protocol::MAX_FILE_NAME_CHARS));
        assert_eq!(taken_name(Some(&"a".repeat(MAX_TAKE_NAME_HEADER + 1))), None);
    }

    #[test]
    fn taken_file_sizes_are_bounded() {
        assert_eq!(taken_size_ok(0, 0), Err("file-empty"));
        assert_eq!(taken_size_ok(1, 0), Ok(()));
        assert_eq!(taken_size_ok(MAX_TAKEN_BYTES, 0), Ok(()));
        assert_eq!(taken_size_ok(MAX_TAKEN_BYTES + 1, 0), Err("take-limit"));
        assert_eq!(taken_size_ok(1, MAX_TAKEN_HELD - 1), Ok(()));
        assert_eq!(taken_size_ok(2, MAX_TAKEN_HELD - 1), Err("take-limit"));
        assert_eq!(taken_size_ok(1, u64::MAX), Err("take-limit"));
    }

    #[test]
    fn taken_content_is_the_raw_body_or_a_byte_array() {
        use tauri::ipc::InvokeBody;
        assert_eq!(taken_bytes(&InvokeBody::Raw(vec![1, 2, 255])), Ok(vec![1, 2, 255]));
        assert_eq!(taken_bytes(&InvokeBody::Raw(Vec::new())), Err("file-empty"));
        assert_eq!(taken_bytes(&InvokeBody::Json(serde_json::json!([0, 7, 255]))), Ok(vec![0, 7, 255]));
        assert_eq!(taken_bytes(&InvokeBody::Json(serde_json::json!([]))), Err("file-empty"));
        for bad in [serde_json::json!([256]), serde_json::json!([-1]), serde_json::json!([1.5]), serde_json::json!(["1"]), serde_json::json!({"a": 1}), serde_json::json!("abc"), serde_json::Value::Null] {
            assert_eq!(taken_bytes(&InvokeBody::Json(bad.clone())), Err("invalid"), "{bad}");
        }
    }

    #[test]
    fn taken_files_are_kept_within_the_budget() {
        let mut picks = Picks::new();
        picks.insert("p".into(), Picked::Path(PathBuf::from("/x/y")));
        let got = store_taken(&mut picks, "h1".into(), "a.png".into(), vec![1, 2, 3]).unwrap();
        assert_eq!((got.handle.as_str(), got.name.as_str(), got.size), ("h1", "a.png", 3));
        assert_eq!(taken_held(&picks), 3);
        assert!(matches!(picks.get("h1"), Some(Picked::Taken { name, bytes }) if name == "a.png" && **bytes == [1, 2, 3]));
        assert_eq!(store_taken(&mut picks, "h2".into(), "b".into(), Vec::new()).unwrap_err(), "file-empty");
        assert_eq!(picks.len(), 2);
        // Forgetting frees the budget; a picked path costs none.
        picks.remove("h1");
        assert_eq!(taken_held(&picks), 0);
        // A full table is emptied, as for picked files.
        for i in 0..MAX_PICKED {
            picks.insert(format!("x{i}"), Picked::Path(PathBuf::from("/x")));
        }
        store_taken(&mut picks, "h3".into(), "c".into(), vec![9]).unwrap();
        assert_eq!(picks.len(), 1);
    }

    #[test]
    fn attached_file_ids_are_validated() {
        let ids = |n: usize| (0..n).map(|i| format!("f{i}")).collect::<Vec<_>>();
        assert!(valid_file_ids(&[]));
        assert!(valid_file_ids(&ids(10)));
        assert!(!valid_file_ids(&ids(11)));
        assert!(!valid_file_ids(&["a".into(), "a".into()]));
        assert!(!valid_file_ids(&["".into()]));
        assert!(!valid_file_ids(&["x".repeat(MAX_ID + 1)]));
    }

    #[test]
    fn message_texts_are_validated() {
        assert!(valid_text("hallo"));
        assert!(valid_text("  zwei\nZeilen\tmit Tab  "));
        assert!(valid_text(&"ä".repeat(4000)));
        for bad in ["", "   ", "\n", "a\u{0}b", "a\u{202E}b"] {
            assert!(!valid_text(bad), "{bad:?}");
        }
        assert!(!valid_text(&"ä".repeat(4001)));
        assert!(!valid_text(&"x".repeat(1_000_000)), "refused by size before it is walked");
        assert!(valid_text_target(&"ab".repeat(32), "c1"));
        assert!(!valid_text_target("kurz", "c1"));
        assert!(!valid_text_target(&"ab".repeat(32), ""));
        let n = sg_text_nonce();
        assert!(singularity_protocol::valid_text_nonce(&n) && n != sg_text_nonce());
    }

    #[test]
    fn transmit_slots_are_validated() {
        assert!(valid_transmit_slot(None));
        for s in 0..=9 {
            assert!(valid_transmit_slot(Some(s)));
        }
        for s in [10u8, 11, 200, 255] {
            assert!(!valid_transmit_slot(Some(s)));
        }
    }

    #[test]
    fn a_failed_manager_join_is_left_again() {
        // A timed-out or refused join may still activate later: leave it.
        assert!(leave_after_failed_join(&SgError::Timeout));
        assert!(leave_after_failed_join(&SgError::Offline));
        assert!(leave_after_failed_join(&SgError::Server { code: "channel-full".into(), text: "t".into() }));
        assert!(leave_after_failed_join(&SgError::Other("x".into())));
        // Another voice operation owns the session, or there is no voice.
        assert!(!leave_after_failed_join(&SgError::VoiceBusy));
        assert!(!leave_after_failed_join(&SgError::Locked));
    }

    #[test]
    fn voice_join_arguments() {
        let sid = "ab".repeat(32);
        assert_eq!(voice_join_args(&sid, "c", None, None), Ok((None, None)));
        assert_eq!(
            voice_join_args(&sid, "c", Some(" Mic ".into()), Some("  ".into())),
            Ok((Some("Mic".into()), None)),
            "trimmed; blank = default device"
        );
        assert_eq!(voice_join_args("nope", "c", None, None), Err("invalid-server-id".into()));
        assert_eq!(voice_join_args(&sid, "", None, None), Err("invalid-channel-id".into()));
        assert_eq!(voice_join_args(&sid, &"c".repeat(65), None, None), Err("invalid-channel-id".into()));
        assert_eq!(voice_join_args(&sid, "c", Some("x".repeat(257)), None), Err("invalid-device".into()));
        assert_eq!(voice_join_args(&sid, "c", None, Some("x".repeat(257))), Err("invalid-device".into()));
    }

    fn view(id: &str, conn: ConnState) -> ServerView {
        ServerView {
            server_id: id.into(),
            url: "wss://a/ws".into(),
            cert_sha256: None,
            server_name: "n".into(),
            user_id: "u".into(),
            conn,
            snapshot: None,
            saved: true,
        }
    }

    #[test]
    fn accept_cert_only_for_the_presented_fingerprint() {
        let pres = "ab".repeat(32);
        let changed = ConnState::CertChanged { expected: "cd".repeat(32), presented: pres.clone() };
        let views = vec![view("s1", changed), view("s2", ConnState::Online)];
        assert!(cert_change_matches(&views, "s1", &pres));
        assert!(cert_change_matches(&views, "s1", &pres.to_uppercase()));
        assert!(!cert_change_matches(&views, "s1", &"ef".repeat(32)));
        assert!(!cert_change_matches(&views, "s2", &pres), "online server must not be re-pinned");
        assert!(!cert_change_matches(&views, "nope", &pres));
        assert!(!cert_change_matches(&[], "s1", &pres));
    }

    #[test]
    fn kdf_single_flight() {
        let f = Arc::new(Flight::default());
        let g = f.try_enter().expect("first acquire");
        assert!(f.try_enter().is_none());
        drop(g);
        let g2 = f.try_enter().expect("acquire after release");
        assert!(f.try_enter().is_none());
        drop(g2);
    }

    #[test]
    fn import_path_keep_or_clear() {
        let a = PathBuf::from("/x/a.vault");
        let b = PathBuf::from("/x/b.vault");
        // no conflicts: forgotten
        assert_eq!(import_path_after(Some(a.clone()), &a, false, false), None);
        // conflicts waiting for the answer: kept for the replace call
        assert_eq!(import_path_after(Some(a.clone()), &a, false, true), Some(a.clone()));
        // the replace call ran: forgotten, conflicts or not
        assert_eq!(import_path_after(Some(a.clone()), &a, true, true), None);
        assert_eq!(import_path_after(Some(a.clone()), &a, true, false), None);
        // a newer pick is never touched; nothing stored stays nothing
        for (r, c) in [(false, false), (false, true), (true, true), (true, false)] {
            assert_eq!(import_path_after(Some(b.clone()), &a, r, c), Some(b.clone()));
            assert_eq!(import_path_after(None, &a, r, c), None);
        }
    }

    /// Where `install` never ran (mobile) or the manager could not be built,
    /// every command answers "unavailable"; nothing panics.
    #[test]
    fn absent_or_failed_state_is_unavailable() {
        assert_eq!(futures::executor::block_on(mgr_of(None)).err().as_deref(), Some(UNAVAILABLE));
        let (_tx, rx) = watch::channel(Init::Failed);
        let sg = Sg { init: rx, import_path: Mutex::new(None), kdf: Arc::new(Flight::default()), picked: Mutex::new(Picks::new()) };
        assert_eq!(futures::executor::block_on(mgr_of(Some(&sg))).err().as_deref(), Some(UNAVAILABLE));
    }

    #[test]
    fn unusable_config_dir_is_an_error_not_a_panic() {
        use singularity_client::keystore::MemKeystore;
        let file = std::env::temp_dir().join(format!("sg-not-a-dir-{}", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let sink: Sink = Arc::new(|_| {});
        let r = build_manager(file.join("cfg"), Arc::new(MemKeystore::new(true)), sink);
        let _ = std::fs::remove_file(&file);
        assert!(r.is_err());
    }
}
