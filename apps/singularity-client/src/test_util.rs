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
