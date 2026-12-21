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
//! thread). Every synchronous `Manager` method, and anything that can reach
//! the OS keystore, runs through `tauri::async_runtime::spawn_blocking`, so
//! Argon2 and keystore prompts never occupy an async worker.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use singularity_client::conn::ConnectError;
use singularity_client::keystore::OsKeystore;
use singularity_client::manager::{
    ImportReport, Manager as SgManager, Prepared, ServerView, SgError, VaultStatus,
};
use singularity_client::tls::server_url_ok;
use singularity_client::vault::VaultError;
use singularity_protocol::{clean_name, ClientMsg, ServerMsg};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

/// Event name the webview listens on; the payload is a `ClientEvent`.
pub const EVENT: &str = "singularity";
const MAX_URL: usize = 300;
const MAX_INVITE_SECS: u64 = 365 * 24 * 60 * 60;
const MAX_ID: usize = 64;

/// Managed state: the manager plus the import file chosen in the last
/// `sg_import_pick` (a path that never leaves Rust).
pub struct Sg {
    manager: SgManager,
    import_path: Mutex<Option<PathBuf>>,
}

/// Creates the manager and registers it as managed state. Must run inside
/// Tauri's async runtime context (the manager spawns tokio tasks).
pub fn install(app: &AppHandle) -> tauri::Result<()> {
    let dir = app.path().app_config_dir()?;
    std::fs::create_dir_all(&dir)?;
    let handle = app.clone();
    let sink: singularity_client::manager::Sink = Arc::new(move |ev| {
        let _ = handle.emit(EVENT, ev);
    });
    let manager = SgManager::new(dir, Arc::new(OsKeystore::new()), sink);
    app.manage(Sg { manager, import_path: Mutex::new(None) });
    Ok(())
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
    match s.split_once("://").map(|(_, rest)| rest) {
        Some(rest) => rest.find('/').map(|i| &rest[i..]) == Some("/ws"),
        None => false,
    }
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
        Ping | ListInvites => true,
        ClaimOwner { code } => (1..=128).contains(&code.len()),
        SetName { name } | SetServerName { name } | CreateCategory { name } => name_ok(name),
        RenameCategory { id, name } | RenameChannel { id, name } => valid_id(id) && name_ok(name),
        MoveCategory { id, .. } | DeleteCategory { id } | DeleteChannel { id } | RevokeInvite { id } => valid_id(id),
        CreateChannel { category_id, name, .. } => valid_id(category_id) && name_ok(name),
        MoveChannel { id, category_id, .. } => valid_id(id) && valid_id(category_id),
        CreateInvite { expires_in_secs, max_uses } => valid_invite_request(*expires_in_secs, *max_uses),
    }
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

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn sg_supported() -> bool {
    cfg!(desktop)
}

#[tauri::command]
pub async fn sg_vault_status(sg: State<'_, Sg>) -> Result<VaultStatus, String> {
    let m = sg.manager.clone();
    blocking(move || Ok(m.vault_status())).await
}

#[tauri::command]
pub async fn sg_vault_create(sg: State<'_, Sg>, passphrase: String, remember: bool) -> Result<(), String> {
    if !valid_passphrase(&passphrase) {
        return Err(bad("passphrase"));
    }
    sg.manager.vault_create(&passphrase, remember).await.map_err(|e| err_string(&e))
}

#[tauri::command]
pub async fn sg_vault_unlock(sg: State<'_, Sg>, passphrase: Option<String>, remember: bool) -> Result<(), String> {
    if passphrase.as_deref().is_some_and(|p| !passphrase_entry_ok(p)) {
        return Err(bad("passphrase"));
    }
    sg.manager.vault_unlock(passphrase.as_deref(), remember).await.map_err(|e| err_string(&e))
}

#[tauri::command]
pub async fn sg_vault_change_passphrase(sg: State<'_, Sg>, old: String, new: String) -> Result<(), String> {
    if !passphrase_entry_ok(&old) || !valid_passphrase(&new) {
        return Err(bad("passphrase"));
    }
    sg.manager.vault_change_passphrase(&old, &new).await.map_err(|e| err_string(&e))
}

#[tauri::command]
pub async fn sg_vault_set_remember(sg: State<'_, Sg>, on: bool) -> Result<(), String> {
    let m = sg.manager.clone();
    blocking(move || m.vault_set_remember(on)).await
}

#[tauri::command]
pub async fn sg_state(sg: State<'_, Sg>) -> Result<Vec<ServerView>, String> {
    Ok(sg.manager.state())
}

#[tauri::command]
pub async fn sg_prepare_join(sg: State<'_, Sg>, url: String, cert_sha256: Option<String>) -> Result<Prepared, String> {
    if !valid_server_url(&url) {
        return Err(bad("url"));
    }
    if cert_sha256.as_deref().is_some_and(|c| !valid_sha256(c)) {
        return Err(bad("fingerprint"));
    }
    sg.manager.prepare_join(&url, cert_sha256).await.map_err(|e| err_string(&e))
}

#[tauri::command]
pub async fn sg_join(
    sg: State<'_, Sg>,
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
    sg.manager.join(pending, &invite, password, &name).await.map_err(|e| err_string(&e))
}

#[tauri::command]
pub async fn sg_cancel_join(sg: State<'_, Sg>, pending: u32) -> Result<(), String> {
    let m = sg.manager.clone();
    blocking(move || {
        m.cancel_join(pending);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn sg_request(sg: State<'_, Sg>, server_id: String, msg: ClientMsg) -> Result<ServerMsg, String> {
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    if !valid_request(&msg) {
        return Err(bad("request"));
    }
    sg.manager.request(&server_id, msg).await.map_err(|e| err_string(&e))
}

#[tauri::command]
pub async fn sg_leave(sg: State<'_, Sg>, server_id: String) -> Result<(), String> {
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    sg.manager.leave(&server_id).await.map_err(|e| err_string(&e))
}

#[tauri::command]
pub async fn sg_remove_local(sg: State<'_, Sg>, server_id: String) -> Result<(), String> {
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    let m = sg.manager.clone();
    blocking(move || m.remove_local(&server_id)).await
}

#[tauri::command]
pub async fn sg_accept_cert(sg: State<'_, Sg>, server_id: String, sha256: String) -> Result<(), String> {
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    if !valid_sha256(&sha256) {
        return Err(bad("fingerprint"));
    }
    let m = sg.manager.clone();
    blocking(move || m.accept_cert(&server_id, &sha256)).await
}

#[tauri::command]
pub async fn sg_reconnect(sg: State<'_, Sg>, server_id: String) -> Result<(), String> {
    if !valid_server_id(&server_id) {
        return Err(bad("server-id"));
    }
    let m = sg.manager.clone();
    blocking(move || m.reconnect(&server_id)).await
}

/// Opens a native save dialog, then writes the export there. `false` = the
/// user cancelled.
#[tauri::command]
pub async fn sg_export(
    app: AppHandle,
    sg: State<'_, Sg>,
    passphrase: String,
    server_id: Option<String>,
) -> Result<bool, String> {
    if !valid_passphrase(&passphrase) {
        return Err(bad("passphrase"));
    }
    if server_id.as_deref().is_some_and(|s| !valid_server_id(s)) {
        return Err(bad("server-id"));
    }
    let m = sg.manager.clone();
    blocking(move || {
        // Do not ask for a file when there is nothing to export yet.
        if !m.vault_status().unlocked {
            return Err(SgError::Locked);
        }
        let picked = app
            .dialog()
            .file()
            .set_title("subraum")
            .set_file_name("subraum-identitaet.vault")
            .add_filter("subraum", &["vault"])
            .blocking_save_file();
        let Some(picked) = picked else { return Ok(false) };
        let path = picked.into_path().map_err(|e| SgError::Other(e.to_string()))?;
        m.export(&path, &passphrase, server_id.as_deref())?;
        Ok(true)
    })
    .await
}

/// Opens a native open dialog and remembers the choice in Rust. Returns the
/// file NAME only; `None` = cancelled (which also forgets an earlier pick).
#[tauri::command]
pub async fn sg_import_pick(app: AppHandle, sg: State<'_, Sg>) -> Result<Option<String>, String> {
    let sg: &Sg = &sg;
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog().file().set_title("subraum").add_filter("subraum", &["vault"]).blocking_pick_file()
    })
    .await
    .map_err(|e| format!("error:{e}"))?;
    let path = match picked {
        Some(p) => Some(p.into_path().map_err(|e| format!("error:{e}"))?),
        None => None,
    };
    let name = path.as_deref().map(file_name_of);
    *sg.import_path.lock().unwrap_or_else(|e| e.into_inner()) = path;
    Ok(name)
}

/// Imports the file chosen by `sg_import_pick`; the path is forgotten on
/// success.
#[tauri::command]
pub async fn sg_import(sg: State<'_, Sg>, passphrase: String, replace: bool) -> Result<ImportReport, String> {
    if !passphrase_entry_ok(&passphrase) {
        return Err(bad("passphrase"));
    }
    let path = sg.import_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let path = path.ok_or_else(|| "error:no file chosen".to_string())?;
    let m = sg.manager.clone();
    let report = blocking(move || m.import(&path, &passphrase, replace)).await?;
    *sg.import_path.lock().unwrap_or_else(|e| e.into_inner()) = None;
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
}
