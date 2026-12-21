//! The WebSocket endpoint: handshake, presence, supersede, resource limits.
//!
//! One task per socket. Before `Welcome` it reads and writes the socket
//! directly; after `Welcome` everything the socket sends (replies and events
//! pushed by the [`Hub`]) goes through its one outbound channel, so the order
//! a client sees is the order the messages were queued in.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use futures::stream::{SplitSink, SplitStream};
use futures::{SinkExt, StreamExt};
use ipnet::IpNet;
use rand::RngCore;
use singularity_protocol::{
    is_terminal, login_payload, perm, register_payload, Category, Channel, ClientFrame, ClientMsg, Member, ServerMsg, ERR_BAD_INVITE,
    ERR_BAD_PASSWORD, ERR_BAD_SIGNATURE, ERR_FORBIDDEN, ERR_INVALID, ERR_LEFT, ERR_PROTOCOL_MISMATCH, ERR_SUPERSEDED, ERR_TOO_MANY_ATTEMPTS, ERR_UNKNOWN_USER,
    KEM_PUB_LEN, NONCE_LEN, SIGN_PUB_LEN, SINGULARITY_PROTOCOL_VERSION,
};
use tokio::sync::{mpsc, watch};

use crate::codes::password_matches;
use crate::db::Db;
use crate::hub::{ConnId, Hub};
use crate::store::{self, ServerMeta, StoreError};
use crate::throttle::{Throttle, CONN_MAX_FAILURES};
use crate::{unix_now, Limits};

/// Set as BOTH max_message_size and max_frame_size on the upgrade, so an
/// oversized frame is refused from its header and never buffered.
pub const MAX_FRAME_BYTES: usize = 64 * 1024;
/// Upgrade → Welcome, the whole handshake.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
/// Authenticated, no frame received (clients ping every 30 s).
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(90);
/// Sockets that have not reached Welcome, server-wide.
pub const MAX_UNAUTH_CONNS: usize = 256;
pub const MAX_UNAUTH_CONNS_PER_IP: usize = 8;

/// A single socket write that takes longer than this drops the connection,
/// so a client that stops reading cannot pin its task (or shutdown).
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a refused socket waits for the client's close reply.
const CLOSE_LINGER: Duration = Duration::from_secs(1);

// ------------------------------------------------------------------ gate

#[derive(Default)]
struct GateState {
    total: usize,
    per_ip: HashMap<String, usize>,
}

/// Counts unauthenticated sockets; the guard decrements on drop or when `promote()` is called at Welcome.
#[derive(Clone, Default)]
pub struct Gate {
    inner: Arc<Mutex<GateState>>,
}

impl Gate {
    pub fn new() -> Self {
        Self::default()
    }

    /// A slot for one unauthenticated socket from `ip`, or None when the
    /// server-wide or the per-IP limit is reached.
    pub fn enter(&self, ip: &str) -> Option<GateGuard> {
        let mut g = self.inner.lock().unwrap();
        if g.total >= MAX_UNAUTH_CONNS || g.per_ip.get(ip).copied().unwrap_or(0) >= MAX_UNAUTH_CONNS_PER_IP {
            return None;
        }
        g.total += 1;
        *g.per_ip.entry(ip.to_string()).or_insert(0) += 1;
        Some(GateGuard { gate: self.clone(), ip: ip.to_string() })
    }

    /// Sockets currently holding a slot.
    pub fn count(&self) -> usize {
        self.inner.lock().unwrap().total
    }

    fn leave(&self, ip: &str) {
        let mut g = self.inner.lock().unwrap();
        g.total = g.total.saturating_sub(1);
        if let Some(n) = g.per_ip.get_mut(ip) {
            *n -= 1;
            if *n == 0 {
                g.per_ip.remove(ip);
            }
        }
    }
}

pub struct GateGuard {
    gate: Gate,
    ip: String,
}

impl GateGuard {
    /// The socket reached Welcome: it no longer counts as unauthenticated.
    pub fn promote(self) {}
}

impl Drop for GateGuard {
    fn drop(&mut self) {
        self.gate.leave(&self.ip);
    }
}

// ----------------------------------------------------------------- state

pub(crate) struct AppState {
    pub db: Db,
    pub hub: Hub,
    pub throttle: Throttle,
    pub gate: Gate,
    pub password: Option<String>,
    /// Peers (besides loopback) whose `X-Forwarded-For` is believed.
    pub trusted_proxies: Vec<IpNet>,
    /// Held across "write to the DB, then broadcast" of every mutating
    /// command, so events reach everyone in the order they were committed.
    pub mutate: tokio::sync::Mutex<()>,
    pub limits: Limits,
    /// Flips to true on shutdown; every socket task watches it.
    pub shutdown: watch::Receiver<bool>,
    /// Dropped with the state; `Running::shutdown` waits for that.
    pub _alive: mpsc::Sender<()>,
    #[cfg(test)]
    pub hooks: Arc<Hooks>,
}

/// A one-shot pause point for tests: armed with [`Hooks::arm`], the next task
/// that passes it signals `reached` and waits for `go`.
#[cfg(test)]
pub(crate) type Pause = Mutex<Option<(tokio::sync::oneshot::Sender<()>, tokio::sync::oneshot::Receiver<()>)>>;

/// Test-only pause points, to force an interleaving of two sockets.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Hooks {
    /// In `session`, after the login check and before `attach`.
    pub before_attach: Pause,
    /// In `leave`, before the departure is written.
    pub before_leave: Pause,
}

#[cfg(test)]
impl Hooks {
    /// Arms `p`; returns (reached, go).
    pub fn arm(p: &Pause) -> (tokio::sync::oneshot::Receiver<()>, tokio::sync::oneshot::Sender<()>) {
        let (reached_tx, reached_rx) = tokio::sync::oneshot::channel();
        let (go_tx, go_rx) = tokio::sync::oneshot::channel();
        *p.lock().unwrap() = Some((reached_tx, go_rx));
        (reached_rx, go_tx)
    }

    async fn pass(p: &Pause) {
        let armed = p.lock().unwrap().take();
        if let Some((reached, go)) = armed {
            let _ = reached.send(());
            let _ = go.await;
        }
    }
}

/// Every route: `GET /ws` (upgrade), `GET /healthz`.
pub(crate) fn router(state: Arc<AppState>) -> Router {
    Router::new().route("/ws", get(ws_handler)).route("/healthz", get(|| async { "ok" })).with_state(state)
}

/// Real client IP. X-Forwarded-For is trusted only when the socket peer is
/// loopback or listed in `TRUSTED_PROXIES` (our reverse proxy), and then its
/// LAST hop: that is what the proxy saw, while earlier hops are
/// client-controlled. A hop that is not an IP address is ignored.
pub(crate) fn client_ip(headers: &HeaderMap, peer: SocketAddr, trusted: &[IpNet]) -> String {
    let peer_ip = peer.ip().to_canonical();
    if peer_ip.is_loopback() || trusted.iter().any(|n| n.contains(&peer_ip)) {
        let hop = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').map(str::trim).rfind(|s| !s.is_empty()))
            .and_then(|s| s.parse::<std::net::IpAddr>().ok());
        if let Some(ip) = hop {
            return ip.to_canonical().to_string();
        }
    }
    peer_ip.to_string()
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(st): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let ip = client_ip(&headers, peer, &st.trusted_proxies);
    let Some(guard) = st.gate.enter(&ip) else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    ws.max_message_size(MAX_FRAME_BYTES)
        .max_frame_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| handle_socket(socket, st, ip, guard))
}

fn error(req: Option<u32>, code: &str, text: &str) -> ServerMsg {
    ServerMsg::Error { req, code: code.to_string(), text: text.to_string() }
}

// ---------------------------------------------------------------- socket

type Sink = SplitSink<WebSocket, Message>;
type Stream = SplitStream<WebSocket>;

async fn send(sink: &mut Sink, msg: &ServerMsg) -> bool {
    let Ok(text) = serde_json::to_string(msg) else { return false };
    matches!(tokio::time::timeout(SEND_TIMEOUT, sink.send(Message::Text(text))).await, Ok(Ok(())))
}

/// The next text frame; a binary frame comes back as "" (which never parses).
/// None once the socket is closed, broken or a frame was too large.
async fn recv_text(stream: &mut Stream) -> Option<String> {
    loop {
        match stream.next().await? {
            Ok(Message::Text(t)) => return Some(t),
            Ok(Message::Binary(_)) => return Some(String::new()),
            Ok(Message::Ping(_) | Message::Pong(_)) => continue,
            Ok(Message::Close(_)) | Err(_) => return None,
        }
    }
}

/// Close handshake: send Close, then read until the client answers (bounded),
/// so unread client data cannot turn our close into a reset that eats the
/// last message.
async fn close(sink: &mut Sink, stream: &mut Stream) {
    let _ = tokio::time::timeout(SEND_TIMEOUT, sink.send(Message::Close(None))).await;
    let _ = tokio::time::timeout(CLOSE_LINGER, async { while recv_text(stream).await.is_some() {} }).await;
}

/// A socket in the unauthenticated phase. Every read and write — including a
/// refusal and its close handshake — ends by `deadline` (the handshake
/// timeout), so the Gate slot is released by then. Only DB calls are not
/// cancelled: they are short, and cutting one off mid-way could leave a
/// registration done whose Welcome never went out.
struct Conn {
    sink: Sink,
    stream: Stream,
    deadline: tokio::time::Instant,
}

impl Conn {
    async fn send(&mut self, msg: &ServerMsg) -> bool {
        tokio::time::timeout_at(self.deadline, send(&mut self.sink, msg)).await.unwrap_or(false)
    }

    /// Next text frame before the deadline; None on close or timeout.
    async fn recv(&mut self) -> Option<String> {
        tokio::time::timeout_at(self.deadline, recv_text(&mut self.stream)).await.ok().flatten()
    }

    /// Sends the error and closes, all by the deadline.
    async fn refuse(&mut self, req: Option<u32>, code: &str, text: &str) {
        let Conn { sink, stream, deadline } = self;
        let _ = tokio::time::timeout_at(*deadline, async {
            if send(sink, &error(req, code, text)).await {
                close(sink, stream).await;
            }
        })
        .await;
    }
}

enum Joined {
    Registered(Member),
    LoggedIn(String),
}

async fn handle_socket(socket: WebSocket, st: Arc<AppState>, ip: String, guard: GateGuard) {
    let (sink, stream) = socket.split();
    let deadline = tokio::time::Instant::now() + st.limits.handshake_timeout;
    let mut conn = Conn { sink, stream, deadline };
    let mut stop = st.shutdown.clone();
    let joined = tokio::select! {
        j = handshake(&mut conn, &st, &ip) => j,
        _ = stopped(&mut stop) => None,
    };
    // A timed-out or refused socket is simply dropped here.
    if let Some(joined) = joined {
        session(conn, &st, joined, guard, &ip).await;
    }
}

/// Steps 1–3: Hello, Challenge, Register/Login. Refusals are sent and the
/// socket closed in here; None means "drop it".
///
/// The IP throttle is NOT checked before `Hello`: it counts guesses (invites,
/// the server password, owner codes), and an Ed25519 login cannot be guessed.
/// Blocking every socket would lock out every member behind a blocked address
/// (behind a reverse proxy or a shared NAT that is everyone). `Register` and
/// `ClaimOwner` check it themselves.
async fn handshake(conn: &mut Conn, st: &AppState, ip: &str) -> Option<Joined> {
    let first = conn.recv().await?;
    match serde_json::from_str::<ClientFrame>(&first) {
        Ok(ClientFrame { msg: ClientMsg::Hello { proto }, .. }) if proto == SINGULARITY_PROTOCOL_VERSION => {}
        Ok(ClientFrame { req, msg: ClientMsg::Hello { .. } }) => {
            conn.refuse(Some(req), ERR_PROTOCOL_MISMATCH, "unsupported protocol version").await;
            return None;
        }
        Ok(ClientFrame { req, .. }) => {
            conn.refuse(Some(req), ERR_INVALID, "expected hello").await;
            return None;
        }
        Err(_) => {
            conn.refuse(None, ERR_PROTOCOL_MISMATCH, "unsupported protocol").await;
            return None;
        }
    }

    let mut nonce = [0u8; NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let meta = match st.db.call(|c| Ok((store::server_meta(c)?, store::has_owner(c)?))).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("reading server meta: {e:#}");
            conn.refuse(None, ERR_INVALID, "internal error").await;
            return None;
        }
    };
    let (meta, has_owner) = meta;
    let challenge = ServerMsg::Challenge {
        nonce: B64.encode(nonce),
        server_id: meta.server_id.clone(),
        server_pub: B64.encode(&meta.server_pub),
        server_name: meta.server_name.clone(),
        has_owner,
        password_required: st.password.is_some(),
    };
    if !conn.send(&challenge).await {
        return None;
    }

    let mut failures = 0u32;
    loop {
        let text = conn.recv().await?;
        let Ok(frame) = serde_json::from_str::<ClientFrame>(&text) else {
            conn.refuse(None, ERR_INVALID, "malformed frame").await;
            return None;
        };
        let req = Some(frame.req);
        match frame.msg {
            ClientMsg::Login { user_id, sig } => {
                return match login(st, &meta, &nonce, user_id, &sig).await {
                    Ok(user_id) => Some(Joined::LoggedIn(user_id)),
                    Err(code) => {
                        conn.refuse(req, code, code).await;
                        None
                    }
                };
            }
            ClientMsg::Register { invite, password, name, sign_pub, kem_pub, sig } => {
                if st.throttle.blocked(ip, Instant::now()) {
                    conn.refuse(req, ERR_TOO_MANY_ATTEMPTS, "too many failed attempts").await;
                    return None;
                }
                let attempt = Registration { invite, password, name, sign_pub, kem_pub, sig };
                match register(st, &meta, &nonce, attempt).await {
                    Ok(member) => return Some(Joined::Registered(member)),
                    Err(Refusal::Fatal(code)) => {
                        conn.refuse(req, code, code).await;
                        return None;
                    }
                    Err(Refusal::Retry(code)) => {
                        failures += 1;
                        let now = Instant::now();
                        st.throttle.fail(ip, now);
                        if failures >= CONN_MAX_FAILURES || st.throttle.blocked(ip, now) {
                            conn.refuse(req, ERR_TOO_MANY_ATTEMPTS, "too many failed attempts").await;
                            return None;
                        }
                        if !conn.send(&error(req, code, code)).await {
                            return None;
                        }
                    }
                }
            }
            _ => {
                conn.refuse(req, ERR_INVALID, "expected register or login").await;
                return None;
            }
        }
    }
}

/// Ed25519 (strict) over `msg` with the raw public key and a base64 signature.
fn verify(public: &[u8], msg: &[u8], sig_b64: &str) -> bool {
    let Ok(pk) = <[u8; 32]>::try_from(public) else { return false };
    let Ok(vk) = VerifyingKey::from_bytes(&pk) else { return false };
    let Ok(sig) = B64.decode(sig_b64) else { return false };
    let Ok(sig) = Signature::from_slice(&sig) else { return false };
    vk.verify_strict(msg, &sig).is_ok()
}

async fn login(st: &AppState, meta: &ServerMeta, nonce: &[u8], user_id: String, sig: &str) -> Result<String, &'static str> {
    let uid = user_id.clone();
    let user = match st.db.call(move |c| Ok(store::user_for_login(c, &uid))).await {
        Ok(Ok(u)) => u,
        Ok(Err(StoreError::NotFound)) => return Err(ERR_UNKNOWN_USER),
        Ok(Err(e)) => {
            tracing::warn!("login lookup: {e}");
            return Err(ERR_INVALID);
        }
        Err(e) => {
            tracing::warn!("login lookup: {e:#}");
            return Err(ERR_INVALID);
        }
    };
    if user.left {
        return Err(ERR_LEFT);
    }
    if !verify(&user.sign_pub, &login_payload(nonce, &meta.server_id, &user_id), sig) {
        return Err(ERR_BAD_SIGNATURE);
    }
    Ok(user_id)
}

struct Registration {
    invite: String,
    password: Option<String>,
    name: String,
    sign_pub: String,
    kem_pub: String,
    sig: String,
}

enum Refusal {
    /// Counts as a failure; the socket may try again against the same nonce.
    Retry(&'static str),
    /// Sent, then the socket is closed.
    Fatal(&'static str),
}

/// Order of the checks: the invite first (read only, not consumed), then the
/// server password, so someone without a valid invite cannot probe the
/// password; both failures count against the IP. Then the signature, then
/// `register_user`, which checks the invite again as it consumes it.
async fn register(st: &AppState, meta: &ServerMeta, nonce: &[u8], r: Registration) -> Result<Member, Refusal> {
    let decode = |s: &str, len: usize| B64.decode(s).ok().filter(|v| v.len() == len);
    let (Some(sign_pub), Some(kem_pub)) = (decode(&r.sign_pub, SIGN_PUB_LEN), decode(&r.kem_pub, KEM_PUB_LEN)) else {
        return Err(Refusal::Fatal(ERR_INVALID));
    };
    let code = r.invite.clone();
    let now = unix_now();
    match st.db.call(move |c| Ok(store::check_invite(c, &code, now))).await {
        Ok(Ok(())) => {}
        Ok(Err(StoreError::BadInvite)) => return Err(Refusal::Retry(ERR_BAD_INVITE)),
        Ok(Err(e)) => {
            tracing::warn!("register: {e}");
            return Err(Refusal::Fatal(ERR_INVALID));
        }
        Err(e) => {
            tracing::warn!("register: {e:#}");
            return Err(Refusal::Fatal(ERR_INVALID));
        }
    }
    if let Some(expected) = &st.password {
        if !r.password.as_deref().is_some_and(|given| password_matches(expected, given)) {
            return Err(Refusal::Retry(ERR_BAD_PASSWORD));
        }
    }
    // Checked before the store is touched, so a bad signature cannot consume the invite.
    if !verify(&sign_pub, &register_payload(nonce, &meta.server_id, &sign_pub, &kem_pub), &r.sig) {
        return Err(Refusal::Fatal(ERR_BAD_SIGNATURE));
    }
    let (invite, name) = (r.invite, r.name);
    match st.db.call(move |c| Ok(store::register_user(c, &invite, &name, &sign_pub, &kem_pub, now))).await {
        Ok(Ok(m)) => Ok(m),
        Ok(Err(StoreError::BadInvite)) => Err(Refusal::Retry(ERR_BAD_INVITE)),
        Ok(Err(e)) => {
            if matches!(e, StoreError::Db(_)) {
                tracing::warn!("register: {e}");
            }
            Err(Refusal::Fatal(e.code()))
        }
        Err(e) => {
            tracing::warn!("register: {e:#}");
            Err(Refusal::Fatal(ERR_INVALID))
        }
    }
}

// --------------------------------------------------------- authenticated

/// Per-connection context handed to [`dispatch`].
pub(crate) struct Session {
    pub user_id: String,
    /// This connection's hub id: `Leave` reports it, so a successor that
    /// superseded this connection is told to close as well.
    pub conn_id: ConnId,
    /// The client address the throttle counts against.
    pub ip: String,
    /// Failed `ClaimOwner` attempts on this connection.
    pub failures: u32,
    /// This socket's outbound channel: replies go here so they keep their
    /// order relative to events the hub pushes.
    pub tx: mpsc::UnboundedSender<ServerMsg>,
}

impl Session {
    fn reply(&self, msg: ServerMsg) {
        let _ = self.tx.send(msg);
    }

    /// The error reply for a failed store call. A database failure is logged
    /// and reported as an opaque "internal error".
    fn fail(&self, req: u32, e: StoreError) {
        let text = match &e {
            StoreError::Db(cause) => {
                tracing::warn!(user = %self.user_id, "store: {cause}");
                "internal error".to_string()
            }
            other => other.to_string(),
        };
        self.reply(error(Some(req), e.code(), &text));
    }

    /// True if the user holds `needed` right now (read from the DB); otherwise
    /// the `forbidden` reply is already queued.
    async fn allowed(&self, st: &AppState, req: u32, needed: u64) -> bool {
        let uid = self.user_id.clone();
        match store_call(st, move |c| store::perms_of(c, &uid)).await {
            Ok(have) if have & needed == needed => true,
            // A user who has left gets `left` (terminal) via `fail` below.
            Ok(_) | Err(StoreError::NotFound) => {
                self.reply(error(Some(req), ERR_FORBIDDEN, "not allowed"));
                false
            }
            Err(e) => {
                self.fail(req, e);
                false
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    Continue,
    /// Flush what is queued, then close.
    Close,
}

/// Step 4–6: attach, Welcome, announce, then the authenticated loop until the
/// socket ends; then detach and, if the user went offline, announce that.
async fn session(mut conn: Conn, st: &AppState, joined: Joined, guard: GateGuard, ip: &str) {
    let user_id = match &joined {
        Joined::Registered(m) => m.user_id.clone(),
        Joined::LoggedIn(id) => id.clone(),
    };
    #[cfg(test)]
    Hooks::pass(&st.hooks.before_attach).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let (conn_id, old) = st.hub.attach(&user_id, tx.clone());
    if let Some(old) = old {
        let _ = old.send(error(None, ERR_SUPERSEDED, "signed in from another connection"));
    }

    // `attach` MUST come before the snapshot: every presence change of
    // another user after this point is queued in `rx`, so a user announced
    // after the snapshot still reaches us as Presence{true}, and a departure
    // after it as Presence{false}. Queued events wait until Welcome is
    // written, so Welcome is always first; re-applying one already in the
    // snapshot is idempotent. The Welcome write is still part of the
    // handshake, so it is bounded by its deadline.
    // Others count as online only once announced (`Hub::is_online`); the
    // connecting user is not announced yet but is online in its own view.
    //
    // The login check read `left` before `attach`; a `Leave` (of another
    // socket of this user) may have committed in between and found no entry
    // of ours to remove. So the same DB job that builds the snapshot checks
    // again: a departure that commits after this check runs its
    // `member_left` after our `attach` and removes us itself.
    let hub = st.hub.clone();
    let uid = user_id.clone();
    let snap = st
        .db
        .call(move |c| {
            if store::user_for_login(c, &uid)?.left {
                return Ok(None);
            }
            Ok(Some(store::snapshot(c, &uid, &|id| id == uid || hub.is_online(id))?))
        })
        .await;
    let welcomed = match snap {
        Ok(Some(snapshot)) => conn.send(&ServerMsg::Welcome { user_id: user_id.clone(), snapshot }).await,
        Ok(None) => {
            // Refused and gone without a trace: the departure is reported
            // once, by the leaving socket's `member_left`.
            st.hub.detach_silent(&user_id, conn_id);
            conn.refuse(None, ERR_LEFT, "left the server").await;
            drop(guard);
            return;
        }
        Err(e) => {
            tracing::warn!("snapshot: {e:#}");
            conn.refuse(None, ERR_INVALID, "internal error").await;
            false
        }
    };
    let Conn { mut sink, mut stream, .. } = conn;
    if welcomed {
        guard.promote();
        announce(&st.hub, &user_id, conn_id, joined);
        let mut s = Session { user_id: user_id.clone(), conn_id, ip: ip.to_string(), failures: 0, tx };
        run(st, &mut s, &mut sink, &mut stream, &mut rx).await;
        close(&mut sink, &mut stream).await;
    } else {
        drop(guard);
        // The member exists in the DB even though its Welcome failed: the
        // others still learn about it (a later login only sends Presence),
        // as offline unless a successor has announced it. Nothing is
        // announced, so the detach below stays silent.
        if let Joined::Registered(member) = joined {
            st.hub.upsert_member(member);
        }
    }

    if st.hub.detach_offline(&user_id, conn_id) {
        let uid = user_id.clone();
        if let Err(e) = st.db.call(move |c| Ok(store::touch_last_seen(c, &uid, unix_now())?)).await {
            tracing::warn!("touch_last_seen: {e:#}");
        }
    }
}

/// Tells the others about this connection, after its Welcome. The hub decides
/// atomically whether the user's arrival still has to be announced: a
/// supersede before the predecessor announced hands that duty to this
/// connection, and a supersede after it is no presence change at all. A new
/// registration is always made known (as `MemberUpserted`, with `online` read
/// under the same lock), even when its connection was superseded already.
fn announce(hub: &Hub, user_id: &str, conn_id: ConnId, joined: Joined) {
    match joined {
        Joined::Registered(member) => {
            hub.announce_member(conn_id, member);
        }
        Joined::LoggedIn(_) => {
            hub.announce(user_id, conn_id, &ServerMsg::Presence { user_id: user_id.to_string(), online: true });
        }
    }
}

/// Resolves once shutdown has been signalled (or the signal is gone).
async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|v| *v).await;
}

fn is_terminal_error(msg: &ServerMsg) -> bool {
    matches!(msg, ServerMsg::Error { code, .. } if is_terminal(code))
}

/// The authenticated loop. Returns when the socket should be closed.
async fn run(st: &AppState, s: &mut Session, sink: &mut Sink, stream: &mut Stream, rx: &mut mpsc::UnboundedReceiver<ServerMsg>) {
    let mut stop = st.shutdown.clone();
    let idle = tokio::time::sleep(st.limits.idle_timeout);
    tokio::pin!(idle);
    let flush = loop {
        tokio::select! {
            _ = stopped(&mut stop) => break false,
            out = rx.recv() => {
                // `s.tx` keeps the channel open, so None cannot happen.
                let Some(msg) = out else { break false };
                if !send(sink, &msg).await || is_terminal_error(&msg) {
                    break false;
                }
            }
            _ = &mut idle => break false,
            text = recv_text(stream) => {
                let Some(text) = text else { break false };
                idle.as_mut().reset(tokio::time::Instant::now() + st.limits.idle_timeout);
                let Ok(frame) = serde_json::from_str::<ClientFrame>(&text) else {
                    s.reply(error(None, ERR_INVALID, "malformed frame"));
                    break true;
                };
                if dispatch(st, s, frame).await == Flow::Close {
                    break true;
                }
            }
        }
    };
    if flush {
        while let Ok(msg) = rx.try_recv() {
            if !send(sink, &msg).await {
                break;
            }
        }
    }
}

/// One authenticated command. The reply is queued on `s.tx` first, then the
/// broadcast goes through the hub, so the sender sees its reply before the
/// event. Permission is read from the DB on every command: roles can change
/// under a live connection.
pub(crate) async fn dispatch(st: &AppState, s: &mut Session, frame: ClientFrame) -> Flow {
    let req = frame.req;
    match frame.msg {
        ClientMsg::Ping => s.reply(ServerMsg::Pong { req }),
        ClientMsg::Hello { .. } | ClientMsg::Register { .. } | ClientMsg::Login { .. } => {
            s.reply(error(Some(req), ERR_INVALID, "already signed in"));
        }
        ClientMsg::ClaimOwner { code } => return claim_owner(st, s, req, code).await,
        ClientMsg::Leave => return leave(st, s, req).await,
        ClientMsg::SetName { name } => {
            let _order = st.mutate.lock().await;
            let uid = s.user_id.clone();
            match store_call(st, move |c| store::set_user_name(c, &uid, &name)).await {
                Ok(m) => {
                    s.reply(ServerMsg::Ok { req });
                    st.hub.broadcast_member(m);
                }
                Err(e) => s.fail(req, e),
            }
        }
        ClientMsg::ListInvites => {
            if s.allowed(st, req, perm::MANAGE_INVITES).await {
                match store_call(st, |c| store::list_invites(c)).await {
                    Ok(invites) => s.reply(ServerMsg::Invites { req, invites }),
                    Err(e) => s.fail(req, e),
                }
            }
        }
        msg => mutate(st, s, req, msg).await,
    }
    Flow::Continue
}

/// The commands that change shared state: one at a time, DB write and
/// broadcast together, so every client sees the events in commit order.
async fn mutate(st: &AppState, s: &Session, req: u32, msg: ClientMsg) {
    let _order = st.mutate.lock().await;
    let events: Result<Vec<ServerMsg>, StoreError> = match msg {
        ClientMsg::SetServerName { name } => {
            if !s.allowed(st, req, perm::MANAGE_SERVER).await {
                return;
            }
            store_call(st, move |c| store::set_server_name(c, &name)).await.map(|name| vec![ServerMsg::ServerRenamed { name }])
        }
        ClientMsg::CreateInvite { expires_in_secs, max_uses } => {
            if !s.allowed(st, req, perm::MANAGE_INVITES).await {
                return;
            }
            let by = s.user_id.clone();
            let made = store_call(st, move |c| {
                let now = unix_now();
                let expires_at = store::invite_expiry(now, expires_in_secs)?;
                store::create_invite(c, Some(&by), expires_at, max_uses, now)
            })
            .await;
            // Invites are private: the reply only, no broadcast.
            match made {
                Ok((invite, code)) => s.reply(ServerMsg::InviteCreated { req, invite, code }),
                Err(e) => s.fail(req, e),
            }
            return;
        }
        ClientMsg::RevokeInvite { id } => {
            if !s.allowed(st, req, perm::MANAGE_INVITES).await {
                return;
            }
            store_call(st, move |c| store::revoke_invite(c, &id)).await.map(|()| Vec::new())
        }
        msg @ (ClientMsg::CreateCategory { .. }
        | ClientMsg::RenameCategory { .. }
        | ClientMsg::MoveCategory { .. }
        | ClientMsg::DeleteCategory { .. }
        | ClientMsg::CreateChannel { .. }
        | ClientMsg::RenameChannel { .. }
        | ClientMsg::MoveChannel { .. }
        | ClientMsg::DeleteChannel { .. }) => {
            if !s.allowed(st, req, perm::MANAGE_CHANNELS).await {
                return;
            }
            structure(st, msg).await
        }
        // `dispatch` handles these itself. Listed (no catch-all) so a new
        // `ClientMsg` variant is a compile error here, not a silent
        // MANAGE_CHANNELS command.
        ClientMsg::Hello { .. }
        | ClientMsg::Register { .. }
        | ClientMsg::Login { .. }
        | ClientMsg::ClaimOwner { .. }
        | ClientMsg::SetName { .. }
        | ClientMsg::ListInvites
        | ClientMsg::VoiceJoin { .. }
        | ClientMsg::VoiceLeave
        | ClientMsg::VoiceSetState { .. }
        | ClientMsg::SetVoiceEncryption { .. }
        | ClientMsg::VoiceKeys { .. }
        | ClientMsg::VoiceKeyRequest { .. }
        | ClientMsg::Leave
        | ClientMsg::Ping => Err(StoreError::Invalid),
    };
    match events {
        Ok(events) => {
            s.reply(ServerMsg::Ok { req });
            for e in &events {
                st.hub.broadcast(e);
            }
        }
        Err(e) => s.fail(req, e),
    }
}

/// The category and channel commands (permission already checked) and the
/// events they produce, in the order they are sent.
async fn structure(st: &AppState, msg: ClientMsg) -> Result<Vec<ServerMsg>, StoreError> {
    let cat_up = |cs: Vec<Category>| cs.into_iter().map(|category| ServerMsg::CategoryUpserted { category }).collect::<Vec<_>>();
    let chan_up = |cs: Vec<Channel>| cs.into_iter().map(|channel| ServerMsg::ChannelUpserted { channel }).collect::<Vec<_>>();
    Ok(match msg {
        ClientMsg::CreateCategory { name } => cat_up(vec![store_call(st, move |c| store::create_category(c, &name)).await?]),
        ClientMsg::RenameCategory { id, name } => cat_up(vec![store_call(st, move |c| store::rename_category(c, &id, &name)).await?]),
        ClientMsg::MoveCategory { id, position } => cat_up(store_call(st, move |c| store::move_category(c, &id, position)).await?),
        ClientMsg::DeleteCategory { id } => {
            let gone = id.clone();
            let renumbered = store_call(st, move |c| store::delete_category(c, &id)).await?;
            let mut ev = vec![ServerMsg::CategoryDeleted { id: gone }];
            ev.extend(cat_up(renumbered));
            ev
        }
        ClientMsg::CreateChannel { category_id, kind, name } => {
            chan_up(vec![store_call(st, move |c| store::create_channel(c, &category_id, kind, &name)).await?])
        }
        ClientMsg::RenameChannel { id, name } => chan_up(vec![store_call(st, move |c| store::rename_channel(c, &id, &name)).await?]),
        ClientMsg::MoveChannel { id, category_id, position } => {
            chan_up(store_call(st, move |c| store::move_channel(c, &id, &category_id, position)).await?)
        }
        ClientMsg::DeleteChannel { id } => {
            let gone = id.clone();
            let renumbered = store_call(st, move |c| store::delete_channel(c, &id)).await?;
            let mut ev = vec![ServerMsg::ChannelDeleted { id: gone }];
            ev.extend(chan_up(renumbered));
            ev
        }
        ClientMsg::Hello { .. }
        | ClientMsg::Register { .. }
        | ClientMsg::Login { .. }
        | ClientMsg::ClaimOwner { .. }
        | ClientMsg::SetName { .. }
        | ClientMsg::SetServerName { .. }
        | ClientMsg::CreateInvite { .. }
        | ClientMsg::ListInvites
        | ClientMsg::RevokeInvite { .. }
        | ClientMsg::VoiceJoin { .. }
        | ClientMsg::VoiceLeave
        | ClientMsg::VoiceSetState { .. }
        | ClientMsg::SetVoiceEncryption { .. }
        | ClientMsg::VoiceKeys { .. }
        | ClientMsg::VoiceKeyRequest { .. }
        | ClientMsg::Leave
        | ClientMsg::Ping => return Err(StoreError::Invalid),
    })
}

/// `ClaimOwner`: failures count toward the connection (3 strikes) and the IP.
async fn claim_owner(st: &AppState, s: &mut Session, req: u32, code: String) -> Flow {
    let too_many = |s: &Session| {
        s.reply(error(Some(req), ERR_TOO_MANY_ATTEMPTS, "too many failed attempts"));
        Flow::Close
    };
    if st.throttle.blocked(&s.ip, Instant::now()) {
        return too_many(s);
    }
    let _order = st.mutate.lock().await;
    let uid = s.user_id.clone();
    match store_call(st, move |c| store::claim_owner(c, &uid, &code)).await {
        Ok(member) => {
            s.reply(ServerMsg::Ok { req });
            st.hub.broadcast_member(member);
            Flow::Continue
        }
        Err(StoreError::BadOwnerCode) => {
            let now = Instant::now();
            s.failures += 1;
            st.throttle.fail(&s.ip, now);
            if s.failures >= CONN_MAX_FAILURES || st.throttle.blocked(&s.ip, now) {
                return too_many(s);
            }
            s.fail(req, StoreError::BadOwnerCode);
            Flow::Continue
        }
        Err(e) => {
            s.fail(req, e);
            Flow::Continue
        }
    }
}

/// `Leave`: the reply, then the close. The others hear `MemberLeft` (the
/// leaver is on its way out and gets no event about itself). Any other
/// connection of the user (one that superseded this one while the `Leave`
/// was in flight) is told `left` and closed by `member_left`. A second
/// `Leave` of the same user is refused with `left`, so the departure is
/// reported once.
async fn leave(st: &AppState, s: &mut Session, req: u32) -> Flow {
    #[cfg(test)]
    Hooks::pass(&st.hooks.before_leave).await;
    let _order = st.mutate.lock().await;
    let uid = s.user_id.clone();
    match store_call(st, move |c| store::leave(c, &uid, unix_now())).await {
        Ok(()) => {
            s.reply(ServerMsg::Ok { req });
            st.hub.member_left(&s.user_id, s.conn_id);
            Flow::Close
        }
        Err(e) => {
            s.fail(req, e);
            Flow::Continue
        }
    }
}

/// Runs a store function on the DB thread. A dead DB thread is reported like
/// a database error.
async fn store_call<T, F>(st: &AppState, f: F) -> Result<T, StoreError>
where
    T: Send + 'static,
    F: FnOnce(&mut rusqlite::Connection) -> Result<T, StoreError> + Send + 'static,
{
    match st.db.call(move |c| Ok(f(c))).await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("db call: {e:#}");
            Err(StoreError::Db(rusqlite::Error::InvalidQuery))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use base64::{engine::general_purpose::STANDARD as B64, Engine};
    use ed25519_dalek::{Signer, SigningKey};
    use singularity_protocol::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::{client_ip, Gate, GateGuard, CLOSE_LINGER, HANDSHAKE_TIMEOUT, IDLE_TIMEOUT, MAX_FRAME_BYTES, MAX_UNAUTH_CONNS, MAX_UNAUTH_CONNS_PER_IP};
    use crate::test_util::*;
    use crate::{start, Limits, Running};

    #[tokio::test]
    async fn healthz_is_ok() {
        let (run, _d) = spawn(None).await;
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", run.addr.port())).await.unwrap();
        s.write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        assert!(out.starts_with("HTTP/1.1 200"), "{out}");
        assert!(out.ends_with("ok"), "{out}");
    }

    #[tokio::test]
    async fn wrong_protocol_version_is_refused() {
        let (run, _d) = spawn(None).await;
        let mut c = connect(&run).await;
        c.send(ClientMsg::Hello { proto: 3 }).await;
        assert_eq!(code(&c.next().await), ERR_PROTOCOL_MISMATCH);
        c.expect_closed().await;
    }

    #[tokio::test]
    async fn garbage_first_frame_is_refused() {
        let (run, _d) = spawn(None).await;
        let mut c = connect(&run).await;
        c.send_raw("hi").await;
        assert_eq!(code(&c.next().await), ERR_PROTOCOL_MISMATCH);
        c.expect_closed().await;
    }

    #[tokio::test]
    async fn challenge_describes_the_server() {
        let (run, _d) = spawn(None).await;
        let (_c, ch) = hello(&run).await;
        assert_eq!(ch.nonce.len(), NONCE_LEN);
        assert_eq!(ch.server_pub.len(), 32);
        assert_eq!(ch.server_id, server_id_of(&ch.server_pub));
        assert_eq!(ch.server_name, "subraum");
        assert!(!ch.has_owner);
        assert!(!ch.password_required);
        let (_c2, ch2) = hello(&run).await;
        assert_ne!(ch.nonce, ch2.nonce, "every challenge has a fresh nonce");
    }

    #[tokio::test]
    async fn register_then_login() {
        let (run, _d) = spawn(None).await;
        let code = invite(&run).await;
        let (mut c, ch) = hello(&run).await;
        let (user_id, snap) = match c.register(&ch, &code, None, " Deimos ").await {
            ServerMsg::Welcome { user_id, snapshot } => (user_id, snapshot),
            other => panic!("expected Welcome, got {other:?}"),
        };
        assert_eq!(snap.me, user_id);
        assert_eq!(snap.server_id, ch.server_id);
        assert_eq!(snap.members.len(), 1);
        let me = &snap.members[0];
        assert_eq!(me.user_id, user_id);
        assert_eq!(me.name, "Deimos");
        assert!(me.online);
        assert_eq!(me.roles, vec![ROLE_MEMBER.to_string()]);
        assert_eq!(B64.decode(&me.sign_pub).unwrap(), c.sign.verifying_key().to_bytes());
        assert!(snap.categories.is_empty());
        assert!(snap.channels.is_empty());

        let sign = c.sign.clone();
        drop(c);
        let (_c2, reply) = login(&run, &sign, &user_id).await;
        match reply {
            ServerMsg::Welcome { user_id: again, snapshot } => {
                assert_eq!(again, user_id);
                assert_eq!(snapshot.me, user_id);
            }
            other => panic!("expected Welcome, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn register_with_a_signature_from_another_key_is_refused() {
        let (run, _d) = spawn(None).await;
        let code = invite(&run).await;
        let (mut c, ch) = hello(&run).await;
        let other = SigningKey::from_bytes(&[5u8; 32]);
        let sign_pub = c.sign.verifying_key().to_bytes();
        let sig = other.sign(&register_payload(&ch.nonce, &ch.server_id, &sign_pub, &c.kem_pub));
        c.send(ClientMsg::Register {
            invite: code,
            password: None,
            name: "X".into(),
            sign_pub: B64.encode(sign_pub),
            kem_pub: B64.encode(&c.kem_pub),
            sig: B64.encode(sig.to_bytes()),
        })
        .await;
        assert_eq!(code_of(&c.next().await), ERR_BAD_SIGNATURE);
        c.expect_closed().await;
        let uses: Vec<u32> = run.db().call(|c| Ok(crate::store::list_invites(c)?)).await.unwrap().iter().map(|i| i.uses).collect();
        assert_eq!(uses, vec![0], "a refused signature must not consume the invite");
    }

    fn code_of(m: &ServerMsg) -> String {
        code(m).to_string()
    }

    #[tokio::test]
    async fn login_with_wrong_key_is_refused() {
        let (run, _d) = spawn(None).await;
        let (_a, a_id) = member(&run, "A").await;
        let (mut c, reply) = login(&run, &SigningKey::from_bytes(&[3u8; 32]), &a_id).await;
        assert_eq!(code(&reply), ERR_BAD_SIGNATURE);
        c.expect_closed().await;
    }

    #[tokio::test]
    async fn login_signature_is_bound_to_this_nonce() {
        let (run, _d) = spawn(None).await;
        let (a, a_id) = member(&run, "A").await;
        let (mut c, ch) = hello(&run).await;
        let sig = a.sign.sign(&login_payload(&[0u8; NONCE_LEN], &ch.server_id, &a_id));
        c.send(ClientMsg::Login { user_id: a_id, sig: B64.encode(sig.to_bytes()) }).await;
        assert_eq!(code(&c.next().await), ERR_BAD_SIGNATURE);
        c.expect_closed().await;
    }

    #[tokio::test]
    async fn login_of_unknown_user() {
        let (run, _d) = spawn(None).await;
        let (mut c, reply) = login(&run, &SigningKey::from_bytes(&[3u8; 32]), "nobody").await;
        assert_eq!(code(&reply), ERR_UNKNOWN_USER);
        c.expect_closed().await;
    }

    #[tokio::test]
    async fn server_password_is_enforced() {
        let (run, _d) = spawn(Some("geheim")).await;
        let code = invite(&run).await;
        let (mut c, ch) = hello(&run).await;
        assert!(ch.password_required);
        assert_eq!(code_of(&c.register(&ch, &code, None, "A").await), ERR_BAD_PASSWORD);
        assert_eq!(code_of(&c.register(&ch, &code, Some("falsch"), "A").await), ERR_BAD_PASSWORD);
        assert!(matches!(c.register(&ch, &code, Some("geheim"), "A").await, ServerMsg::Welcome { .. }));
    }

    #[tokio::test]
    async fn three_bad_invites_close_the_connection() {
        let (run, _d) = spawn(None).await;
        let (mut c, ch) = hello(&run).await;
        assert_eq!(code_of(&c.register(&ch, "nope", None, "A").await), ERR_BAD_INVITE);
        assert_eq!(code_of(&c.register(&ch, "nope", None, "A").await), ERR_BAD_INVITE);
        assert_eq!(code_of(&c.register(&ch, "nope", None, "A").await), ERR_TOO_MANY_ATTEMPTS);
        c.expect_closed().await;
    }

    /// Nine bad invites on three connections, then the tenth blocks the IP.
    async fn block_ip_with_bad_invites(run: &Running) {
        for _ in 0..3 {
            let (mut c, ch) = hello(run).await;
            for _ in 0..2 {
                assert_eq!(code_of(&c.register(&ch, "nope", None, "A").await), ERR_BAD_INVITE);
            }
            assert_eq!(code_of(&c.register(&ch, "nope", None, "A").await), ERR_TOO_MANY_ATTEMPTS);
            c.expect_closed().await;
        }
        let (mut c, ch) = hello(run).await;
        assert_eq!(code_of(&c.register(&ch, "nope", None, "A").await), ERR_TOO_MANY_ATTEMPTS);
        c.expect_closed().await;
    }

    #[tokio::test]
    async fn ip_is_blocked_after_ten_failures() {
        let (run, _d) = spawn(None).await;
        block_ip_with_bad_invites(&run).await;
        // Blocked: a Register is refused even with a valid invite, and it
        // does not consume the invite ...
        let code = invite(&run).await;
        let (mut c, ch) = hello(&run).await;
        assert_eq!(code_of(&c.register(&ch, &code, None, "A").await), ERR_TOO_MANY_ATTEMPTS);
        c.expect_closed().await;
        let uses: Vec<u32> = run.db().call(|c| Ok(crate::store::list_invites(c)?)).await.unwrap().iter().map(|i| i.uses).collect();
        assert!(uses.iter().all(|u| *u == 0), "{uses:?}");
    }

    /// The throttle counts guesses; an Ed25519 login is no guess. Every member
    /// behind a blocked address (a reverse proxy, a shared NAT) still gets in.
    #[tokio::test]
    async fn a_blocked_ip_can_still_log_in() {
        let (run, _d) = spawn(None).await;
        let (a, a_id) = member(&run, "A").await;
        let sign = a.sign.clone();
        drop(a);
        block_ip_with_bad_invites(&run).await;
        let (_c, reply) = login(&run, &sign, &a_id).await;
        assert!(matches!(reply, ServerMsg::Welcome { .. }), "{reply:?}");
    }

    /// The invite is checked before the server password: without a valid
    /// invite the password cannot be probed, and a wrong password does not
    /// consume the invite.
    #[tokio::test]
    async fn the_invite_is_checked_before_the_password() {
        let (run, _d) = spawn(Some("geheim")).await;
        let (mut c, ch) = hello(&run).await;
        // Both wrong: the invite must be the one reported, so the password
        // cannot be probed without a valid invite.
        assert_eq!(code_of(&c.register(&ch, "nope", Some("falsch"), "A").await), ERR_BAD_INVITE);
        let code = invite(&run).await;
        assert_eq!(code_of(&c.register(&ch, &code, Some("falsch"), "A").await), ERR_BAD_PASSWORD);
        let uses: Vec<u32> = run.db().call(|c| Ok(crate::store::list_invites(c)?)).await.unwrap().iter().map(|i| i.uses).collect();
        assert_eq!(uses, vec![0], "a wrong password must not consume the invite");
    }

    #[tokio::test]
    async fn second_login_supersedes_the_first() {
        let (run, _d) = spawn(None).await;
        let (mut w, _) = member(&run, "Watcher").await;
        let (a, a_id) = member(&run, "A").await;
        assert!(matches!(w.next().await, ServerMsg::MemberUpserted { .. }));
        let sign = a.sign.clone();
        drop(a);
        assert_eq!(w.next().await, ServerMsg::Presence { user_id: a_id.clone(), online: false });

        let (mut c1, r1) = login(&run, &sign, &a_id).await;
        assert!(matches!(r1, ServerMsg::Welcome { .. }));
        assert_eq!(w.next().await, ServerMsg::Presence { user_id: a_id.clone(), online: true });

        let (mut c2, r2) = login(&run, &sign, &a_id).await;
        assert!(matches!(r2, ServerMsg::Welcome { .. }));
        match c1.next().await {
            ServerMsg::Error { req: None, code, .. } => assert_eq!(code, ERR_SUPERSEDED),
            other => panic!("expected superseded, got {other:?}"),
        }
        c1.expect_closed().await;
        // Keep polling so the client's Close reply goes out and the old task
        // runs its (stale) cleanup now rather than after the close linger.
        c1.drain().await;

        // Longer than CLOSE_LINGER: the stale cleanup has run inside this window either way.
        assert!(w.quiet(CLOSE_LINGER.as_millis() as u64 + 500).await, "the watcher must see no presence change");
        let req = c2.send(ClientMsg::Ping).await;
        assert_eq!(c2.next().await, ServerMsg::Pong { req });

        // The hub still has A: a newcomer's snapshot lists A as online.
        let code = invite(&run).await;
        let (mut n, ch) = hello(&run).await;
        match n.register(&ch, &code, None, "Newcomer").await {
            ServerMsg::Welcome { snapshot, .. } => {
                let a = snapshot.members.iter().find(|m| m.user_id == a_id).expect("A is a member");
                assert!(a.online, "A must still be online after the stale cleanup");
            }
            other => panic!("expected Welcome, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn presence_is_broadcast() {
        let (run, _d) = spawn(None).await;
        let (mut b, _) = member(&run, "B").await;
        let (a, a_id) = member(&run, "A").await;
        assert!(matches!(b.next().await, ServerMsg::MemberUpserted { .. }));
        let sign = a.sign.clone();
        drop(a);
        assert_eq!(b.next().await, ServerMsg::Presence { user_id: a_id.clone(), online: false });

        let (a, reply) = login(&run, &sign, &a_id).await;
        assert!(matches!(reply, ServerMsg::Welcome { .. }));
        assert_eq!(b.next().await, ServerMsg::Presence { user_id: a_id.clone(), online: true });
        drop(a);
        assert_eq!(b.next().await, ServerMsg::Presence { user_id: a_id, online: false });
    }

    #[tokio::test]
    async fn new_registration_is_broadcast_as_member_upserted() {
        let (run, _d) = spawn(None).await;
        let (mut b, _) = member(&run, "B").await;
        let (mut a, a_id) = member(&run, "A").await;
        match b.next().await {
            ServerMsg::MemberUpserted { member } => {
                assert_eq!(member.user_id, a_id);
                assert_eq!(member.name, "A");
                assert!(member.online);
                assert_eq!(member.roles, vec![ROLE_MEMBER.to_string()]);
            }
            other => panic!("expected MemberUpserted, got {other:?}"),
        }
        assert!(a.quiet(200).await, "the new member gets no event about itself");
    }

    #[tokio::test]
    async fn ping_pong_carries_req() {
        let (run, _d) = spawn(None).await;
        let (mut a, _) = member(&run, "A").await;
        a.req = 41;
        let req = a.send(ClientMsg::Ping).await;
        assert_eq!(req, 42);
        assert_eq!(a.next().await, ServerMsg::Pong { req: 42 });
    }

    #[tokio::test]
    async fn non_auth_message_in_the_handshake_is_invalid() {
        let (run, _d) = spawn(None).await;
        let (mut c, _) = hello(&run).await;
        c.send(ClientMsg::Ping).await;
        assert_eq!(code(&c.next().await), ERR_INVALID);
        c.expect_closed().await;
    }

    #[tokio::test]
    async fn oversized_and_malformed_frames_close() {
        let (run, _d) = spawn(None).await;
        let big = "x".repeat(65 * 1024);

        let mut c = connect(&run).await;
        c.send_raw(&big).await;
        c.expect_closed().await;

        let (mut c, _) = hello(&run).await;
        c.send_raw(&big).await;
        c.expect_closed().await;

        let (mut a, _) = member(&run, "A").await;
        a.send_raw(&big).await;
        a.expect_closed().await;

        let (mut b, _) = member(&run, "B").await;
        b.send_raw("{}").await;
        assert_eq!(code(&b.next().await), ERR_INVALID);
        b.expect_closed().await;
    }

    #[tokio::test]
    async fn silent_socket_is_dropped_after_the_handshake_timeout() {
        let (run, _d) = spawn_with(Limits { handshake_timeout: Duration::from_millis(300), idle_timeout: IDLE_TIMEOUT }).await;
        let t = std::time::Instant::now();
        let mut c = connect(&run).await;
        c.expect_closed().await;
        assert!(t.elapsed() < Duration::from_secs(3));

        let (mut c, _) = hello(&run).await;
        c.expect_closed().await;
        wait_unauth(&run, 0).await;
    }

    #[tokio::test]
    async fn idle_authenticated_socket_is_closed() {
        let (run, _d) = spawn_with(Limits { handshake_timeout: HANDSHAKE_TIMEOUT, idle_timeout: Duration::from_millis(400) }).await;
        let (mut a, _) = member(&run, "A").await;
        // Frames keep it alive past the idle timeout.
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let req = a.send(ClientMsg::Ping).await;
            assert_eq!(a.next().await, ServerMsg::Pong { req });
        }
        a.expect_closed().await;
    }

    #[tokio::test]
    async fn unauthenticated_sockets_are_capped_per_ip() {
        let (run, _d) = spawn(None).await;
        let mut open = Vec::new();
        for _ in 0..MAX_UNAUTH_CONNS_PER_IP {
            open.push(connect(&run).await);
        }
        assert_eq!(run.unauth_count(), MAX_UNAUTH_CONNS_PER_IP);
        match tokio_tungstenite::connect_async(run.local_url()).await {
            Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => assert_eq!(resp.status(), 503),
            Err(e) => panic!("expected HTTP 503, got {e}"),
            Ok(_) => panic!("expected HTTP 503, got an upgrade"),
        }
        drop(open.pop());
        let t = std::time::Instant::now();
        while run.unauth_count() >= MAX_UNAUTH_CONNS_PER_IP {
            assert!(t.elapsed() < Duration::from_secs(3), "slot never freed");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let (_c, _ch) = hello(&run).await;
    }

    #[tokio::test]
    async fn authenticated_sockets_do_not_count_against_the_gate() {
        let (run, _d) = spawn(None).await;
        let mut members = Vec::new();
        for i in 0..MAX_UNAUTH_CONNS_PER_IP + 1 {
            members.push(member(&run, &format!("M{i}")).await.0);
        }
        wait_unauth(&run, 0).await;
        for m in &mut members {
            let req = m.send(ClientMsg::Ping).await;
            // Skip the MemberUpserted/presence events of later members.
            loop {
                match m.next().await {
                    ServerMsg::Pong { req: r } => {
                        assert_eq!(r, req);
                        break;
                    }
                    ServerMsg::MemberUpserted { .. } => continue,
                    other => panic!("unexpected {other:?}"),
                }
            }
        }
    }

    #[tokio::test]
    async fn owner_code_is_generated_only_without_owner() {
        let (run, _d) = spawn(None).await;
        let code = run.owner_code.clone().expect("fresh server has no owner");
        assert_eq!(code.len(), 14);
        let (_c, ch) = hello(&run).await;
        assert!(!ch.has_owner);
    }

    #[tokio::test]
    async fn shutdown_releases_port_and_database() {
        let dir = tempfile::tempdir().unwrap();
        let run = start(config(&dir, None)).await.unwrap();
        let (a, a_id) = member(&run, "A").await;
        let port = run.addr.port();
        let sign = a.sign.clone();
        run.shutdown().await;
        let mut a = a;
        a.expect_closed().await;

        let mut cfg = config(&dir, None);
        cfg.port = port;
        let run = start(cfg).await.expect("same port and data dir right after shutdown");
        assert_eq!(run.addr.port(), port);
        let (_c, reply) = login(&run, &sign, &a_id).await;
        assert!(matches!(reply, ServerMsg::Welcome { .. }), "{reply:?}");
        run.shutdown().await;
    }

    #[tokio::test]
    async fn self_signed_mode_reports_its_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = config(&dir, None);
        cfg.tls = crate::config::TlsMode::SelfSigned { sans: vec![] };
        let run = start(cfg).await.unwrap();
        let pem = std::fs::read_to_string(dir.path().join(crate::tls::CERT_FILE)).unwrap();
        assert_eq!(run.cert_sha256.as_deref(), Some(crate::tls::fingerprint_of(&pem).unwrap().as_str()));
        assert!(run.local_url().starts_with("wss://127.0.0.1:"));
        run.shutdown().await;
    }

    #[test]
    fn limits_are_the_documented_values() {
        assert_eq!(MAX_FRAME_BYTES, 64 * 1024);
        assert_eq!(HANDSHAKE_TIMEOUT, Duration::from_secs(15));
        assert_eq!(IDLE_TIMEOUT, Duration::from_secs(90));
        assert_eq!(MAX_UNAUTH_CONNS, 256);
        assert_eq!(MAX_UNAUTH_CONNS_PER_IP, 8);
    }

    #[test]
    fn gate_caps_server_wide_and_frees_slots() {
        let gate = Gate::new();
        let mut guards: Vec<GateGuard> = (0..MAX_UNAUTH_CONNS).map(|i| gate.enter(&format!("10.0.{}.{}", i / 256, i % 256)).unwrap()).collect();
        assert_eq!(gate.count(), MAX_UNAUTH_CONNS);
        assert!(gate.enter("192.168.1.1").is_none(), "the 257th is refused");
        drop(guards.pop());
        let g = gate.enter("192.168.1.1").expect("dropping a guard frees a slot");
        assert!(gate.enter("192.168.1.2").is_none());
        g.promote();
        assert!(gate.enter("192.168.1.2").is_some(), "promote() frees a slot");
    }

    #[test]
    fn gate_caps_per_ip() {
        let gate = Gate::new();
        let guards: Vec<GateGuard> = (0..MAX_UNAUTH_CONNS_PER_IP).map(|_| gate.enter("1.1.1.1").unwrap()).collect();
        assert!(gate.enter("1.1.1.1").is_none());
        assert!(gate.enter("2.2.2.2").is_some());
        drop(guards);
        assert_eq!(gate.count(), 0);
        assert!(gate.enter("1.1.1.1").is_some());
    }

    fn hdr(xff: Option<&str>) -> axum::http::HeaderMap {
        let mut h = axum::http::HeaderMap::new();
        if let Some(v) = xff {
            h.insert("x-forwarded-for", v.parse().unwrap());
        }
        h
    }

    fn nets(list: &[&str]) -> Vec<ipnet::IpNet> {
        list.iter().map(|s| s.parse().unwrap_or_else(|_| ipnet::IpNet::from(s.parse::<std::net::IpAddr>().unwrap()))).collect()
    }

    fn ip_for(xff: Option<&str>, peer: &str, trusted: &[&str]) -> String {
        client_ip(&hdr(xff), peer.parse().unwrap(), &nets(trusted))
    }

    #[test]
    fn client_ip_trusts_forwarded_for_only_from_loopback_by_default() {
        let xff = Some("6.6.6.6, 9.9.9.9");
        assert_eq!(ip_for(xff, "127.0.0.1:5000", &[]), "9.9.9.9");
        assert_eq!(ip_for(xff, "[::1]:5000", &[]), "9.9.9.9");
        assert_eq!(ip_for(xff, "8.8.8.8:5000", &[]), "8.8.8.8");
        assert_eq!(ip_for(None, "127.0.0.1:5000", &[]), "127.0.0.1");
    }

    #[test]
    fn client_ip_uses_the_last_hop_from_a_listed_proxy() {
        let trusted = ["172.18.0.0/16"];
        assert_eq!(ip_for(Some("6.6.6.6, 9.9.9.9"), "172.18.0.2:5000", &trusted), "9.9.9.9");
        assert_eq!(ip_for(Some("9.9.9.9"), "172.18.0.2:5000", &trusted), "9.9.9.9");
        assert_eq!(ip_for(None, "172.18.0.2:5000", &trusted), "172.18.0.2", "no header: the peer");
    }

    #[test]
    fn client_ip_ignores_forwarded_for_from_an_unlisted_peer() {
        let trusted = ["172.18.0.0/16", "10.0.0.7"];
        let spoof = Some("1.2.3.4");
        assert_eq!(ip_for(spoof, "172.19.0.2:5000", &trusted), "172.19.0.2");
        assert_eq!(ip_for(spoof, "8.8.8.8:5000", &trusted), "8.8.8.8");
        assert_eq!(ip_for(spoof, "10.0.0.8:5000", &trusted), "10.0.0.8");
        assert_eq!(ip_for(spoof, "10.0.0.7:5000", &trusted), "1.2.3.4", "a single listed host");
    }

    #[test]
    fn client_ip_cidr_boundaries() {
        let trusted = ["192.168.4.0/23"];
        for (peer, listed) in [("192.168.3.255", false), ("192.168.4.0", true), ("192.168.5.255", true), ("192.168.6.0", false)] {
            let got = ip_for(Some("7.7.7.7"), &format!("{peer}:1"), &trusted);
            let want = if listed { "7.7.7.7" } else { peer };
            assert_eq!(got, want, "{peer}");
        }
    }

    #[test]
    fn client_ip_handles_ipv6_proxies_and_clients() {
        let trusted = ["fd00:abcd::/32"];
        assert_eq!(ip_for(Some("2001:db8::5"), "[fd00:abcd::7]:1", &trusted), "2001:db8::5");
        assert_eq!(ip_for(Some("2001:db8::5"), "[fd00:abce::7]:1", &trusted), "fd00:abce::7");
        assert_eq!(ip_for(Some("2001:DB8:0:0:0:0:0:5"), "[fd00:abcd::7]:1", &trusted), "2001:db8::5", "normalised");
        // The same IPv4 proxy seen as an IPv4-mapped IPv6 peer still matches.
        assert_eq!(ip_for(Some("9.9.9.9"), "[::ffff:172.18.0.2]:1", &["172.18.0.0/16"]), "9.9.9.9");
        // A v6 list entry never matches a v4 peer.
        assert_eq!(ip_for(Some("9.9.9.9"), "172.18.0.2:1", &trusted), "172.18.0.2");
    }

    #[test]
    fn client_ip_malformed_forwarded_for_falls_back_to_the_peer() {
        let trusted = ["172.18.0.0/16"];
        for bad in ["not-an-ip", "1.2.3.4, evil", "999.1.1.1", "1.2.3.4:80", " , "] {
            assert_eq!(ip_for(Some(bad), "172.18.0.2:1", &trusted), "172.18.0.2", "{bad:?}");
        }
        assert_eq!(ip_for(Some("evil"), "127.0.0.1:1", &[]), "127.0.0.1");
    }

    // ------------------------------------------------- management commands

    async fn ok(c: &mut TestClient, req: u32) {
        assert_eq!(c.next().await, ServerMsg::Ok { req });
    }

    fn err_code(m: &ServerMsg, req: u32) -> String {
        match m {
            ServerMsg::Error { req: r, code, .. } => {
                assert_eq!(*r, Some(req), "the error echoes the request");
                code.clone()
            }
            other => panic!("expected Error, got {other:?}"),
        }
    }

    /// Next `n` messages.
    async fn take(c: &mut TestClient, n: usize) -> Vec<ServerMsg> {
        let mut v = Vec::new();
        for _ in 0..n {
            v.push(c.next().await);
        }
        v
    }

    /// Next message that is not a `MemberUpserted` (those are noise from earlier registrations).
    async fn next_skipping_members(c: &mut TestClient) -> ServerMsg {
        loop {
            let m = c.next().await;
            if !matches!(m, ServerMsg::MemberUpserted { .. }) {
                return m;
            }
        }
    }

    /// Registers an owner (claims with the server's code) and a plain member.
    /// Both sockets are idle afterwards. Returns (owner, owner_id, member, member_id).
    async fn owner_and_member(run: &Running) -> (TestClient, String, TestClient, String) {
        let (mut o, oid) = member(run, "Owner").await;
        let (mut m, mid) = member(run, "Member").await;
        assert!(matches!(o.next().await, ServerMsg::MemberUpserted { .. }), "the owner sees the member arrive");
        let code = run.owner_code.clone().expect("fresh server");
        let req = o.send(ClientMsg::ClaimOwner { code }).await;
        ok(&mut o, req).await;
        for c in [&mut o, &mut m] {
            match c.next().await {
                ServerMsg::MemberUpserted { member } => {
                    assert_eq!(member.user_id, oid);
                    assert!(member.roles.iter().any(|r| r == ROLE_OWNER));
                }
                other => panic!("expected MemberUpserted, got {other:?}"),
            }
        }
        (o, oid, m, mid)
    }

    async fn make_category(o: &mut TestClient, m: &mut TestClient, name: &str) -> Category {
        let req = o.send(ClientMsg::CreateCategory { name: name.into() }).await;
        ok(o, req).await;
        let cat = match (o.next().await, m.next().await) {
            (ServerMsg::CategoryUpserted { category: a }, ServerMsg::CategoryUpserted { category: b }) => {
                assert_eq!(a, b);
                a
            }
            other => panic!("{other:?}"),
        };
        cat
    }

    async fn make_channel(o: &mut TestClient, m: &mut TestClient, cat: &str, kind: ChannelKind, name: &str) -> Channel {
        let req = o.send(ClientMsg::CreateChannel { category_id: cat.into(), kind, name: name.into() }).await;
        ok(o, req).await;
        let ch = match (o.next().await, m.next().await) {
            (ServerMsg::ChannelUpserted { channel: a }, ServerMsg::ChannelUpserted { channel: b }) => {
                assert_eq!(a, b);
                a
            }
            other => panic!("{other:?}"),
        };
        ch
    }

    #[tokio::test]
    async fn claim_owner_grants_all_perms_and_is_broadcast() {
        let (run, _d) = spawn(None).await;
        let (mut a, a_id) = member(&run, "A").await;
        let (mut b, _) = member(&run, "B").await;
        assert!(matches!(a.next().await, ServerMsg::MemberUpserted { .. }));
        let code = run.owner_code.clone().unwrap();
        let req = a.send(ClientMsg::ClaimOwner { code: code.clone() }).await;
        assert_eq!(a.next().await, ServerMsg::Ok { req }, "the reply comes first");
        for c in [&mut a, &mut b] {
            match c.next().await {
                ServerMsg::MemberUpserted { member } => {
                    assert_eq!(member.user_id, a_id);
                    assert!(member.roles.iter().any(|r| r == ROLE_OWNER), "{:?}", member.roles);
                    assert!(member.online);
                }
                other => panic!("expected MemberUpserted, got {other:?}"),
            }
        }
        // All permissions: structure works, and the next Challenge says there is an owner.
        let req = a.send(ClientMsg::CreateCategory { name: "Einsatz".into() }).await;
        ok(&mut a, req).await;
        assert!(matches!(a.next().await, ServerMsg::CategoryUpserted { .. }));
        let (_c, ch) = hello(&run).await;
        assert!(ch.has_owner);
        // The code was single use.
        let req = b.send(ClientMsg::ClaimOwner { code }).await;
        let m = next_non_event(&mut b).await;
        assert_eq!(err_code(&m, req), ERR_BAD_OWNER_CODE);
    }

    /// Next message that is a reply or error (skips broadcast events).
    async fn next_non_event(c: &mut TestClient) -> ServerMsg {
        loop {
            let m = c.next().await;
            if matches!(m, ServerMsg::Ok { .. } | ServerMsg::Error { .. }) {
                return m;
            }
        }
    }

    #[tokio::test]
    async fn claim_owner_with_wrong_code_three_times_closes() {
        let (run, _d) = spawn(None).await;
        let (mut a, _) = member(&run, "A").await;
        for _ in 0..2 {
            let req = a.send(ClientMsg::ClaimOwner { code: "AAAA-AAAA-AAAA".into() }).await;
            assert_eq!(err_code(&a.next().await, req), ERR_BAD_OWNER_CODE);
        }
        let req = a.send(ClientMsg::ClaimOwner { code: "AAAA-AAAA-AAAA".into() }).await;
        assert_eq!(err_code(&a.next().await, req), ERR_TOO_MANY_ATTEMPTS);
        a.expect_closed().await;
    }

    #[tokio::test]
    async fn claim_owner_failures_count_toward_the_ip_throttle() {
        let (run, _d) = spawn(None).await;
        let mut clients = Vec::new();
        for i in 0..4 {
            clients.push(member(&run, &format!("M{i}")).await.0);
        }
        // 3 + 3 + 3 failures on three connections, then the 10th blocks the IP.
        for c in clients.iter_mut().take(3) {
            for _ in 0..2 {
                let req = c.send(ClientMsg::ClaimOwner { code: "AAAA-AAAA-AAAA".into() }).await;
                assert_eq!(err_code(&next_skipping_members(c).await, req), ERR_BAD_OWNER_CODE);
            }
            let req = c.send(ClientMsg::ClaimOwner { code: "AAAA-AAAA-AAAA".into() }).await;
            assert_eq!(err_code(&c.next().await, req), ERR_TOO_MANY_ATTEMPTS);
            c.expect_closed().await;
        }
        let c = &mut clients[3];
        let req = c.send(ClientMsg::ClaimOwner { code: "AAAA-AAAA-AAAA".into() }).await;
        assert_eq!(err_code(&next_skipping_members(c).await, req), ERR_TOO_MANY_ATTEMPTS, "the 10th failure on this IP blocks it");
        c.expect_closed().await;
        // The block holds for registrations from this IP ...
        let code = invite(&run).await;
        let (mut late, ch) = hello(&run).await;
        assert_eq!(code_of(&late.register(&ch, &code, None, "Spät").await), ERR_TOO_MANY_ATTEMPTS);
    }

    #[tokio::test]
    async fn claim_owner_by_a_blocked_ip_is_refused_even_with_the_right_code() {
        let (run, _d) = spawn(None).await;
        let (mut a, _) = member(&run, "A").await;
        // Burn the IP budget through the register path on other connections.
        for _ in 0..3 {
            let (mut c, ch) = hello(&run).await;
            for _ in 0..2 {
                assert_eq!(code_of(&c.register(&ch, "nope", None, "X").await), ERR_BAD_INVITE);
            }
            assert_eq!(code_of(&c.register(&ch, "nope", None, "X").await), ERR_TOO_MANY_ATTEMPTS);
        }
        let (mut c, ch) = hello(&run).await;
        assert_eq!(code_of(&c.register(&ch, "nope", None, "X").await), ERR_TOO_MANY_ATTEMPTS);
        let req = a.send(ClientMsg::ClaimOwner { code: run.owner_code.clone().unwrap() }).await;
        assert_eq!(err_code(&a.next().await, req), ERR_TOO_MANY_ATTEMPTS);
        a.expect_closed().await;
    }

    #[tokio::test]
    async fn member_cannot_manage_structure() {
        let (run, _d) = spawn(None).await;
        let (mut o, oid, mut m, _) = owner_and_member(&run).await;
        // Ids that exist, so only the permission can be the reason.
        let cat = make_category(&mut o, &mut m, "Einsatz").await;
        let ch = make_channel(&mut o, &mut m, &cat.id, ChannelKind::Voice, "Brücke").await;

        let forbidden = vec![
            ClientMsg::SetServerName { name: "X".into() },
            ClientMsg::CreateCategory { name: "X".into() },
            ClientMsg::RenameCategory { id: cat.id.clone(), name: "X".into() },
            ClientMsg::MoveCategory { id: cat.id.clone(), position: 0 },
            ClientMsg::DeleteCategory { id: cat.id.clone() },
            ClientMsg::CreateChannel { category_id: cat.id.clone(), kind: ChannelKind::Text, name: "X".into() },
            ClientMsg::RenameChannel { id: ch.id.clone(), name: "X".into() },
            ClientMsg::MoveChannel { id: ch.id.clone(), category_id: cat.id.clone(), position: 0 },
            ClientMsg::DeleteChannel { id: ch.id.clone() },
            ClientMsg::CreateInvite { expires_in_secs: None, max_uses: None },
            ClientMsg::ListInvites,
            ClientMsg::RevokeInvite { id: "whatever".into() },
        ];
        for msg in forbidden {
            let label = format!("{msg:?}");
            let req = m.send(msg).await;
            assert_eq!(err_code(&m.next().await, req), ERR_FORBIDDEN, "{label}");
        }
        assert!(o.quiet(300).await, "nothing was broadcast");
        // Nothing changed.
        let sign = o.sign.clone();
        let (_o2, reply) = login(&run, &sign, &oid).await;
        match reply {
            ServerMsg::Welcome { snapshot, .. } => {
                assert_eq!(snapshot.categories, vec![cat]);
                assert_eq!(snapshot.channels, vec![ch]);
                assert_eq!(snapshot.server_name, "subraum");
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn owner_builds_and_reorders_structure() {
        let (run, _d) = spawn(None).await;
        let (mut o, _, mut m, _) = owner_and_member(&run).await;

        let einsatz = make_category(&mut o, &mut m, "  Einsatz ").await;
        assert_eq!((einsatz.name.as_str(), einsatz.position), ("Einsatz", 0));
        let lager = make_category(&mut o, &mut m, "Lager").await;
        assert_eq!(lager.position, 1);
        let bruecke = make_channel(&mut o, &mut m, &einsatz.id, ChannelKind::Voice, "Brücke").await;
        assert_eq!((bruecke.kind, bruecke.position), (ChannelKind::Voice, 0));
        let hangar = make_channel(&mut o, &mut m, &einsatz.id, ChannelKind::Text, "Hangar").await;
        assert_eq!(hangar.position, 1);

        // a. rename a category: one upsert
        let req = o.send(ClientMsg::RenameCategory { id: einsatz.id.clone(), name: "Einsatz 2".into() }).await;
        ok(&mut o, req).await;
        for c in [&mut o, &mut m] {
            match c.next().await {
                ServerMsg::CategoryUpserted { category } => {
                    assert_eq!((category.id.as_str(), category.name.as_str()), (einsatz.id.as_str(), "Einsatz 2"))
                }
                other => panic!("{other:?}"),
            }
        }
        // b. move a category: one upsert per changed category
        let req = o.send(ClientMsg::MoveCategory { id: lager.id.clone(), position: 0 }).await;
        ok(&mut o, req).await;
        for c in [&mut o, &mut m] {
            let mut got: Vec<(String, u32)> = take(c, 2)
                .await
                .into_iter()
                .map(|e| match e {
                    ServerMsg::CategoryUpserted { category } => (category.id, category.position),
                    other => panic!("{other:?}"),
                })
                .collect();
            got.sort();
            let mut want = vec![(lager.id.clone(), 0), (einsatz.id.clone(), 1)];
            want.sort();
            assert_eq!(got, want);
        }
        // c. rename a channel
        let req = o.send(ClientMsg::RenameChannel { id: hangar.id.clone(), name: "Dock".into() }).await;
        ok(&mut o, req).await;
        for c in [&mut o, &mut m] {
            match c.next().await {
                ServerMsg::ChannelUpserted { channel } => {
                    assert_eq!((channel.id.as_str(), channel.name.as_str()), (hangar.id.as_str(), "Dock"))
                }
                other => panic!("{other:?}"),
            }
        }
        // d. move Brücke to position 0 of another category: it and the renumbered Dock
        let req = o.send(ClientMsg::MoveChannel { id: bruecke.id.clone(), category_id: lager.id.clone(), position: 0 }).await;
        ok(&mut o, req).await;
        for c in [&mut o, &mut m] {
            let mut got: Vec<(String, String, u32)> = take(c, 2)
                .await
                .into_iter()
                .map(|e| match e {
                    ServerMsg::ChannelUpserted { channel } => (channel.id, channel.category_id, channel.position),
                    other => panic!("{other:?}"),
                })
                .collect();
            got.sort();
            let mut want = vec![(bruecke.id.clone(), lager.id.clone(), 0), (hangar.id.clone(), einsatz.id.clone(), 0)];
            want.sort();
            assert_eq!(got, want);
        }
        // e. a category with a channel cannot go
        let req = o.send(ClientMsg::DeleteCategory { id: lager.id.clone() }).await;
        assert_eq!(err_code(&o.next().await, req), ERR_NOT_EMPTY);
        assert!(m.quiet(300).await, "a refused delete broadcasts nothing");
        // f. delete a channel
        let req = o.send(ClientMsg::DeleteChannel { id: bruecke.id.clone() }).await;
        ok(&mut o, req).await;
        for c in [&mut o, &mut m] {
            assert_eq!(c.next().await, ServerMsg::ChannelDeleted { id: bruecke.id.clone() });
        }
        // g. delete the now empty category at position 0: CategoryDeleted, then the renumbered one
        let req = o.send(ClientMsg::DeleteCategory { id: lager.id.clone() }).await;
        ok(&mut o, req).await;
        for c in [&mut o, &mut m] {
            assert_eq!(c.next().await, ServerMsg::CategoryDeleted { id: lager.id.clone() });
            match c.next().await {
                ServerMsg::CategoryUpserted { category } => {
                    assert_eq!((category.id.as_str(), category.position), (einsatz.id.as_str(), 0))
                }
                other => panic!("{other:?}"),
            }
        }
        // h. the last channel and category go without renumbering events
        let req = o.send(ClientMsg::DeleteChannel { id: hangar.id.clone() }).await;
        ok(&mut o, req).await;
        assert_eq!(o.next().await, ServerMsg::ChannelDeleted { id: hangar.id.clone() });
        assert_eq!(m.next().await, ServerMsg::ChannelDeleted { id: hangar.id.clone() });
        let req = o.send(ClientMsg::DeleteCategory { id: einsatz.id.clone() }).await;
        ok(&mut o, req).await;
        for c in [&mut o, &mut m] {
            assert_eq!(c.next().await, ServerMsg::CategoryDeleted { id: einsatz.id.clone() });
            assert!(c.quiet(200).await);
        }
        // unknown ids
        let req = o.send(ClientMsg::DeleteChannel { id: "nope".into() }).await;
        assert_eq!(err_code(&o.next().await, req), ERR_NOT_FOUND);
        let req = o.send(ClientMsg::MoveChannel { id: "nope".into(), category_id: "nope".into(), position: 0 }).await;
        assert_eq!(err_code(&o.next().await, req), ERR_NOT_FOUND);
    }

    #[tokio::test]
    async fn reply_comes_before_the_broadcast_on_the_senders_socket() {
        let (run, _d) = spawn(None).await;
        let (mut o, _, mut m, _) = owner_and_member(&run).await;
        for i in 0..10 {
            let req = o.send(ClientMsg::CreateCategory { name: format!("c{i}") }).await;
            assert_eq!(o.next().await, ServerMsg::Ok { req }, "first frame after the request is the reply");
            assert!(matches!(o.next().await, ServerMsg::CategoryUpserted { .. }), "then the event");
            assert!(matches!(m.next().await, ServerMsg::CategoryUpserted { .. }));
        }
    }

    #[tokio::test]
    async fn hostile_names_are_refused_over_the_wire() {
        let (run, _d) = spawn(None).await;
        let (mut o, _, mut m, _) = owner_and_member(&run).await;
        let cat = make_category(&mut o, &mut m, "Einsatz").await;
        let ch = make_channel(&mut o, &mut m, &cat.id, ChannelKind::Text, "Brücke").await;

        let long = "x".repeat(5000);
        let bidi = "evil\u{202E}name";
        let hostile = vec![
            ClientMsg::SetName { name: "   ".into() },
            ClientMsg::SetName { name: bidi.into() },
            ClientMsg::SetServerName { name: long.clone() },
            ClientMsg::CreateCategory { name: long.clone() },
            ClientMsg::CreateCategory { name: "tab\there".into() },
            ClientMsg::RenameCategory { id: cat.id.clone(), name: bidi.into() },
            ClientMsg::CreateChannel { category_id: cat.id.clone(), kind: ChannelKind::Voice, name: long },
            ClientMsg::RenameChannel { id: ch.id.clone(), name: bidi.into() },
            ClientMsg::RenameChannel { id: ch.id.clone(), name: "".into() },
        ];
        for msg in hostile {
            let label = format!("{msg:.40?}");
            let req = o.send(msg).await;
            assert_eq!(err_code(&o.next().await, req), ERR_INVALID, "{label}");
        }
        assert!(m.quiet(300).await, "no broadcast for refused names");
        assert!(o.quiet(100).await);
        let req = o.send(ClientMsg::Ping).await;
        assert_eq!(o.next().await, ServerMsg::Pong { req }, "the socket is fine");
    }

    #[tokio::test]
    async fn set_name_is_broadcast() {
        let (run, _d) = spawn(None).await;
        let (mut o, _, mut m, mid) = owner_and_member(&run).await;
        let req = m.send(ClientMsg::SetName { name: " Neuer Name ".into() }).await;
        ok(&mut m, req).await;
        for c in [&mut m, &mut o] {
            match c.next().await {
                ServerMsg::MemberUpserted { member } => {
                    assert_eq!(member.user_id, mid);
                    assert_eq!(member.name, "Neuer Name");
                    assert!(member.online);
                    assert_eq!(member.roles, vec![ROLE_MEMBER.to_string()]);
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn invite_lifecycle() {
        let (run, _d) = spawn(None).await;
        let (mut o, oid, mut m, _) = owner_and_member(&run).await;

        let req = o.send(ClientMsg::CreateInvite { expires_in_secs: None, max_uses: Some(1) }).await;
        let (invite, code) = match o.next().await {
            ServerMsg::InviteCreated { req: r, invite, code } => {
                assert_eq!(r, req);
                (invite, code)
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(code.len(), 26);
        assert_eq!((invite.max_uses, invite.uses, invite.revoked), (Some(1), 0, false));
        assert_eq!(invite.created_by.as_deref(), Some(oid.as_str()));
        assert!(m.quiet(200).await, "invites are not broadcast");

        let (mut c1, ch1) = hello(&run).await;
        assert!(matches!(c1.register(&ch1, &code, None, "Neu").await, ServerMsg::Welcome { .. }));
        let (mut c2, ch2) = hello(&run).await;
        assert_eq!(code_of(&c2.register(&ch2, &code, None, "Zu spät").await), ERR_BAD_INVITE);

        for c in [&mut o, &mut m] {
            assert!(matches!(c.next().await, ServerMsg::MemberUpserted { .. }));
        }

        let find = |msg: ServerMsg, req: u32| match msg {
            ServerMsg::Invites { req: r, invites } => {
                assert_eq!(r, req);
                invites.into_iter().find(|i| i.id == invite.id).expect("listed")
            }
            other => panic!("{other:?}"),
        };
        let req = o.send(ClientMsg::ListInvites).await;
        let listed = find(o.next().await, req);
        assert_eq!((listed.uses, listed.revoked), (1, false));

        let req = o.send(ClientMsg::RevokeInvite { id: invite.id.clone() }).await;
        ok(&mut o, req).await;
        let req = o.send(ClientMsg::ListInvites).await;
        assert!(find(o.next().await, req).revoked);
        let req = o.send(ClientMsg::RevokeInvite { id: "nope".into() }).await;
        assert_eq!(err_code(&o.next().await, req), ERR_NOT_FOUND);

        let req = m.send(ClientMsg::CreateInvite { expires_in_secs: None, max_uses: None }).await;
        assert_eq!(err_code(&m.next().await, req), ERR_FORBIDDEN);
    }

    #[tokio::test]
    async fn expired_invite_is_refused() {
        let (run, _d) = spawn(None).await;
        let (mut o, _, _m, _) = owner_and_member(&run).await;
        let req = o.send(ClientMsg::CreateInvite { expires_in_secs: Some(0), max_uses: None }).await;
        let code = match o.next().await {
            ServerMsg::InviteCreated { req: r, invite, code } => {
                assert_eq!(r, req);
                assert!(invite.expires_at.is_some());
                code
            }
            other => panic!("{other:?}"),
        };
        let (mut c, ch) = hello(&run).await;
        assert_eq!(code_of(&c.register(&ch, &code, None, "X").await), ERR_BAD_INVITE);
    }

    #[tokio::test]
    async fn invite_limits_over_the_wire() {
        let (run, _d) = spawn(None).await;
        let (mut o, _, _m, _) = owner_and_member(&run).await;
        for msg in [
            ClientMsg::CreateInvite { expires_in_secs: Some(u64::MAX), max_uses: None },
            ClientMsg::CreateInvite { expires_in_secs: Some(crate::store::INVITE_MAX_LIFETIME_SECS + 1), max_uses: None },
            ClientMsg::CreateInvite { expires_in_secs: None, max_uses: Some(0) },
        ] {
            let label = format!("{msg:?}");
            let req = o.send(msg).await;
            assert_eq!(err_code(&o.next().await, req), ERR_INVALID, "{label}");
        }
        // The server is still up and a normal invite works.
        let req = o.send(ClientMsg::CreateInvite { expires_in_secs: Some(3600), max_uses: Some(5) }).await;
        match o.next().await {
            ServerMsg::InviteCreated { req: r, invite, .. } => {
                assert_eq!(r, req);
                assert_eq!(invite.max_uses, Some(5));
                assert!(invite.expires_at.is_some());
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn set_server_name_needs_manage_server() {
        let (run, _d) = spawn(None).await;
        let (mut o, _, mut m, _) = owner_and_member(&run).await;
        let req = m.send(ClientMsg::SetServerName { name: "Mein Server".into() }).await;
        assert_eq!(err_code(&m.next().await, req), ERR_FORBIDDEN);
        assert!(o.quiet(200).await);

        let req = o.send(ClientMsg::SetServerName { name: " Basis Alpha ".into() }).await;
        ok(&mut o, req).await;
        for c in [&mut o, &mut m] {
            assert_eq!(c.next().await, ServerMsg::ServerRenamed { name: "Basis Alpha".into() });
        }
        let (_c, ch) = hello(&run).await;
        assert_eq!(ch.server_name, "Basis Alpha");
    }

    #[tokio::test]
    async fn leave_removes_the_member() {
        let (run, _d) = spawn(None).await;
        let (mut o, _, mut m, mid) = owner_and_member(&run).await;
        let sign = m.sign.clone();
        let req = m.send(ClientMsg::Leave).await;
        ok(&mut m, req).await;
        m.expect_closed().await;
        assert_eq!(o.next().await, ServerMsg::MemberLeft { user_id: mid.clone() });
        // Give the leaver's disconnect cleanup time to run: nothing more about that user.
        assert!(o.quiet(CLOSE_LINGER.as_millis() as u64 + 500).await, "no Presence after MemberLeft");
        let (mut again, reply) = login(&run, &sign, &mid).await;
        assert_eq!(code(&reply), ERR_LEFT);
        again.expect_closed().await;
        // A newcomer's snapshot no longer lists the member.
        let code = invite(&run).await;
        let (mut n, ch) = hello(&run).await;
        match n.register(&ch, &code, None, "N").await {
            ServerMsg::Welcome { snapshot, .. } => assert!(snapshot.members.iter().all(|x| x.user_id != mid)),
            other => panic!("{other:?}"),
        }
    }

    /// Path A: the member's first socket sends `Leave`, a second login
    /// supersedes it while that `Leave` is in flight. The departure must
    /// close the successor too: afterwards no socket of the user is attached,
    /// and the others hear exactly one `MemberLeft`.
    #[tokio::test]
    async fn leave_from_a_superseded_socket_closes_the_successor() {
        let (run, _d) = spawn(None).await;
        let (mut o, _, mut m1, mid) = owner_and_member(&run).await;
        let sign = m1.sign.clone();
        let (reached, go) = super::Hooks::arm(&run.hooks.before_leave);
        let req = m1.send(ClientMsg::Leave).await;
        reached.await.unwrap();
        // The Leave is being handled; now the same user logs in again.
        let (mut m2, reply) = login(&run, &sign, &mid).await;
        assert!(matches!(reply, ServerMsg::Welcome { .. }), "{reply:?}");
        go.send(()).unwrap();
        // m1: superseded (queued first) and its Leave reply, then closed.
        let mut seen = Vec::new();
        while let Some(msg) = m1.next_opt().await {
            seen.push(msg);
        }
        assert!(seen.contains(&ServerMsg::Ok { req }), "{seen:?}");
        // m2: told it has left, then closed.
        assert_eq!(code(&m2.next().await), ERR_LEFT);
        m2.expect_closed().await;
        assert_eq!(o.next().await, ServerMsg::MemberLeft { user_id: mid.clone() });
        assert!(o.quiet(CLOSE_LINGER.as_millis() as u64 + 500).await, "nothing more about the user");
        assert!(!run.hub.is_attached(&mid), "no socket of a departed user stays attached");
        let (mut again, reply) = login(&run, &sign, &mid).await;
        assert_eq!(code(&reply), ERR_LEFT);
        again.expect_closed().await;
    }

    /// Path B: a login passed its `left` check, then the user's departure
    /// committed (on another socket) before the login attached. The login
    /// must be refused with `left`, announce nothing and stay detached.
    #[tokio::test]
    async fn a_login_overtaken_by_the_departure_is_refused() {
        let (run, _d) = spawn(None).await;
        let (mut o, _, mut m1, mid) = owner_and_member(&run).await;
        let sign = m1.sign.clone();
        let (reached, go) = super::Hooks::arm(&run.hooks.before_attach);
        let late_login = login(&run, &sign, &mid);
        let leave_meanwhile = async {
            reached.await.unwrap();
            let req = m1.send(ClientMsg::Leave).await;
            ok(&mut m1, req).await;
            m1.expect_closed().await;
            assert_eq!(o.next().await, ServerMsg::MemberLeft { user_id: mid.clone() });
            go.send(()).unwrap();
        };
        let ((mut late, reply), ()) = tokio::join!(late_login, leave_meanwhile);
        assert_eq!(code(&reply), ERR_LEFT);
        late.expect_closed().await;
        assert!(o.quiet(CLOSE_LINGER.as_millis() as u64 + 500).await, "nothing more about the user");
        assert!(!run.hub.is_attached(&mid));
    }

    /// What a socket that outlived its user's departure would run into: on
    /// the live server's database every write in the departed user's name
    /// (`SetName`, `CreateInvite`, the permission read behind every managing
    /// command) is refused with `Left` (terminal `left` on the wire), and
    /// nothing is broadcast.
    #[tokio::test]
    async fn commands_of_a_departed_user_are_refused() {
        let (run, _d) = spawn(None).await;
        let (mut o, _, mut m, mid) = owner_and_member(&run).await;
        let req = m.send(ClientMsg::Leave).await;
        ok(&mut m, req).await;
        m.expect_closed().await;
        assert_eq!(o.next().await, ServerMsg::MemberLeft { user_id: mid.clone() });
        let uid = mid.clone();
        let name = run.db().call(move |c| Ok(crate::store::set_user_name(c, &uid, "Geist"))).await.unwrap();
        assert!(matches!(name, Err(crate::store::StoreError::Left)));
        let uid = mid.clone();
        let invite = run.db().call(move |c| Ok(crate::store::create_invite(c, Some(&uid), None, None, 0))).await.unwrap();
        assert!(matches!(invite, Err(crate::store::StoreError::Left)));
        let uid = mid.clone();
        let perms = run.db().call(move |c| Ok(crate::store::perms_of(c, &uid))).await.unwrap();
        assert!(matches!(perms, Err(crate::store::StoreError::Left)));
        assert!(o.quiet(300).await, "nothing broadcast");
    }

    #[tokio::test]
    async fn sole_owner_cannot_leave() {
        let (run, _d) = spawn(None).await;
        let (mut o, _, mut m, _) = owner_and_member(&run).await;
        let req = o.send(ClientMsg::Leave).await;
        assert_eq!(err_code(&o.next().await, req), ERR_LAST_OWNER);
        let req = o.send(ClientMsg::Ping).await;
        assert_eq!(o.next().await, ServerMsg::Pong { req }, "the socket stays open");
        assert!(m.quiet(200).await);
    }

    #[tokio::test]
    async fn auth_messages_after_auth_are_invalid() {
        let (run, _d) = spawn(None).await;
        let (mut a, a_id) = member(&run, "A").await;
        let dummy = B64.encode([0u8; 32]);
        for msg in [
            ClientMsg::Hello { proto: SINGULARITY_PROTOCOL_VERSION },
            ClientMsg::Login { user_id: a_id.clone(), sig: "x".into() },
            ClientMsg::Register {
                invite: "x".into(),
                password: None,
                name: "B".into(),
                sign_pub: dummy.clone(),
                kem_pub: dummy.clone(),
                sig: dummy.clone(),
            },
        ] {
            let label = format!("{msg:.30?}");
            let req = a.send(msg).await;
            assert_eq!(err_code(&a.next().await, req), ERR_INVALID, "{label}");
        }
        let req = a.send(ClientMsg::Ping).await;
        assert_eq!(a.next().await, ServerMsg::Pong { req }, "still open");
    }

    #[tokio::test]
    async fn permissions_are_read_on_every_command() {
        let (run, _d) = spawn(None).await;
        let (mut o, oid, mut m, _) = owner_and_member(&run).await;
        let _ = make_category(&mut o, &mut m, "A").await;
        // The role changes under the live connection.
        run.db()
            .call(move |c| Ok(c.execute("DELETE FROM user_roles WHERE user_id = ?1 AND role_id = 'owner'", [&oid])?))
            .await
            .unwrap();
        let req = o.send(ClientMsg::CreateCategory { name: "B".into() }).await;
        assert_eq!(err_code(&o.next().await, req), ERR_FORBIDDEN);
        assert!(m.quiet(200).await);
    }

    #[tokio::test]
    async fn an_owner_code_set_from_outside_works_on_a_running_server() {
        // What `subraum-singularity owner-code` does from another process.
        let (run, _d) = spawn(None).await;
        let (_o, _, mut m, mid) = owner_and_member(&run).await;
        run.db().call(|c| Ok(crate::store::set_owner_code(c, "ABCD-EFGH-JKMN")?)).await.unwrap();
        let req = m.send(ClientMsg::ClaimOwner { code: "abcd-efgh-jkmn".into() }).await;
        ok(&mut m, req).await;
        match m.next().await {
            ServerMsg::MemberUpserted { member } => {
                assert_eq!(member.user_id, mid);
                assert!(member.roles.iter().any(|r| r == ROLE_OWNER));
            }
            other => panic!("{other:?}"),
        }
        // Now an owner: the member can manage structure.
        let req = m.send(ClientMsg::CreateCategory { name: "Neu".into() }).await;
        ok(&mut m, req).await;
    }

    #[tokio::test]
    async fn state_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let run = start(config(&dir, None)).await.unwrap();
        let (mut o, oid, mut m, mid) = owner_and_member(&run).await;
        let cat = make_category(&mut o, &mut m, "Einsatz").await;
        let channel = make_channel(&mut o, &mut m, &cat.id, ChannelKind::Voice, "Brücke").await;
        let req = o.send(ClientMsg::SetServerName { name: "Basis".into() }).await;
        ok(&mut o, req).await;
        assert_eq!(o.next().await, ServerMsg::ServerRenamed { name: "Basis".into() });
        let (osign, msign) = (o.sign.clone(), m.sign.clone());
        let server_id = run.server_id.clone();
        assert_eq!(server_id.len(), 64);
        run.shutdown().await;
        drop((o, m));

        let run2 = start(config(&dir, None)).await.unwrap();
        assert!(run2.owner_code.is_none(), "an owner exists: no owner code is minted after a restart");
        assert_eq!(run2.server_id, server_id);
        let (_o, reply) = login(&run2, &osign, &oid).await;
        match reply {
            ServerMsg::Welcome { snapshot, .. } => {
                assert_eq!(snapshot.me, oid);
                assert_eq!(snapshot.server_name, "Basis");
                assert_eq!(snapshot.server_id, server_id);
                assert_eq!(snapshot.categories, vec![cat]);
                assert_eq!(snapshot.channels, vec![channel]);
                assert_eq!(snapshot.members.len(), 2);
                let owner = snapshot.members.iter().find(|x| x.user_id == oid).unwrap();
                assert!(owner.roles.iter().any(|r| r == ROLE_OWNER));
                assert!(owner.online);
                assert!(snapshot.members.iter().any(|x| x.user_id == mid));
            }
            other => panic!("{other:?}"),
        }
        let (_m, reply) = login(&run2, &msign, &mid).await;
        assert!(matches!(reply, ServerMsg::Welcome { .. }));
        run2.shutdown().await;
    }

    #[tokio::test]
    async fn a_server_without_owner_mints_a_code_on_every_start() {
        let dir = tempfile::tempdir().unwrap();
        let run = start(config(&dir, None)).await.unwrap();
        let first = run.owner_code.clone().expect("no owner yet");
        run.shutdown().await;
        let run = start(config(&dir, None)).await.unwrap();
        let second = run.owner_code.clone().expect("still no owner");
        assert_ne!(first, second, "a restart replaces the unused code");
        run.shutdown().await;
    }
}
