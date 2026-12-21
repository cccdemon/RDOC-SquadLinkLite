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
use rand::RngCore;
use singularity_protocol::{
    is_terminal, login_payload, register_payload, ClientFrame, ClientMsg, Member, ServerMsg, ERR_BAD_INVITE, ERR_BAD_PASSWORD,
    ERR_BAD_SIGNATURE, ERR_INVALID, ERR_LEFT, ERR_PROTOCOL_MISMATCH, ERR_SUPERSEDED, ERR_TOO_MANY_ATTEMPTS, ERR_UNKNOWN_USER,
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
    pub limits: Limits,
    /// Flips to true on shutdown; every socket task watches it.
    pub shutdown: watch::Receiver<bool>,
    /// Dropped with the state; `Running::shutdown` waits for that.
    pub _alive: mpsc::Sender<()>,
}

/// Every route: `GET /ws` (upgrade), `GET /healthz`.
pub(crate) fn router(state: Arc<AppState>) -> Router {
    Router::new().route("/ws", get(ws_handler)).route("/healthz", get(|| async { "ok" })).with_state(state)
}

/// Real client IP (copied from `server/init`). X-Forwarded-For is trusted only
/// from a loopback peer (our reverse proxy), and then its LAST hop: that is
/// what the proxy saw, while earlier hops are client-controlled.
pub(crate) fn client_ip(headers: &HeaderMap, peer: SocketAddr) -> String {
    if peer.ip().is_loopback() {
        if let Some(last) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').map(str::trim).rfind(|s| !s.is_empty()))
        {
            return last.to_string();
        }
    }
    peer.ip().to_string()
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(st): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let ip = client_ip(&headers, peer);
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
        session(conn, &st, joined, guard).await;
    }
}

/// Steps 1–3: Hello, Challenge, Register/Login. Refusals are sent and the
/// socket closed in here; None means "drop it".
async fn handshake(conn: &mut Conn, st: &AppState, ip: &str) -> Option<Joined> {
    if st.throttle.blocked(ip, Instant::now()) {
        conn.refuse(None, ERR_TOO_MANY_ATTEMPTS, "too many failed attempts").await;
        return None;
    }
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

async fn register(st: &AppState, meta: &ServerMeta, nonce: &[u8], r: Registration) -> Result<Member, Refusal> {
    let decode = |s: &str, len: usize| B64.decode(s).ok().filter(|v| v.len() == len);
    let (Some(sign_pub), Some(kem_pub)) = (decode(&r.sign_pub, SIGN_PUB_LEN), decode(&r.kem_pub, KEM_PUB_LEN)) else {
        return Err(Refusal::Fatal(ERR_INVALID));
    };
    if let Some(expected) = &st.password {
        if !r.password.as_deref().is_some_and(|given| password_matches(expected, given)) {
            return Err(Refusal::Retry(ERR_BAD_PASSWORD));
        }
    }
    // Checked before the store is touched, so a bad signature cannot consume the invite.
    if !verify(&sign_pub, &register_payload(nonce, &meta.server_id, &sign_pub, &kem_pub), &r.sig) {
        return Err(Refusal::Fatal(ERR_BAD_SIGNATURE));
    }
    let now = unix_now();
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
    /// This socket's outbound channel: replies go here so they keep their
    /// order relative to events the hub pushes.
    pub tx: mpsc::UnboundedSender<ServerMsg>,
}

impl Session {
    fn reply(&self, msg: ServerMsg) {
        let _ = self.tx.send(msg);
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
async fn session(mut conn: Conn, st: &AppState, joined: Joined, guard: GateGuard) {
    let user_id = match &joined {
        Joined::Registered(m) => m.user_id.clone(),
        Joined::LoggedIn(id) => id.clone(),
    };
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
    let hub = st.hub.clone();
    let uid = user_id.clone();
    let snap = st.db.call(move |c| Ok(store::snapshot(c, &uid, &|id| id == uid || hub.is_online(id))?)).await;
    let welcomed = match snap {
        Ok(snapshot) => conn.send(&ServerMsg::Welcome { user_id: user_id.clone(), snapshot }).await,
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
        let mut s = Session { user_id: user_id.clone(), tx };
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

/// One authenticated command. Replies (and, later, broadcasts) are queued on
/// `s.tx`; Task 5 adds the management commands here.
pub(crate) async fn dispatch(_st: &AppState, s: &mut Session, frame: ClientFrame) -> Flow {
    let req = frame.req;
    match frame.msg {
        ClientMsg::Ping => s.reply(ServerMsg::Pong { req }),
        _ => {
            tracing::debug!(user = %s.user_id, req, "unsupported command");
            s.reply(error(Some(req), ERR_INVALID, "not supported"))
        }
    }
    Flow::Continue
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
    use crate::{start, Limits};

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
        c.send(ClientMsg::Hello { proto: 2 }).await;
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

    #[tokio::test]
    async fn ip_is_blocked_after_ten_failures() {
        let (run, _d) = spawn(None).await;
        for _ in 0..3 {
            let (mut c, ch) = hello(&run).await;
            for _ in 0..2 {
                assert_eq!(code_of(&c.register(&ch, "nope", None, "A").await), ERR_BAD_INVITE);
            }
            assert_eq!(code_of(&c.register(&ch, "nope", None, "A").await), ERR_TOO_MANY_ATTEMPTS);
            c.expect_closed().await;
        }
        // The tenth failure blocks the IP, so it is answered with too-many-attempts.
        let (mut c, ch) = hello(&run).await;
        assert_eq!(code_of(&c.register(&ch, "nope", None, "A").await), ERR_TOO_MANY_ATTEMPTS);
        c.expect_closed().await;

        let mut c = connect(&run).await;
        c.send(ClientMsg::Hello { proto: SINGULARITY_PROTOCOL_VERSION }).await;
        assert_eq!(code(&c.next().await), ERR_TOO_MANY_ATTEMPTS);
        c.expect_closed().await;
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
    async fn other_commands_are_invalid_for_now() {
        let (run, _d) = spawn(None).await;
        let (mut a, _) = member(&run, "A").await;
        let req = a.send(ClientMsg::CreateCategory { name: "x".into() }).await;
        match a.next().await {
            ServerMsg::Error { req: r, code, .. } => {
                assert_eq!(r, Some(req));
                assert_eq!(code, ERR_INVALID);
            }
            other => panic!("expected invalid, got {other:?}"),
        }
        let req = a.send(ClientMsg::Ping).await;
        assert_eq!(a.next().await, ServerMsg::Pong { req }, "the socket stays open");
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

    #[test]
    fn client_ip_trusts_forwarded_for_only_from_loopback() {
        let mut h = axum::http::HeaderMap::new();
        h.insert("x-forwarded-for", "6.6.6.6, 9.9.9.9".parse().unwrap());
        let local: std::net::SocketAddr = "127.0.0.1:5000".parse().unwrap();
        let remote: std::net::SocketAddr = "8.8.8.8:5000".parse().unwrap();
        assert_eq!(client_ip(&h, local), "9.9.9.9");
        assert_eq!(client_ip(&h, remote), "8.8.8.8");
        assert_eq!(client_ip(&axum::http::HeaderMap::new(), local), "127.0.0.1");
    }
}
