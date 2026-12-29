//! Singularity server: configuration, the encrypted store and the WebSocket
//! endpoint.

pub mod codes;
pub mod config;
pub mod db;
pub mod files;
pub mod hub;
pub mod preview;
pub mod store;
pub mod throttle;
pub mod tls;
pub mod view;
pub mod voice;
pub mod voice_send;
pub mod voice_targets;
pub mod voice_udp;
pub mod ws;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::sync::{mpsc, watch};

use crate::config::{Config, TlsMode};
use crate::db::Db;
use crate::hub::Hub;
use crate::throttle::{Throttle, IP_MAX_FAILURES, IP_WINDOW};
use crate::voice::VoiceHub;
use crate::voice_udp::VoiceRouter;
use crate::ws::{AppState, Gate};

/// Timeouts of the WebSocket layer; a parameter so tests can shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub handshake_timeout: Duration,
    pub idle_timeout: Duration,
    /// How many replies and events may wait for one connection's socket.
    pub conn_queue_max: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { handshake_timeout: ws::HANDSHAKE_TIMEOUT, idle_timeout: ws::IDLE_TIMEOUT, conn_queue_max: hub::CONN_QUEUE_MAX }
    }
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn unix_now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// A server serving in the background until [`Running::shutdown`].
pub struct Running {
    /// The bound address (`0.0.0.0:<port>`); connect via [`Running::local_url`].
    pub addr: SocketAddr,
    /// This server's identity (`Challenge.server_id`), for the startup log.
    pub server_id: String,
    /// The server had no owner at start. The code to become one is never
    /// made or logged by the server itself: see [`Running::new_owner_code`]
    /// and the `owner-code` subcommand.
    pub needs_owner: bool,
    /// SHA-256 of the served certificate (lower hex) in the two TLS modes.
    pub cert_sha256: Option<String>,
    /// The bound voice UDP socket (`0.0.0.0:<voice_port>`).
    pub voice_addr: SocketAddr,
    /// The UDP port clients are told to send voice to.
    pub voice_public_port: u16,
    tls: bool,
    gate: Gate,
    db: Db,
    handle: axum_server::Handle,
    server: tokio::task::JoinHandle<std::io::Result<()>>,
    stop: watch::Sender<bool>,
    alive: mpsc::Receiver<()>,
    /// Supervises the voice receive loop and tick; ends once both ended
    /// on the stop signal.
    voice_tasks: tokio::task::JoinHandle<()>,
    /// Set when a voice task ended before shutdown: the server has no
    /// voice any more and must stop.
    voice_fatal: watch::Receiver<Option<String>>,
    /// The live hub and the pause points, so tests can force interleavings
    /// and check who is attached.
    #[cfg(test)]
    pub(crate) hub: Hub,
    #[cfg(test)]
    pub(crate) hooks: Arc<ws::Hooks>,
    #[cfg(test)]
    pub(crate) voice: VoiceHub,
    /// The rate limit on broad mentions, so tests can let its time pass.
    #[cfg(test)]
    pub(crate) broad: Arc<ws::BroadLimit>,
    /// The shared state, not kept alive (shutdown waits for it to go), so
    /// tests can run the admission clean-up at a time of their choosing.
    #[cfg(test)]
    state: std::sync::Weak<AppState>,
    #[cfg(feature = "test-hooks")]
    voice_hooks: voice::VoiceHooks,
}

impl Running {
    /// A fresh one-time owner code, replacing any earlier one; what the
    /// `owner-code` subcommand does, for an embedding process (tests, the
    /// load tool).
    pub async fn new_owner_code(&self) -> Result<String> {
        let code = codes::new_owner_code();
        let stored = code.clone();
        self.db.call(move |c| Ok(store::set_owner_code(c, &stored)?)).await?;
        Ok(code)
    }

    /// `ws://127.0.0.1:<port>/ws`, or `wss://…` in the TLS modes.
    pub fn local_url(&self) -> String {
        format!("{}://127.0.0.1:{}/ws", if self.tls { "wss" } else { "ws" }, self.addr.port())
    }

    /// Sockets that have not reached `Welcome` yet.
    pub fn unauth_count(&self) -> usize {
        self.gate.count()
    }

    /// Creates an invite without limits and returns its code (for tests and
    /// tooling that run the server in-process).
    pub async fn mint_invite(&self) -> Result<String> {
        let now = unix_now();
        self.db.call(move |c| Ok(store::create_invite(c, None, None, None, now)?.1)).await
    }

    /// Observation and fault-injection points on the voice path (feature
    /// `test-hooks`, for tests that run the server in-process).
    #[cfg(feature = "test-hooks")]
    pub fn voice_hooks(&self) -> voice::VoiceHooks {
        self.voice_hooks.clone()
    }

    #[cfg(test)]
    pub(crate) fn db(&self) -> &Db {
        &self.db
    }

    /// One round of the admission clean-up as if it were `now` (seconds).
    #[cfg(test)]
    pub(crate) async fn onboarding_sweep(&self, now: i64) {
        let st = self.state.upgrade().expect("the server is running");
        ws::onboarding_sweep(&st, now).await;
    }

    /// The clock of the rules' deadline as if it were `now` (seconds).
    #[cfg(test)]
    pub(crate) async fn rules_clock(&self, now: i64) {
        let st = self.state.upgrade().expect("the server is running");
        ws::rules_clock(&st, now).await;
    }

    /// Resolves if the server can no longer serve voice (a voice task ended
    /// before shutdown), with the reason; the caller must shut it down and
    /// exit with an error. Never resolves otherwise.
    pub async fn failed(&mut self) -> String {
        match self.voice_fatal.wait_for(Option::is_some).await {
            Ok(why) => why.clone().unwrap_or_default(),
            Err(_) => std::future::pending().await,
        }
    }

    /// Stops accepting, closes every socket, and returns once the listening
    /// port and the database are released.
    pub async fn shutdown(self) {
        let Running { db, handle, server, stop, mut alive, voice_tasks, .. } = self;
        stop.send_replace(true);
        handle.shutdown();
        let _ = server.await;
        // Ends them and releases the UDP port.
        let _ = voice_tasks.await;
        // Resolves once the shared state (and every socket task holding it) is gone.
        let _ = alive.recv().await;
        release(db).await;
    }
}

/// Drops a `Db` off the async threads: the last drop joins the DB thread.
async fn release(db: Db) {
    let _ = tokio::task::spawn_blocking(move || drop(db)).await;
}

/// Binds `cfg.port` on 0.0.0.0 (port 0 = ephemeral, used by tests), opens the DB,
/// generates + stores an owner code when there is no owner, serves until shutdown.
pub async fn start(cfg: Config) -> Result<Running> {
    start_with(cfg, Limits::default()).await
}

pub async fn start_with(cfg: Config, limits: Limits) -> Result<Running> {
    let (dir, key) = (cfg.data_dir.clone(), cfg.data_key.clone());
    let db = tokio::task::spawn_blocking(move || Db::open(&dir, key.as_deref())).await??;
    match serve(&cfg, limits, &db).await {
        Ok(run) => Ok(run),
        Err(e) => {
            release(db).await;
            Err(e)
        }
    }
}

async fn serve(cfg: &Config, limits: Limits, db: &Db) -> Result<Running> {
    let server_id = db.call(|c| Ok(store::server_meta(c)?.server_id)).await?;
    // No owner code is minted here: a start must neither put a credential
    // into the log nor replace a code the operator has already fetched.
    let needs_owner = db.call(|c| Ok(!store::has_owner(c)?)).await?;

    let tls = match &cfg.tls {
        TlsMode::Plain => None,
        TlsMode::SelfSigned { sans } => Some(tls::ensure(&cfg.data_dir, sans).context("self-signed certificate")?),
        TlsMode::Provided { cert, key } => {
            let cert_pem = std::fs::read_to_string(cert).with_context(|| format!("reading {}", cert.display()))?;
            let key_pem = std::fs::read_to_string(key).with_context(|| format!("reading {}", key.display()))?;
            let fingerprint = tls::fingerprint_of(&cert_pem)?;
            Some(tls::Tls { cert_pem, key_pem, fingerprint })
        }
    };
    let rustls = match &tls {
        None => None,
        Some(t) => {
            let _ = rustls::crypto::ring::default_provider().install_default();
            let pem = (t.cert_pem.clone().into_bytes(), t.key_pem.clone().into_bytes());
            Some(axum_server::tls_rustls::RustlsConfig::from_pem(pem.0, pem.1).await.context("loading the TLS certificate")?)
        }
    };

    let listener = std::net::TcpListener::bind(("0.0.0.0", cfg.port)).with_context(|| format!("binding port {}", cfg.port))?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let udp = std::net::UdpSocket::bind(("0.0.0.0", cfg.voice_port)).with_context(|| format!("binding voice port {}", cfg.voice_port))?;
    udp.set_nonblocking(true)?;
    voice_udp::tune_socket(&udp);
    let udp = tokio::net::UdpSocket::from_std(udp)?;
    let voice_addr = udp.local_addr()?;
    // Configured 0 (tests): announce the port that was actually bound.
    let public_port = if cfg.voice_public_port == 0 { voice_addr.port() } else { cfg.voice_public_port };

    let (stop, stop_rx) = watch::channel(false);
    let stop_rx_voice = stop_rx.clone();
    let (alive_tx, alive) = mpsc::channel(1);
    let gate = Gate::new();
    let hub = Hub::new();
    let voice = VoiceHub::new(cfg.voice_channel_max, public_port);
    // Blocks apply from the first whisper list on; nobody is in voice yet.
    voice.load_blocks(db.call(|c| Ok(store::all_whisper_blocks(c)?)).await?);
    // A moderator's mute outlives a restart.
    voice.load_server_mutes(db.call(|c| Ok(store::server_muted(c)?)).await?);
    // Who sees which channel, from the first moment on: the voice plane
    // and every event are addressed with it (`ws::view`).
    let seen = Arc::new(db.call(|c| Ok(store::visibility(c)?)).await?);
    let _ = voice.set_view(seen.clone());
    #[cfg(feature = "test-hooks")]
    let voice_hooks = voice.hooks().clone();
    #[cfg(test)]
    let hooks = Arc::new(ws::Hooks::default());
    let (preview_tx, preview_rx) = mpsc::unbounded_channel();
    let broad = Arc::new(ws::BroadLimit::default());
    let state = Arc::new(AppState {
        db: db.clone(),
        hub: hub.clone(),
        voice: voice.clone(),
        throttle: Throttle::new(IP_MAX_FAILURES, IP_WINDOW),
        gate: gate.clone(),
        // A password set from the app (or removed there) outlives the
        // start configuration; until then `SERVER_PASSWORD` decides.
        password: std::sync::RwLock::new(match db.call(|c| Ok(store::stored_password(c)?)).await? {
            Some(from_app) => from_app,
            None => cfg.server_password.clone().map(codes::Password::Plain),
        }),
        start_password_set: cfg.server_password.is_some(),
        trusted_proxies: cfg.trusted_proxies.clone(),
        mutate: tokio::sync::Mutex::new(()),
        view: std::sync::Mutex::new(seen),
        limits,
        command_burst: ws::command_burst(cfg.voice_channel_max),
        broad: broad.clone(),
        files: Arc::new(files::Files::new(&cfg.data_dir, cfg.data_key.clone(), cfg.file_max_bytes, cfg.files_max_bytes).context("creating the files directory")?),
        previews: cfg.link_preview.then_some(preview_tx),
        gif_key: cfg.gif_key.clone(),
        shutdown: stop_rx,
        _alive: alive_tx,
        #[cfg(test)]
        hooks: hooks.clone(),
    });
    spawn_rotation(state.clone());
    // Ends with the shutdown signal; holds the state only that long.
    tokio::spawn(files::sweep_loop(state.clone()));
    // Waiting members who waited too long, old proofs of consent.
    tokio::spawn(ws::onboarding_loop(state.clone()));
    #[cfg(test)]
    let weak = Arc::downgrade(&state);
    if cfg.link_preview {
        // The unit tests of this crate fetch from local test pages; the
        // running server only ever fetches public addresses.
        #[cfg(test)]
        let fetcher = preview::Fetcher::lenient();
        #[cfg(not(test))]
        let fetcher = preview::Fetcher::new();
        tokio::spawn(ws::preview_loop(state.clone(), preview_rx, Arc::new(fetcher)));
    }
    let (fatal, voice_fatal) = watch::channel(None);
    let router = VoiceRouter::new(voice.clone(), Arc::new(udp)).with_send(cfg.voice_send_batch, cfg.voice_stats_secs);
    if router.send_batch() != cfg.voice_send_batch {
        tracing::warn!("VOICE_SEND_BATCH={} needs Linux: datagrams are sent one by one", cfg.voice_send_batch);
    } else if cfg.voice_send_batch > 1 {
        tracing::info!("voice udp: up to {} datagrams per send call", cfg.voice_send_batch);
    }
    let voice_tasks = voice_udp::spawn_tasks(router, stop_rx_voice, fatal);
    let app = ws::router(state).into_make_service_with_connect_info::<SocketAddr>();
    let handle = axum_server::Handle::new();
    let server = match rustls {
        None => tokio::spawn(axum_server::from_tcp(listener).handle(handle.clone()).serve(app)),
        Some(rc) => tokio::spawn(axum_server::from_tcp_rustls(listener, rc).handle(handle.clone()).serve(app)),
    };
    Ok(Running {
        addr,
        server_id,
        needs_owner,
        cert_sha256: tls.map(|t| t.fingerprint),
        voice_addr,
        voice_public_port: public_port,
        tls: matches!(cfg.tls, TlsMode::SelfSigned { .. } | TlsMode::Provided { .. }),
        gate,
        db: db.clone(),
        handle,
        server,
        stop,
        alive,
        voice_tasks,
        voice_fatal,
        #[cfg(test)]
        hub,
        #[cfg(test)]
        hooks,
        #[cfg(test)]
        voice,
        #[cfg(test)]
        broad,
        #[cfg(test)]
        state: weak,
        #[cfg(feature = "test-hooks")]
        voice_hooks,
    })
}

/// Rotates due standard-mode voice secrets once per [`voice::ROTATION_TICK`]
/// until shutdown (or until the shutdown sender is gone).
fn spawn_rotation(state: Arc<AppState>) {
    let mut stop = state.shutdown.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(voice::ROTATION_TICK);
        let stopped = async move {
            let _ = stop.wait_for(|v| *v).await;
        };
        tokio::pin!(stopped);
        loop {
            tokio::select! {
                _ = &mut stopped => break,
                _ = tick.tick() => ws::rotate_secrets(&state).await,
            }
        }
    });
}

#[cfg(test)]
pub(crate) mod test_util {
    //! Real sockets against a real in-process server, modelled on the helpers
    //! in `server/init/src/main.rs`.
    use std::time::Duration;

    use base64::{engine::general_purpose::STANDARD as B64, Engine};
    use ed25519_dalek::{Signer, SigningKey};
    use futures::{SinkExt, StreamExt};
    use rand::RngCore;
    use singularity_protocol::{
        login_payload, register_payload, ClientFrame, ClientMsg, ServerMsg, KEM_PUB_LEN, SINGULARITY_PROTOCOL_VERSION,
    };
    use tempfile::TempDir;
    use tokio::net::TcpStream;
    use tokio_tungstenite::tungstenite::Message as WsMsg;
    use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

    use crate::config::{Config, TlsMode};
    use crate::{start, start_with, Limits, Running};

    pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

    pub fn config(dir: &TempDir, password: Option<&str>) -> Config {
        Config {
            data_dir: dir.path().to_path_buf(),
            port: 0,
            voice_port: 0,
            voice_public_port: 0,
            voice_channel_max: 100,
            voice_send_batch: std::env::var("SG_TEST_SEND_BATCH").ok().and_then(|v| v.parse().ok()).unwrap_or(1),
            voice_stats_secs: 0,
            file_max_bytes: 25 << 20,
            files_max_bytes: 10 << 30,
            link_preview: false,
            gif_key: None,
            tls: TlsMode::Plain,
            server_password: password.map(String::from),
            data_key: Some("0123456789abcdef".into()),
            trusted_proxies: Vec::new(),
        }
    }

    pub async fn spawn(password: Option<&str>) -> (Running, TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let run = start(config(&dir, password)).await.unwrap();
        (run, dir)
    }

    /// A server whose config `f` adjusted first.
    pub async fn spawn_cfg(f: impl FnOnce(&mut Config)) -> (Running, TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = config(&dir, None);
        f(&mut cfg);
        let run = start(cfg).await.unwrap();
        (run, dir)
    }

    pub async fn spawn_with(limits: Limits) -> (Running, TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let run = start_with(config(&dir, None), limits).await.unwrap();
        (run, dir)
    }

    /// A fresh invite code with no limits.
    pub async fn invite(run: &Running) -> String {
        run.mint_invite().await.unwrap()
    }

    /// The fields of a `Challenge`, decoded.
    pub struct Ch {
        pub nonce: Vec<u8>,
        pub server_id: String,
        pub server_pub: Vec<u8>,
        pub server_name: String,
        pub has_owner: bool,
        pub password_required: bool,
    }

    pub struct TestClient {
        pub ws: Ws,
        pub sign: SigningKey,
        pub kem_pub: Vec<u8>,
        pub req: u32,
    }

    fn new_key() -> SigningKey {
        let mut seed = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut seed);
        SigningKey::from_bytes(&seed)
    }

    /// Connects without sending anything.
    pub async fn connect(run: &Running) -> TestClient {
        let (ws, _) = connect_async(run.local_url()).await.unwrap();
        let mut kem_pub = vec![0u8; KEM_PUB_LEN];
        rand::rngs::OsRng.fill_bytes(&mut kem_pub);
        TestClient { ws, sign: new_key(), kem_pub, req: 0 }
    }

    /// Like [`hello`], from a client the server takes to be at `ip`: the
    /// test socket comes from loopback, whose `X-Forwarded-For` is believed.
    pub async fn hello_from(run: &Running, ip: &str) -> (TestClient, Ch) {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let mut request = run.local_url().into_client_request().unwrap();
        request.headers_mut().insert("x-forwarded-for", ip.parse().unwrap());
        let (ws, _) = connect_async(request).await.unwrap();
        let mut kem_pub = vec![0u8; KEM_PUB_LEN];
        rand::rngs::OsRng.fill_bytes(&mut kem_pub);
        let mut c = TestClient { ws, sign: new_key(), kem_pub, req: 0 };
        c.send(ClientMsg::Hello { proto: SINGULARITY_PROTOCOL_VERSION }).await;
        let ch = c.challenge().await;
        (c, ch)
    }

    /// Connects, sends `Hello`, reads the `Challenge`.
    pub async fn hello(run: &Running) -> (TestClient, Ch) {
        let mut c = connect(run).await;
        c.send(ClientMsg::Hello { proto: SINGULARITY_PROTOCOL_VERSION }).await;
        let ch = c.challenge().await;
        (c, ch)
    }

    /// Logs in on a fresh connection as `user_id` with `sign`; returns the reply.
    pub async fn login(run: &Running, sign: &SigningKey, user_id: &str) -> (TestClient, ServerMsg) {
        let (mut c, ch) = hello(run).await;
        c.sign = sign.clone();
        let sig = sign.sign(&login_payload(&ch.nonce, &ch.server_id, user_id));
        c.send(ClientMsg::Login { user_id: user_id.into(), sig: B64.encode(sig.to_bytes()) }).await;
        let reply = c.next().await;
        (c, reply)
    }

    /// Registers a new member with a fresh invite; returns the client after `Welcome` and its id.
    pub async fn member(run: &Running, name: &str) -> (TestClient, String) {
        let code = invite(run).await;
        let (mut c, ch) = hello(run).await;
        match c.register(&ch, &code, None, name).await {
            ServerMsg::Welcome { user_id, .. } => (c, user_id),
            other => panic!("expected Welcome, got {other:?}"),
        }
    }

    impl TestClient {
        pub async fn challenge(&mut self) -> Ch {
            match self.next().await {
                ServerMsg::Challenge { nonce, server_id, server_pub, server_name, has_owner, password_required } => Ch {
                    nonce: B64.decode(nonce).unwrap(),
                    server_id,
                    server_pub: B64.decode(server_pub).unwrap(),
                    server_name,
                    has_owner,
                    password_required,
                },
                other => panic!("expected Challenge, got {other:?}"),
            }
        }

        /// `Register` signed with this client's key over the challenge nonce.
        pub async fn register(&mut self, ch: &Ch, invite: &str, password: Option<&str>, name: &str) -> ServerMsg {
            let sign_pub = self.sign.verifying_key().to_bytes();
            let sig = self.sign.sign(&register_payload(&ch.nonce, &ch.server_id, &sign_pub, &self.kem_pub));
            self.send(ClientMsg::Register {
                invite: invite.into(),
                password: password.map(String::from),
                name: name.into(),
                sign_pub: B64.encode(sign_pub),
                kem_pub: B64.encode(&self.kem_pub),
                sig: B64.encode(sig.to_bytes()),
            })
            .await;
            self.next().await
        }

        /// Sends a frame with the next `req`; returns it.
        pub async fn send(&mut self, msg: ClientMsg) -> u32 {
            self.req += 1;
            let req = self.req;
            self.send_raw(&serde_json::to_string(&ClientFrame { req, msg }).unwrap()).await;
            req
        }

        pub async fn send_raw(&mut self, text: &str) {
            self.ws.send(WsMsg::Text(text.into())).await.unwrap();
        }

        pub async fn send_binary(&mut self, body: Vec<u8>) {
            self.ws.send(WsMsg::Binary(body)).await.unwrap();
        }

        /// The next binary message, or None if `ms` pass without one. Text
        /// frames in between are skipped.
        pub async fn next_binary(&mut self, ms: u64) -> Option<Vec<u8>> {
            let until = tokio::time::Instant::now() + Duration::from_millis(ms);
            loop {
                match tokio::time::timeout_at(until, self.ws.next()).await {
                    Ok(Some(Ok(WsMsg::Binary(b)))) => return Some(b),
                    Ok(Some(Ok(_))) => continue,
                    Ok(_) | Err(_) => return None,
                }
            }
        }

        /// Next message, or None once the server has closed the socket.
        pub async fn next_opt(&mut self) -> Option<ServerMsg> {
            loop {
                match tokio::time::timeout(Duration::from_secs(5), self.ws.next()).await {
                    Ok(Some(Ok(WsMsg::Text(t)))) => return Some(serde_json::from_str(&t).unwrap()),
                    Ok(Some(Ok(WsMsg::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => return None,
                    Ok(Some(Ok(_))) => continue,
                    Err(_) => panic!("no frame within 5 s"),
                }
            }
        }

        pub async fn next(&mut self) -> ServerMsg {
            self.next_opt().await.expect("socket closed")
        }

        /// Asserts the next thing that happens is the server closing the socket.
        pub async fn expect_closed(&mut self) {
            if let Some(m) = self.next_opt().await {
                panic!("expected close, got {m:?}");
            }
        }

        /// Reads until the stream has ended (bounded), which also flushes
        /// tungstenite's reply to a server Close.
        pub async fn drain(&mut self) {
            let _ = tokio::time::timeout(Duration::from_secs(5), async { while let Some(Ok(_)) = self.ws.next().await {} }).await;
        }

        /// True if nothing arrives within `ms`.
        pub async fn quiet(&mut self, ms: u64) -> bool {
            tokio::time::timeout(Duration::from_millis(ms), self.ws.next()).await.is_err()
        }
    }

    /// Waits (up to 3 s) until the Gate holds exactly `n` sockets: a client
    /// can see its close or Welcome before the server task releases the slot.
    pub async fn wait_unauth(run: &Running, n: usize) {
        let t = std::time::Instant::now();
        while run.unauth_count() != n {
            assert!(t.elapsed() < Duration::from_secs(3), "unauth_count stuck at {}, want {n}", run.unauth_count());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The error code of `msg`, or a panic naming what arrived instead.
    pub fn code(msg: &ServerMsg) -> &str {
        match msg {
            ServerMsg::Error { code, .. } => code,
            other => panic!("expected Error, got {other:?}"),
        }
    }
}
