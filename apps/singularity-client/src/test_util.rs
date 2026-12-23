//! In-process Singularity servers for the client tests.

use std::path::Path;
use std::time::Duration;

use subraum_singularity::config::{Config, TlsMode};
use subraum_singularity::{start, Running};
use tempfile::TempDir;

pub const DATA_KEY: &str = "0123456789abcdef";

pub fn config(dir: &Path, port: u16, tls: bool) -> Config {
    Config {
        data_dir: dir.to_path_buf(),
        port,
        voice_port: 0,
        voice_public_port: 0,
        voice_channel_max: 100,
        voice_send_batch: std::env::var("SG_TEST_SEND_BATCH").ok().and_then(|v| v.parse().ok()).unwrap_or(1),
        voice_stats_secs: 0,
        file_max_bytes: 25 << 20,
        files_max_bytes: 10 << 30,
        link_preview: false,
        gif_key: None,
        tls: if tls { TlsMode::SelfSigned { sans: Vec::new() } } else { TlsMode::Plain },
        server_password: None,
        data_key: Some(DATA_KEY.into()),
        trusted_proxies: Vec::new(),
    }
}

/// A port that was free a moment ago (bind :0, read it, release it).
pub fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

/// A server on an ephemeral port with its own data dir.
pub async fn server(tls: bool) -> (Running, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let run = start(config(dir.path(), 0, tls)).await.unwrap();
    (run, dir)
}

/// A server on an ephemeral port with its own data dir and a voice channel
/// limit of `voice_channel_max`.
pub async fn server_with_voice_max(voice_channel_max: usize) -> (Running, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let run = start(Config { voice_channel_max, ..config(dir.path(), 0, false) }).await.unwrap();
    (run, dir)
}

/// A server on `port` over `dir` (for restarts on the same address).
pub async fn server_at(dir: &Path, port: u16, tls: bool) -> Running {
    // A just-released port can linger briefly; retry for a moment.
    let mut tries = 0;
    loop {
        match start(config(dir, port, tls)).await {
            Ok(r) => return r,
            Err(e) if tries < 50 => {
                tries += 1;
                tracing::debug!("restart on {port}: {e:#}");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(e) => panic!("server did not start on {port}: {e:#}"),
        }
    }
}

/// Waits (up to 3 s) until the server holds `n` unauthenticated sockets.
pub async fn wait_unauth(run: &Running, n: usize) {
    let t = std::time::Instant::now();
    while run.unauth_count() != n {
        assert!(t.elapsed() < Duration::from_secs(3), "unauth_count stuck at {}, want {n}", run.unauth_count());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A new member registered over a bare socket (what a tool without the
/// `Manager` does): the socket past `Welcome`, its identity, its user id and
/// the snapshot.
pub async fn member(run: &Running, name: &str) -> (crate::conn::Socket, crate::identity::Identity, String, singularity_protocol::Snapshot) {
    use base64::engine::general_purpose::STANDARD as B64;
    use base64::Engine;
    use singularity_protocol::{register_payload, ClientFrame, ClientMsg, ServerMsg};
    let identity = crate::identity::Identity::generate();
    let (mut sock, ch) = crate::conn::open(&run.local_url(), None).await.unwrap();
    let (sign_pub, kem_pub) = (identity.sign_pub(), identity.kem_pub());
    let sig = identity.sign(&register_payload(&ch.nonce, &ch.server_id, &sign_pub, &kem_pub));
    let invite = run.mint_invite().await.unwrap();
    let msg = ClientMsg::Register {
        invite,
        password: None,
        name: name.into(),
        sign_pub: B64.encode(sign_pub),
        kem_pub: B64.encode(&kem_pub),
        sig: B64.encode(sig),
    };
    sock.send(&ClientFrame { req: 0, msg }).await.unwrap();
    match sock.recv_timeout().await.unwrap() {
        ServerMsg::Welcome { user_id, snapshot } => (sock, identity, user_id, snapshot),
        other => panic!("expected Welcome, got {other:?}"),
    }
}
