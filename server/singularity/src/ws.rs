//! The WebSocket endpoint: handshake, presence, supersede, resource limits.
//!
//! One task per socket. Before `Welcome` it reads and writes the socket
//! directly; after `Welcome` everything the socket sends (replies and events
//! pushed by the [`Hub`]) goes through its one outbound channel, so the order
//! a client sees is the order the messages were queued in. Voice for the
//! WebSocket fallback goes through a second, bounded queue
//! ([`VoiceQueue`]) as binary messages; it may drop the oldest voice, never
//! a control message. A binary message from the client is a voice `Frame`
//! body; before `Welcome` it is invalid like any non-JSON frame.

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
use singularity_protocol::voice::{is_list_slot, kem_sig_payload, parse_body, parse_sid, Body, KEM_CT_LEN, TARGET_CHANNEL, TARGET_COMMAND, WRAPPED_KEY_LEN};
use singularity_protocol::{
    is_terminal, login_payload, perm, register_payload, Access, AccessTarget, ChannelKind, ClientFrame, ClientMsg, Id, Member, ServerMsg,
    QuestionDraft, VoiceKeyOut, VoiceStateInfo, MAX_ACCESS_USERS, MAX_ANSWERS, MAX_ANSWER_ROLES, MAX_QUESTIONS, MAX_ROLES, ERR_BAD_INVITE, ERR_BAD_KEM_SIGNATURE, ERR_BAD_PASSWORD, ERR_BAD_SIGNATURE, ERR_FORBIDDEN, ERR_BANNED, ERR_INVALID, ERR_KICKED, ERR_LEFT, ERR_LIMIT, ERR_NOT_IN_VOICE, ERR_PENDING,
    ERR_COMMANDER_TAKEN, ERR_PROTOCOL_MISMATCH, ERR_SUPERSEDED, ERR_TOO_MANY_ATTEMPTS, ERR_UNKNOWN_USER, KEM_PUB_LEN, MAX_LIST_CHANNELS,
    MAX_LIST_USERS, NONCE_LEN, SIGN_PUB_LEN, OnboardingInfo, RulesAsk, Snapshot,
    SINGULARITY_PROTOCOL_VERSION,
};
use singularity_protocol::{page_limit, Message as TextMessage};
use tokio::sync::{mpsc, watch};

use crate::db::Db;
use crate::hub::{outbox, ConnId, Hub, Inbox, Outbox};
use crate::store::{self, ServerMeta, StoreError};
use crate::throttle::{Throttle, CONN_MAX_FAILURES};
use crate::view::{self, Visibility};
use crate::voice::{
    CommanderError, LeaveOutcome, Perms, Renewal, TargetNews, VoiceHub, ENDED_CHANNEL_DELETED, ENDED_MOVED, ENDED_NO_ACCESS, ENDED_RESET, ENDED_RULES, ENDED_SUPERSEDED,
};
use crate::voice_targets::ListSpec;
use crate::voice_udp::{VoiceQueue, WS_SEND_BATCH};
use crate::{unix_now, unix_now_ms, Limits};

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
/// Commands per second an authenticated connection may send. Every command
/// after `Welcome` counts (voice bodies over the WebSocket have their own
/// limit).
pub const COMMANDS_PER_SEC: f64 = 20.0;

/// The burst a connection may save up, for a server whose voice channels
/// hold `voice_channel_max`. The largest legitimate burst is a mass rejoin
/// into a full end-to-end channel (a server restart, everyone reconnecting
/// at once): a present member sends one `VoiceKeys` per newcomer, two while
/// a rotation is pending, plus a few other commands.
pub fn command_burst(voice_channel_max: usize) -> f64 {
    (2 * voice_channel_max + 50).max(100) as f64
}

/// Token bucket for [`COMMANDS_PER_SEC`] and a [`command_burst`].
pub(crate) struct CommandBucket {
    tokens: f64,
    burst: f64,
    at: Instant,
}

impl CommandBucket {
    pub(crate) fn new(burst: f64, now: Instant) -> Self {
        CommandBucket { tokens: burst, burst, at: now }
    }

    /// One command's worth; false when the bucket is empty.
    pub(crate) fn take(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + elapsed * COMMANDS_PER_SEC).min(self.burst);
        self.at = self.at.max(now);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// `VoiceTargetSet` per connection: a burst (all eight lists once, as after
/// a rejoin), then one every [`TARGET_SET_EVERY`]. Each one may recompute a
/// target of 250 recipients and tell every one of them.
/// Longest id a whisper list entry may carry; real ids are far shorter.
const MAX_ID_LEN: usize = 128;
pub const TARGET_SET_BURST: f64 = 8.0;
pub const TARGET_SET_EVERY: Duration = Duration::from_secs(5);

pub(crate) struct TargetBucket {
    tokens: f64,
    at: Instant,
}

impl TargetBucket {
    pub(crate) fn new(now: Instant) -> Self {
        TargetBucket { tokens: TARGET_SET_BURST, at: now }
    }

    pub(crate) fn take(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + elapsed / TARGET_SET_EVERY.as_secs_f64()).min(TARGET_SET_BURST);
        self.at = self.at.max(now);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Text messages and edits per connection: a burst of `TEXT_BURST`, then
/// one per `TEXT_EVERY`.
pub const TEXT_BURST: f64 = 5.0;
pub const TEXT_EVERY: Duration = Duration::from_secs(1);

pub(crate) struct TextBucket {
    tokens: f64,
    at: Instant,
}

impl TextBucket {
    pub(crate) fn new(now: Instant) -> Self {
        TextBucket { tokens: TEXT_BURST, at: now }
    }

    pub(crate) fn take(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + elapsed / TEXT_EVERY.as_secs_f64()).min(TEXT_BURST);
        self.at = self.at.max(now);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Changes of one's own interests (`SetAnswers`, `DropSelfRole`) per
/// connection: a burst of `ANSWER_BURST`, then one per `ANSWER_EVERY`, so
/// ten a minute. Each one may show or hide whole categories.
pub const ANSWER_BURST: f64 = 10.0;
pub const ANSWER_EVERY: Duration = Duration::from_secs(6);

pub(crate) struct AnswerBucket {
    tokens: f64,
    at: Instant,
}

impl AnswerBucket {
    pub(crate) fn new(now: Instant) -> Self {
        AnswerBucket { tokens: ANSWER_BURST, at: now }
    }

    pub(crate) fn take(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + elapsed / ANSWER_EVERY.as_secs_f64()).min(ANSWER_BURST);
        self.at = self.at.max(now);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Mentions of a role or of everyone that one sender gets honoured: at
/// most `BROAD_BURST` at once (within `BROAD_BURST_WINDOW`) and at most
/// `BROAD_PER_MINUTE` in any minute. Every member holds the right to
/// mention roles and everyone until an admin takes it away, so this limit
/// is the guard against mass mentions: do not loosen it. Beyond it the
/// message is stored as it is and the mention is not honoured (the sender
/// sees that in `MsgSent`).
pub const BROAD_BURST: usize = 3;
pub const BROAD_BURST_WINDOW: Duration = Duration::from_secs(10);
pub const BROAD_PER_MINUTE: usize = 6;
pub const BROAD_MINUTE: Duration = Duration::from_secs(60);

/// Whether one more honoured mention fits behind those at `spent`.
fn broad_fits(spent: &[Instant], now: Instant) -> bool {
    let within = |window: Duration| spent.iter().filter(|t| now.saturating_duration_since(**t) < window).count();
    within(BROAD_MINUTE) < BROAD_PER_MINUTE && within(BROAD_BURST_WINDOW) < BROAD_BURST
}

/// The limit above, kept per member and not per connection: a member that
/// reconnects does not start afresh. (A restart of the server does.)
#[derive(Default)]
pub(crate) struct BroadLimit {
    /// When each member's honoured mentions of the last minute were sent.
    spent: Mutex<HashMap<String, Vec<Instant>>>,
}

impl BroadLimit {
    /// Whether a role or everyone mention of `user` would be honoured now.
    pub(crate) fn ready(&self, user: &str, now: Instant) -> bool {
        self.spent.lock().unwrap().get(user).is_none_or(|spent| broad_fits(spent, now))
    }

    /// One was honoured.
    pub(crate) fn spend(&self, user: &str, now: Instant) {
        let mut all = self.spent.lock().unwrap();
        // What is older than a minute counts for nothing any more.
        all.retain(|_, spent| {
            spent.retain(|t| now.saturating_duration_since(*t) < BROAD_MINUTE);
            !spent.is_empty()
        });
        all.entry(user.to_string()).or_default().push(now);
    }

    /// Makes what `user` spent look `by` older, so a test need not wait.
    #[cfg(test)]
    pub(crate) fn age(&self, user: &str, by: Duration) {
        if let Some(spent) = self.spent.lock().unwrap().get_mut(user) {
            for t in spent.iter_mut() {
                *t = t.checked_sub(by).expect("the clock is older than the test");
            }
        }
    }
}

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
    /// Who is in voice. Membership, mode and secret changes and their events
    /// happen under `mutate` (see the lock order in `voice.rs`).
    pub voice: VoiceHub,
    pub throttle: Throttle,
    pub gate: Gate,
    /// The server password in force: read on every challenge and
    /// registration, replaced by `SetServerPassword`.
    pub password: std::sync::RwLock<Option<crate::codes::Password>>,
    /// Whether the start configuration sets a password (`SERVER_PASSWORD`):
    /// in force until one is set or removed from the app.
    pub start_password_set: bool,
    /// Peers (besides loopback) whose `X-Forwarded-For` is believed.
    pub trusted_proxies: Vec<IpNet>,
    /// Held across "write to the DB, then broadcast" of every mutating
    /// command, so events reach everyone in the order they were committed.
    pub mutate: tokio::sync::Mutex<()>,
    /// Who sees which category and channel, as the members were last told.
    /// Never read directly: [`view`] brings it up to date first.
    pub view: Mutex<Arc<Visibility>>,
    pub limits: Limits,
    /// Every authenticated connection's [`command_burst`], from the config.
    pub command_burst: f64,
    /// The rate limit on mentions of roles and of everyone, per member.
    pub broad: Arc<BroadLimit>,
    /// Attached files: storage, limits and the HTTP tickets.
    pub files: Arc<crate::files::Files>,
    /// The operator's key for the GIF search, handed to members.
    pub gif_key: Option<String>,
    /// Messages whose links wait for a preview; `None` with `LINK_PREVIEW=0`.
    pub previews: Option<mpsc::UnboundedSender<PreviewJob>>,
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
    /// In the authenticated loop, before a batch of voice bodies is written.
    pub before_voice_send: Pause,
    /// In the authenticated loop, before a reply or event is written.
    pub before_event_send: Pause,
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

/// Every route: `GET /ws` (upgrade), `GET /healthz`, and the two file
/// paths, which do nothing without a one-time ticket from the WebSocket.
pub(crate) fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/ws", get(ws_handler))
        .route("/healthz", get(|| async { "ok" }))
        .route("/files/up/:token", axum::routing::put(crate::files::upload))
        .route("/files/dl/:token", get(crate::files::download))
        .with_state(state)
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

/// How a ban names the address `ip`: an IPv4 address as it is, an IPv6
/// address as its /64 (one household or one host holds a whole /64, so a
/// single address would be left behind in a moment). `None` if `ip` is no
/// address.
pub(crate) fn address_key(ip: &str) -> Option<String> {
    match ip.parse::<std::net::IpAddr>().ok()?.to_canonical() {
        std::net::IpAddr::V4(a) => Some(a.to_string()),
        std::net::IpAddr::V6(a) => {
            let s = a.segments();
            Some(format!("{}/64", std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0)))
        }
    }
}

/// What an address ban of a member connected from `ip` stores, or `None`
/// when that address must never be banned: loopback and the operator's
/// proxies (`trusted`). Everyone behind the proxy would share such a ban.
/// For IPv6 the whole /64 must be free of them.
pub(crate) fn ban_address(ip: &str, trusted: &[IpNet]) -> Option<String> {
    let addr = ip.parse::<std::net::IpAddr>().ok()?.to_canonical();
    if addr.is_loopback() || addr.is_unspecified() || trusted.iter().any(|n| n.contains(&addr)) {
        return None;
    }
    let key = address_key(ip)?;
    if addr.is_ipv6() {
        let net: IpNet = key.parse().ok()?;
        let loopback = std::net::IpAddr::V6(std::net::Ipv6Addr::LOCALHOST);
        if net.contains(&loopback) || trusted.iter().any(|n| net.contains(n) || n.contains(&net)) {
            return None;
        }
    }
    Some(key)
}

/// `Some(code)` when a connection from `ip` must not register or log in:
/// `banned` when a ban blocks the address, `invalid` when that could not
/// be read (refused rather than let through).
async fn address_refused(st: &AppState, ip: &str) -> Option<&'static str> {
    let key = address_key(ip)?;
    match st.db.call(move |c| Ok(store::address_banned(c, &key)?)).await {
        Ok(false) => None,
        Ok(true) => Some(ERR_BANNED),
        Err(e) => {
            tracing::warn!("reading address bans: {e:#}");
            Some(ERR_INVALID)
        }
    }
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

/// A data frame from the client.
enum Incoming {
    Text(String),
    Binary(Vec<u8>),
}

/// The next data frame. None once the socket is closed, broken or a frame
/// was too large.
async fn recv(stream: &mut Stream) -> Option<Incoming> {
    loop {
        match stream.next().await? {
            Ok(Message::Text(t)) => return Some(Incoming::Text(t)),
            Ok(Message::Binary(b)) => return Some(Incoming::Binary(b)),
            Ok(Message::Ping(_) | Message::Pong(_)) => continue,
            Ok(Message::Close(_)) | Err(_) => return None,
        }
    }
}

/// The next text frame; a binary frame comes back as "" (which never
/// parses): before login nothing binary is valid.
async fn recv_text(stream: &mut Stream) -> Option<String> {
    match recv(stream).await? {
        Incoming::Text(t) => Some(t),
        Incoming::Binary(_) => Some(String::new()),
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
        password_required: st.password.read().unwrap().is_some(),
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
                if let Some(code) = address_refused(st, ip).await {
                    conn.refuse(req, code, "this address is banned from this server").await;
                    return None;
                }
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
                if let Some(code) = address_refused(st, ip).await {
                    conn.refuse(req, code, "this address is banned from this server").await;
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
    let expected = st.password.read().unwrap().clone();
    if let Some(expected) = expected {
        if !r.password.as_deref().is_some_and(|given| expected.matches(given)) {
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
    pub tx: Outbox,
    /// This socket's voice bodies (WebSocket fallback): bounded, separate
    /// from `tx`, so voice can be dropped and control messages cannot.
    pub voice_out: Arc<VoiceQueue>,
    /// The per-connection command rate limit.
    pub commands: CommandBucket,
    /// The `VoiceTargetSet` rate limit.
    pub target_sets: TargetBucket,
    /// The rate limit for writing and editing text.
    pub texts: TextBucket,
    /// The rate limit for changing one's own interests.
    pub answers: AnswerBucket,
}

impl Session {
    fn reply(&self, msg: ServerMsg) {
        self.tx.send(msg);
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
    let (tx, mut rx) = outbox(st.limits.conn_queue_max);
    // Held: nothing meant for everyone reaches it until its snapshot job
    // has read from the database whether it waits for its admission.
    let (conn_id, old) = st.hub.attach_held(&user_id, tx.clone());
    // Known only while connected: a ban "with the address" reads it here.
    st.hub.set_ip(&user_id, conn_id, ip);
    if let Some(old) = old {
        // Always under `mutate`: the old connection may be inside a
        // `VoiceJoin` right now. That join either finished (and is ended
        // here) or will find itself superseded and refuse.
        {
            let _order = st.mutate.lock().await;
            if let Some(out) = st.voice.leave(&user_id) {
                tracing::debug!(user = %user_id, channel = %out.channel_id, "voice end: {ENDED_SUPERSEDED}");
                old.send(ServerMsg::VoiceEnded { reason: ENDED_SUPERSEDED.into() });
                voice_left(st, &user_id, &out).await;
            }
        }
        old.send(error(None, ERR_SUPERSEDED, "signed in from another connection"));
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
    //
    // A member that has just registered is not in the view the events are
    // addressed with yet: it is taken in here, before its snapshot is read,
    // so no change of the tree after the snapshot passes it by.
    if matches!(joined, Joined::Registered(_)) {
        let _order = st.mutate.lock().await;
        view(st).await;
    }
    let welcomed = match welcome_snapshot(st, &user_id).await {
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
        let mut s = Session {
            user_id: user_id.clone(),
            conn_id,
            ip: ip.to_string(),
            failures: 0,
            tx,
            voice_out: Arc::default(),
            commands: CommandBucket::new(st.command_burst, Instant::now()),
            target_sets: TargetBucket::new(Instant::now()),
            texts: TextBucket::new(Instant::now()),
            answers: AnswerBucket::new(Instant::now()),
        };
        run(st, &mut s, &mut sink, &mut stream, &mut rx).await;
        end_voice_on_close(st, &user_id, conn_id).await;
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

/// What only an admitted member's snapshot carries besides the store's
/// part, gathered before the database job that reads the snapshot.
#[derive(Clone)]
struct Extras {
    voice: VoiceHub,
    gif_key: Option<String>,
    /// See [`AppState::start_password_set`]. Whether a password is set is
    /// read inside the job, from the database: a change committed after
    /// the job reaches the member as `ServerPasswordChanged`.
    start_password_set: bool,
}

impl Extras {
    fn of(st: &AppState) -> Self {
        Extras { voice: st.voice.clone(), gif_key: st.gif_key.clone(), start_password_set: st.start_password_set }
    }
}

/// THE snapshot of `user_id`, read inside a database job: for its
/// `Welcome` ([`welcome_snapshot`]), when it is let in ([`admit`]) and
/// when it starts to wait again ([`enforce`]). One function for all, so
/// they cannot drift. `None`: the user has left.
///
/// `hold`: set the hub's waiting mark from the database before the
/// snapshot is read (the `Welcome`): a change committed before the job is
/// in the snapshot, an event sent after it reaches the connection exactly
/// when it is admitted. A waiting member gets the bare snapshot of the
/// store (the server, itself, the state of the admission) and nothing of
/// `Extras`.
fn read_snapshot(c: &rusqlite::Connection, hub: &Hub, x: &Extras, uid: &str, hold: bool) -> anyhow::Result<Option<Snapshot>> {
    if store::user_for_login(c, uid)?.left {
        return Ok(None);
    }
    let pending = store::is_pending(c, uid)?;
    if hold {
        hub.set_pending(uid, pending);
    }
    let mut snapshot = store::snapshot(c, uid, &|id| id == uid || hub.is_online(id))?;
    if !pending {
        // Read after `attach`, like the presence: a later change reaches us as an event.
        // Only who stands in a channel this member sees: to it, anyone
        // in a hidden channel is not in voice.
        snapshot.voice = x.voice.states().into_iter().filter(|v| snapshot.channels.iter().any(|c| c.id == v.channel_id)).collect();
        // Only a member that is logged in and let in learns the operator's key.
        snapshot.gif_key = x.gif_key.clone();
        snapshot.password_set = match store::stored_password(c)? {
            Some(from_app) => from_app.is_some(),
            None => x.start_password_set,
        };
    }
    Ok(Some(snapshot))
}

/// The snapshot for the `Welcome`, which is written to the socket ahead of
/// everything queued. Sets the hub's waiting mark ([`read_snapshot`]).
async fn welcome_snapshot(st: &AppState, user_id: &str) -> anyhow::Result<Option<Snapshot>> {
    let (hub, x, uid) = (st.hub.clone(), Extras::of(st), user_id.to_string());
    st.db.call(move |c| read_snapshot(c, &hub, &x, &uid, true)).await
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

/// Writes the next batch of voice bodies waiting in `q` (the rest after
/// the next turn of the loop, so control messages interleave); false if
/// the socket failed.
async fn send_voice(sink: &mut Sink, q: &VoiceQueue) -> bool {
    for body in q.take(WS_SEND_BATCH) {
        if !matches!(tokio::time::timeout(SEND_TIMEOUT, sink.send(Message::Binary(body))).await, Ok(Ok(()))) {
            return false;
        }
    }
    true
}

/// A binary message from an authenticated client: a voice `Frame` body
/// (the WebSocket fallback), routed like one that came over UDP, or a bare
/// `Ping` body, which means "my UDP path is gone, send voice here" (no
/// reply; ignored without a voice session). Anything else is a protocol
/// violation.
fn voice_in(st: &AppState, s: &Session, body: Vec<u8>) -> Flow {
    match parse_body(&body) {
        Some(Body::Frame { .. }) => {
            st.voice.ws_frame(&s.user_id, &s.voice_out, body, Instant::now());
        }
        Some(Body::Ping) => st.voice.ws_unbind(&s.user_id, &s.voice_out),
        _ => {
            s.reply(error(None, ERR_INVALID, "unexpected binary frame"));
            return Flow::Close;
        }
    }
    Flow::Continue
}

/// The authenticated loop. Returns when the socket should be closed.
async fn run(st: &AppState, s: &mut Session, sink: &mut Sink, stream: &mut Stream, rx: &mut Inbox) {
    let mut stop = st.shutdown.clone();
    let idle = tokio::time::sleep(st.limits.idle_timeout);
    tokio::pin!(idle);
    let voice_out = s.voice_out.clone();
    let overflow = rx.overflow();
    let flush = loop {
        tokio::select! {
            _ = stopped(&mut stop) => break false,
            // The client does not read fast enough and its queue is full:
            // events were dropped, so its view is broken. Closing makes it
            // reconnect and start from a fresh snapshot.
            _ = overflow.overflowed() => {
                tracing::warn!(user = %s.user_id, "closing a connection that fell {} messages behind", st.limits.conn_queue_max);
                break false;
            }
            out = rx.recv() => {
                // `s.tx` keeps the channel open, so None cannot happen.
                let Some(msg) = out else { break false };
                #[cfg(test)]
                Hooks::pass(&st.hooks.before_event_send).await;
                if !send(sink, &msg).await || is_terminal_error(&msg) {
                    break false;
                }
            }
            _ = voice_out.ready() => {
                #[cfg(test)]
                Hooks::pass(&st.hooks.before_voice_send).await;
                if !send_voice(sink, &voice_out).await {
                    break false;
                }
            }
            _ = &mut idle => break false,
            got = recv(stream) => {
                let Some(got) = got else { break false };
                idle.as_mut().reset(tokio::time::Instant::now() + st.limits.idle_timeout);
                let flow = match got {
                    Incoming::Text(text) => match serde_json::from_str::<ClientFrame>(&text) {
                        // Refused, not processed; the connection stays.
                        Ok(frame) if !s.commands.take(Instant::now()) => {
                            s.reply(error(Some(frame.req), ERR_LIMIT, "too many commands, slow down"));
                            Flow::Continue
                        }
                        Ok(frame) => dispatch(st, s, frame).await,
                        Err(_) => {
                            s.reply(error(None, ERR_INVALID, "malformed frame"));
                            Flow::Close
                        }
                    },
                    Incoming::Binary(body) => voice_in(st, s, body),
                };
                if flow == Flow::Close {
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
    // A member that waits for its admission may do nothing but get in.
    if st.hub.is_pending(&s.user_id) && !allowed_while_pending(&frame.msg) {
        s.reply(error(Some(req), ERR_PENDING, "waiting for admission"));
        return Flow::Continue;
    }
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
                    refresh_voice_perms(st, &s.user_id).await;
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
        ClientMsg::VoiceJoin { channel_id, sid, kem_pub, kem_sig } => voice_join(st, s, req, channel_id, &sid, kem_pub, kem_sig).await,
        ClientMsg::VoiceLeave => {
            let _order = st.mutate.lock().await;
            match st.voice.leave(&s.user_id) {
                Some(out) => {
                    tracing::debug!(user = %s.user_id, channel = %out.channel_id, "voice leave");
                    s.reply(ServerMsg::Ok { req });
                    voice_left(st, &s.user_id, &out).await;
                }
                None => s.reply(error(Some(req), ERR_NOT_IN_VOICE, "not in voice")),
            }
        }
        ClientMsg::VoiceSetState { muted, deafened } => {
            // Under `mutate` so it cannot overtake a voice end's `VoiceState{None}`.
            let _order = st.mutate.lock().await;
            match st.voice.set_state(&s.user_id, muted, deafened) {
                Some(state) => {
                    s.reply(ServerMsg::Ok { req });
                    tell_voice_state(st, &*view(st).await, &s.user_id, None, Some(state));
                }
                None => s.reply(error(Some(req), ERR_NOT_IN_VOICE, "not in voice")),
            }
        }
        ClientMsg::VoiceKeys { keys } => voice_keys(st, s, req, keys),
        ClientMsg::VoiceKeyRequest { from, slot } => {
            if slot > TARGET_COMMAND {
                s.reply(error(Some(req), ERR_INVALID, "no such slot"));
                return Flow::Continue;
            }
            match st.voice.peers_among(&s.user_id, &[from.as_str()]) {
                None => s.reply(error(Some(req), ERR_NOT_IN_VOICE, "not in voice")),
                Some((_, here)) => {
                    s.reply(ServerMsg::Ok { req });
                    // The channel key: from someone in my channel. A whisper
                    // key: only while I am in that target of `from`. Anything
                    // else is dropped silently, so a member cannot make
                    // another one mint keys for it.
                    let entitled = if slot == TARGET_CHANNEL { here[0] } else { st.voice.in_target(&from, slot, &s.user_id) };
                    if entitled {
                        st.hub.send_to(&from, ServerMsg::VoiceKeyRequested { by: s.user_id.clone(), slot });
                    }
                }
            }
        }
        ClientMsg::VoiceTargetSet { slot, channels, users } => voice_target_set(st, s, req, slot, channels, users).await,
        ClientMsg::VoiceCommander { user_id, on } => voice_commander(st, s, req, user_id, on).await,
        ClientMsg::SetWhisperBlock { user_id, on } => set_whisper_block(st, s, req, user_id, on).await,
        ClientMsg::MsgSend { channel_id, nonce, text, reply_to, files, gif } => msg_send(st, s, req, channel_id, nonce, text, reply_to, files, gif).await,
        ClientMsg::MsgSearch { query, channel_id } => msg_search(st, s, req, query, channel_id).await,
        ClientMsg::FileBegin { channel_id, name, size } => file_begin(st, s, req, channel_id, name, size).await,
        ClientMsg::FileGet { channel_id, file_id } => file_get(st, s, req, channel_id, file_id).await,
        ClientMsg::MsgEdit { channel_id, id, text } => msg_change(st, s, req, channel_id, id, Some(text)).await,
        ClientMsg::MsgDelete { channel_id, id } => msg_change(st, s, req, channel_id, id, None).await,
        ClientMsg::MsgHistory { channel_id, before, limit } => msg_history(st, s, req, channel_id, before, limit).await,
        ClientMsg::MsgReact { channel_id, id, emoji, on } => msg_react(st, s, req, channel_id, id, emoji, on).await,
        ClientMsg::MsgReactionRemove { channel_id, id, emoji } => msg_reaction_remove(st, s, req, channel_id, id, emoji).await,
        ClientMsg::MentionsRead { channel_id, upto } => mentions_read(st, s, req, channel_id, upto).await,
        ClientMsg::GetQuestions => get_questions(st, s, req).await,
        ClientMsg::RoleOpens { id } => role_opens(st, s, req, id).await,
        ClientMsg::GetRules => get_rules(st, s, req).await,
        ClientMsg::GetOnboarding => get_onboarding(st, s, req).await,
        ClientMsg::GetConsents { user_id } => get_consents(st, s, req, user_id).await,
        ClientMsg::FindConsents { fingerprint } => find_consents(st, s, req, fingerprint).await,
        ClientMsg::SetAnswers { .. } | ClientMsg::DropSelfRole { .. } if !s.answers.take(Instant::now()) => {
            s.reply(error(Some(req), ERR_LIMIT, "too many changes of interests, slow down"));
        }
        msg @ (ClientMsg::SetServerPassword { .. }
        | ClientMsg::CreateRole { .. }
        | ClientMsg::UpdateRole { .. }
        | ClientMsg::DeleteRole { .. }
        | ClientMsg::SetMemberRoles { .. }
        | ClientMsg::Kick { .. }
        | ClientMsg::Ban { .. }
        | ClientMsg::Unban { .. }
        | ClientMsg::ListBans
        | ClientMsg::ListAudit
        | ClientMsg::VoiceMove { .. }
        | ClientMsg::VoiceServerMute { .. }
        | ClientMsg::TransferOwner { .. }
        | ClientMsg::SetRoleSelfAssign { .. }
        | ClientMsg::SetQuestions { .. }
        | ClientMsg::SetAnswers { .. }
        | ClientMsg::DropSelfRole { .. }
        | ClientMsg::AcceptRules { .. }
        | ClientMsg::PublishRules { .. }
        | ClientMsg::RetireRules
        | ClientMsg::SetOnboarding { .. }) => moderate(st, s, req, msg).await,
        msg => mutate(st, s, req, msg).await,
    }
    Flow::Continue
}

/// What a member that waits for its admission may send: what gets it in,
/// and nothing else, whatever right it may hold. Not every command checks
/// a right (`SetWhisperBlock` does not), so the list is the guard. No
/// catch-all on purpose: a new command is closed to a waiting member until
/// someone has decided otherwise here.
fn allowed_while_pending(msg: &ClientMsg) -> bool {
    match msg {
        ClientMsg::Ping
        | ClientMsg::SetName { .. }
        | ClientMsg::Leave
        | ClientMsg::ClaimOwner { .. }
        | ClientMsg::GetRules
        | ClientMsg::AcceptRules { .. }
        | ClientMsg::GetQuestions
        | ClientMsg::SetAnswers { .. } => true,
        ClientMsg::Hello { .. }
        | ClientMsg::Register { .. }
        | ClientMsg::Login { .. }
        | ClientMsg::SetServerName { .. }
        | ClientMsg::CreateInvite { .. }
        | ClientMsg::ListInvites
        | ClientMsg::RevokeInvite { .. }
        | ClientMsg::CreateCategory { .. }
        | ClientMsg::RenameCategory { .. }
        | ClientMsg::MoveCategory { .. }
        | ClientMsg::DeleteCategory { .. }
        | ClientMsg::CreateChannel { .. }
        | ClientMsg::RenameChannel { .. }
        | ClientMsg::MoveChannel { .. }
        | ClientMsg::DeleteChannel { .. }
        | ClientMsg::SetAccess { .. }
        | ClientMsg::GetAccess { .. }
        | ClientMsg::GetViewers { .. }
        | ClientMsg::VoiceJoin { .. }
        | ClientMsg::VoiceLeave
        | ClientMsg::VoiceSetState { .. }
        | ClientMsg::SetVoiceEncryption { .. }
        | ClientMsg::VoiceKeys { .. }
        | ClientMsg::VoiceKeyRequest { .. }
        | ClientMsg::VoiceTargetSet { .. }
        | ClientMsg::VoiceCommander { .. }
        | ClientMsg::SetWhisperBlock { .. }
        | ClientMsg::MsgSend { .. }
        | ClientMsg::MsgEdit { .. }
        | ClientMsg::MsgDelete { .. }
        | ClientMsg::MsgHistory { .. }
        | ClientMsg::MsgReact { .. }
        | ClientMsg::MsgReactionRemove { .. }
        | ClientMsg::MentionsRead { .. }
        | ClientMsg::MsgSearch { .. }
        | ClientMsg::FileBegin { .. }
        | ClientMsg::FileGet { .. }
        | ClientMsg::SetServerPassword { .. }
        | ClientMsg::CreateRole { .. }
        | ClientMsg::UpdateRole { .. }
        | ClientMsg::DeleteRole { .. }
        | ClientMsg::SetMemberRoles { .. }
        | ClientMsg::Kick { .. }
        | ClientMsg::Ban { .. }
        | ClientMsg::Unban { .. }
        | ClientMsg::ListBans
        | ClientMsg::ListAudit
        | ClientMsg::VoiceMove { .. }
        | ClientMsg::VoiceServerMute { .. }
        | ClientMsg::TransferOwner { .. }
        | ClientMsg::SetRoleSelfAssign { .. }
        | ClientMsg::RoleOpens { .. }
        | ClientMsg::SetQuestions { .. }
        | ClientMsg::DropSelfRole { .. }
        | ClientMsg::PublishRules { .. }
        | ClientMsg::RetireRules
        | ClientMsg::GetOnboarding
        | ClientMsg::SetOnboarding { .. }
        | ClientMsg::GetConsents { .. }
        | ClientMsg::FindConsents { .. } => false,
    }
}

/// The member stopped waiting (the store said so in the transaction that
/// let it in). Caller holds `st.mutate`.
///
/// The view (which now holds it) is brought up to date (`resync` skips
/// it: it has no "before"); then its whole snapshot is read as at
/// `Welcome` ([`read_snapshot`]) and, in the same database job, handed to
/// the hub, which queues it and takes the connection off hold under one
/// lock ([`Hub::admit_with`]). So nothing the hub sends can fall between
/// the read and the queueing: what came before is in the snapshot, what
/// comes after is queued behind it. Then everyone hears the member with
/// `pending: false`.
async fn admit(st: &AppState, member: Member) {
    let user_id = member.user_id.clone();
    view(st).await;
    let (hub, x, uid) = (st.hub.clone(), Extras::of(st), user_id.clone());
    let read = st
        .db
        .call(move |c| {
            let Some(snapshot) = read_snapshot(c, &hub, &x, &uid, false)? else { return Ok(false) };
            hub.admit_with(&uid, snapshot);
            Ok(true)
        })
        .await;
    match read {
        Ok(true) => {}
        // Gone in the meantime: its departure is told by whoever made it.
        Ok(false) => return,
        Err(e) => {
            tracing::warn!(user = %user_id, "snapshot at admission: {e:#}");
            // Let in all the same; it reads a fresh snapshot at its next login.
            st.hub.set_pending(&user_id, false);
        }
    }
    st.hub.broadcast_member(member);
}

/// The state of the admission and the start channel as it is set
/// (`None`: the default), read together.
async fn read_onboarding(st: &AppState) -> Result<(OnboardingInfo, Option<String>), StoreError> {
    store_call(st, |c| Ok((store::onboarding_info(c)?, store::start_channel_setting(c)?))).await
}

/// `OnboardingChanged` for `user`: with its own start channel
/// ([`Visibility::start_channel`]; a waiting member has none).
fn onboarding_for(info: &OnboardingInfo, configured: Option<&str>, seen: &Visibility, user: &str) -> ServerMsg {
    ServerMsg::OnboardingChanged { info: OnboardingInfo { start_channel: seen.start_channel(user, configured), ..info.clone() } }
}

/// Tells every connected member the state of the admission, each with its
/// own start channel. Not a broadcast: a waiting member hears of a new
/// version of the rules too. Caller holds `st.mutate`.
async fn tell_onboarding(st: &AppState) {
    let (info, configured) = match read_onboarding(st).await {
        Ok(read) => read,
        Err(e) => return tracing::warn!("reading the admission: {e}"),
    };
    let seen = view(st).await;
    for user in st.hub.attached() {
        st.hub.send_to(&user, onboarding_for(&info, configured.as_deref(), &seen, &user));
    }
}

/// The view changed from `old` to `new`: who now has another start channel
/// (its channel went out of sight or away, another came first in its tree)
/// is told, after the tree itself. Caller holds `st.mutate`.
async fn tell_start_channels(st: &AppState, old: &Visibility, new: &Visibility) {
    let Ok((info, configured)) = read_onboarding(st).await.map_err(|e| tracing::warn!("reading the admission: {e}")) else { return };
    let configured = configured.as_deref();
    for user in st.hub.attached() {
        // Someone the old view did not know reads it in its snapshot.
        if old.knows(&user) && new.knows(&user) && old.start_channel(&user, configured) != new.start_channel(&user, configured) {
            st.hub.send_to(&user, onboarding_for(&info, configured, new, &user));
        }
    }
}

/// `GetRules`: the welcome, the rules in force and my consents.
async fn get_rules(st: &AppState, s: &Session, req: u32) {
    let me = s.user_id.clone();
    match store_call(st, move |c| store::rules(c, &me)).await {
        Ok((welcome, rules, mine)) => s.reply(ServerMsg::Rules { req, welcome, rules, mine }),
        Err(e) => s.fail(req, e),
    }
}

/// `GetOnboarding`: the settings and the counts (`MANAGE_ONBOARDING`, checked by the store).
async fn get_onboarding(st: &AppState, s: &Session, req: u32) {
    let me = s.user_id.clone();
    match store_call(st, move |c| store::onboarding(c, &me)).await {
        Ok(o) => s.reply(ServerMsg::Onboarding {
            req,
            welcome: o.welcome,
            start_channel: o.start_channel,
            pending_days: o.pending_days,
            versions: o.versions,
            accepted: o.accepted,
            waiting: o.waiting,
            members: o.members,
        }),
        Err(e) => s.fail(req, e),
    }
}

/// `GetConsents`: my own, or anyone's with `VIEW_AUDIT` (checked by the store).
async fn get_consents(st: &AppState, s: &Session, req: u32, user_id: Id) {
    if !id_ok(&user_id) {
        return s.reply(error(Some(req), ERR_INVALID, "malformed user id"));
    }
    let me = s.user_id.clone();
    match store_call(st, move |c| store::consents_of(c, &me, &user_id)).await {
        Ok((fingerprint, consents)) => s.reply(ServerMsg::Consents { req, fingerprint, consents }),
        Err(e) => s.fail(req, e),
    }
}

/// Longest fingerprint `FindConsents` looks up (a `member_fingerprint` is far shorter).
const MAX_FINGERPRINT_LEN: usize = 128;

/// `FindConsents`: by fingerprint, former members included (`VIEW_AUDIT`).
async fn find_consents(st: &AppState, s: &Session, req: u32, fingerprint: String) {
    if fingerprint.trim().is_empty() || fingerprint.len() > MAX_FINGERPRINT_LEN {
        return s.reply(error(Some(req), ERR_INVALID, "malformed fingerprint"));
    }
    let me = s.user_id.clone();
    let fp = fingerprint.trim().to_uppercase();
    match store_call(st, move |c| store::find_consents(c, &me, &fingerprint)).await {
        Ok(consents) => s.reply(ServerMsg::Consents { req, fingerprint: fp, consents }),
        Err(e) => s.fail(req, e),
    }
}

/// Roles, kick, ban, mute, moving a member, handing over ownership, the
/// moderation log, and the questions and roles members pick for
/// themselves. Permission
/// and rank are checked by the store inside the transaction that makes
/// the change, so a role taken away in the same moment cannot be used.
///
/// Roles and members decide who sees what: whatever the command was, the
/// view is brought up to date before the lock is released ([`view`]).
async fn moderate(st: &AppState, s: &Session, req: u32, msg: ClientMsg) {
    let _order = st.mutate.lock().await;
    moderate_locked(st, s, req, msg).await;
    view(st).await;
}

async fn moderate_locked(st: &AppState, s: &Session, req: u32, msg: ClientMsg) {
    let me = s.user_id.clone();
    let now = unix_now();
    match msg {
        ClientMsg::CreateRole { name, perms, rank } => match store_call(st, move |c| store::create_role(c, &me, &name, perms, rank, now)).await {
            Ok(role) => {
                s.reply(ServerMsg::Ok { req });
                st.hub.broadcast(&ServerMsg::RoleUpserted { role });
            }
            Err(e) => s.fail(req, e),
        },
        ClientMsg::UpdateRole { id, name, perms, rank } => match store_call(st, move |c| store::update_role(c, &me, &id, &name, perms, rank, now)).await {
            Ok(role) => {
                s.reply(ServerMsg::Ok { req });
                st.hub.broadcast(&ServerMsg::RoleUpserted { role });
                refresh_all_voice_perms(st).await;
            }
            Err(e) => s.fail(req, e),
        },
        ClientMsg::DeleteRole { id } => {
            let gone = id.clone();
            match store_call(st, move |c| store::delete_role(c, &me, &id, now)).await {
                Ok(()) => {
                    s.reply(ServerMsg::Ok { req });
                    st.hub.broadcast(&ServerMsg::RoleDeleted { id: gone });
                    refresh_all_voice_perms(st).await;
                }
                Err(e) => s.fail(req, e),
            }
        }
        ClientMsg::SetMemberRoles { user_id, roles } => {
            let target = user_id.clone();
            match store_call(st, move |c| store::set_member_roles(c, &me, &user_id, &roles, now)).await {
                Ok(m) => {
                    s.reply(ServerMsg::Ok { req });
                    st.hub.broadcast_member(m);
                    refresh_voice_perms(st, &target).await;
                }
                Err(e) => s.fail(req, e),
            }
        }
        ClientMsg::SetServerPassword { password } => {
            if password.as_deref().is_some_and(|p| !singularity_protocol::password_ok(p)) {
                return s.reply(error(Some(req), ERR_INVALID, "not a usable password"));
            }
            let new = password.as_deref().map(crate::codes::Password::hashed);
            let stored = new.clone();
            match store_call(st, move |c| store::set_server_password(c, &me, stored.as_ref(), now)).await {
                Ok(()) => {
                    let set = new.is_some();
                    *st.password.write().unwrap() = new;
                    s.reply(ServerMsg::Ok { req });
                    st.hub.broadcast(&ServerMsg::ServerPasswordChanged { set });
                }
                Err(e) => s.fail(req, e),
            }
        }
        ClientMsg::Kick { user_id, reason } => remove_member(st, s, req, user_id, false, None, reason).await,
        ClientMsg::Ban { user_id, reason, ip } => {
            // The address is the one of the member's connection at this
            // moment. Offline there is none, and none is ever stored for
            // a member that is not being banned.
            let addr = if ip { st.hub.ip_of(&user_id).and_then(|a| ban_address(&a, &st.trusted_proxies)) } else { None };
            remove_member(st, s, req, user_id, true, addr, reason).await
        }
        ClientMsg::VoiceServerMute { user_id, on } => {
            let target = user_id.clone();
            match store_call(st, move |c| store::set_server_mute(c, &me, &user_id, on, now)).await {
                Ok(m) => {
                    // From here on the voice plane drops the member's frames.
                    let state = st.voice.set_server_mute(&target, on);
                    s.reply(ServerMsg::Ok { req });
                    st.hub.broadcast_member(m);
                    if let Some(state) = state {
                        tell_voice_state(st, &*view(st).await, &target, None, Some(state));
                    }
                }
                Err(e) => s.fail(req, e),
            }
        }
        ClientMsg::TransferOwner { user_id } => {
            let target = user_id.clone();
            match store_call(st, move |c| store::transfer_owner(c, &me, &user_id, now)).await {
                Ok((old, new, admitted)) => {
                    s.reply(ServerMsg::Ok { req });
                    // An owner never waits: a waiting member made owner is let in.
                    if admitted {
                        admit(st, new).await;
                    } else {
                        st.hub.broadcast_member(new);
                    }
                    st.hub.broadcast_member(old);
                    refresh_voice_perms(st, &target).await;
                    refresh_voice_perms(st, &s.user_id).await;
                }
                Err(e) => s.fail(req, e),
            }
        }
        ClientMsg::Unban { id } => match store_call(st, move |c| store::unban(c, &me, &id, now)).await {
            Ok(()) => s.reply(ServerMsg::Ok { req }),
            Err(e) => s.fail(req, e),
        },
        ClientMsg::ListBans => match store_call(st, move |c| store::bans(c, &me)).await {
            Ok(bans) => s.reply(ServerMsg::Bans { req, bans }),
            Err(e) => s.fail(req, e),
        },
        ClientMsg::ListAudit => match store_call(st, move |c| store::audit_log(c, &me)).await {
            Ok(entries) => s.reply(ServerMsg::Audit { req, entries }),
            Err(e) => s.fail(req, e),
        },
        ClientMsg::VoiceMove { user_id, channel_id } => {
            // Someone in a channel the actor does not see is, to the actor,
            // not in voice: the answer must not say otherwise.
            let seen = view(st).await;
            match st.voice.channel_of(&user_id).filter(|ch| seen.sees_channel(&me, ch)) {
                None => return s.reply(error(Some(req), ERR_NOT_IN_VOICE, "that member is not in voice")),
                Some(now_in) if now_in == channel_id => return s.reply(error(Some(req), ERR_INVALID, "already there")),
                Some(_) => {}
            }
            let (target, into) = (user_id.clone(), channel_id.clone());
            match store_call(st, move |c| store::voice_move(c, &me, &user_id, &channel_id, now)).await {
                Ok(()) => {
                    s.reply(ServerMsg::Ok { req });
                    if let Some(out) = st.voice.leave(&target) {
                        voice_left(st, &target, &out).await;
                    }
                    // The session ends first, then the client is told where to go.
                    st.hub.send_to(&target, ServerMsg::VoiceEnded { reason: ENDED_MOVED.into() });
                    st.hub.send_to(&target, ServerMsg::VoiceMoved { channel_id: into, by: s.user_id.clone() });
                }
                Err(e) => s.fail(req, e),
            }
        }
        ClientMsg::SetRoleSelfAssign { id, on } => {
            if !id_ok(&id) {
                return s.reply(error(Some(req), ERR_INVALID, "malformed role id"));
            }
            match store_call(st, move |c| store::set_role_self_assign(c, &me, &id, on, now)).await {
                Ok(role) => {
                    s.reply(ServerMsg::Ok { req });
                    st.hub.broadcast(&ServerMsg::RoleUpserted { role });
                }
                Err(e) => s.fail(req, e),
            }
        }
        ClientMsg::SetQuestions { rev, questions } => {
            if !drafts_ok(&questions) {
                return s.reply(error(Some(req), ERR_INVALID, "malformed questions"));
            }
            match store_call(st, move |c| store::set_questions(c, &me, rev, &questions, now)).await {
                Ok((_, members, admitted)) => {
                    s.reply(ServerMsg::Ok { req });
                    for m in members {
                        let uid = m.user_id.clone();
                        st.hub.broadcast_member(m);
                        refresh_voice_perms(st, &uid).await;
                    }
                    // A required question that is gone lets in who lacked only that.
                    for m in admitted {
                        admit(st, m).await;
                    }
                    tell_onboarding(st).await;
                }
                Err(e) => s.fail(req, e),
            }
        }
        ClientMsg::SetAnswers { answers } => {
            if answers.len() > 2 * MAX_QUESTIONS * MAX_ANSWERS || !answers.iter().all(id_ok) {
                return s.reply(error(Some(req), ERR_INVALID, "malformed answers"));
            }
            match store_call(st, move |c| store::set_answers(c, &me, &answers, now)).await {
                // The last required answer: it is let in, with the roles it chose.
                Ok((m, true)) => {
                    s.reply(ServerMsg::Ok { req });
                    admit(st, m).await;
                }
                Ok((m, false)) => own_roles_changed(st, s, req, Ok(m)).await,
                Err(e) => s.fail(req, e),
            }
        }
        ClientMsg::AcceptRules { version } => {
            let who = me.clone();
            // Whether a deadline was open for it, read in the same job.
            let accept = move |c: &mut rusqlite::Connection| Ok((store::consent_due(c, &me)?.is_some(), store::accept_rules(c, &me, version, now)?));
            match store_call(st, accept).await {
                Ok((due, (m, admitted))) => {
                    s.reply(ServerMsg::Ok { req });
                    if admitted {
                        admit(st, m).await;
                    } else if due {
                        st.hub.send_to(&who, ServerMsg::ConsentDue { version, due_at: None });
                    }
                }
                Err(e) => s.fail(req, e),
            }
        }
        ClientMsg::PublishRules { text, ask } => match store_call(st, move |c| store::publish_rules(c, &me, &text, ask, now)).await {
            Ok((version, tell)) => {
                s.reply(ServerMsg::Ok { req });
                // The new version first: it clears an older deadline.
                tell_onboarding(st).await;
                match ask {
                    RulesAsk::Everyone { days: 0 } => enforce(st, now).await,
                    RulesAsk::Everyone { days } => {
                        let due_at = Some(now + i64::from(days) * 86400);
                        for user in &tell {
                            st.hub.send_to(user, ServerMsg::ConsentDue { version, due_at });
                        }
                    }
                    RulesAsk::NewMembers => {}
                }
            }
            Err(e) => s.fail(req, e),
        },
        ClientMsg::RetireRules => match store_call(st, move |c| store::retire_rules(c, &me, now)).await {
            Ok(admitted) => {
                s.reply(ServerMsg::Ok { req });
                for m in admitted {
                    admit(st, m).await;
                }
                tell_onboarding(st).await;
            }
            Err(e) => s.fail(req, e),
        },
        ClientMsg::SetOnboarding { welcome, start_channel, pending_days } => {
            if start_channel.as_ref().is_some_and(|id| !id_ok(id)) {
                return s.reply(error(Some(req), ERR_INVALID, "malformed channel id"));
            }
            match store_call(st, move |c| store::set_onboarding(c, &me, &welcome, start_channel.as_deref(), pending_days, now)).await {
                Ok(()) => {
                    s.reply(ServerMsg::Ok { req });
                    tell_onboarding(st).await;
                }
                Err(e) => s.fail(req, e),
            }
        }
        ClientMsg::DropSelfRole { role_id } => {
            if !id_ok(&role_id) {
                return s.reply(error(Some(req), ERR_INVALID, "malformed role id"));
            }
            own_roles_changed(st, s, req, store_call(st, move |c| store::drop_self_role(c, &me, &role_id)).await).await;
        }
        _ => s.reply(error(Some(req), ERR_INVALID, "not a moderation command")),
    }
}

/// A member changed its own roles (answers, a dropped role): everyone
/// hears the member, the voice plane reads its rights again. What it sees
/// follows by [`view`] when [`moderate`] releases the lock. Caller holds
/// `st.mutate`.
async fn own_roles_changed(st: &AppState, s: &Session, req: u32, done: Result<Member, StoreError>) {
    match done {
        Ok(m) => {
            s.reply(ServerMsg::Ok { req });
            st.hub.broadcast_member(m);
            refresh_voice_perms(st, &s.user_id).await;
        }
        Err(e) => s.fail(req, e),
    }
}

/// `GetQuestions`: every member may read the questions and its own choice.
async fn get_questions(st: &AppState, s: &Session, req: u32) {
    let me = s.user_id.clone();
    match store_call(st, move |c| Ok((store::questions(c)?, store::chosen(c, &me)?))).await {
        Ok(((rev, questions), chosen)) => s.reply(ServerMsg::Questions { req, rev, questions, chosen }),
        Err(e) => s.fail(req, e),
    }
}

/// `RoleOpens`: the right is checked by the store, before the role is
/// looked at.
async fn role_opens(st: &AppState, s: &Session, req: u32, id: Id) {
    if !id_ok(&id) {
        return s.reply(error(Some(req), ERR_INVALID, "malformed role id"));
    }
    let me = s.user_id.clone();
    match store_call(st, move |c| store::role_opens(c, &me, &id)).await {
        Ok((categories, channels, more)) => s.reply(ServerMsg::RoleOpens { req, categories, channels, more }),
        Err(e) => s.fail(req, e),
    }
}

/// Drafts of questions are bounded before they reach the store, at twice
/// the limits (the store refuses what is over them with `limit`).
fn drafts_ok(drafts: &[QuestionDraft]) -> bool {
    drafts.len() <= 2 * MAX_QUESTIONS
        && drafts.iter().all(|q| {
            q.id.as_ref().is_none_or(id_ok)
                && q.answers.len() <= 2 * MAX_ANSWERS
                && q.answers.iter().all(|a| a.id.as_ref().is_none_or(id_ok) && a.roles.len() <= 2 * MAX_ANSWER_ROLES && a.roles.iter().all(id_ok))
        })
}

/// Kick or ban: like a departure for everyone else; the member's own
/// connection gets a terminal error and closes. Caller holds `st.mutate`.
async fn remove_member(st: &AppState, s: &Session, req: u32, target: Id, ban: bool, addr: Option<String>, reason: String) {
    let (me, uid) = (s.user_id.clone(), target.clone());
    match store_call(st, move |c| store::remove_member(c, &me, &uid, ban, addr.as_deref(), &reason, unix_now())).await {
        Ok(()) => {
            s.reply(ServerMsg::Ok { req });
            if let Some(out) = st.voice.leave(&target) {
                voice_left(st, &target, &out).await;
            }
            st.voice.forget_blocks(&target);
            let (code, text) = if ban { (ERR_BANNED, "banned from this server") } else { (ERR_KICKED, "removed from this server") };
            st.hub.member_removed(&target, code, text);
        }
        Err(e) => s.fail(req, e),
    }
}

/// Role rights changed: every voice occupant's rights are read again.
/// Caller holds `st.mutate`.
async fn refresh_all_voice_perms(st: &AppState) {
    for v in st.voice.states() {
        refresh_voice_perms(st, &v.user_id).await;
    }
}

/// The commands that change shared state: one at a time, DB write and
/// events together, so every client sees the events in commit order.
///
/// Nothing here sends a category or a channel itself. The command changes
/// the database; [`view`] then tells every member the difference between
/// what it saw and what it sees now. That is the only way the tree leaves
/// the server after the snapshot, so no command can tell a member about
/// something it does not see.
async fn mutate(st: &AppState, s: &Session, req: u32, msg: ClientMsg) {
    let _order = st.mutate.lock().await;
    mutate_locked(st, s, req, msg).await;
    view(st).await;
}

/// Ids a member names are bounded before they reach the store.
fn id_ok(id: &Id) -> bool {
    !id.is_empty() && id.len() <= MAX_ID_LEN
}

fn target_ok(target: &AccessTarget) -> bool {
    match target {
        AccessTarget::Category { id } | AccessTarget::Channel { id } => id_ok(id),
    }
}

fn access_ok(access: &Access) -> bool {
    match access {
        Access::Everyone | Access::Inherit => true,
        // Twice the limits: an id named twice counts once in the store.
        Access::Only { roles, users } => roles.len() <= 2 * MAX_ROLES && users.len() <= 2 * MAX_ACCESS_USERS && roles.iter().all(id_ok) && users.iter().all(id_ok),
    }
}

async fn mutate_locked(st: &AppState, s: &Session, req: u32, msg: ClientMsg) {
    let done: Result<Vec<ServerMsg>, StoreError> = match msg {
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
        ClientMsg::SetVoiceEncryption { channel_id, on } => {
            if s.allowed(st, req, perm::MANAGE_VOICE_ENCRYPTION).await {
                set_voice_encryption(st, s, req, channel_id, on).await;
            }
            return;
        }
        // The right is checked by the store, in the transaction and before
        // the target is looked at: without it the answer is `forbidden`
        // for every id, existing or not.
        ClientMsg::SetAccess { target, access } => {
            if !target_ok(&target) || !access_ok(&access) {
                return s.reply(error(Some(req), ERR_INVALID, "malformed access"));
            }
            let me = s.user_id.clone();
            store_call(st, move |c| store::set_access(c, &me, &target, &access, unix_now())).await.map(|()| Vec::new())
        }
        ClientMsg::GetAccess { target } => {
            if !target_ok(&target) {
                return s.reply(error(Some(req), ERR_INVALID, "malformed id"));
            }
            let (me, asked) = (s.user_id.clone(), target.clone());
            match store_call(st, move |c| store::get_access(c, &me, &asked)).await {
                Ok(access) => s.reply(ServerMsg::Access { req, target, access }),
                Err(e) => s.fail(req, e),
            }
            return;
        }
        // Whoever sees a channel may know who else does: no right beyond
        // that. The answer is `Visibility`'s, like the decision whether
        // the member sees the channel at all; one it does not see is
        // `not-found`, exactly like one that does not exist.
        ClientMsg::GetViewers { channel_id } => {
            if !id_ok(&channel_id) {
                return s.reply(error(Some(req), ERR_INVALID, "malformed channel id"));
            }
            let seen = view(st).await;
            if !seen.sees_channel(&s.user_id, &channel_id) {
                return s.fail(req, StoreError::NotFound);
            }
            let users = seen.viewers_of_channel(&channel_id);
            return s.reply(ServerMsg::Viewers { req, channel_id, users });
        }
        ClientMsg::DeleteChannel { id } => {
            if !s.allowed(st, req, perm::MANAGE_CHANNELS).await {
                return;
            }
            // Who saw the channel, read while it still exists: they hear
            // that its occupants are out of voice.
            let before = view(st).await;
            let gone = id.clone();
            match structure(st, ClientMsg::DeleteChannel { id }).await {
                Ok(()) => {
                    s.reply(ServerMsg::Ok { req });
                    let (users, targets) = st.voice.drop_channel(&gone);
                    voice_ended(st, &before, &gone, users, ENDED_CHANNEL_DELETED);
                    send_targets(st, targets);
                }
                Err(e) => s.fail(req, e),
            }
            return;
        }
        ClientMsg::CreateChannel { ref access, .. } if !access_ok(access) => {
            return s.reply(error(Some(req), ERR_INVALID, "malformed access"));
        }
        msg @ (ClientMsg::CreateCategory { .. }
        | ClientMsg::RenameCategory { .. }
        | ClientMsg::MoveCategory { .. }
        | ClientMsg::DeleteCategory { .. }
        | ClientMsg::CreateChannel { .. }
        | ClientMsg::RenameChannel { .. }) => {
            if !s.allowed(st, req, perm::MANAGE_CHANNELS).await {
                return;
            }
            structure(st, msg).await.map(|()| Vec::new())
        }
        ClientMsg::MoveChannel { id, category_id, position } => {
            if !s.allowed(st, req, perm::MANAGE_CHANNELS).await {
                return;
            }
            let (moved, into) = (id.clone(), category_id.clone());
            match structure(st, ClientMsg::MoveChannel { id, category_id, position }).await {
                Ok(()) => {
                    s.reply(ServerMsg::Ok { req });
                    // The tree first (a channel that inherits may be seen
                    // by others in its new category), then the command
                    // circles follow the channel into its category.
                    view(st).await;
                    send_targets(st, st.voice.channel_moved(&moved, &into));
                }
                Err(e) => s.fail(req, e),
            }
            return;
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
        | ClientMsg::VoiceKeys { .. }
        | ClientMsg::VoiceKeyRequest { .. }
        | ClientMsg::VoiceTargetSet { .. }
        | ClientMsg::VoiceCommander { .. }
        | ClientMsg::SetWhisperBlock { .. }
        | ClientMsg::MsgSend { .. }
        | ClientMsg::MsgEdit { .. }
        | ClientMsg::MsgDelete { .. }
        | ClientMsg::MsgHistory { .. }
        | ClientMsg::MsgReact { .. }
        | ClientMsg::MsgReactionRemove { .. }
        | ClientMsg::MentionsRead { .. }
        | ClientMsg::MsgSearch { .. }
        | ClientMsg::FileBegin { .. }
        | ClientMsg::FileGet { .. }
        | ClientMsg::SetServerPassword { .. }
        | ClientMsg::CreateRole { .. }
        | ClientMsg::UpdateRole { .. }
        | ClientMsg::DeleteRole { .. }
        | ClientMsg::SetMemberRoles { .. }
        | ClientMsg::Kick { .. }
        | ClientMsg::Ban { .. }
        | ClientMsg::Unban { .. }
        | ClientMsg::ListBans
        | ClientMsg::ListAudit
        | ClientMsg::VoiceMove { .. }
        | ClientMsg::VoiceServerMute { .. }
        | ClientMsg::TransferOwner { .. }
        | ClientMsg::SetRoleSelfAssign { .. }
        | ClientMsg::RoleOpens { .. }
        | ClientMsg::GetQuestions
        | ClientMsg::SetQuestions { .. }
        | ClientMsg::SetAnswers { .. }
        | ClientMsg::DropSelfRole { .. }
        | ClientMsg::GetRules
        | ClientMsg::AcceptRules { .. }
        | ClientMsg::PublishRules { .. }
        | ClientMsg::RetireRules
        | ClientMsg::GetOnboarding
        | ClientMsg::SetOnboarding { .. }
        | ClientMsg::GetConsents { .. }
        | ClientMsg::FindConsents { .. }
        | ClientMsg::Leave
        | ClientMsg::Ping => Err(StoreError::Invalid),
    };
    match done {
        Ok(events) => {
            s.reply(ServerMsg::Ok { req });
            // Only what every member may know is left to send here.
            for e in &events {
                st.hub.broadcast(e);
            }
        }
        Err(e) => s.fail(req, e),
    }
}

/// The category and channel commands (permission already checked): the
/// change in the database and nothing else. What the members hear of it is
/// [`view`]'s to say, each of them only what it sees.
async fn structure(st: &AppState, msg: ClientMsg) -> Result<(), StoreError> {
    match msg {
        ClientMsg::CreateCategory { name } => store_call(st, move |c| store::create_category(c, &name)).await.map(drop),
        ClientMsg::RenameCategory { id, name } => store_call(st, move |c| store::rename_category(c, &id, &name)).await.map(drop),
        ClientMsg::MoveCategory { id, position } => store_call(st, move |c| store::move_category(c, &id, position)).await.map(drop),
        ClientMsg::DeleteCategory { id } => store_call(st, move |c| store::delete_category(c, &id)).await.map(drop),
        // The access is stored with the channel, in one transaction: the
        // channel is never there with another one.
        ClientMsg::CreateChannel { category_id, kind, name, access } => {
            store_call(st, move |c| store::create_channel_with(c, &category_id, kind, &name, &access)).await.map(drop)
        }
        ClientMsg::RenameChannel { id, name } => store_call(st, move |c| store::rename_channel(c, &id, &name)).await.map(drop),
        ClientMsg::MoveChannel { id, category_id, position } => store_call(st, move |c| store::move_channel(c, &id, &category_id, position)).await.map(drop),
        ClientMsg::DeleteChannel { id } => store_call(st, move |c| store::delete_channel(c, &id)).await.map(drop),
        ClientMsg::Hello { .. }
        | ClientMsg::Register { .. }
        | ClientMsg::Login { .. }
        | ClientMsg::ClaimOwner { .. }
        | ClientMsg::SetName { .. }
        | ClientMsg::SetServerName { .. }
        | ClientMsg::CreateInvite { .. }
        | ClientMsg::ListInvites
        | ClientMsg::RevokeInvite { .. }
        | ClientMsg::SetAccess { .. }
        | ClientMsg::GetAccess { .. }
        | ClientMsg::GetViewers { .. }
        | ClientMsg::VoiceJoin { .. }
        | ClientMsg::VoiceLeave
        | ClientMsg::VoiceSetState { .. }
        | ClientMsg::SetVoiceEncryption { .. }
        | ClientMsg::VoiceKeys { .. }
        | ClientMsg::VoiceKeyRequest { .. }
        | ClientMsg::VoiceTargetSet { .. }
        | ClientMsg::VoiceCommander { .. }
        | ClientMsg::SetWhisperBlock { .. }
        | ClientMsg::MsgSend { .. }
        | ClientMsg::MsgEdit { .. }
        | ClientMsg::MsgDelete { .. }
        | ClientMsg::MsgHistory { .. }
        | ClientMsg::MsgReact { .. }
        | ClientMsg::MsgReactionRemove { .. }
        | ClientMsg::MentionsRead { .. }
        | ClientMsg::MsgSearch { .. }
        | ClientMsg::FileBegin { .. }
        | ClientMsg::FileGet { .. }
        | ClientMsg::SetServerPassword { .. }
        | ClientMsg::CreateRole { .. }
        | ClientMsg::UpdateRole { .. }
        | ClientMsg::DeleteRole { .. }
        | ClientMsg::SetMemberRoles { .. }
        | ClientMsg::Kick { .. }
        | ClientMsg::Ban { .. }
        | ClientMsg::Unban { .. }
        | ClientMsg::ListBans
        | ClientMsg::ListAudit
        | ClientMsg::VoiceMove { .. }
        | ClientMsg::VoiceServerMute { .. }
        | ClientMsg::TransferOwner { .. }
        | ClientMsg::SetRoleSelfAssign { .. }
        | ClientMsg::RoleOpens { .. }
        | ClientMsg::GetQuestions
        | ClientMsg::SetQuestions { .. }
        | ClientMsg::SetAnswers { .. }
        | ClientMsg::DropSelfRole { .. }
        | ClientMsg::GetRules
        | ClientMsg::AcceptRules { .. }
        | ClientMsg::PublishRules { .. }
        | ClientMsg::RetireRules
        | ClientMsg::GetOnboarding
        | ClientMsg::SetOnboarding { .. }
        | ClientMsg::GetConsents { .. }
        | ClientMsg::FindConsents { .. }
        | ClientMsg::Leave
        | ClientMsg::Ping => Err(StoreError::Invalid),
    }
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
    match store_call(st, move |c| store::claim_owner(c, &uid, &code, unix_now())).await {
        Ok((member, admitted)) => {
            refresh_voice_perms(st, &s.user_id).await;
            s.reply(ServerMsg::Ok { req });
            // An owner never waits.
            if admitted {
                admit(st, member).await;
            } else {
                st.hub.broadcast_member(member);
            }
            // An owner manages channels: it sees everything from now on.
            view(st).await;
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
            if let Some(out) = st.voice.leave(&s.user_id) {
                voice_left(st, &s.user_id, &out).await;
            }
            // The store dropped the leaver's blocks and those against it.
            st.voice.forget_blocks(&s.user_id);
            st.hub.member_left(&s.user_id, s.conn_id);
            view(st).await;
            Flow::Close
        }
        Err(e) => {
            s.fail(req, e);
            Flow::Continue
        }
    }
}

// ----------------------------------------------------------------- voice
//
// Every change of voice membership, mode or secret and the events it causes
// happen under `st.mutate`, so each client sees them in the order they took
// effect (a `VoicePeerLeft` never overtakes the `VoiceJoined` that listed
// the peer, a rotated secret never overtakes the join that carried the
// previous one). `VoiceKeys` and `VoiceKeyRequest` only relay and take no
// global lock.

// ------------------------------------------------------------ visibility
//
// Who sees what is answered by `Visibility` and by nothing else. `view`
// hands out the one that is in force; `resync` tells the members when it
// changed; `tell_voice_state` is the only sender of `VoiceState`.

/// The visibility in force. Caller holds `st.mutate`.
///
/// Read from the database every time, so it cannot be stale. If it is not
/// what the members were last told (a command of this very moment changed
/// an access, a role, a member or the tree), they are told the difference
/// first ([`resync`]). So whoever asks for the view may address events
/// with it: every recipient knows the channel by then.
///
/// If the database cannot be read, the empty view comes back: nobody sees
/// anything, so nothing is sent rather than sent too far.
async fn view(st: &AppState) -> Arc<Visibility> {
    let fresh = match store_call(st, |c| store::visibility(c)).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("reading who sees what: {e}");
            return Arc::default();
        }
    };
    let old = st.view.lock().unwrap().clone();
    if *old == fresh {
        return old;
    }
    let new = Arc::new(fresh);
    *st.view.lock().unwrap() = new.clone();
    resync(st, &old, &new);
    tell_start_channels(st, &old, &new).await;
    new
}

/// The members saw `old` and see `new` from now on. Caller holds `st.mutate`.
///
/// 1. Nobody stays in a voice channel it no longer sees: its session ends
///    with `no-access`.
/// 2. The whisper lists and command circles drop channels their sender no
///    longer sees.
/// 3. Every connected member gets the difference of its own tree
///    ([`view::shift`]): what is hidden now as a deletion, what is shown
///    now as an upsert, and for a channel that appeared who is in voice
///    there. This is the ONLY place `CategoryUpserted`, `CategoryDeleted`,
///    `ChannelUpserted` and `ChannelDeleted` are sent from.
/// 4. Who sees a restricted channel and saw it before is told when the
///    set of members with access changed ([`view::viewer_changes`]). This
///    is the ONLY place `ViewersChanged` is sent from.
fn resync(st: &AppState, old: &Visibility, new: &Arc<Visibility>) {
    for state in st.voice.states() {
        if new.sees_channel(&state.user_id, &state.channel_id) {
            continue;
        }
        let Some(out) = st.voice.leave(&state.user_id) else { continue };
        tracing::debug!(user = %state.user_id, channel = %out.channel_id, "voice end: {ENDED_NO_ACCESS}");
        st.hub.send_to(&state.user_id, ServerMsg::VoiceEnded { reason: ENDED_NO_ACCESS.into() });
        for u in &out.remaining {
            st.hub.send_to(u, ServerMsg::VoicePeerLeft { user_id: state.user_id.clone() });
        }
        // Who saw the member there and still sees the channel. Who lost
        // sight of the channel hears of its "deletion" below; who gained
        // it never heard of this member being in it.
        let after = new.viewers_of_channel(&out.channel_id);
        let mut told: Vec<Id> = old.viewers_of_channel(&out.channel_id).into_iter().filter(|u| after.contains(u)).collect();
        told.push(state.user_id.clone());
        st.hub.send_to_many(&told, &ServerMsg::VoiceState { user_id: state.user_id.clone(), state: None });
        send_targets(st, out.targets);
    }
    send_targets(st, st.voice.set_view(new.clone()));
    let in_voice = st.voice.states();
    for user in st.hub.attached() {
        // Someone the old view did not know has no "before": it registered
        // a moment ago and reads its snapshot after this (see `session`).
        if !old.knows(&user) || !new.knows(&user) {
            continue;
        }
        let shift = view::shift(old, new, &user);
        for msg in shift.msgs {
            st.hub.send_to(&user, msg);
        }
        for state in in_voice.iter().filter(|v| shift.appeared.contains(&v.channel_id)) {
            st.hub.send_to(&user, ServerMsg::VoiceState { user_id: state.user_id.clone(), state: Some(state.clone()) });
        }
    }
    // After the tree: every member told here knows the channel as it is now.
    for (channel_id, stayed) in view::viewer_changes(old, new) {
        st.hub.send_to_many(&stayed, &ServerMsg::ViewersChanged { channel_id });
    }
}

/// The ONLY sender of `VoiceState` besides [`resync`]. `state`: where the
/// member is now, told to who sees that channel. `left`: the channel it
/// was in before; who saw it there and does not see where it is now is
/// told `None`. So to a member that does not see a channel, whoever is in
/// it is not in voice, and nothing is ever said about a member to someone
/// who did not see it in voice before. Caller holds `st.mutate`.
///
/// The member itself always hears of its own state (it may be on its way
/// out of the server and in no view any more).
fn tell_voice_state(st: &AppState, view: &Visibility, user_id: &str, left: Option<&str>, state: Option<VoiceStateInfo>) {
    let me = user_id.to_string();
    let mut now = state.as_ref().map(|s| view.viewers_of_channel(&s.channel_id)).unwrap_or_default();
    if state.is_some() {
        if !now.contains(&me) {
            now.push(me.clone());
        }
        st.hub.send_to_many(&now, &ServerMsg::VoiceState { user_id: me.clone(), state });
    }
    if let Some(left) = left {
        let mut gone: Vec<Id> = view.viewers_of_channel(left).into_iter().filter(|u| !now.contains(u)).collect();
        if !now.contains(&me) && !gone.contains(&me) {
            gone.push(me.clone());
        }
        st.hub.send_to_many(&gone, &ServerMsg::VoiceState { user_id: me, state: None });
    }
}

/// Tells the others that `user_id` left voice: `VoicePeerLeft` to the
/// channel, `VoiceState{None}` to who saw it there. Caller holds `st.mutate`.
async fn voice_left(st: &AppState, user_id: &str, out: &LeaveOutcome) {
    for u in &out.remaining {
        st.hub.send_to(u, ServerMsg::VoicePeerLeft { user_id: user_id.to_string() });
    }
    tell_voice_state(st, &*view(st).await, user_id, Some(&out.channel_id), None);
    for (to, msg) in &out.targets.msgs {
        st.hub.send_to(to, msg.clone());
    }
}

/// Sends what a voice change did to the whisper targets: to each sender its
/// changed recipients, to each recipient its changed sources. Caller holds
/// `st.mutate`, and calls this after the events of the change itself, so
/// nobody hears of a session before the event that brought it.
fn send_targets(st: &AppState, news: TargetNews) {
    for (to, msg) in news.msgs {
        st.hub.send_to(&to, msg);
    }
}

/// The server took `users` out of voice together (their room is gone, so
/// there is nobody left to send `VoicePeerLeft` to): `VoiceEnded` to each,
/// `VoiceState{None}` to who saw them there. `seen`: the view in which
/// the channel still exists. Caller holds `st.mutate`.
fn voice_ended(st: &AppState, seen: &Visibility, channel_id: &str, users: Vec<String>, reason: &str) {
    for user_id in users {
        tracing::debug!(user = %user_id, channel = %channel_id, "voice end: {reason}");
        st.hub.send_to(&user_id, ServerMsg::VoiceEnded { reason: reason.into() });
        tell_voice_state(st, seen, &user_id, Some(channel_id), None);
    }
}

/// Sends what a secret renewal produced. Caller holds `st.mutate`.
async fn send_renewal(st: &AppState, channel_id: &str, renewal: Renewal) {
    match renewal {
        Renewal::Secret { secret, occupants } => {
            for u in &occupants {
                st.hub.send_to(u, ServerMsg::VoiceSecret { secret: secret.clone() });
            }
        }
        Renewal::Reset { removed, targets } => {
            voice_ended(st, &*view(st).await, channel_id, removed, ENDED_RESET);
            send_targets(st, targets);
        }
    }
}

/// The socket ended: its voice session ends too, unless the connection was
/// superseded or the user left the server (those paths ended it already, and
/// the user's voice may belong to a successor by now).
async fn end_voice_on_close(st: &AppState, user_id: &str, conn_id: ConnId) {
    // Only this connection's task can put it into voice, and it is done.
    if st.voice.channel_of(user_id).is_none() {
        return;
    }
    let _order = st.mutate.lock().await;
    if st.hub.is_current(user_id, conn_id) {
        if let Some(out) = st.voice.leave(user_id) {
            tracing::debug!(user = %user_id, channel = %out.channel_id, "voice end: connection closed");
            voice_left(st, user_id, &out).await;
        }
    }
}

/// The voice rights (`SPEAK`, `WHISPER_CHANNEL`, `CHANNEL_COMMANDER`) are
/// read at join; afterwards whenever the user's `MemberUpserted` is
/// broadcast (the user's roles may have changed). A commander status the
/// user took itself ends with its right, and everyone is told. Caller holds
/// `st.mutate`.
async fn refresh_voice_perms(st: &AppState, user_id: &str) {
    if st.voice.channel_of(user_id).is_none() {
        return;
    }
    let uid = user_id.to_string();
    if let Ok(perms) = store_call(st, move |c| store::perms_of(c, &uid)).await {
        let out = st.voice.set_perms(user_id, Perms::from_bits(perms));
        if out.lost_commander {
            if let Some(state) = st.voice.state(user_id) {
                tell_voice_state(st, &*view(st).await, user_id, None, Some(state));
            }
        }
        send_targets(st, out.targets);
    }
}

async fn voice_join(st: &AppState, s: &Session, req: u32, channel_id: String, sid: &str, kem_pub: String, kem_sig: String) {
    let kem = B64.decode(&kem_pub).ok().filter(|k| k.len() == KEM_PUB_LEN);
    let (Some(sid), Some(kem)) = (parse_sid(sid), kem) else {
        s.reply(error(Some(req), ERR_INVALID, "malformed voice session"));
        return;
    };
    let _order = st.mutate.lock().await;
    let uid = s.user_id.clone();
    let got = store_call(st, move |c| {
        let perms = store::perms_of(c, &uid)?;
        let sign_pub = store::user_for_login(c, &uid)?.sign_pub;
        // A channel the member does not see is `not-found`, like one that
        // does not exist.
        Ok((perms, sign_pub, store::seen_channel(c, &uid, &channel_id)))
    })
    .await;
    let (perms, sign_pub, channel) = match got {
        Ok(v) => v,
        Err(StoreError::NotFound) => return s.reply(error(Some(req), ERR_FORBIDDEN, "not allowed")),
        Err(e) => return s.fail(req, e),
    };
    if perms & perm::JOIN == 0 {
        return s.reply(error(Some(req), ERR_FORBIDDEN, "not allowed"));
    }
    let channel = match channel {
        Ok(c) => c,
        Err(e) => return s.fail(req, e),
    };
    if channel.kind != ChannelKind::Voice {
        return s.reply(error(Some(req), ERR_INVALID, "not a voice channel"));
    }
    if !verify(&sign_pub, &kem_sig_payload(&channel.id, &sid, &kem), &kem_sig) {
        return s.reply(error(Some(req), ERR_BAD_KEM_SIGNATURE, "session key signature does not verify"));
    }
    // A superseded connection must not (re)enter voice: its successor's
    // cleanup may have run already.
    if !st.hub.is_current(&s.user_id, s.conn_id) {
        return s.reply(error(Some(req), ERR_INVALID, "connection superseded"));
    }
    let out = match st.voice.join(&s.user_id, &channel, Perms::from_bits(perms), sid, kem_pub, kem_sig, s.voice_out.clone()) {
        Ok(out) => out,
        Err(code) => return s.reply(error(Some(req), code, code)),
    };
    let mut left_channel = None;
    if let Some(left) = out.left {
        tracing::debug!(user = %s.user_id, channel = %left.channel_id, "voice end: switched channels");
        for u in &left.remaining {
            st.hub.send_to(u, ServerMsg::VoicePeerLeft { user_id: s.user_id.clone() });
        }
        // The old session leaves every target before the new one enters any.
        send_targets(st, left.targets);
        left_channel = Some(left.channel_id);
    }
    tracing::debug!(user = %s.user_id, channel = %channel.id, "voice join");
    let others: Vec<String> = out.peers.iter().map(|p| p.user_id.clone()).collect();
    s.reply(ServerMsg::VoiceJoined { req, channel_id: channel.id.clone(), session: out.session, peers: out.peers, secret: out.secret });
    // The channel list entry goes out before the peer announcement: a client
    // flags anyone its voice core knows but the list does not show, and the
    // other order made that flag flash on every ordinary join.
    // Read from the hub: a moderator's mute comes back with the member.
    let state = st.voice.state(&s.user_id).unwrap_or(VoiceStateInfo {
        user_id: s.user_id.clone(),
        channel_id: channel.id,
        muted: false,
        deafened: false,
        commander: false,
        server_muted: false,
    });
    // Who saw the member in its old channel and does not see the new one
    // hears that it left voice.
    tell_voice_state(st, &*view(st).await, &s.user_id, left_channel.as_deref(), Some(state));
    for u in &others {
        st.hub.send_to(u, ServerMsg::VoicePeerJoined { peer: out.me.clone() });
    }
    // After `VoiceJoined`: the joiner may be a recipient of someone's target.
    send_targets(st, out.targets);
}

/// `VoiceTargetSet`: rate-limited per connection, shape-checked before the
/// hub is touched, answered with the whole target.
async fn voice_target_set(st: &AppState, s: &mut Session, req: u32, slot: u8, channels: Vec<Id>, users: Vec<Id>) {
    if !s.target_sets.take(Instant::now()) {
        return s.reply(error(Some(req), ERR_LIMIT, "too many list changes, slow down"));
    }
    let id_ok = |id: &Id| !id.is_empty() && id.len() <= MAX_ID_LEN;
    if !is_list_slot(slot)
        || channels.len() > MAX_LIST_CHANNELS
        || users.len() > MAX_LIST_USERS
        || !channels.iter().all(id_ok)
        || !users.iter().all(id_ok)
    {
        return s.reply(error(Some(req), ERR_INVALID, "malformed whisper list"));
    }
    let _order = st.mutate.lock().await;
    match st.voice.set_list(&s.user_id, slot, ListSpec { channels, users }) {
        Ok(set) => {
            s.reply(ServerMsg::VoiceTarget { req: Some(req), slot, members: set.members, dropped: set.dropped });
            send_targets(st, set.news);
        }
        Err(code) => s.reply(error(Some(req), code, code)),
    }
}

/// `VoiceCommander`: one's own id takes or gives up the status of one's
/// channel; another id appoints or removes and needs `MANAGE_COMMANDERS`.
async fn voice_commander(st: &AppState, s: &Session, req: u32, user_id: Id, on: bool) {
    let _order = st.mutate.lock().await;
    if user_id != s.user_id && !s.allowed(st, req, perm::MANAGE_COMMANDERS).await {
        return;
    }
    let seen = view(st).await;
    // Someone in a channel the actor does not see is not in voice to it.
    if user_id != s.user_id && !st.voice.channel_of(&user_id).is_some_and(|ch| seen.sees_channel(&s.user_id, &ch)) {
        return s.reply(error(Some(req), ERR_NOT_IN_VOICE, "not in voice"));
    }
    let change = match st.voice.set_commander(&s.user_id, &user_id, on) {
        Ok(change) => change,
        Err(CommanderError::NotInVoice) => return s.reply(error(Some(req), ERR_NOT_IN_VOICE, "not in voice")),
        Err(CommanderError::Taken) => return s.reply(error(Some(req), ERR_COMMANDER_TAKEN, "the channel has a commander")),
        Err(CommanderError::Forbidden) => return s.reply(error(Some(req), ERR_FORBIDDEN, "not allowed")),
    };
    s.reply(ServerMsg::Ok { req });
    // Who lost it first: nobody ever sees two commanders in one channel.
    for u in change.lost.iter().chain(change.gained.iter()) {
        if let Some(state) = st.voice.state(u) {
            tell_voice_state(st, &seen, u, None, Some(state));
        }
    }
    send_targets(st, change.targets);
}

/// `SetWhisperBlock`: stored, applied to the running targets, answered to
/// the blocker only. The blocked member is not told; its target just no
/// longer lists the blocker.
async fn set_whisper_block(st: &AppState, s: &Session, req: u32, user_id: Id, on: bool) {
    let _order = st.mutate.lock().await;
    let (me, other) = (s.user_id.clone(), user_id.clone());
    match store_call(st, move |c| store::set_whisper_block(c, &me, &other, on)).await {
        Ok(()) => {
            let news = st.voice.set_block(&s.user_id, &user_id, on);
            s.reply(ServerMsg::WhisperBlock { req, user_id, on });
            send_targets(st, news);
        }
        Err(e) => s.fail(req, e),
    }
}

/// At most this many entries per `VoiceKeys` message.
pub const MAX_VOICE_KEYS: usize = 24;
const SIG_LEN: usize = 64;

/// Standard base64 of exactly `len` bytes (length checked before decoding).
/// A message whose links the server looks up.
pub(crate) struct PreviewJob {
    pub channel_id: Id,
    pub message_id: Id,
    /// `extract_links` of the text the job was made for.
    pub urls: Vec<String>,
}

/// Queues the links of `m` for a preview, if the server makes previews and
/// the text has any.
fn queue_previews(st: &AppState, m: &TextMessage) {
    let (Some(tx), Some(text)) = (&st.previews, &m.text) else { return };
    let urls = singularity_protocol::extract_links(text);
    if !urls.is_empty() {
        let _ = tx.send(PreviewJob { channel_id: m.channel_id.clone(), message_id: m.id.clone(), urls });
    }
}

/// Takes the queued jobs until shutdown; each runs on its own, so a slow
/// page delays nobody else.
pub(crate) async fn preview_loop(st: Arc<AppState>, mut rx: mpsc::UnboundedReceiver<PreviewJob>, fetcher: Arc<crate::preview::Fetcher>) {
    let mut stop = st.shutdown.clone();
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            job = rx.recv() => match job {
                Some(job) => {
                    tokio::spawn(run_preview(st.clone(), fetcher.clone(), job));
                }
                None => break,
            },
        }
    }
}

/// Fetches the previews of one message, stores them and tells everyone
/// that may read the channel. The message went out long before: this only
/// ever adds to it.
async fn run_preview(st: Arc<AppState>, fetcher: Arc<crate::preview::Fetcher>, job: PreviewJob) {
    let mut found = Vec::new();
    for url in &job.urls {
        let Some(f) = fetcher.preview(url).await else { continue };
        let image = match f.image {
            None => None,
            Some((bytes, kind)) => {
                let id = store::new_id();
                let used = st.db.call(|c| Ok(store::files_total(c)?)).await.unwrap_or(u64::MAX);
                let fits = used.saturating_add(bytes.len() as u64) <= st.files.max_total;
                if fits && st.files.write(&id, &bytes).await.is_ok() {
                    Some((id, bytes.len() as u64, kind.to_string()))
                } else {
                    None
                }
            }
        };
        found.push(store::NewPreview { url: url.clone(), site: f.site, title: f.title, description: f.description, image });
    }
    if found.is_empty() {
        return;
    }
    let _order = st.mutate.lock().await;
    let PreviewJob { channel_id, message_id, urls } = job;
    let stored = store_call(&st, move |c| {
        let m = store::set_previews(c, &channel_id, &message_id, &urls, found, unix_now())?;
        let readers = store::text_readers(c, &m.channel_id)?;
        Ok((m, readers))
    })
    .await;
    match stored {
        Ok((message, readers)) => {
            st.hub.send_to_many(&readers, &ServerMsg::MsgChanged { message });
        }
        // Edited or deleted meanwhile: the pictures written above have no row.
        Err(_) => st.files.sweep_now.notify_one(),
    }
}

/// `MsgSearch`: the messages I may read that contain the query. Counts
/// against the text rate (a search reads a lot).
async fn msg_search(st: &AppState, s: &mut Session, req: u32, query: String, channel_id: Option<Id>) {
    if !s.texts.take(Instant::now()) {
        return s.reply(error(Some(req), ERR_LIMIT, "too many searches, slow down"));
    }
    if query.len() > 1024 || channel_id.as_ref().is_some_and(|c| c.is_empty() || c.len() > MAX_ID_LEN) {
        return s.reply(error(Some(req), ERR_INVALID, "malformed search"));
    }
    let user = s.user_id.clone();
    let found = store_call(st, move |c| store::search(c, &user, &query, channel_id.as_deref(), singularity_protocol::MAX_SEARCH_RESULTS, store::SEARCH_SCAN)).await;
    match found {
        Ok((messages, more)) => s.reply(ServerMsg::MsgFound { req, messages, more }),
        Err(e) => s.fail(req, e),
    }
}

/// A text message into a text channel or a voice channel's chat. The
/// sender gets `MsgSent`, every other member that may read the channel
/// `MsgPosted`. Under `mutate`, so everyone sees messages in the order of
/// their sequence numbers.
///
/// A member the message mentions gets `Mentioned` behind its `MsgPosted`.
/// A mention of a role or of everyone counts only within the sender's
/// rate ([`BroadLimit`]); the store checks the right.
#[allow(clippy::too_many_arguments)]
async fn msg_send(
    st: &AppState,
    s: &mut Session,
    req: u32,
    channel_id: Id,
    nonce: String,
    text: String,
    reply_to: Option<Id>,
    files: Vec<Id>,
    gif: Option<singularity_protocol::GifRef>,
) {
    // A GIF reference only on a server that offers the search, and only a valid one.
    if gif.as_ref().is_some_and(|g| st.gif_key.is_none() || !singularity_protocol::gif_ok(g)) {
        return s.reply(error(Some(req), ERR_INVALID, "no such GIF"));
    }
    if !s.texts.take(Instant::now()) {
        return s.reply(error(Some(req), ERR_LIMIT, "too many messages, slow down"));
    }
    let id_ok = |id: &Id| !id.is_empty() && id.len() <= MAX_ID_LEN;
    if !id_ok(&channel_id) || reply_to.as_ref().is_some_and(|r| !id_ok(r)) || files.len() > singularity_protocol::MAX_MESSAGE_FILES || !files.iter().all(id_ok) {
        return s.reply(error(Some(req), ERR_INVALID, "malformed id"));
    }
    let _order = st.mutate.lock().await;
    let author = s.user_id.clone();
    // The limit is asked only for a text that mentions a role or everyone.
    let tokens = singularity_protocol::mentions_in(&text);
    let broad_allowed = (!tokens.everyone && tokens.roles.is_empty()) || st.broad.ready(&s.user_id, Instant::now());
    let stored = store_call(st, move |c| {
        let p = store::post_message_with(c, &author, &channel_id, &nonce, &text, reply_to.as_deref(), &files, gif.as_ref(), broad_allowed, unix_now_ms())?;
        // A repeated nonce answers the sender only: the others have it.
        let readers = if p.new { store::text_readers(c, &p.message.channel_id)? } else { Vec::new() };
        let mut mentioned = Vec::with_capacity(p.mentioned.len());
        for (user, broad) in p.mentioned {
            let head = store::mention_head(c, &user, &p.message.channel_id)?;
            mentioned.push((user, broad, head));
        }
        Ok((p.message, p.new, readers, mentioned))
    })
    .await;
    match stored {
        Ok((message, new, readers, mentioned)) => {
            if new && !message.mentions.is_empty() {
                st.broad.spend(&s.user_id, Instant::now());
            }
            s.reply(ServerMsg::MsgSent { req, message: message.clone() });
            let others: Vec<Id> = readers.iter().filter(|u| **u != s.user_id).cloned().collect();
            st.hub.send_to_many(&others, &ServerMsg::MsgPosted { message: message.clone() });
            // Each of them reads the channel, so it got the message just now.
            for (user, broad, head) in mentioned {
                st.hub.send_to(&user, ServerMsg::Mentioned { channel_id: message.channel_id.clone(), id: message.id.clone(), seq: message.seq, author: message.author.clone(), broad, head });
            }
            // A repeated nonce has no readers: its previews exist or are on their way.
            if !readers.is_empty() {
                queue_previews(st, &message);
            }
        }
        Err(e) => s.fail(req, e),
    }
}

/// `MsgEdit` (`text: Some`) and `MsgDelete` (`None`): answered with `Ok`,
/// and announced as `MsgChanged` to everyone that may read the channel,
/// the actor included. A reader whose unread mention went with the change
/// hears `MentionsChanged`.
async fn msg_change(st: &AppState, s: &mut Session, req: u32, channel_id: Id, id: Id, text: Option<String>) {
    if text.is_some() && !s.texts.take(Instant::now()) {
        return s.reply(error(Some(req), ERR_LIMIT, "too many messages, slow down"));
    }
    let id_ok = |id: &Id| !id.is_empty() && id.len() <= MAX_ID_LEN;
    if !id_ok(&channel_id) || !id_ok(&id) {
        return s.reply(error(Some(req), ERR_INVALID, "malformed id"));
    }
    let _order = st.mutate.lock().await;
    let user = s.user_id.clone();
    let changed = store_call(st, move |c| {
        let done = match text {
            Some(text) => store::edit_message_told(c, &user, &channel_id, &id, &text, unix_now_ms())?,
            None => store::delete_message_told(c, &user, &channel_id, &id, unix_now_ms())?,
        };
        let readers = store::text_readers(c, &done.message.channel_id)?;
        // Only to who reads the channel now: someone that lost sight of
        // it since is told nothing about it.
        let mut heads = Vec::new();
        for user in done.unmentioned.iter().filter(|u| readers.contains(u)) {
            heads.push((user.clone(), store::mention_head(c, user, &done.message.channel_id)?));
        }
        Ok((done.message, readers, heads))
    })
    .await;
    match changed {
        Ok((message, readers, heads)) => {
            s.reply(ServerMsg::Ok { req });
            st.hub.send_to_many(&readers, &ServerMsg::MsgChanged { message: message.clone() });
            for (user, head) in heads {
                st.hub.send_to(&user, ServerMsg::MentionsChanged { head });
            }
            // A deleted message's files, and an edited one's preview
            // pictures, leave the disk now, not in a minute.
            st.files.sweep_now.notify_one();
            queue_previews(st, &message);
        }
        Err(e) => s.fail(req, e),
    }
}

/// `MentionsRead`: I have read the channel up to `upto`. Answered with
/// `Ok` and then `MentionsChanged` with what is left. Under `mutate`, so
/// the answer cannot overtake the `Mentioned` of a message of this moment.
async fn mentions_read(st: &AppState, s: &Session, req: u32, channel_id: Id, upto: u64) {
    if !id_ok(&channel_id) {
        return s.reply(error(Some(req), ERR_INVALID, "malformed channel id"));
    }
    let _order = st.mutate.lock().await;
    let user = s.user_id.clone();
    match store_call(st, move |c| store::mentions_read(c, &user, &channel_id, upto)).await {
        Ok(head) => {
            s.reply(ServerMsg::Ok { req });
            s.reply(ServerMsg::MentionsChanged { head });
        }
        Err(e) => s.fail(req, e),
    }
}

/// `MsgReact`: my reaction to a message, added or taken back. Answered
/// with `Ok`; if something changed, everyone that may read the channel
/// (the actor included) hears `MsgReaction`. Counts against the text rate.
async fn msg_react(st: &AppState, s: &mut Session, req: u32, channel_id: Id, id: Id, emoji: String, on: bool) {
    if !s.texts.take(Instant::now()) {
        return s.reply(error(Some(req), ERR_LIMIT, "too many reactions, slow down"));
    }
    if !id_ok(&channel_id) || !id_ok(&id) || emoji.is_empty() || emoji.len() > singularity_protocol::REACTION_MAX_BYTES {
        return s.reply(error(Some(req), ERR_INVALID, "malformed reaction"));
    }
    let _order = st.mutate.lock().await;
    let (user, channel, message, what) = (s.user_id.clone(), channel_id.clone(), id.clone(), emoji.clone());
    let done = store_call(st, move |c| {
        let changed = store::react(c, &user, &channel, &message, &what, on, unix_now_ms())?;
        // Nothing changed (the same reaction twice): nobody is told.
        if changed { store::text_readers(c, &channel) } else { Ok(Vec::new()) }
    })
    .await;
    match done {
        Ok(readers) => {
            s.reply(ServerMsg::Ok { req });
            st.hub.send_to_many(&readers, &ServerMsg::MsgReaction { channel_id, id, emoji, user_id: s.user_id.clone(), on });
        }
        Err(e) => s.fail(req, e),
    }
}

/// `MsgReactionRemove`: a moderator takes the reactions `emoji` of members
/// below it off a message. Right and rank are checked by the store, in the
/// transaction. Answered with `Ok`; one `MsgReaction` per removed reaction
/// to everyone that may read the channel.
async fn msg_reaction_remove(st: &AppState, s: &Session, req: u32, channel_id: Id, id: Id, emoji: String) {
    if !id_ok(&channel_id) || !id_ok(&id) || emoji.is_empty() || emoji.len() > singularity_protocol::REACTION_MAX_BYTES {
        return s.reply(error(Some(req), ERR_INVALID, "malformed reaction"));
    }
    let _order = st.mutate.lock().await;
    let (actor, channel, message, what) = (s.user_id.clone(), channel_id.clone(), id.clone(), emoji.clone());
    let done = store_call(st, move |c| {
        let removed = store::remove_reaction(c, &actor, &channel, &message, &what, unix_now_ms())?;
        let readers = if removed.is_empty() { Vec::new() } else { store::text_readers(c, &channel)? };
        Ok((removed, readers))
    })
    .await;
    match done {
        Ok((removed, readers)) => {
            s.reply(ServerMsg::Ok { req });
            for user_id in removed {
                st.hub.send_to_many(&readers, &ServerMsg::MsgReaction { channel_id: channel_id.clone(), id: id.clone(), emoji: emoji.clone(), user_id, on: false });
            }
        }
        Err(e) => s.fail(req, e),
    }
}

/// `FileBegin`: announces an upload and answers with the ticket for it.
/// Counts against the text rate, so tickets cannot be minted in bulk.
async fn file_begin(st: &AppState, s: &mut Session, req: u32, channel_id: Id, name: String, size: u64) {
    if !s.texts.take(Instant::now()) {
        return s.reply(error(Some(req), ERR_LIMIT, "too many uploads, slow down"));
    }
    if channel_id.is_empty() || channel_id.len() > MAX_ID_LEN || name.len() > 1024 {
        return s.reply(error(Some(req), ERR_INVALID, "malformed upload"));
    }
    let (user, max_file, max_total) = (s.user_id.clone(), st.files.max_file, st.files.max_total);
    match store_call(st, move |c| store::file_begin(c, &user, &channel_id, &name, size, max_file, max_total, unix_now())).await {
        Ok(file_id) => {
            let token = st.files.mint(crate::files::Ticket::Up { file_id: file_id.clone(), size }, Instant::now());
            s.reply(ServerMsg::FileTicket { req, file_id, token });
        }
        Err(e) => s.fail(req, e),
    }
}

/// `FileGet`: a ticket to read one file of a message, for a member that
/// may read the channel.
async fn file_get(st: &AppState, s: &Session, req: u32, channel_id: Id, file_id: Id) {
    let id_ok = |id: &Id| !id.is_empty() && id.len() <= MAX_ID_LEN;
    if !id_ok(&channel_id) || !id_ok(&file_id) {
        return s.reply(error(Some(req), ERR_INVALID, "malformed id"));
    }
    let (user, fid) = (s.user_id.clone(), file_id.clone());
    match store_call(st, move |c| store::file_for_download(c, &user, &channel_id, &fid)).await {
        Ok(()) => {
            let token = st.files.mint(crate::files::Ticket::Down { file_id: file_id.clone() }, Instant::now());
            s.reply(ServerMsg::FileTicket { req, file_id, token });
        }
        Err(e) => s.fail(req, e),
    }
}

/// One page of a channel's history, newest first in time, ascending in the
/// answer.
async fn msg_history(st: &AppState, s: &Session, req: u32, channel_id: Id, before: Option<u64>, limit: u32) {
    if channel_id.is_empty() || channel_id.len() > MAX_ID_LEN {
        return s.reply(error(Some(req), ERR_INVALID, "malformed channel id"));
    }
    let (user, ch) = (s.user_id.clone(), channel_id.clone());
    match store_call(st, move |c| store::history(c, &user, &ch, before, page_limit(limit))).await {
        Ok((messages, more)) => s.reply(ServerMsg::MsgPage { req, channel_id, messages, more }),
        Err(e) => s.fail(req, e),
    }
}

fn plausible_b64(s: &str, len: usize) -> bool {
    s.len() == len.div_ceil(3) * 4 && B64.decode(s).is_ok_and(|v| v.len() == len)
}

/// Relays sender keys inside an E2E channel. The entries are checked for
/// shape only, and each recipient may appear once (bounding what a member
/// can push through the server); their content is the clients' business.
/// No DB, no global lock.
fn voice_keys(st: &AppState, s: &Session, req: u32, keys: Vec<VoiceKeyOut>) {
    let mut seen = std::collections::HashSet::new();
    let shaped = keys.len() <= MAX_VOICE_KEYS
        && keys.iter().all(|k| k.slot <= TARGET_COMMAND && seen.insert((k.to.as_str(), k.slot)))
        && keys.iter().all(|k| {
            plausible_b64(&k.wrapped, WRAPPED_KEY_LEN)
                && plausible_b64(&k.sig, SIG_LEN)
                && k.kem.as_deref().is_none_or(|kem| plausible_b64(kem, KEM_CT_LEN))
        });
    if !shaped {
        return s.reply(error(Some(req), ERR_INVALID, "malformed voice keys"));
    }
    let targets: Vec<&str> = keys.iter().map(|k| k.to.as_str()).collect();
    let Some((e2e, here)) = st.voice.peers_among(&s.user_id, &targets) else {
        return s.reply(error(Some(req), ERR_INVALID, "not in voice"));
    };
    // Channel keys exist in an end-to-end channel only. Whisper keys do not
    // depend on the channel's mode.
    if !e2e && keys.iter().any(|k| k.slot == TARGET_CHANNEL) {
        return s.reply(error(Some(req), ERR_INVALID, "not in an end-to-end voice channel"));
    }
    s.reply(ServerMsg::Ok { req });
    for (k, here) in keys.into_iter().zip(here) {
        // Slot 0: to someone in my channel. A whisper slot: only to someone
        // in that target of mine at this moment (slot 9 exists only for a
        // commander). An entry for anyone else is dropped silently.
        let entitled = if k.slot == TARGET_CHANNEL { here } else { st.voice.in_target(&s.user_id, k.slot, &k.to) };
        if entitled {
            let VoiceKeyOut { to, slot, epoch, kem, wrapped, sig } = k;
            st.hub.send_to(&to, ServerMsg::VoiceKey { from: s.user_id.clone(), slot, epoch, kem, wrapped, sig });
        }
    }
}

/// Permission already checked; under `mutate`. Switching to the mode the
/// channel already has is a no-op (`Ok`, no events).
///
/// The right to switch the mode does not come with the right to manage
/// channels, so its holder may not see the channel: `not-found` then.
async fn set_voice_encryption(st: &AppState, s: &Session, req: u32, channel_id: String, on: bool) {
    let (id, me) = (channel_id.clone(), s.user_id.clone());
    let switched = store_call(st, move |c| {
        let was = store::seen_channel(c, &me, &id)?.e2e;
        Ok((was, store::set_channel_e2e(c, &id, on)?))
    })
    .await;
    match switched {
        Ok((was, _)) if was == on => return s.reply(ServerMsg::Ok { req }),
        Ok((_, _)) => {}
        Err(e) => return s.fail(req, e),
    };
    s.reply(ServerMsg::Ok { req });
    // Read before the renewal: a reset empties the room.
    let occupants = st.voice.occupant_ids(&channel_id);
    let renewal = st.voice.mode_changed(&channel_id, on);
    // Occupants hear who switched first: `ChannelUpserted` carries no name, and
    // the client applies the mode at whichever of the two arrives first.
    let changed = ServerMsg::VoiceModeChanged { channel_id: channel_id.clone(), e2e: on, by: s.user_id.clone() };
    for u in &occupants {
        st.hub.send_to(u, changed.clone());
    }
    // The channel with its new mode, to who sees it.
    view(st).await;
    if let Some(renewal) = renewal {
        send_renewal(st, &channel_id, renewal).await;
    }
}

// ------------------------------------------------------------- admission

/// How often waiting members who waited too long, and old proofs of
/// consent, are cleared away.
pub const ONBOARDING_SWEEP_EVERY: Duration = Duration::from_secs(10 * 60);
/// How often the deadline of the rules is looked at: a member waits at
/// most this long past it.
pub const RULES_CLOCK_EVERY: Duration = Duration::from_secs(60);

/// Runs [`rules_clock`] at start and every [`RULES_CLOCK_EVERY`], and
/// [`onboarding_sweep`] at start and every [`ONBOARDING_SWEEP_EVERY`],
/// until shutdown.
pub(crate) async fn onboarding_loop(st: Arc<AppState>) {
    let mut stop = st.shutdown.clone();
    let mut swept: Option<tokio::time::Instant> = None;
    loop {
        rules_clock(&st, unix_now()).await;
        if swept.is_none_or(|t| t.elapsed() >= ONBOARDING_SWEEP_EVERY) {
            onboarding_sweep(&st, unix_now()).await;
            swept = Some(tokio::time::Instant::now());
        }
        tokio::select! {
            // Shutdown, or the sender is gone: either way this is over.
            _ = stop.changed() => break,
            _ = tokio::time::sleep(RULES_CLOCK_EVERY) => {}
        }
    }
}

/// The clock of the rules' deadline at time `now` (seconds): [`enforce`]
/// under `st.mutate`.
pub(crate) async fn rules_clock(st: &AppState, now: i64) {
    let _order = st.mutate.lock().await;
    enforce(st, now).await;
}

/// Carries out a deadline of the rules that is reached
/// ([`store::enforce_rules`]). Caller holds `st.mutate`.
///
/// For every member that starts to wait, in this order: its voice session
/// ends with `rules` (before the view changes, or [`resync`] would end it
/// with `no-access`); the hub holds its connection back like a newcomer's
/// (nothing meant for others reaches it any more); the view is brought up
/// to date once, without it; it gets its bare snapshot, which takes the
/// place of everything it knew; and everyone hears it with `pending`.
async fn enforce(st: &AppState, now: i64) {
    let started = match store_call(st, move |c| store::enforce_rules(c, now)).await {
        Ok(started) => started,
        Err(e) => return tracing::warn!("carrying out the deadline of the rules: {e}"),
    };
    if started.is_empty() {
        return;
    }
    tracing::info!("{} members wait for their consent to the rules", started.len());
    let mut left = Vec::new();
    for user in &started {
        if let Some(out) = st.voice.leave(user) {
            tracing::debug!(user = %user, channel = %out.channel_id, "voice end: {ENDED_RULES}");
            st.hub.send_to(user, ServerMsg::VoiceEnded { reason: ENDED_RULES.into() });
            left.push((user.clone(), out));
        }
    }
    for user in &started {
        st.hub.set_pending(user, true);
    }
    view(st).await;
    for (user, out) in &left {
        voice_left(st, user, out).await;
    }
    for user in started {
        let (hub, x, uid) = (st.hub.clone(), Extras::of(st), user.clone());
        let read = st.db.call(move |c| Ok(read_snapshot(c, &hub, &x, &uid, false)?.map(|s| (s, store::member(c, &uid)))))
            .await;
        match read {
            Ok(Some((snapshot, Ok(member)))) => {
                st.hub.send_to(&user, ServerMsg::Snapshot { snapshot });
                st.hub.broadcast_member(member);
            }
            // Gone in the meantime: its departure is told by whoever made it.
            Ok(None) => {}
            Ok(Some((_, Err(e)))) => tracing::warn!(user = %user, "the member that starts to wait: {e}"),
            Err(e) => tracing::warn!(user = %user, "snapshot of the member that starts to wait: {e:#}"),
        }
    }
}

/// One round of the clean-up at time `now` (seconds): every member that
/// waited for its admission for the set days is removed like a kick (its
/// socket gets `kicked` and closes, the others hear `MemberLeft`), and the
/// proof of consent of keys that left a year ago is deleted.
pub(crate) async fn onboarding_sweep(st: &AppState, now: i64) {
    let _order = st.mutate.lock().await;
    match store_call(st, move |c| store::sweep_pending(c, now)).await {
        Ok(gone) => {
            for user in &gone {
                tracing::info!(user = %user, "removed: waited too long for admission");
                // A waiting member is never in voice; its blocks go all the same.
                if let Some(out) = st.voice.leave(user) {
                    voice_left(st, user, &out).await;
                }
                st.voice.forget_blocks(user);
                st.hub.member_removed(user, ERR_KICKED, "waited too long for admission");
            }
            if !gone.is_empty() {
                view(st).await;
            }
        }
        Err(e) => tracing::warn!("clearing waiting members: {e}"),
    }
    match store_call(st, move |c| store::sweep_consents(c, now)).await {
        Ok(0) => {}
        Ok(n) => tracing::info!("deleted {n} proofs of consent older than a year after leaving"),
        Err(e) => tracing::warn!("clearing old consents: {e}"),
    }
}

/// Sends every standard-mode secret rotation that is due to the channel's
/// occupants. Under `mutate`, so a rotation cannot overtake a `VoiceJoined`
/// that carried the previous secret.
pub(crate) async fn rotate_secrets(st: &AppState) {
    // Cheap check first, so the global lock is only taken when needed. A
    // rotation that becomes due right after is caught on the next tick.
    if !st.voice.any_rotation_due(Instant::now()) {
        return;
    }
    let _order = st.mutate.lock().await;
    for (channel_id, renewal) in st.voice.rotate_due(Instant::now()) {
        send_renewal(st, &channel_id, renewal).await;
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
pub(crate) mod tests {
    use std::time::Duration;

    use base64::{engine::general_purpose::STANDARD as B64, Engine};
    use ed25519_dalek::{Signer, SigningKey};
    use singularity_protocol::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::{
        address_key, ban_address, client_ip, command_burst, Gate, GateGuard, CLOSE_LINGER, COMMANDS_PER_SEC, HANDSHAKE_TIMEOUT, IDLE_TIMEOUT, MAX_FRAME_BYTES, MAX_UNAUTH_CONNS,
        MAX_UNAUTH_CONNS_PER_IP,
    };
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
        // The next version and the previous one (a part-2 client): neither is humoured.
        for proto in [SINGULARITY_PROTOCOL_VERSION + 1, SINGULARITY_PROTOCOL_VERSION - 1] {
            let (run, _d) = spawn(None).await;
            let mut c = connect(&run).await;
            c.send(ClientMsg::Hello { proto }).await;
            assert_eq!(code(&c.next().await), ERR_PROTOCOL_MISMATCH);
            c.expect_closed().await;
        }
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
        let (run, _d) = spawn_with(Limits { handshake_timeout: Duration::from_millis(300), ..Limits::default() }).await;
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
        let (run, _d) = spawn_with(Limits { idle_timeout: Duration::from_millis(400), ..Limits::default() }).await;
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
    async fn a_start_mints_no_owner_code_and_keeps_a_fetched_one() {
        let dir = tempfile::tempdir().unwrap();
        let run = start(config(&dir, None)).await.unwrap();
        assert!(run.needs_owner, "fresh server has no owner");
        let (_c, ch) = hello(&run).await;
        assert!(!ch.has_owner);
        // The operator fetches a code, then the server restarts before it is
        // used: the code still works, the start did not replace it.
        let code = run.new_owner_code().await.unwrap();
        assert_eq!(code.len(), 14);
        let (a, a_id) = member(&run, "A").await;
        let sign = a.sign.clone();
        run.shutdown().await;
        let run = start(config(&dir, None)).await.unwrap();
        assert!(run.needs_owner);
        let (mut a, reply) = login(&run, &sign, &a_id).await;
        assert!(matches!(reply, ServerMsg::Welcome { .. }), "{reply:?}");
        let req = a.send(ClientMsg::ClaimOwner { code: code.clone() }).await;
        ok(&mut a, req).await;
        assert!(matches!(a.next().await, ServerMsg::MemberUpserted { .. }));
        // Once, and with an owner the next start asks for none.
        let req = a.send(ClientMsg::ClaimOwner { code }).await;
        assert!(matches!(a.next().await, ServerMsg::Error { req: r, .. } if r == Some(req)));
        run.shutdown().await;
        let run = start(config(&dir, None)).await.unwrap();
        assert!(!run.needs_owner);
        run.shutdown().await;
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
        let code = run.new_owner_code().await.unwrap();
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

    /// The next message is `OnboardingChanged`: its start channel.
    async fn start_told(c: &mut TestClient) -> Option<String> {
        match c.next().await {
            ServerMsg::OnboardingChanged { info } => info.start_channel,
            other => panic!("expected OnboardingChanged, got {other:?}"),
        }
    }

    async fn make_channel(o: &mut TestClient, m: &mut TestClient, cat: &str, kind: ChannelKind, name: &str) -> Channel {
        let req = o.send(ClientMsg::CreateChannel { category_id: cat.into(), kind, name: name.into(), access: Access::Inherit }).await;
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
    async fn a_connection_that_does_not_read_is_closed_and_the_others_go_on() {
        let (run, _d) = spawn_with(Limits { conn_queue_max: 4, ..Limits::default() }).await;
        let (mut o, _oid, mut m, mid) = owner_and_member(&run).await;
        // The member's writer stalls on its next message, as on a socket
        // whose peer has stopped reading. Only its own task has one to write.
        let (reached, go) = super::Hooks::arm(&run.hooks.before_event_send);
        m.send(ClientMsg::Ping).await;
        reached.await.unwrap();
        // More events than its queue holds. The owner gets every one of them.
        for n in 0..8 {
            let name = format!("Basis {n}");
            let req = o.send(ClientMsg::SetServerName { name: name.clone() }).await;
            ok(&mut o, req).await;
            assert_eq!(o.next().await, ServerMsg::ServerRenamed { name });
        }
        go.send(()).unwrap();
        // The member is closed with at most what was queued before the
        // overflow, and the others see it go offline.
        let mut got = 0;
        while m.next_opt().await.is_some() {
            got += 1;
        }
        assert!((1..=5).contains(&got), "the stalled message and at most a full queue, got {got}");
        assert_eq!(o.next().await, ServerMsg::Presence { user_id: mid.clone(), online: false });
        // The owner's connection is unharmed.
        let req = o.send(ClientMsg::Ping).await;
        assert_eq!(o.next().await, ServerMsg::Pong { req });
    }

    #[tokio::test]
    async fn claim_owner_grants_all_perms_and_is_broadcast() {
        let (run, _d) = spawn(None).await;
        let (mut a, a_id) = member(&run, "A").await;
        let (mut b, _) = member(&run, "B").await;
        assert!(matches!(a.next().await, ServerMsg::MemberUpserted { .. }));
        let code = run.new_owner_code().await.unwrap();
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
        let req = a.send(ClientMsg::ClaimOwner { code: run.new_owner_code().await.unwrap() }).await;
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
            ClientMsg::CreateChannel { category_id: cat.id.clone(), kind: ChannelKind::Text, name: "X".into(), access: Access::Inherit },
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
        // The first text channel is everyone's start channel.
        for c in [&mut o, &mut m] {
            assert_eq!(start_told(c).await, Some(hangar.id.clone()));
        }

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
        for c in [&mut o, &mut m] {
            assert_eq!(c.next().await, ServerMsg::ChannelDeleted { id: hangar.id.clone() });
            assert_eq!(start_told(c).await, None, "no text channel, no start channel");
        }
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
        for c in [&mut o, &mut m] {
            assert_eq!(start_told(c).await, Some(ch.id.clone()));
        }

        let long = "x".repeat(5000);
        let bidi = "evil\u{202E}name";
        let hostile = vec![
            ClientMsg::SetName { name: "   ".into() },
            ClientMsg::SetName { name: bidi.into() },
            ClientMsg::SetServerName { name: long.clone() },
            ClientMsg::CreateCategory { name: long.clone() },
            ClientMsg::CreateCategory { name: "tab\there".into() },
            ClientMsg::RenameCategory { id: cat.id.clone(), name: bidi.into() },
            ClientMsg::CreateChannel { category_id: cat.id.clone(), kind: ChannelKind::Voice, name: long, access: Access::Inherit },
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
        assert!(!run2.needs_owner, "an owner exists");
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

    // ------------------------------------------------------------------ voice

    fn new_sid() -> [u8; 8] {
        let mut s = [0u8; 8];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut s);
        s
    }

    /// A `VoiceJoin` for `sid` with a random session KEM key of the right
    /// length, signed by `signer`.
    fn join_msg(channel_id: &str, sid: [u8; 8], signer: &SigningKey) -> ClientMsg {
        let mut kem = vec![0u8; KEM_PUB_LEN];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut kem);
        let sig = signer.sign(&voice::kem_sig_payload(channel_id, &sid, &kem));
        ClientMsg::VoiceJoin { channel_id: channel_id.into(), sid: hex::encode(sid), kem_pub: B64.encode(&kem), kem_sig: B64.encode(sig.to_bytes()) }
    }

    /// Next message that is not member noise (`MemberUpserted`, `Presence`).
    pub(crate) async fn next_voice(c: &mut TestClient) -> ServerMsg {
        loop {
            let m = c.next().await;
            if !matches!(m, ServerMsg::MemberUpserted { .. } | ServerMsg::Presence { .. }) {
                return m;
            }
        }
    }

    /// Joins with a fresh sid and a correctly signed dummy KEM key; returns the
    /// reply (`VoiceJoined` or `Error`), checked against the request.
    pub(crate) async fn voice_join(c: &mut TestClient, channel_id: &str) -> ServerMsg {
        let sign = c.sign.clone();
        voice_join_as(c, channel_id, new_sid(), &sign).await
    }

    async fn voice_join_as(c: &mut TestClient, channel_id: &str, sid: [u8; 8], signer: &SigningKey) -> ServerMsg {
        let req = c.send(join_msg(channel_id, sid, signer)).await;
        // Events queued before the reply (others' voice states) are skipped.
        loop {
            let m = c.next().await;
            match &m {
                ServerMsg::VoiceJoined { req: r, .. } => assert_eq!(*r, req),
                ServerMsg::Error { req: r, .. } => assert_eq!(*r, Some(req)),
                _ => continue,
            }
            return m;
        }
    }

    /// Reads until nothing arrives for 150 ms.
    pub(crate) async fn settle(c: &mut TestClient) {
        while !c.quiet(150).await {}
    }

    pub(crate) fn joined(m: ServerMsg) -> (VoiceSession, Vec<VoicePeerInfo>, Option<VoiceSecretInfo>) {
        match m {
            ServerMsg::VoiceJoined { session, peers, secret, .. } => (session, peers, secret),
            other => panic!("expected VoiceJoined, got {other:?}"),
        }
    }

    fn state(user: &str, ch: &str) -> ServerMsg {
        ServerMsg::VoiceState {
            user_id: user.into(),
            state: Some(VoiceStateInfo { user_id: user.into(), channel_id: ch.into(), muted: false, deafened: false, commander: false, server_muted: false }),
        }
    }

    fn gone(user: &str) -> ServerMsg {
        ServerMsg::VoiceState { user_id: user.into(), state: None }
    }

    pub(crate) struct World {
        pub(crate) o: TestClient,
        pub(crate) oid: String,
        /// (client, id) in the order of `names`.
        pub(crate) m: Vec<(TestClient, String)>,
        /// Two voice channels and a text channel.
        pub(crate) v1: Channel,
        pub(crate) v2: Channel,
        pub(crate) text: Channel,
    }

    /// An owner, three channels and one member per name; every socket idle.
    pub(crate) async fn world(run: &Running, names: &[&str]) -> World {
        let (mut o, oid, mut first, first_id) = owner_and_member(run).await;
        let cat = make_category(&mut o, &mut first, "Einsatz").await;
        let v1 = make_channel(&mut o, &mut first, &cat.id, ChannelKind::Voice, "Brücke").await;
        let v2 = make_channel(&mut o, &mut first, &cat.id, ChannelKind::Voice, "Hangar").await;
        let text = make_channel(&mut o, &mut first, &cat.id, ChannelKind::Text, "Log").await;
        let mut m = vec![(first, first_id)];
        for n in names.iter().skip(1) {
            m.push(member(run, n).await);
        }
        settle(&mut o).await;
        for (c, _) in &mut m {
            settle(c).await;
        }
        World { o, oid, m, v1, v2, text }
    }

    // ---------------------------------------------------------- moderation
    /// A newcomer with a fresh invite and `pw`: whether the challenge asked
    /// for a password, and the answer to the registration.
    async fn join_with(run: &Running, pw: Option<&str>) -> (bool, ServerMsg) {
        let code = invite(run).await;
        let (mut n, ch) = hello(run).await;
        (ch.password_required, n.register(&ch, &code, pw, "N").await)
    }

    #[tokio::test]
    async fn the_server_password_is_set_and_removed_from_the_app() {
        // The start configuration asks for "start"; the app replaces it.
        let (run, _d) = spawn(Some("start")).await;
        let code = invite(&run).await;
        let (mut o, ch) = hello(&run).await;
        assert!(ch.password_required);
        let oid = match o.register(&ch, &code, Some("start"), "Owner").await {
            ServerMsg::Welcome { user_id, snapshot } => {
                assert!(snapshot.password_set);
                user_id
            }
            other => panic!("{other:?}"),
        };
        let code = invite(&run).await;
        let (mut m, ch) = hello(&run).await;
        assert!(matches!(m.register(&ch, &code, Some("start"), "Member").await, ServerMsg::Welcome { .. }));
        let set = |p: Option<&str>| ClientMsg::SetServerPassword { password: p.map(String::from) };
        // Not without the right, and not an unusable one.
        assert_eq!(code_of(&ask(&mut m, set(Some("neues Passwort"))).await), ERR_FORBIDDEN);
        let owner_code = run.new_owner_code().await.unwrap();
        assert!(is_ok(&ask(&mut o, ClientMsg::ClaimOwner { code: owner_code }).await));
        assert_eq!(code_of(&ask(&mut o, set(Some("abc"))).await), ERR_INVALID);
        assert_eq!(code_of(&ask(&mut o, set(Some(" mit Rand "))).await), ERR_INVALID);
        assert!(is_ok(&ask(&mut o, set(Some("neues Passwort"))).await));
        loop {
            if let ServerMsg::ServerPasswordChanged { set } = m.next().await {
                assert!(set);
                break;
            }
        }
        // The old one no longer opens the door, the new one does.
        let (required, r) = join_with(&run, Some("start")).await;
        assert!(required);
        assert_eq!(code_of(&r), ERR_BAD_PASSWORD);
        assert!(matches!(join_with(&run, Some("neues Passwort")).await.1, ServerMsg::Welcome { .. }));
        // Removed: nobody is asked any more, although the configuration names one.
        assert!(is_ok(&ask(&mut o, set(None)).await));
        let (required, r) = join_with(&run, None).await;
        assert!(!required);
        match r {
            ServerMsg::Welcome { snapshot, .. } => assert!(!snapshot.password_set),
            other => panic!("{other:?}"),
        }
        // The log has both, without the password.
        match ask(&mut o, ClientMsg::ListAudit).await {
            ServerMsg::Audit { entries, .. } => {
                let pw: Vec<_> = entries.iter().filter(|e| e.action == "server-password").map(|e| e.target.as_str()).collect();
                assert_eq!(pw, vec!["entfernt", "gesetzt"]);
                assert!(entries.iter().all(|e| !e.detail.contains("Passwort") && !e.target.contains("Passwort")));
            }
            other => panic!("{other:?}"),
        }
        let _ = oid;
    }


    #[tokio::test]
    async fn kick_removes_a_lower_member_and_only_that() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        // A plain member kicks nobody, and nobody kicks the owner or itself.
        let r = ask(&mut a, ClientMsg::Kick { user_id: b_id.clone(), reason: String::new() }).await;
        assert_eq!(code(&r), ERR_FORBIDDEN);
        let r = ask(&mut w.o, ClientMsg::Kick { user_id: w.oid.clone(), reason: String::new() }).await;
        assert_eq!(code(&r), ERR_FORBIDDEN);
        // A moderator kicks a member, but not another moderator and not the owner.
        for id in [&a_id, &b_id] {
            assert!(is_ok(&ask(&mut w.o, ClientMsg::SetMemberRoles { user_id: id.clone(), roles: vec![ROLE_MODERATOR.into()] }).await));
        }
        let r = ask(&mut a, ClientMsg::Kick { user_id: b_id.clone(), reason: String::new() }).await;
        assert_eq!(code(&r), ERR_FORBIDDEN, "equal rank");
        let r = ask(&mut a, ClientMsg::Kick { user_id: w.oid.clone(), reason: String::new() }).await;
        assert_eq!(code(&r), ERR_FORBIDDEN);
        assert!(is_ok(&ask(&mut w.o, ClientMsg::SetMemberRoles { user_id: b_id.clone(), roles: vec![] }).await));
        joined(voice_join(&mut b, &w.v1.id).await);
        settle(&mut w.o).await;
        settle(&mut b).await;
        assert!(is_ok(&ask(&mut a, ClientMsg::Kick { user_id: b_id.clone(), reason: "Spam".into() }).await));
        // The kicked member: one terminal error, then the socket closes.
        assert_eq!(next_voice(&mut b).await, gone(&b_id));
        let m = next_voice(&mut b).await;
        assert_eq!(code(&m), ERR_KICKED, "{m:?}");
        b.expect_closed().await;
        // Everyone else: out of voice, then gone.
        assert_eq!(next_voice(&mut w.o).await, gone(&b_id));
        assert_eq!(next_voice(&mut w.o).await, ServerMsg::MemberLeft { user_id: b_id.clone() });
        let sign = b.sign.clone();
        let (_, reply) = login(&run, &sign, &b_id).await;
        assert_eq!(code(&reply), ERR_LEFT);
        // A kick is not a ban: the same key registers again with an invite.
        let inv = invite(&run).await;
        let (mut n, ch) = hello(&run).await;
        n.sign = sign;
        n.kem_pub = b.kem_pub.clone();
        assert!(matches!(n.register(&ch, &inv, None, "B").await, ServerMsg::Welcome { .. }));
        // The log names it.
        match ask(&mut w.o, ClientMsg::ListAudit).await {
            ServerMsg::Audit { entries, .. } => {
                assert_eq!((entries[0].action.as_str(), entries[0].target.as_str(), entries[0].detail.as_str(), entries[0].actor_name.as_str()), ("kick", "B", "Spam", "Member"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(code(&ask(&mut n, ClientMsg::ListAudit).await), ERR_FORBIDDEN);
    }

    /// Registers with a fresh invite and the given keys.
    async fn register_key(run: &Running, sign: &SigningKey, kem: &[u8], name: &str) -> ServerMsg {
        let inv = invite(run).await;
        let (mut n, ch) = hello(run).await;
        n.sign = sign.clone();
        n.kem_pub = kem.to_vec();
        n.register(&ch, &inv, None, name).await
    }

    #[tokio::test]
    async fn a_ban_locks_the_key_out_until_it_is_lifted() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, _) = w.m.pop().unwrap();
        assert_eq!(code(&ask(&mut a, ClientMsg::ListBans).await), ERR_FORBIDDEN);
        assert!(is_ok(&ask(&mut w.o, ClientMsg::Ban { user_id: b_id.clone(), reason: "x".into(), ip: false }).await));
        let m = next_voice(&mut b).await;
        assert_eq!(code(&m), ERR_BANNED);
        b.expect_closed().await;
        let (sign, kem) = (b.sign.clone(), b.kem_pub.clone());
        assert_eq!(code(&register_key(&run, &sign, &kem, "B2").await), ERR_BANNED);
        let id = match ask(&mut w.o, ClientMsg::ListBans).await {
            ServerMsg::Bans { bans, .. } => {
                assert_eq!(bans.len(), 1);
                assert_eq!((bans[0].name.as_str(), bans[0].reason.as_str(), bans[0].by_name.as_str()), ("B", "x", "Owner"));
                assert!(!bans[0].fingerprint.is_empty());
                bans[0].id.clone()
            }
            other => panic!("{other:?}"),
        };
        assert!(is_ok(&ask(&mut w.o, ClientMsg::Unban { id: id.clone() }).await));
        assert_eq!(code(&ask(&mut w.o, ClientMsg::Unban { id }).await), ERR_NOT_FOUND);
        assert!(matches!(register_key(&run, &sign, &kem, "B2").await, ServerMsg::Welcome { .. }));
    }

    #[test]
    fn a_ban_names_an_ipv4_address_or_the_64_of_an_ipv6_address() {
        assert_eq!(address_key("203.0.113.7").as_deref(), Some("203.0.113.7"));
        assert_eq!(address_key("::ffff:203.0.113.7").as_deref(), Some("203.0.113.7"), "a mapped address is the IPv4 one");
        assert_eq!(address_key("2001:db8:1:2:aaaa:bbbb:cccc:dddd").as_deref(), Some("2001:db8:1:2::/64"));
        assert_eq!(address_key("2001:db8:1:2::1"), address_key("2001:db8:1:2:ffff:ffff:ffff:ffff"), "one /64, one ban");
        assert_ne!(address_key("2001:db8:1:2::1"), address_key("2001:db8:1:3::1"));
        assert_eq!(address_key("not-an-ip"), None);
    }

    #[test]
    fn loopback_and_the_proxies_are_never_banned() {
        let trusted = nets(&["172.18.0.0/16", "10.0.0.5", "fd00:1:2:3::5", "2001:db8:aaaa::/48"]);
        assert_eq!(ban_address("203.0.113.7", &trusted).as_deref(), Some("203.0.113.7"));
        assert_eq!(ban_address("2001:db8:1:2::9", &trusted).as_deref(), Some("2001:db8:1:2::/64"));
        for never in ["127.0.0.1", "127.8.8.8", "::1", "::ffff:127.0.0.1", "0.0.0.0", "172.18.4.4", "10.0.0.5", "::ffff:10.0.0.5", "not-an-ip"] {
            assert_eq!(ban_address(never, &trusted), None, "{never}");
        }
        // IPv6: the whole /64 would be banned, so a proxy anywhere in it
        // (or a proxy network around it) protects it. So does ::1.
        assert_eq!(ban_address("fd00:1:2:3::77", &trusted), None, "the /64 holds a proxy");
        assert_eq!(ban_address("2001:db8:aaaa:5::1", &trusted), None, "inside a proxy network");
        assert_eq!(ban_address("::2", &trusted), None, "the /64 of loopback");
        assert_eq!(ban_address("10.0.0.6", &trusted).as_deref(), Some("10.0.0.6"), "the neighbour of a single proxy address");
    }

    /// Registers from `ip` with a fresh invite; the client after `Welcome` and its id.
    async fn member_from(run: &Running, ip: &str, name: &str) -> (TestClient, String) {
        let inv = invite(run).await;
        let (mut c, ch) = hello_from(run, ip).await;
        match c.register(&ch, &inv, None, name).await {
            ServerMsg::Welcome { user_id, .. } => (c, user_id),
            other => panic!("{other:?}"),
        }
    }

    /// Logs in from `ip`; returns the reply.
    async fn login_from(run: &Running, ip: &str, sign: &SigningKey, user_id: &str) -> ServerMsg {
        let (mut c, ch) = hello_from(run, ip).await;
        let sig = sign.sign(&login_payload(&ch.nonce, &ch.server_id, user_id));
        c.send(ClientMsg::Login { user_id: user_id.into(), sig: B64.encode(sig.to_bytes()) }).await;
        c.next().await
    }

    async fn ban_list(o: &mut TestClient) -> Vec<Ban> {
        match ask(o, ClientMsg::ListBans).await {
            ServerMsg::Bans { bans, .. } => bans,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_ban_with_the_address_locks_the_address_out_until_it_is_lifted() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let (mut b, b_id) = member_from(&run, "203.0.113.7", "B").await;
        // C is a member in good standing that happens to sit behind the same address.
        let (c, c_id) = member_from(&run, "203.0.113.7", "C").await;
        let c_sign = c.sign.clone();
        drop(c);
        assert!(is_ok(&ask(&mut w.o, ClientMsg::Ban { user_id: b_id.clone(), reason: "Spam".into(), ip: true }).await));
        assert_eq!(code(&next_voice(&mut b).await), ERR_BANNED);
        b.expect_closed().await;
        let bans = ban_list(&mut w.o).await;
        assert_eq!(bans.len(), 1);
        assert_eq!((bans[0].name.as_str(), bans[0].address.as_deref()), ("B", Some("203.0.113.7")));
        // A new key from that address does not get in, with a good invite ...
        let inv = invite(&run).await;
        let (mut n, ch) = hello_from(&run, "203.0.113.7").await;
        assert_eq!(code(&n.register(&ch, &inv, None, "Neu").await), ERR_BANNED);
        n.expect_closed().await;
        // ... and nobody logs in from it. The invite was not used up.
        assert_eq!(code(&login_from(&run, "203.0.113.7", &c_sign, &c_id).await), ERR_BANNED);
        // The banned key stays out from anywhere; everyone else gets in from elsewhere.
        assert_eq!(code(&register_key(&run, &b.sign, &b.kem_pub, "B2").await), ERR_BANNED);
        assert!(matches!(login_from(&run, "203.0.113.8", &c_sign, &c_id).await, ServerMsg::Welcome { .. }));
        let (mut n, ch) = hello_from(&run, "198.51.100.1").await;
        assert!(matches!(n.register(&ch, &inv, None, "Neu").await, ServerMsg::Welcome { .. }));
        // The log says that the address went with it.
        match ask(&mut w.o, ClientMsg::ListAudit).await {
            ServerMsg::Audit { entries, .. } => assert_eq!((entries[0].action.as_str(), entries[0].target.as_str(), entries[0].detail.as_str()), ("ban-address", "B", "Spam")),
            other => panic!("{other:?}"),
        }
        // Lifting the ban lifts both.
        assert!(is_ok(&ask(&mut w.o, ClientMsg::Unban { id: bans[0].id.clone() }).await));
        assert!(matches!(login_from(&run, "203.0.113.7", &c_sign, &c_id).await, ServerMsg::Welcome { .. }));
        let (mut b2, ch) = hello_from(&run, "203.0.113.7").await;
        b2.sign = b.sign.clone();
        b2.kem_pub = b.kem_pub.clone();
        let inv = invite(&run).await;
        assert!(matches!(b2.register(&ch, &inv, None, "B2").await, ServerMsg::Welcome { .. }));
    }

    #[tokio::test]
    async fn an_ipv6_ban_covers_the_64() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let (_b, b_id) = member_from(&run, "2001:db8:1:2::aaaa", "B").await;
        assert!(is_ok(&ask(&mut w.o, ClientMsg::Ban { user_id: b_id, reason: String::new(), ip: true }).await));
        assert_eq!(ban_list(&mut w.o).await[0].address.as_deref(), Some("2001:db8:1:2::/64"));
        let inv = invite(&run).await;
        let (mut n, ch) = hello_from(&run, "2001:db8:1:2:1:2:3:4").await;
        assert_eq!(code(&n.register(&ch, &inv, None, "Neu").await), ERR_BANNED);
        let (mut n, ch) = hello_from(&run, "2001:db8:1:3::aaaa").await;
        assert!(matches!(n.register(&ch, &inv, None, "Neu").await, ServerMsg::Welcome { .. }));
    }

    #[tokio::test]
    async fn an_address_ban_spares_loopback_the_proxy_and_the_absent() {
        let (run, _d) = spawn_cfg(|c| c.trusted_proxies = vec!["10.0.0.0/8".parse().unwrap()]).await;
        let mut w = world(&run, &["A"]).await;
        // A is connected from loopback (the test socket): the key is banned, no address.
        let (_a, a_id) = w.m.pop().unwrap();
        assert!(is_ok(&ask(&mut w.o, ClientMsg::Ban { user_id: a_id, reason: String::new(), ip: true }).await));
        // P shows the address of a listed proxy.
        let (_p, p_id) = member_from(&run, "10.1.2.3", "P").await;
        assert!(is_ok(&ask(&mut w.o, ClientMsg::Ban { user_id: p_id, reason: String::new(), ip: true }).await));
        // Q is not connected: there is no address to ban, and none was kept.
        let (q, q_id) = member_from(&run, "203.0.113.50", "Q").await;
        drop(q);
        settle(&mut w.o).await;
        assert!(is_ok(&ask(&mut w.o, ClientMsg::Ban { user_id: q_id, reason: String::new(), ip: true }).await));
        // Without the flag the address of a connected member is not touched.
        let (_r, r_id) = member_from(&run, "203.0.113.51", "R").await;
        assert!(is_ok(&ask(&mut w.o, ClientMsg::Ban { user_id: r_id, reason: String::new(), ip: false }).await));
        let bans = ban_list(&mut w.o).await;
        assert_eq!(bans.len(), 4);
        assert!(bans.iter().all(|b| b.address.is_none()), "{bans:?}");
        // Everyone else still gets in from all of these addresses.
        for ip in ["127.0.0.1", "10.1.2.3", "203.0.113.50", "203.0.113.51"] {
            let inv = invite(&run).await;
            let (mut n, ch) = hello_from(&run, ip).await;
            assert!(matches!(n.register(&ch, &inv, None, "Neu").await, ServerMsg::Welcome { .. }), "{ip}");
        }
    }

    fn member_of(m: ServerMsg) -> Member {
        match m {
            ServerMsg::MemberUpserted { member } => member,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_mute_needs_the_right_and_the_rank_and_everyone_sees_it() {
        let dir = tempfile::tempdir().unwrap();
        let run = start(config(&dir, None)).await.unwrap();
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let v1 = w.v1.id.clone();
        let mute = |id: &str, on: bool| ClientMsg::VoiceServerMute { user_id: id.to_string(), on };
        // A plain member mutes nobody; nobody mutes itself or someone of its own rank or above.
        assert_eq!(code(&ask(&mut a, mute(&b_id, true)).await), ERR_FORBIDDEN);
        assert_eq!(code(&ask(&mut w.o, mute(&w.oid, true)).await), ERR_FORBIDDEN);
        for id in [&a_id, &b_id] {
            assert!(is_ok(&ask(&mut w.o, ClientMsg::SetMemberRoles { user_id: id.clone(), roles: vec![ROLE_MODERATOR.into()] }).await));
        }
        assert_eq!(code(&ask(&mut a, mute(&b_id, true)).await), ERR_FORBIDDEN, "equal rank");
        assert_eq!(code(&ask(&mut a, mute(&w.oid, true)).await), ERR_FORBIDDEN);
        assert_eq!(code(&ask(&mut a, mute("nobody", true)).await), ERR_NOT_FOUND);
        assert!(is_ok(&ask(&mut w.o, ClientMsg::SetMemberRoles { user_id: b_id.clone(), roles: vec![] }).await));
        settle(&mut w.o).await;
        settle(&mut b).await;
        // B is not in voice: the member list says it, the muted member included.
        assert!(is_ok(&ask(&mut a, mute(&b_id, true)).await));
        let m = member_of(b.next().await);
        assert!(m.user_id == b_id && m.server_muted);
        assert!(member_of(w.o.next().await).server_muted);
        // Entering voice, the channel list carries it from the first entry on.
        joined(voice_join(&mut b, &v1).await);
        let muted_state = |on: bool| ServerMsg::VoiceState {
            user_id: b_id.clone(),
            state: Some(VoiceStateInfo { user_id: b_id.clone(), channel_id: v1.clone(), muted: false, deafened: false, commander: false, server_muted: on }),
        };
        assert_eq!(next_voice(&mut w.o).await, muted_state(true));
        // The member's own state changes nothing about it.
        assert!(is_ok(&ask(&mut b, ClientMsg::VoiceSetState { muted: false, deafened: false }).await));
        assert_eq!(next_voice(&mut w.o).await, muted_state(true));
        // Twice is fine and logged once.
        assert!(is_ok(&ask(&mut a, mute(&b_id, true)).await));
        settle(&mut w.o).await;
        let (osign, bsign) = (w.o.sign.clone(), b.sign.clone());
        let oid = w.oid.clone();
        run.shutdown().await;
        drop((w, a, b));

        // It outlives a restart, in the snapshot and in voice.
        let run = start(config(&dir, None)).await.unwrap();
        let (mut o, reply) = login(&run, &osign, &oid).await;
        match reply {
            ServerMsg::Welcome { snapshot, .. } => {
                let muted: Vec<&str> = snapshot.members.iter().filter(|m| m.server_muted).map(|m| m.user_id.as_str()).collect();
                assert_eq!(muted, vec![b_id.as_str()]);
            }
            other => panic!("{other:?}"),
        }
        let (mut b, reply) = login(&run, &bsign, &b_id).await;
        assert!(matches!(reply, ServerMsg::Welcome { .. }));
        match ask(&mut o, ClientMsg::ListAudit).await {
            ServerMsg::Audit { entries, .. } => {
                let mutes: Vec<_> = entries.iter().filter(|e| e.action.starts_with("voice-")).map(|e| (e.action.as_str(), e.target.as_str(), e.actor_name.as_str())).collect();
                assert_eq!(mutes, vec![("voice-mute", "B", "Member")]);
            }
            other => panic!("{other:?}"),
        }
        joined(voice_join(&mut b, &v1).await);
        match next_voice(&mut o).await {
            ServerMsg::VoiceState { state: Some(st), .. } => assert!(st.user_id == b_id && st.server_muted),
            other => panic!("{other:?}"),
        }
        // Only an unmute ends it; everyone hears that too.
        assert!(is_ok(&ask(&mut o, mute(&b_id, false)).await));
        match next_voice(&mut o).await {
            ServerMsg::VoiceState { state: Some(st), .. } => assert!(st.user_id == b_id && !st.server_muted),
            other => panic!("{other:?}"),
        }
        match ask(&mut o, ClientMsg::ListAudit).await {
            ServerMsg::Audit { entries, .. } => assert_eq!((entries[0].action.as_str(), entries[0].target.as_str()), ("voice-unmute", "B")),
            other => panic!("{other:?}"),
        }
        run.shutdown().await;
    }

    #[tokio::test]
    async fn ownership_is_handed_over_once_and_not_taken_back() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let give = |id: &str| ClientMsg::TransferOwner { user_id: id.to_string() };
        // Only an owner hands it over: not a member, not an admin.
        assert_eq!(code(&ask(&mut a, give(&b_id)).await), ERR_FORBIDDEN);
        assert!(is_ok(&ask(&mut w.o, ClientMsg::SetMemberRoles { user_id: a_id.clone(), roles: vec![ROLE_ADMIN.into()] }).await));
        assert_eq!(code(&ask(&mut a, give(&b_id)).await), ERR_FORBIDDEN);
        assert_eq!(code(&ask(&mut a, give(&a_id)).await), ERR_FORBIDDEN);
        // Not to itself, not to a stranger.
        assert_eq!(code(&ask(&mut w.o, give(&w.oid)).await), ERR_INVALID);
        assert_eq!(code(&ask(&mut w.o, give("nobody")).await), ERR_NOT_FOUND);
        settle(&mut b).await;
        assert!(is_ok(&ask(&mut w.o, give(&b_id)).await));
        // Everyone learns both changes: B is the owner, the old owner an admin.
        let new = member_of(a.next().await);
        let old = member_of(a.next().await);
        assert!(new.user_id == b_id && new.roles.contains(&ROLE_OWNER.to_string()));
        assert!(old.user_id == w.oid && !old.roles.contains(&ROLE_OWNER.to_string()) && old.roles.contains(&ROLE_ADMIN.to_string()));
        // The old owner cannot undo it, nor act on the new one.
        assert_eq!(code(&ask(&mut w.o, give(&w.oid)).await), ERR_FORBIDDEN);
        assert_eq!(code(&ask(&mut w.o, ClientMsg::Kick { user_id: b_id.clone(), reason: String::new() }).await), ERR_FORBIDDEN);
        assert_eq!(code(&ask(&mut w.o, ClientMsg::SetMemberRoles { user_id: b_id.clone(), roles: vec![] }).await), ERR_FORBIDDEN);
        // The new owner has the full rights, also over the old one, and may hand it on.
        assert!(is_ok(&ask(&mut b, ClientMsg::SetMemberRoles { user_id: w.oid.clone(), roles: vec![] }).await));
        match ask(&mut b, ClientMsg::ListAudit).await {
            ServerMsg::Audit { entries, .. } => {
                let e = entries.iter().find(|e| e.action == "owner-transfer").expect("logged");
                assert_eq!((e.actor_name.as_str(), e.target.as_str()), ("Owner", "B"));
            }
            other => panic!("{other:?}"),
        }
        assert!(is_ok(&ask(&mut b, give(&a_id)).await));
        // There was one owner all along: the last one still cannot leave.
        assert_eq!(code(&ask(&mut a, ClientMsg::Leave).await), ERR_LAST_OWNER);
    }

    #[tokio::test]
    async fn roles_obey_the_rank() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        // The owner makes A an admin; everyone hears it.
        assert!(is_ok(&ask(&mut w.o, ClientMsg::SetMemberRoles { user_id: a_id.clone(), roles: vec![ROLE_ADMIN.into()] }).await));
        match b.next().await {
            ServerMsg::MemberUpserted { member } => assert!(member.user_id == a_id && member.roles.contains(&ROLE_ADMIN.to_string())),
            other => panic!("{other:?}"),
        }
        // An admin creates roles below itself, not at or above its rank.
        assert_eq!(code(&ask(&mut a, ClientMsg::CreateRole { name: "Zu hoch".into(), perms: 0, rank: RANK_ADMIN }).await), ERR_FORBIDDEN);
        assert_eq!(code(&ask(&mut a, ClientMsg::CreateRole { name: "  ".into(), perms: 0, rank: 1 }).await), ERR_INVALID);
        assert!(is_ok(&ask(&mut a, ClientMsg::CreateRole { name: "Raidlead".into(), perms: perm::MOVE_MEMBERS, rank: 300 }).await));
        let role = loop {
            if let ServerMsg::RoleUpserted { role } = b.next().await {
                break role;
            }
        };
        assert_eq!((role.name.as_str(), role.perms, role.rank, role.builtin), ("Raidlead", perm::MOVE_MEMBERS, 300, false));
        // It hands out roles below itself, never its own or the owner's.
        assert!(is_ok(&ask(&mut a, ClientMsg::SetMemberRoles { user_id: b_id.clone(), roles: vec![role.id.clone()] }).await));
        assert_eq!(code(&ask(&mut a, ClientMsg::SetMemberRoles { user_id: b_id.clone(), roles: vec![ROLE_ADMIN.into()] }).await), ERR_FORBIDDEN);
        assert_eq!(code(&ask(&mut a, ClientMsg::SetMemberRoles { user_id: b_id.clone(), roles: vec![ROLE_OWNER.into()] }).await), ERR_FORBIDDEN);
        assert_eq!(code(&ask(&mut a, ClientMsg::SetMemberRoles { user_id: w.oid.clone(), roles: vec![] }).await), ERR_FORBIDDEN);
        assert_eq!(code(&ask(&mut a, ClientMsg::SetMemberRoles { user_id: a_id.clone(), roles: vec![] }).await), ERR_FORBIDDEN, "not on itself");
        assert_eq!(code(&ask(&mut a, ClientMsg::SetMemberRoles { user_id: b_id.clone(), roles: vec!["nope".into()] }).await), ERR_NOT_FOUND);
        // The owner role and the built-in ranks are fixed; built-ins cannot be deleted.
        assert_eq!(code(&ask(&mut w.o, ClientMsg::UpdateRole { id: ROLE_OWNER.into(), name: "X".into(), perms: 0, rank: 1 }).await), ERR_FORBIDDEN);
        assert_eq!(code(&ask(&mut w.o, ClientMsg::UpdateRole { id: ROLE_MODERATOR.into(), name: "Mod".into(), perms: perm::MODERATOR_DEFAULT, rank: 1 }).await), ERR_INVALID);
        assert_eq!(code(&ask(&mut w.o, ClientMsg::DeleteRole { id: ROLE_MODERATOR.into() }).await), ERR_INVALID);
        // B, holding only the new role, manages no roles.
        assert_eq!(code(&ask(&mut b, ClientMsg::DeleteRole { id: role.id.clone() }).await), ERR_FORBIDDEN);
        // Deleting the role takes it from its holders.
        assert!(is_ok(&ask(&mut w.o, ClientMsg::DeleteRole { id: role.id.clone() }).await));
        let inv = invite(&run).await;
        let (mut n, ch) = hello(&run).await;
        match n.register(&ch, &inv, None, "N").await {
            ServerMsg::Welcome { snapshot, .. } => {
                assert!(snapshot.roles.iter().all(|r| r.id != role.id));
                assert_eq!(snapshot.roles.len(), 4);
                assert!(snapshot.members.iter().find(|m| m.user_id == b_id).unwrap().roles.iter().all(|r| r != &role.id));
                assert_eq!(snapshot.rank_of(&a_id), RANK_ADMIN);
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_moderator_moves_a_member_into_another_voice_channel() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let (v1, v2, text) = (w.v1.id.clone(), w.v2.id.clone(), w.text.id.clone());
        let mv = |user_id: &str, channel_id: &str| ClientMsg::VoiceMove { user_id: user_id.into(), channel_id: channel_id.into() };
        assert_eq!(code(&ask(&mut w.o, mv(&b_id, &v2)).await), ERR_NOT_IN_VOICE);
        joined(voice_join(&mut b, &v1).await);
        for c in [&mut w.o, &mut a, &mut b] {
            settle(c).await;
        }
        assert_eq!(code(&ask(&mut a, mv(&b_id, &v2)).await), ERR_FORBIDDEN, "a member moves nobody");
        assert_eq!(code(&ask(&mut w.o, mv(&b_id, &v1)).await), ERR_INVALID, "already there");
        assert_eq!(code(&ask(&mut w.o, mv(&b_id, &text)).await), ERR_INVALID, "not a voice channel");
        assert_eq!(code(&ask(&mut w.o, mv(&b_id, "nope")).await), ERR_NOT_FOUND);
        assert!(is_ok(&ask(&mut w.o, ClientMsg::SetMemberRoles { user_id: a_id.clone(), roles: vec![ROLE_MODERATOR.into()] }).await));
        for c in [&mut w.o, &mut a, &mut b] {
            settle(c).await;
        }
        assert!(is_ok(&ask(&mut a, mv(&b_id, &v2)).await));
        assert_eq!(next_voice(&mut b).await, gone(&b_id));
        assert_eq!(next_voice(&mut b).await, ServerMsg::VoiceEnded { reason: "moved".into() });
        assert_eq!(next_voice(&mut b).await, ServerMsg::VoiceMoved { channel_id: v2.clone(), by: a_id.clone() });
        // The member's client follows: an ordinary join.
        joined(voice_join(&mut b, &v2).await);
        assert_eq!(next_voice(&mut w.o).await, gone(&b_id));
        assert_eq!(next_voice(&mut w.o).await, state(&b_id, &v2));
    }

    /// A newcomer's `Welcome` snapshot voice list, sorted by user.
    async fn newcomer_voice(run: &Running) -> Vec<VoiceStateInfo> {
        let code = invite(run).await;
        let (mut n, ch) = hello(run).await;
        match n.register(&ch, &code, None, "Neu").await {
            ServerMsg::Welcome { mut snapshot, .. } => {
                snapshot.voice.sort_by(|a, b| a.user_id.cmp(&b.user_id));
                snapshot.voice
            }
            other => panic!("{other:?}"),
        }
    }

    fn key_out(to: &str, kem: bool) -> VoiceKeyOut {
        VoiceKeyOut {
            to: to.into(),
            slot: 0,
            epoch: voice::epoch(1, 0),
            kem: kem.then(|| B64.encode([7u8; voice::KEM_CT_LEN])),
            wrapped: B64.encode([8u8; voice::WRAPPED_KEY_LEN]),
            sig: B64.encode([9u8; 64]),
        }
    }

    pub(crate) async fn set_e2e(o: &mut TestClient, ch: &str, on: bool) {
        let req = o.send(ClientMsg::SetVoiceEncryption { channel_id: ch.into(), on }).await;
        assert_eq!(next_non_event(o).await, ServerMsg::Ok { req });
    }

    #[tokio::test]
    async fn join_announces_to_channel_and_to_everyone() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "W"]).await;
        let ch = w.v1.id.clone();
        let (a_id, b_id) = (w.m[0].1.clone(), w.m[1].1.clone());

        let (a_session, peers, a_secret) = joined(voice_join(&mut w.m[0].0, &ch).await);
        assert!(peers.is_empty());
        let a_secret = a_secret.expect("standard mode hands out the channel secret");
        assert_eq!(a_secret.epoch, voice::epoch(1, 0));
        assert_eq!(B64.decode(&a_secret.secret).unwrap().len(), 32);
        assert_eq!(B64.decode(&a_session.key_c2s).unwrap().len(), 32);
        assert_ne!(a_session.key_c2s, a_session.key_s2c);
        assert_eq!(next_voice(&mut w.m[0].0).await, state(&a_id, &ch), "the joiner sees its own state too");
        assert_eq!(next_voice(&mut w.m[2].0).await, state(&a_id, &ch), "a watcher outside voice");
        assert_eq!(next_voice(&mut w.o).await, state(&a_id, &ch));

        let (_, peers, b_secret) = joined(voice_join(&mut w.m[1].0, &ch).await);
        assert_eq!(peers.len(), 1);
        assert_eq!((peers[0].user_id.as_str(), peers[0].index, peers[0].sid.as_str()), (a_id.as_str(), 0, a_session.sid.as_str()));
        assert_eq!(b_secret, Some(a_secret), "same epoch, same secret");
        // List entry first, peer announcement second: the client flags a
        // peer the channel list does not show.
        assert_eq!(next_voice(&mut w.m[0].0).await, state(&b_id, &ch));
        match next_voice(&mut w.m[0].0).await {
            ServerMsg::VoicePeerJoined { peer } => assert_eq!((peer.user_id.as_str(), peer.index), (b_id.as_str(), 1)),
            other => panic!("{other:?}"),
        }
        assert_eq!(next_voice(&mut w.m[2].0).await, state(&b_id, &ch));

        let voice = newcomer_voice(&run).await;
        let mut want = vec![(a_id, ch.clone()), (b_id, ch)];
        want.sort();
        assert_eq!(voice.into_iter().map(|v| (v.user_id, v.channel_id)).collect::<Vec<_>>(), want);
    }

    #[tokio::test]
    async fn switching_channels_leaves_the_old_one() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "W"]).await;
        let (ch1, ch2) = (w.v1.id.clone(), w.v2.id.clone());
        let a_id = w.m[0].1.clone();
        joined(voice_join(&mut w.m[0].0, &ch1).await);
        joined(voice_join(&mut w.m[1].0, &ch1).await);
        for (c, _) in &mut w.m {
            settle(c).await;
        }
        let (_, peers, _) = joined(voice_join(&mut w.m[0].0, &ch2).await);
        assert!(peers.is_empty());
        let b = &mut w.m[1].0;
        assert_eq!(next_voice(b).await, ServerMsg::VoicePeerLeft { user_id: a_id.clone() });
        assert_eq!(next_voice(b).await, state(&a_id, &ch2));
        assert!(b.quiet(300).await);
        let watcher = &mut w.m[2].0;
        assert_eq!(next_voice(watcher).await, state(&a_id, &ch2), "no None in between");
        assert!(watcher.quiet(300).await);
    }

    #[tokio::test]
    async fn full_channel_is_refused() {
        let (run, _d) = spawn_cfg(|cfg| cfg.voice_channel_max = 2).await;
        let mut w = world(&run, &["A", "B", "C"]).await;
        let ch = w.v1.id.clone();
        joined(voice_join(&mut w.m[0].0, &ch).await);
        joined(voice_join(&mut w.m[1].0, &ch).await);
        let refused = voice_join(&mut w.m[2].0, &ch).await;
        assert_eq!(code(&refused), ERR_CHANNEL_FULL);
        let c_id = w.m[2].1.clone();
        let voice = newcomer_voice(&run).await;
        assert_eq!(voice.len(), 2);
        assert!(voice.iter().all(|v| v.user_id != c_id));
        // Another channel still works.
        joined(voice_join(&mut w.m[2].0, &w.v2.id).await);
    }

    #[tokio::test]
    async fn join_needs_a_valid_kem_signature() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "W"]).await;
        let ch = w.v1.id.clone();
        let a = &mut w.m[0].0;
        let other = SigningKey::from_bytes(&[5u8; 32]);
        assert_eq!(code(&voice_join_as(a, &ch, new_sid(), &other).await), ERR_BAD_KEM_SIGNATURE);
        let req = a.send(ClientMsg::Ping).await;
        assert_eq!(a.next().await, ServerMsg::Pong { req }, "the connection stays usable");
        // A signature over another channel does not count either.
        let sign = a.sign.clone();
        let sid = new_sid();
        let mut msg = join_msg(&w.v2.id, sid, &sign);
        if let ClientMsg::VoiceJoin { channel_id, .. } = &mut msg {
            *channel_id = ch.clone();
        }
        let req = a.send(msg).await;
        assert_eq!(err_code(&a.next().await, req), ERR_BAD_KEM_SIGNATURE);
        let req = a.send(ClientMsg::Ping).await;
        assert_eq!(a.next().await, ServerMsg::Pong { req }, "still usable");
        // Malformed sid or KEM key: invalid.
        for (sid, kem) in [("XYZ".to_string(), B64.encode([0u8; KEM_PUB_LEN])), (hex::encode(new_sid()).to_uppercase(), B64.encode([0u8; KEM_PUB_LEN])), (hex::encode(new_sid()), B64.encode([0u8; 32]))] {
            let req = a.send(ClientMsg::VoiceJoin { channel_id: ch.clone(), sid, kem_pub: kem, kem_sig: B64.encode([0u8; 64]) }).await;
            assert_eq!(err_code(&a.next().await, req), ERR_INVALID);
        }
        assert!(w.m[1].0.quiet(300).await, "nothing was announced");
        assert!(newcomer_voice(&run).await.is_empty());
    }

    #[tokio::test]
    async fn text_channels_cannot_be_joined() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let text = w.text.id.clone();
        assert_eq!(code(&voice_join(&mut w.m[0].0, &text).await), ERR_INVALID);
        assert_eq!(code(&voice_join(&mut w.m[0].0, "nope").await), ERR_NOT_FOUND);
    }

    #[tokio::test]
    async fn joining_needs_the_join_right() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        run.db()
            .call(|c| Ok(c.execute("UPDATE roles SET perms = ?1 WHERE id = 'member'", [(perm::SEE_CHANNEL | perm::SPEAK) as i64])?))
            .await
            .unwrap();
        assert_eq!(code(&voice_join(&mut w.m[0].0, &w.v1.id).await), ERR_FORBIDDEN);
    }

    #[tokio::test]
    async fn closing_the_socket_leaves_voice() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "W"]).await;
        let ch = w.v1.id.clone();
        let a_id = w.m[0].1.clone();
        joined(voice_join(&mut w.m[0].0, &ch).await);
        joined(voice_join(&mut w.m[1].0, &ch).await);
        for (c, _) in w.m.iter_mut().skip(1) {
            settle(c).await;
        }
        drop(w.m.remove(0));
        assert_eq!(next_voice(&mut w.m[0].0).await, ServerMsg::VoicePeerLeft { user_id: a_id.clone() });
        assert_eq!(next_voice(&mut w.m[0].0).await, gone(&a_id));
        assert_eq!(next_voice(&mut w.m[1].0).await, gone(&a_id));
        assert!(newcomer_voice(&run).await.iter().all(|v| v.user_id != a_id));
    }

    #[tokio::test]
    async fn superseding_login_ends_voice_on_the_old_connection() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let ch = w.v1.id.clone();
        let a_id = w.m[0].1.clone();
        joined(voice_join(&mut w.m[0].0, &ch).await);
        joined(voice_join(&mut w.m[1].0, &ch).await);
        settle(&mut w.m[0].0).await;
        settle(&mut w.m[1].0).await;
        let sign = w.m[0].0.sign.clone();
        let (_a2, reply) = login(&run, &sign, &a_id).await;
        match reply {
            ServerMsg::Welcome { snapshot, .. } => assert!(snapshot.voice.iter().all(|v| v.user_id != a_id), "{:?}", snapshot.voice),
            other => panic!("{other:?}"),
        }
        let old = &mut w.m[0].0;
        assert_eq!(next_voice(old).await, ServerMsg::VoiceEnded { reason: "superseded".into() });
        assert_eq!(code(&old.next().await), ERR_SUPERSEDED, "then the existing superseded error");
        let b = &mut w.m[1].0;
        assert_eq!(next_voice(b).await, ServerMsg::VoicePeerLeft { user_id: a_id.clone() });
        assert_eq!(next_voice(b).await, gone(&a_id));
        assert!(b.quiet(CLOSE_LINGER.as_millis() as u64 + 500).await, "the old socket's close reports nothing more");
    }

    #[tokio::test]
    async fn leaving_the_server_ends_voice() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let ch = w.v1.id.clone();
        let a_id = w.m[0].1.clone();
        joined(voice_join(&mut w.m[0].0, &ch).await);
        joined(voice_join(&mut w.m[1].0, &ch).await);
        settle(&mut w.m[1].0).await;
        settle(&mut w.m[0].0).await;
        let req = w.m[0].0.send(ClientMsg::Leave).await;
        assert_eq!(next_voice(&mut w.m[0].0).await, ServerMsg::Ok { req });
        let b = &mut w.m[1].0;
        assert_eq!(next_voice(b).await, ServerMsg::VoicePeerLeft { user_id: a_id.clone() });
        assert_eq!(next_voice(b).await, gone(&a_id));
        assert_eq!(next_voice(b).await, ServerMsg::MemberLeft { user_id: a_id });
    }

    #[tokio::test]
    async fn deleting_the_channel_ends_voice_for_its_occupants() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "W"]).await;
        let ch = w.v1.id.clone();
        let a_id = w.m[0].1.clone();
        joined(voice_join(&mut w.m[0].0, &ch).await);
        settle(&mut w.m[0].0).await;
        settle(&mut w.m[1].0).await;
        settle(&mut w.o).await;
        let req = w.o.send(ClientMsg::DeleteChannel { id: ch.clone() }).await;
        assert_eq!(next_voice(&mut w.o).await, ServerMsg::Ok { req });
        let a = &mut w.m[0].0;
        assert_eq!(next_voice(a).await, ServerMsg::VoiceEnded { reason: "channel-deleted".into() });
        assert_eq!(next_voice(a).await, gone(&a_id));
        assert_eq!(next_voice(a).await, ServerMsg::ChannelDeleted { id: ch.clone() });
        assert_eq!(next_voice(&mut w.m[1].0).await, gone(&a_id));
        assert!(newcomer_voice(&run).await.is_empty());
        // Voice works again in another channel.
        joined(voice_join(&mut w.m[0].0, &w.v2.id).await);
    }

    #[tokio::test]
    async fn standard_secret_rotates_after_a_leave() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let ch = w.v1.id.clone();
        let b_id = w.m[1].1.clone();
        let (_, _, s1) = joined(voice_join(&mut w.m[0].0, &ch).await);
        let (_, _, s2) = joined(voice_join(&mut w.m[1].0, &ch).await);
        let old = s1.unwrap();
        assert_eq!(s2.as_ref(), Some(&old));
        settle(&mut w.m[0].0).await;
        settle(&mut w.m[1].0).await;
        let req = w.m[1].0.send(ClientMsg::VoiceLeave).await;
        assert_eq!(next_voice(&mut w.m[1].0).await, ServerMsg::Ok { req });
        assert_eq!(next_voice(&mut w.m[1].0).await, gone(&b_id));
        let a = &mut w.m[0].0;
        assert_eq!(next_voice(a).await, ServerMsg::VoicePeerLeft { user_id: b_id.clone() });
        assert_eq!(next_voice(a).await, gone(&b_id));
        match next_voice(a).await {
            ServerMsg::VoiceSecret { secret } => {
                assert!(secret.epoch > old.epoch);
                assert_ne!(secret.secret, old.secret);
            }
            other => panic!("expected VoiceSecret, got {other:?}"),
        }
        assert!(a.quiet(4000).await, "one rotation per leave burst");
        assert!(w.m[1].0.quiet(100).await, "the leaver gets no secret");
    }

    #[tokio::test]
    async fn only_the_right_holder_switches_the_mode() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "W"]).await;
        let ch = w.v1.id.clone();
        joined(voice_join(&mut w.m[0].0, &ch).await);
        for (c, _) in &mut w.m {
            settle(c).await;
        }
        settle(&mut w.o).await;
        let a = &mut w.m[0].0;
        let req = a.send(ClientMsg::SetVoiceEncryption { channel_id: ch.clone(), on: true }).await;
        assert_eq!(err_code(&a.next().await, req), ERR_FORBIDDEN);
        assert!(w.m[1].0.quiet(200).await);

        set_e2e(&mut w.o, &ch, true).await;
        for c in [&mut w.o, &mut w.m[1].0] {
            match next_voice(c).await {
                ServerMsg::ChannelUpserted { channel } => assert!(channel.e2e && channel.id == ch),
                other => panic!("{other:?}"),
            }
        }
        // An occupant learns who switched before the (nameless) channel update.
        let a = &mut w.m[0].0;
        assert_eq!(a.next().await, ServerMsg::VoiceModeChanged { channel_id: ch.clone(), e2e: true, by: w.oid.clone() });
        match a.next().await {
            ServerMsg::ChannelUpserted { channel } => assert!(channel.e2e),
            other => panic!("{other:?}"),
        }
        assert!(a.quiet(300).await, "no secret when turning e2e on");
        assert!(w.m[1].0.quiet(100).await, "VoiceModeChanged goes to the occupants only");
        // Text channels have no mode.
        let req = w.o.send(ClientMsg::SetVoiceEncryption { channel_id: w.text.id.clone(), on: true }).await;
        assert_eq!(err_code(&next_voice(&mut w.o).await, req), ERR_INVALID);
    }

    #[tokio::test]
    async fn e2e_channel_never_hands_out_a_secret() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let ch = w.v1.id.clone();
        set_e2e(&mut w.o, &ch, true).await;
        for (c, _) in &mut w.m {
            settle(c).await;
        }
        let (_, _, secret) = joined(voice_join(&mut w.m[0].0, &ch).await);
        assert_eq!(secret, None);
        let (_, _, secret) = joined(voice_join(&mut w.m[1].0, &ch).await);
        assert_eq!(secret, None);
        settle(&mut w.m[0].0).await;
        settle(&mut w.m[1].0).await;
        let req = w.m[1].0.send(ClientMsg::VoiceLeave).await;
        assert_eq!(next_voice(&mut w.m[1].0).await, ServerMsg::Ok { req });
        let b_id = w.m[1].1.clone();
        let a = &mut w.m[0].0;
        assert_eq!(next_voice(a).await, ServerMsg::VoicePeerLeft { user_id: b_id.clone() });
        assert_eq!(next_voice(a).await, gone(&b_id));
        assert!(a.quiet(5000).await, "no VoiceSecret in e2e mode");
    }

    #[tokio::test]
    async fn turning_e2e_off_issues_a_secret() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let ch = w.v1.id.clone();
        let (_, _, first) = joined(voice_join(&mut w.m[0].0, &ch).await);
        let first = first.unwrap();
        set_e2e(&mut w.o, &ch, true).await;
        settle(&mut w.m[0].0).await;
        set_e2e(&mut w.o, &ch, false).await;
        let a = &mut w.m[0].0;
        assert_eq!(a.next().await, ServerMsg::VoiceModeChanged { channel_id: ch.clone(), e2e: false, by: w.oid.clone() });
        assert!(matches!(a.next().await, ServerMsg::ChannelUpserted { channel } if !channel.e2e));
        match a.next().await {
            ServerMsg::VoiceSecret { secret } => {
                assert!(secret.epoch > first.epoch, "a fresh generation");
                assert_ne!(secret.secret, first.secret);
            }
            other => panic!("{other:?}"),
        }
        // Switching to the mode it already has changes nothing.
        set_e2e(&mut w.o, &ch, false).await;
        assert!(w.m[0].0.quiet(300).await);
    }

    #[tokio::test]
    async fn keys_are_relayed_only_inside_the_channel() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C"]).await;
        let (ch1, ch2) = (w.v1.id.clone(), w.v2.id.clone());
        set_e2e(&mut w.o, &ch1, true).await;
        set_e2e(&mut w.o, &ch2, true).await;
        let (a_id, b_id, c_id) = (w.m[0].1.clone(), w.m[1].1.clone(), w.m[2].1.clone());
        joined(voice_join(&mut w.m[0].0, &ch1).await);
        joined(voice_join(&mut w.m[1].0, &ch1).await);
        joined(voice_join(&mut w.m[2].0, &ch2).await);
        for (c, _) in &mut w.m {
            settle(c).await;
        }
        let (kb, kc) = (key_out(&b_id, true), key_out(&c_id, false));
        let req = w.m[0].0.send(ClientMsg::VoiceKeys { keys: vec![kb.clone(), kc] }).await;
        assert_eq!(w.m[0].0.next().await, ServerMsg::Ok { req });
        assert_eq!(
            w.m[1].0.next().await,
            ServerMsg::VoiceKey { from: a_id, slot: 0, epoch: kb.epoch, kem: kb.kem.clone(), wrapped: kb.wrapped.clone(), sig: kb.sig.clone() }
        );
        assert!(w.m[2].0.quiet(300).await, "another channel gets nothing");

        let a = &mut w.m[0].0;
        let too_many: Vec<VoiceKeyOut> = (0..25).map(|_| key_out(&b_id, false)).collect();
        let req = a.send(ClientMsg::VoiceKeys { keys: too_many }).await;
        assert_eq!(err_code(&a.next().await, req), ERR_INVALID);
        let mut short = key_out(&b_id, false);
        short.wrapped = B64.encode([1u8; 47]);
        let mut bad_kem = key_out(&b_id, true);
        bad_kem.kem = Some(B64.encode([1u8; 1088]));
        let mut bad_sig = key_out(&b_id, false);
        bad_sig.sig = "not base64!".into();
        for k in [short, bad_kem, bad_sig, key_out(&b_id, false)] {
            let req = a.send(ClientMsg::VoiceKeys { keys: vec![key_out(&b_id, false), k] }).await;
            assert_eq!(err_code(&a.next().await, req), ERR_INVALID);
        }
        assert!(w.m[1].0.quiet(200).await, "a refused message relays nothing, not even its valid entries (also: one entry per recipient)");

        // Standard mode: no key messages.
        set_e2e(&mut w.o, &ch2, false).await;
        let c = &mut w.m[2].0;
        settle(c).await;
        let req = c.send(ClientMsg::VoiceKeys { keys: vec![key_out(&c_id, false)] }).await;
        assert_eq!(err_code(&c.next().await, req), ERR_INVALID);
        // Not in voice: no key messages either.
        let req = w.o.send(ClientMsg::VoiceKeys { keys: vec![] }).await;
        assert_eq!(err_code(&next_non_event(&mut w.o).await, req), ERR_INVALID);
    }

    /// The test servers' `VOICE_CHANNEL_MAX` for the command-limit tests:
    /// small, so the burst is the floor of 100 and the tests stay fast.
    const SMALL_MAX: usize = 10;

    /// The most commands that may pass the bucket in `elapsed`: the burst,
    /// the refill, and a token of slack for rounding.
    fn command_allowance(elapsed: Duration) -> usize {
        command_burst(SMALL_MAX) as usize + (elapsed.as_secs_f64() * COMMANDS_PER_SEC).ceil() as usize + 1
    }

    #[test]
    fn the_command_burst_covers_two_keys_per_occupant() {
        assert_eq!(command_burst(100), 250.0, "the default VOICE_CHANNEL_MAX");
        assert_eq!(command_burst(SMALL_MAX), 100.0, "the floor");
        assert_eq!(command_burst(1000), 2050.0);
        for max in [1, 10, 100, 1000] {
            assert!(command_burst(max) >= (2 * max) as f64);
        }
    }

    #[tokio::test]
    async fn commands_beyond_the_burst_get_limit_and_the_connection_stays() {
        let (run, _d) = spawn_cfg(|cfg| cfg.voice_channel_max = SMALL_MAX).await;
        let (mut a, _) = member(&run, "A").await;
        settle(&mut a).await;
        let burst = command_burst(SMALL_MAX) as usize;
        let start = std::time::Instant::now();
        let mut reqs = Vec::new();
        for _ in 0..burst + 40 {
            reqs.push(a.send(ClientMsg::Ping).await);
        }
        let (mut accepted, mut limited) = (0, 0);
        for (i, req) in reqs.into_iter().enumerate() {
            match a.next().await {
                ServerMsg::Pong { req: r } => {
                    assert_eq!(r, req);
                    accepted += 1;
                }
                ServerMsg::Error { req: r, code, .. } => {
                    assert!(i >= burst, "command {i} refused within the burst");
                    assert_eq!((r, code.as_str()), (Some(req), ERR_LIMIT));
                    limited += 1;
                }
                other => panic!("{other:?}"),
            }
        }
        let allowed = command_allowance(start.elapsed());
        assert!(limited >= 1, "nothing beyond the burst was refused ({accepted} accepted)");
        assert!(accepted <= allowed, "{accepted} accepted, at most {allowed} allowed");
        tokio::time::sleep(Duration::from_millis(1000)).await;
        let req = a.send(ClientMsg::Ping).await;
        assert_eq!(a.next().await, ServerMsg::Pong { req }, "not closed, and usable again");
    }

    #[tokio::test]
    async fn a_voice_keys_flood_is_bounded_by_the_command_limit() {
        let (run, _d) = spawn_cfg(|cfg| cfg.voice_channel_max = SMALL_MAX).await;
        let mut w = world(&run, &["A", "B"]).await;
        let ch = w.v1.id.clone();
        set_e2e(&mut w.o, &ch, true).await;
        let b_id = w.m[1].1.clone();
        joined(voice_join(&mut w.m[0].0, &ch).await);
        joined(voice_join(&mut w.m[1].0, &ch).await);
        for (c, _) in &mut w.m {
            settle(c).await;
        }
        let burst = command_burst(SMALL_MAX) as usize;
        let sent = 3 * burst;
        let start = std::time::Instant::now();
        let a = &mut w.m[0].0;
        for _ in 0..sent {
            a.send(ClientMsg::VoiceKeys { keys: vec![key_out(&b_id, false)] }).await;
        }
        let mut relayed = 0;
        while !w.m[1].0.quiet(300).await {
            relayed += 1;
        }
        let allowed = command_allowance(start.elapsed());
        assert!(relayed >= burst, "{relayed} key messages reached B, the burst is {burst}");
        assert!(relayed < sent, "nothing of {sent} was refused");
        assert!(relayed <= allowed, "{relayed} key messages reached B, at most {allowed} allowed");
    }

    #[tokio::test]
    async fn keys_for_every_occupant_twice_pass_in_one_burst() {
        // A present member answers a mass rejoin (a server restart): one
        // `VoiceKeys` per newcomer, two while a rotation is pending.
        let (run, _d) = spawn_cfg(|cfg| cfg.voice_channel_max = SMALL_MAX).await;
        let mut w = world(&run, &["A", "B"]).await;
        let ch = w.v1.id.clone();
        set_e2e(&mut w.o, &ch, true).await;
        let b_id = w.m[1].1.clone();
        joined(voice_join(&mut w.m[0].0, &ch).await);
        joined(voice_join(&mut w.m[1].0, &ch).await);
        for (c, _) in &mut w.m {
            settle(c).await;
        }
        // Two key messages for every possible occupant, plus room for the
        // rest of a rejoin, all at once.
        let n = 2 * SMALL_MAX + 50;
        let a = &mut w.m[0].0;
        let mut reqs = Vec::new();
        for _ in 0..n {
            reqs.push(a.send(ClientMsg::VoiceKeys { keys: vec![key_out(&b_id, false)] }).await);
        }
        for req in reqs {
            assert_eq!(next_non_event(a).await, ServerMsg::Ok { req }, "refused within the burst");
        }
        let mut relayed = 0;
        while !w.m[1].0.quiet(300).await {
            relayed += 1;
        }
        assert_eq!(relayed, n, "every key message reached B");
    }

    #[tokio::test]
    async fn key_request_is_relayed() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C"]).await;
        let ch = w.v1.id.clone();
        let (a_id, b_id) = (w.m[0].1.clone(), w.m[1].1.clone());
        joined(voice_join(&mut w.m[0].0, &ch).await);
        joined(voice_join(&mut w.m[1].0, &ch).await);
        joined(voice_join(&mut w.m[2].0, &w.v2.id).await);
        for (c, _) in &mut w.m {
            settle(c).await;
        }
        let req = w.m[1].0.send(ClientMsg::VoiceKeyRequest { from: a_id.clone(), slot: 0 }).await;
        assert_eq!(w.m[1].0.next().await, ServerMsg::Ok { req });
        assert_eq!(w.m[0].0.next().await, ServerMsg::VoiceKeyRequested { by: b_id, slot: 0 });
        // From another channel: not relayed.
        let req = w.m[2].0.send(ClientMsg::VoiceKeyRequest { from: a_id, slot: 0 }).await;
        assert_eq!(w.m[2].0.next().await, ServerMsg::Ok { req });
        assert!(w.m[0].0.quiet(300).await);
    }

    #[tokio::test]
    async fn leave_without_voice_is_reported() {
        let (run, _d) = spawn(None).await;
        let (mut a, _) = member(&run, "A").await;
        let req = a.send(ClientMsg::VoiceLeave).await;
        assert_eq!(err_code(&a.next().await, req), ERR_NOT_IN_VOICE);
        let req = a.send(ClientMsg::VoiceSetState { muted: true, deafened: false }).await;
        assert_eq!(err_code(&a.next().await, req), ERR_NOT_IN_VOICE);
        let req = a.send(ClientMsg::VoiceKeyRequest { from: "x".into(), slot: 0 }).await;
        assert_eq!(err_code(&a.next().await, req), ERR_NOT_IN_VOICE);
    }

    #[tokio::test]
    async fn voice_state_is_broadcast() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "W"]).await;
        let ch = w.v1.id.clone();
        let a_id = w.m[0].1.clone();
        joined(voice_join(&mut w.m[0].0, &ch).await);
        settle(&mut w.m[0].0).await;
        settle(&mut w.m[1].0).await;
        let req = w.m[0].0.send(ClientMsg::VoiceSetState { muted: true, deafened: true }).await;
        assert_eq!(w.m[0].0.next().await, ServerMsg::Ok { req });
        let want = ServerMsg::VoiceState {
            user_id: a_id.clone(),
            state: Some(VoiceStateInfo { user_id: a_id, channel_id: ch, muted: true, deafened: true, commander: false, server_muted: false }),
        };
        assert_eq!(w.m[0].0.next().await, want);
        assert_eq!(w.m[1].0.next().await, want);
    }

    #[tokio::test]
    async fn can_speak_follows_the_owner_claim() {
        let (run, _d) = spawn(None).await;
        // No owner yet: build the channel in the store, and take SPEAK from members.
        let ch = run
            .db()
            .call(|c| {
                c.execute("UPDATE roles SET perms = ?1 WHERE id = 'member'", [(perm::SEE_CHANNEL | perm::JOIN) as i64])?;
                let cat = crate::store::create_category(c, "Einsatz")?;
                Ok(crate::store::create_channel(c, &cat.id, ChannelKind::Voice, "Brücke")?)
            })
            .await
            .unwrap();
        let (mut a, _) = member(&run, "A").await;
        let sid = new_sid();
        let sign = a.sign.clone();
        joined(voice_join_as(&mut a, &ch.id, sid, &sign).await);
        settle(&mut a).await;
        assert!(!run.voice.session(&sid).unwrap().can_speak);
        let req = a.send(ClientMsg::ClaimOwner { code: run.new_owner_code().await.unwrap() }).await;
        assert_eq!(a.next().await, ServerMsg::Ok { req });
        assert!(run.voice.session(&sid).unwrap().can_speak, "re-evaluated with the MemberUpserted");
        assert!(matches!(a.next().await, ServerMsg::MemberUpserted { .. }));
    }

    // ---------------------------------------------- whisper targets, commander

    fn is_target_msg(m: &ServerMsg) -> bool {
        matches!(
            m,
            ServerMsg::VoiceTarget { .. } | ServerMsg::VoiceTargetPeer { .. } | ServerMsg::VoiceTargetDropped { .. } | ServerMsg::VoiceSource { .. }
        )
    }

    /// The next message `want` accepts; everything else is skipped.
    async fn until(c: &mut TestClient, want: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
        loop {
            let m = c.next().await;
            if want(&m) {
                return m;
            }
        }
    }

    /// True if nothing `unwanted` accepts arrives until the socket has been
    /// quiet for 200 ms.
    async fn none_of(c: &mut TestClient, unwanted: impl Fn(&ServerMsg) -> bool) -> bool {
        loop {
            match tokio::time::timeout(Duration::from_millis(200), c.next()).await {
                Err(_) => return true,
                Ok(m) if unwanted(&m) => return false,
                Ok(_) => {}
            }
        }
    }

    /// Sends a `VoiceTargetSet`; returns its answer (`VoiceTarget` or `Error`).
    pub(crate) async fn target_set(c: &mut TestClient, slot: u8, channels: &[&str], users: &[&str]) -> ServerMsg {
        let msg = ClientMsg::VoiceTargetSet {
            slot,
            channels: channels.iter().map(|s| s.to_string()).collect(),
            users: users.iter().map(|s| s.to_string()).collect(),
        };
        let req = c.send(msg).await;
        until(c, |m| matches!(m, ServerMsg::VoiceTarget { req: Some(r), .. } | ServerMsg::Error { req: Some(r), .. } if *r == req)).await
    }

    /// (user, kind, carries the remote) per member, and the dropped channels.
    fn target_reply(m: ServerMsg) -> (Vec<(String, WhisperKind, bool)>, Vec<String>) {
        match m {
            ServerMsg::VoiceTarget { members, dropped, .. } => (members.into_iter().map(|x| (x.user_id, x.kind, x.remote.is_some())).collect(), dropped),
            other => panic!("expected VoiceTarget, got {other:?}"),
        }
    }

    /// (slot, user, kind, on, carries the remote) of a `VoiceSource`.
    fn source(m: ServerMsg) -> (u8, String, WhisperKind, bool, bool) {
        match m {
            ServerMsg::VoiceSource { slot, from, on } => (slot, from.user_id, from.kind, on, from.remote.is_some()),
            other => panic!("expected VoiceSource, got {other:?}"),
        }
    }

    /// The same of a `VoiceTargetPeer`.
    fn peer(m: ServerMsg) -> (u8, String, WhisperKind, bool, bool) {
        match m {
            ServerMsg::VoiceTargetPeer { slot, member, on } => (slot, member.user_id, member.kind, on, member.remote.is_some()),
            other => panic!("expected VoiceTargetPeer, got {other:?}"),
        }
    }

    async fn next_target(c: &mut TestClient) -> ServerMsg {
        until(c, is_target_msg).await
    }

    /// Sends a command and returns its answer (`Ok`, `Error`, a list).
    pub(crate) async fn ask(c: &mut TestClient, msg: ClientMsg) -> ServerMsg {
        let req = c.send(msg).await;
        until(c, |m| match m {
            ServerMsg::Ok { req: r } | ServerMsg::Bans { req: r, .. } | ServerMsg::Audit { req: r, .. } | ServerMsg::Error { req: Some(r), .. } => *r == req,
            _ => false,
        })
        .await
    }

    async fn commander(c: &mut TestClient, user: &str, on: bool) -> ServerMsg {
        ask(c, ClientMsg::VoiceCommander { user_id: user.into(), on }).await
    }

    pub(crate) fn is_ok(m: &ServerMsg) -> bool {
        matches!(m, ServerMsg::Ok { .. })
    }

    fn key_for(to: &str, slot: u8) -> VoiceKeyOut {
        VoiceKeyOut { slot, ..key_out(to, false) }
    }

    #[tokio::test]
    async fn list_with_channels_and_persons_reaches_exactly_them() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C"]).await;
        let (v1, v2, oid) = (w.v1.id.clone(), w.v2.id.clone(), w.oid.clone());
        let (a, b, c) = (w.m[0].1.clone(), w.m[1].1.clone(), w.m[2].1.clone());
        joined(voice_join(&mut w.o, &v1).await);
        joined(voice_join(&mut w.m[0].0, &v2).await);
        joined(voice_join(&mut w.m[1].0, &v1).await);
        // The owner may whisper into channels: A through its channel, B as a
        // person (in the owner's own channel, so its keys are known), C is
        // not in voice, and the unknown channel matches nobody.
        let (mut members, dropped) = target_reply(target_set(&mut w.o, 1, &[&v2, "no-such-channel"], &[&b, &c]).await);
        members.sort_by(|x, y| x.0.cmp(&y.0));
        let mut want = vec![(a.clone(), WhisperKind::Announce, true), (b.clone(), WhisperKind::Direct, false)];
        want.sort_by(|x, y| x.0.cmp(&y.0));
        assert_eq!(members, want);
        assert!(dropped.is_empty());
        assert_eq!(source(next_target(&mut w.m[0].0).await), (1, oid.clone(), WhisperKind::Announce, true, true));
        assert_eq!(source(next_target(&mut w.m[1].0).await), (1, oid.clone(), WhisperKind::Direct, true, false));
        assert!(none_of(&mut w.m[2].0, is_target_msg).await, "not in voice: not a recipient");
        assert!(none_of(&mut w.o, is_target_msg).await, "the sender's view was the reply");
        // An empty list deletes the target; the recipients hear the source go.
        let (members, _) = target_reply(target_set(&mut w.o, 1, &[], &[]).await);
        assert!(members.is_empty());
        assert_eq!(source(next_target(&mut w.m[0].0).await), (1, oid.clone(), WhisperKind::Direct, false, false));
        assert!(run.voice.target_snapshot(&oid, 1).is_none());
    }

    #[tokio::test]
    async fn without_whisper_channel_a_list_reaches_only_persons() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (v1, v2) = (w.v1.id.clone(), w.v2.id.clone());
        let (a, b) = (w.m[0].1.clone(), w.m[1].1.clone());
        joined(voice_join(&mut w.m[0].0, &v1).await);
        joined(voice_join(&mut w.m[1].0, &v2).await);
        joined(voice_join(&mut w.o, &v2).await);
        // A member has no WHISPER_CHANNEL: the channel part reaches nobody,
        // so the owner in that channel is not a recipient, and B is one
        // directly, not as part of an announcement.
        let (members, dropped) = target_reply(target_set(&mut w.m[0].0, 1, &[&v2], &[&b]).await);
        assert_eq!(members, vec![(b.clone(), WhisperKind::Direct, true)]);
        assert!(dropped.is_empty());
        assert_eq!(source(next_target(&mut w.m[1].0).await), (1, a, WhisperKind::Direct, true, true));
        assert!(none_of(&mut w.o, is_target_msg).await);
    }

    #[tokio::test]
    async fn blocked_member_gets_no_direct_whisper() {
        let dir = tempfile::tempdir().unwrap();
        let run = start(config(&dir, None)).await.unwrap();
        let mut w = world(&run, &["A", "B"]).await;
        let (v1, v2) = (w.v1.id.clone(), w.v2.id.clone());
        let (a, b) = (w.m[0].1.clone(), w.m[1].1.clone());
        joined(voice_join(&mut w.m[0].0, &v1).await);
        joined(voice_join(&mut w.m[1].0, &v2).await);
        // B blocks A before A has a list. Only B is told.
        let req = w.m[1].0.send(ClientMsg::SetWhisperBlock { user_id: a.clone(), on: true }).await;
        assert_eq!(until(&mut w.m[1].0, |m| matches!(m, ServerMsg::WhisperBlock { .. })).await, ServerMsg::WhisperBlock { req, user_id: a.clone(), on: true });
        let (members, _) = target_reply(target_set(&mut w.m[0].0, 1, &[], &[&b]).await);
        assert!(members.is_empty(), "the blocked sender reaches nobody");
        assert!(none_of(&mut w.m[1].0, is_target_msg).await);
        assert!(none_of(&mut w.m[0].0, |m| matches!(m, ServerMsg::WhisperBlock { .. })).await, "the blocked one is not told");
        // Unblocking and blocking again while the list stands.
        w.m[1].0.send(ClientMsg::SetWhisperBlock { user_id: a.clone(), on: false }).await;
        assert_eq!(peer(next_target(&mut w.m[0].0).await), (1, b.clone(), WhisperKind::Direct, true, true));
        assert_eq!(source(next_target(&mut w.m[1].0).await), (1, a.clone(), WhisperKind::Direct, true, true));
        w.m[1].0.send(ClientMsg::SetWhisperBlock { user_id: a.clone(), on: true }).await;
        assert_eq!(peer(next_target(&mut w.m[0].0).await), (1, b.clone(), WhisperKind::Direct, false, false));
        assert_eq!(source(next_target(&mut w.m[1].0).await), (1, a.clone(), WhisperKind::Direct, false, false));
        // Oneself and a stranger cannot be blocked.
        assert_eq!(code(&ask(&mut w.m[1].0, ClientMsg::SetWhisperBlock { user_id: b.clone(), on: true }).await), ERR_INVALID);
        assert_eq!(code(&ask(&mut w.m[1].0, ClientMsg::SetWhisperBlock { user_id: "nobody".into(), on: true }).await), ERR_NOT_FOUND);

        // The block list survives a restart and is in force before anyone asks.
        let (a_sign, b_sign) = (w.m[0].0.sign.clone(), w.m[1].0.sign.clone());
        run.shutdown().await;
        drop(w);
        let run = start(config(&dir, None)).await.unwrap();
        let (mut ca, reply) = login(&run, &a_sign, &a).await;
        assert!(matches!(reply, ServerMsg::Welcome { .. }));
        let (mut cb, reply) = login(&run, &b_sign, &b).await;
        match reply {
            ServerMsg::Welcome { snapshot, .. } => assert_eq!(snapshot.whisper_blocks, vec![a.clone()], "B's own list rides its snapshot"),
            other => panic!("{other:?}"),
        }
        joined(voice_join(&mut ca, &v1).await);
        joined(voice_join(&mut cb, &v2).await);
        let (members, _) = target_reply(target_set(&mut ca, 1, &[], &[&b]).await);
        assert!(members.is_empty());
        assert!(none_of(&mut cb, is_target_msg).await);
        run.shutdown().await;
    }

    #[tokio::test]
    async fn circle_reaches_only_commanders_of_the_category() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C"]).await;
        let (v1, v2, cat1) = (w.v1.id.clone(), w.v2.id.clone(), w.v1.category_id.clone());
        let (a, b, c) = (w.m[0].1.clone(), w.m[1].1.clone(), w.m[2].1.clone());
        let cat2 = make_category(&mut w.o, &mut w.m[0].0, "Reserve").await;
        let v3 = make_channel(&mut w.o, &mut w.m[0].0, &cat2.id, ChannelKind::Voice, "Lager").await.id;
        joined(voice_join(&mut w.m[0].0, &v1).await);
        joined(voice_join(&mut w.m[1].0, &v2).await);
        joined(voice_join(&mut w.m[2].0, &v3).await);
        // The owner appoints; the appointed need no right of their own.
        assert!(is_ok(&commander(&mut w.o, &a, true).await));
        assert_eq!(next_target(&mut w.m[0].0).await, ServerMsg::VoiceTarget { req: None, slot: 9, members: vec![], dropped: vec![] });
        assert!(is_ok(&commander(&mut w.o, &b, true).await));
        assert_eq!(target_reply(next_target(&mut w.m[1].0).await).0, vec![(a.clone(), WhisperKind::Command, true)], "B gets its circle whole");
        // A hears of B twice, as a recipient of its circle and as a source;
        // whichever comes first (the order follows the ids) carries B's keys.
        let mut two = vec![next_target(&mut w.m[0].0).await, next_target(&mut w.m[0].0).await];
        two.sort_by_key(|m| matches!(m, ServerMsg::VoiceSource { .. }));
        let (as_peer, as_source) = (peer(two.remove(0)), source(two.remove(0)));
        assert_eq!((as_peer.0, &as_peer.1, as_peer.2, as_peer.3), (9, &b, WhisperKind::Command, true));
        assert_eq!((as_source.0, &as_source.1, as_source.2, as_source.3), (9, &b, WhisperKind::Command, true));
        assert!(as_peer.4 != as_source.4, "the remote is sent exactly once");
        assert_eq!(source(next_target(&mut w.m[1].0).await), (9, a.clone(), WhisperKind::Command, true, false));
        // Another category is another circle.
        assert!(is_ok(&commander(&mut w.o, &c, true).await));
        assert_eq!(next_target(&mut w.m[2].0).await, ServerMsg::VoiceTarget { req: None, slot: 9, members: vec![], dropped: vec![] });
        assert!(none_of(&mut w.m[0].0, is_target_msg).await && none_of(&mut w.m[1].0, is_target_msg).await);
        let voice = newcomer_voice(&run).await;
        assert_eq!(voice.len(), 3);
        assert!(voice.iter().all(|v| v.commander), "everyone sees the status: {voice:?}");
        // The channel moves into the first category: its commander joins that circle.
        assert!(is_ok(&ask(&mut w.o, ClientMsg::MoveChannel { id: v3, category_id: cat1, position: 0 }).await));
        let mut got = Vec::new();
        for _ in 0..4 {
            got.push(match next_target(&mut w.m[2].0).await {
                ServerMsg::VoiceTargetPeer { slot: 9, member, on: true } => ("peer", member.user_id, member.kind),
                ServerMsg::VoiceSource { slot: 9, from, on: true } => ("source", from.user_id, from.kind),
                other => panic!("{other:?}"),
            });
        }
        got.sort_by(|x, y| (x.0, &x.1).cmp(&(y.0, &y.1)));
        let mut want = vec![("peer", a.clone(), WhisperKind::Command), ("peer", b.clone(), WhisperKind::Command), ("source", a, WhisperKind::Command), ("source", b, WhisperKind::Command)];
        want.sort_by(|x, y| (x.0, &x.1).cmp(&(y.0, &y.1)));
        assert_eq!(got, want);
        assert_eq!(run.voice.target_snapshot(&c, 9).unwrap().0.len(), 2);
    }

    #[tokio::test]
    async fn second_commander_is_refused_and_rehanging_works() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (v1, oid) = (w.v1.id.clone(), w.oid.clone());
        let (a, b) = (w.m[0].1.clone(), w.m[1].1.clone());
        // A becomes a second owner: it holds CHANNEL_COMMANDER and MANAGE_COMMANDERS.
        let code_a = run.new_owner_code().await.unwrap();
        assert!(is_ok(&ask(&mut w.m[0].0, ClientMsg::ClaimOwner { code: code_a }).await));
        joined(voice_join(&mut w.o, &v1).await);
        joined(voice_join(&mut w.m[0].0, &v1).await);
        joined(voice_join(&mut w.m[1].0, &v1).await);
        // A plain member can neither take the status nor appoint.
        assert_eq!(code(&commander(&mut w.m[1].0, &b, true).await), ERR_FORBIDDEN);
        assert_eq!(code(&commander(&mut w.m[1].0, &a, true).await), ERR_FORBIDDEN);
        // The first take wins, the second is refused.
        assert!(is_ok(&commander(&mut w.o, &oid, true).await));
        assert_eq!(code(&commander(&mut w.m[0].0, &a, true).await), ERR_COMMANDER_TAKEN);
        assert_eq!(run.voice.commander_of(&v1), Some(oid.clone()));
        // Appointing re-hangs: everyone hears the old one lose it, then the new one gain it.
        settle(&mut w.m[1].0).await;
        assert!(is_ok(&commander(&mut w.m[0].0, &b, true).await));
        let flag = |m: ServerMsg| match m {
            ServerMsg::VoiceState { user_id, state: Some(st) } => (user_id, st.commander),
            other => panic!("{other:?}"),
        };
        assert_eq!(flag(next_voice(&mut w.m[1].0).await), (oid.clone(), false));
        assert_eq!(flag(next_voice(&mut w.m[1].0).await), (b.clone(), true));
        let voice = newcomer_voice(&run).await;
        assert_eq!(voice.iter().filter(|v| v.commander).map(|v| v.user_id.clone()).collect::<Vec<_>>(), vec![b.clone()]);
        // The appointed one may resign, but cannot take it back without the right.
        assert!(is_ok(&commander(&mut w.m[1].0, &b, false).await));
        assert_eq!(code(&commander(&mut w.m[1].0, &b, true).await), ERR_FORBIDDEN);
        assert_eq!(run.voice.commander_of(&v1), None);
        // Someone outside voice cannot be a commander.
        assert_eq!(code(&commander(&mut w.o, "nobody", true).await), ERR_NOT_IN_VOICE);
    }

    #[tokio::test]
    async fn commander_status_ends_on_leave() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (v1, v2) = (w.v1.id.clone(), w.v2.id.clone());
        let (a, b) = (w.m[0].1.clone(), w.m[1].1.clone());
        joined(voice_join(&mut w.m[0].0, &v1).await);
        joined(voice_join(&mut w.m[1].0, &v2).await);
        assert!(is_ok(&commander(&mut w.o, &a, true).await));
        assert!(is_ok(&commander(&mut w.o, &b, true).await));
        assert!(run.voice.in_target(&b, 9, &a) && run.voice.in_target(&a, 9, &b));
        assert!(none_of(&mut w.m[1].0, |_| false).await, "drained");
        // A leaves voice: its circle ends and it leaves B's.
        assert!(is_ok(&ask(&mut w.m[0].0, ClientMsg::VoiceLeave).await));
        let mut got = vec![next_target(&mut w.m[1].0).await, next_target(&mut w.m[1].0).await];
        got.sort_by_key(|m| matches!(m, ServerMsg::VoiceTargetPeer { .. }));
        assert_eq!(source(got.remove(0)), (9, a.clone(), WhisperKind::Command, false, false));
        assert_eq!(peer(got.remove(0)), (9, a.clone(), WhisperKind::Command, false, false));
        assert_eq!(run.voice.commander_of(&v1), None);
        assert!(run.voice.target_snapshot(&a, 9).is_none());
        // Back in the channel it is an ordinary occupant.
        joined(voice_join(&mut w.m[0].0, &v1).await);
        let voice = newcomer_voice(&run).await;
        assert_eq!(voice.iter().filter(|v| v.commander).map(|v| v.user_id.clone()).collect::<Vec<_>>(), vec![b]);
        assert!(none_of(&mut w.m[1].0, is_target_msg).await);
    }

    #[tokio::test]
    async fn recipient_set_follows_join_leave_and_switch() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let (v1, v2, oid) = (w.v1.id.clone(), w.v2.id.clone(), w.oid.clone());
        let a = w.m[0].1.clone();
        joined(voice_join(&mut w.o, &v1).await);
        let (members, _) = target_reply(target_set(&mut w.o, 1, &[&v2], &[&a]).await);
        assert!(members.is_empty(), "nobody there yet");
        // A joins the listed channel: an announcement recipient, with its keys.
        let (s1, ..) = joined(voice_join(&mut w.m[0].0, &v2).await);
        match next_target(&mut w.o).await {
            ServerMsg::VoiceTargetPeer { slot: 1, member, on: true } => {
                assert_eq!((member.user_id.as_str(), member.sid.as_str(), member.kind), (a.as_str(), s1.sid.as_str(), WhisperKind::Announce));
                let remote = member.remote.expect("first mention of this session");
                assert_eq!((remote.index, remote.channel_id), (s1.index, v2.clone()));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(source(next_target(&mut w.m[0].0).await), (1, oid.clone(), WhisperKind::Announce, true, true));
        // A switches into the sender's channel: the old session goes, the new
        // one comes as a direct recipient (the person entry), known as a
        // channel peer, so without the remote.
        let (s2, ..) = joined(voice_join(&mut w.m[0].0, &v1).await);
        match next_target(&mut w.o).await {
            ServerMsg::VoiceTargetPeer { slot: 1, member, on: false } => assert_eq!(member.sid, s1.sid, "the session that ended"),
            other => panic!("{other:?}"),
        }
        match next_target(&mut w.o).await {
            ServerMsg::VoiceTargetPeer { slot: 1, member, on: true } => {
                assert_eq!((member.sid.as_str(), member.kind, member.remote.is_none()), (s2.sid.as_str(), WhisperKind::Direct, true));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(source(next_target(&mut w.m[0].0).await), (1, oid.clone(), WhisperKind::Direct, true, false));
        // A leaves voice.
        assert!(is_ok(&ask(&mut w.m[0].0, ClientMsg::VoiceLeave).await));
        match next_target(&mut w.o).await {
            ServerMsg::VoiceTargetPeer { slot: 1, member, on: false } => assert_eq!(member.sid, s2.sid),
            other => panic!("{other:?}"),
        }
        // The sender's lists end with its voice session.
        joined(voice_join(&mut w.o, &v1).await);
        joined(voice_join(&mut w.m[0].0, &v2).await);
        assert!(none_of(&mut w.o, is_target_msg).await && none_of(&mut w.m[0].0, is_target_msg).await);
        assert!(run.voice.target_snapshot(&oid, 1).is_none());
    }

    #[tokio::test]
    async fn target_set_is_rate_limited() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (v1, a_id, b) = (w.v1.id.clone(), w.m[0].1.clone(), w.m[1].1.clone());
        let a = &mut w.m[0].0;
        // Refused ones count too: each may have cost a recomputation.
        assert_eq!(code(&target_set(a, 1, &[], &[&b]).await), ERR_NOT_IN_VOICE);
        joined(voice_join(a, &v1).await);
        assert_eq!(code(&target_set(a, 0, &[], &[&b]).await), ERR_INVALID);
        assert_eq!(code(&target_set(a, 9, &[], &[&b]).await), ERR_INVALID);
        let many: Vec<String> = (0..=MAX_LIST_USERS).map(|i| format!("u{i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(code(&target_set(a, 1, &[], &many).await), ERR_INVALID);
        assert_eq!(code(&target_set(a, 1, &[], &[&b, &b]).await), ERR_INVALID);
        for slot in [1, 2, 8] {
            assert!(matches!(target_set(a, slot, &[], &[&b]).await, ServerMsg::VoiceTarget { .. }));
        }
        // The burst of eight is used up.
        assert_eq!(code(&target_set(a, 3, &[], &[&b]).await), ERR_LIMIT);
        assert!(run.voice.target_snapshot(&a_id, 3).is_none(), "refused, not applied");
        // Other commands are not affected.
        let req = a.send(ClientMsg::Ping).await;
        assert_eq!(a.next().await, ServerMsg::Pong { req });
    }

    #[tokio::test]
    async fn keys_for_a_slot_reach_only_its_recipients() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C"]).await;
        let (v1, v2) = (w.v1.id.clone(), w.v2.id.clone());
        let (a, b, c) = (w.m[0].1.clone(), w.m[1].1.clone(), w.m[2].1.clone());
        // All three sit in standard channels: whisper keys do not depend on the mode.
        joined(voice_join(&mut w.m[0].0, &v1).await);
        joined(voice_join(&mut w.m[1].0, &v2).await);
        joined(voice_join(&mut w.m[2].0, &v2).await);
        target_reply(target_set(&mut w.m[0].0, 1, &[], &[&b]).await);
        let is_key = |m: &ServerMsg| matches!(m, ServerMsg::VoiceKey { .. });
        // To the recipient of slot 1, to a non-recipient, to a slot without a
        // list, and to the circle of someone who is no commander.
        let keys = vec![key_for(&b, 1), key_for(&c, 1), key_for(&b, 2), key_for(&b, 9)];
        assert!(is_ok(&ask(&mut w.m[0].0, ClientMsg::VoiceKeys { keys }).await));
        match until(&mut w.m[1].0, is_key).await {
            ServerMsg::VoiceKey { from, slot, .. } => assert_eq!((from, slot), (a.clone(), 1)),
            other => panic!("{other:?}"),
        }
        assert!(none_of(&mut w.m[1].0, is_key).await, "nothing for the other slots");
        assert!(none_of(&mut w.m[2].0, is_key).await, "not a recipient");
        // A channel key has no place in a standard channel.
        assert_eq!(code(&ask(&mut w.m[0].0, ClientMsg::VoiceKeys { keys: vec![key_for(&b, 0)] }).await), ERR_INVALID);
        assert_eq!(code(&ask(&mut w.m[0].0, ClientMsg::VoiceKeys { keys: vec![key_for(&b, 10)] }).await), ERR_INVALID);
        // As commanders, A and B exchange circle keys; C still gets none.
        assert!(is_ok(&commander(&mut w.o, &a, true).await));
        assert!(is_ok(&commander(&mut w.o, &b, true).await));
        assert!(is_ok(&ask(&mut w.m[0].0, ClientMsg::VoiceKeys { keys: vec![key_for(&b, 9), key_for(&c, 9)] }).await));
        match until(&mut w.m[1].0, is_key).await {
            ServerMsg::VoiceKey { from, slot, .. } => assert_eq!((from, slot), (a.clone(), 9)),
            other => panic!("{other:?}"),
        }
        assert!(none_of(&mut w.m[2].0, is_key).await);
        // Once the recipient left the target, its key is no longer relayed.
        target_reply(target_set(&mut w.m[0].0, 1, &[], &[&c]).await);
        assert!(is_ok(&ask(&mut w.m[0].0, ClientMsg::VoiceKeys { keys: vec![key_for(&b, 1)] }).await));
        assert!(none_of(&mut w.m[1].0, is_key).await);
    }

    #[tokio::test]
    async fn key_request_from_a_non_recipient_is_dropped() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C", "D"]).await;
        let (v1, v2) = (w.v1.id.clone(), w.v2.id.clone());
        let (a, b) = (w.m[0].1.clone(), w.m[1].1.clone());
        joined(voice_join(&mut w.m[0].0, &v1).await);
        joined(voice_join(&mut w.m[1].0, &v2).await);
        joined(voice_join(&mut w.m[2].0, &v2).await);
        target_reply(target_set(&mut w.m[0].0, 1, &[], &[&b]).await);
        let asked = |m: &ServerMsg| matches!(m, ServerMsg::VoiceKeyRequested { .. });
        // The recipient asks: relayed.
        assert!(is_ok(&ask(&mut w.m[1].0, ClientMsg::VoiceKeyRequest { from: a.clone(), slot: 1 }).await));
        assert_eq!(until(&mut w.m[0].0, asked).await, ServerMsg::VoiceKeyRequested { by: b.clone(), slot: 1 });
        // Someone else asks, or the recipient asks for another slot: answered
        // the same way, relayed to nobody.
        assert!(is_ok(&ask(&mut w.m[2].0, ClientMsg::VoiceKeyRequest { from: a.clone(), slot: 1 }).await));
        assert!(is_ok(&ask(&mut w.m[1].0, ClientMsg::VoiceKeyRequest { from: a.clone(), slot: 2 }).await));
        assert!(is_ok(&ask(&mut w.m[1].0, ClientMsg::VoiceKeyRequest { from: a.clone(), slot: 9 }).await));
        assert!(none_of(&mut w.m[0].0, asked).await);
        assert_eq!(code(&ask(&mut w.m[1].0, ClientMsg::VoiceKeyRequest { from: a.clone(), slot: 10 }).await), ERR_INVALID);
        assert_eq!(code(&ask(&mut w.m[3].0, ClientMsg::VoiceKeyRequest { from: a.clone(), slot: 1 }).await), ERR_NOT_IN_VOICE);
        assert!(none_of(&mut w.m[0].0, asked).await);
    }

    // --- text ---

    use super::{broad_fits, AnswerBucket, BroadLimit, TextBucket, TextMessage, BROAD_BURST, BROAD_BURST_WINDOW, BROAD_MINUTE, BROAD_PER_MINUTE};
    use std::time::Instant;

    fn nonce(n: u32) -> String {
        format!("{n:032x}")
    }

    /// Sends a text and returns the stored message from `MsgSent`.
    async fn say(c: &mut TestClient, channel: &str, n: u32, text: &str) -> TextMessage {
        let req = c.send(ClientMsg::MsgSend { channel_id: channel.into(), nonce: nonce(n), text: text.into(), reply_to: None, files: vec![], gif: None }).await;
        match until(c, |m| matches!(m, ServerMsg::MsgSent { req: r, .. } if *r == req) || matches!(m, ServerMsg::Error { req: Some(r), .. } if *r == req)).await {
            ServerMsg::MsgSent { message, .. } => message,
            other => panic!("{other:?}"),
        }
    }

    async fn page(c: &mut TestClient, channel: &str, before: Option<u64>, limit: u32) -> (Vec<TextMessage>, bool) {
        let req = c.send(ClientMsg::MsgHistory { channel_id: channel.into(), before, limit }).await;
        match until(c, |m| matches!(m, ServerMsg::MsgPage { req: r, .. } if *r == req) || matches!(m, ServerMsg::Error { req: Some(r), .. } if *r == req)).await {
            ServerMsg::MsgPage { messages, more, channel_id, .. } => {
                assert_eq!(channel_id, channel);
                (messages, more)
            }
            other => panic!("{other:?}"),
        }
    }

    fn posted(m: ServerMsg) -> TextMessage {
        match m {
            ServerMsg::MsgPosted { message } => message,
            other => panic!("expected MsgPosted, got {other:?}"),
        }
    }

    fn changed(m: ServerMsg) -> TextMessage {
        match m {
            ServerMsg::MsgChanged { message } => message,
            other => panic!("expected MsgChanged, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_message_reaches_every_reader_once_and_stays() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let log = w.text.id.clone();
        let a_id = w.m[0].1.clone();
        let sent = say(&mut w.m[0].0, &log, 1, "  Lage ruhig  ").await;
        assert_eq!((sent.seq, sent.text.as_deref(), sent.author.as_str(), sent.channel_id.as_str()), (1, Some("Lage ruhig"), a_id.as_str(), log.as_str()));
        assert_eq!(sent.origin, run.server_id);
        // The others get it as an event, the sender only as its answer.
        assert_eq!(posted(w.m[1].0.next().await), sent);
        assert_eq!(posted(w.o.next().await), sent);
        assert!(w.m[0].0.quiet(150).await, "the sender is not told twice");
        // The same nonce again (a retry): the stored message, and no second event.
        assert_eq!(say(&mut w.m[0].0, &log, 1, "anders").await, sent);
        assert!(w.m[1].0.quiet(150).await);
        let second = say(&mut w.m[1].0, &log, 1, "verstanden").await;
        assert_eq!(second.seq, 2);
        assert_eq!(posted(w.m[0].0.next().await), second);
        assert_eq!(posted(w.o.next().await), second);
        assert_eq!(page(&mut w.o, &log, None, 50).await, (vec![sent.clone(), second.clone()], false));
        assert_eq!(page(&mut w.o, &log, Some(2), 50).await, (vec![sent], false));
        // A newcomer's snapshot names the head of the channel.
        let code = invite(&run).await;
        let (mut n, ch) = hello(&run).await;
        match n.register(&ch, &code, None, "Neu").await {
            ServerMsg::Welcome { snapshot, .. } => assert_eq!(snapshot.text_heads, vec![singularity_protocol::TextHead { channel_id: log, last_seq: 2 }]),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_reply_reaches_everyone_with_what_it_answers() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let log = w.text.id.clone();
        let a_id = w.m[0].1.clone();
        let first = say(&mut w.m[0].0, &log, 1, "Wer übernimmt die Wache?").await;
        posted(w.m[1].0.next().await);
        posted(w.o.next().await);
        let send = |reply: &str, n: u32| ClientMsg::MsgSend { channel_id: log.clone(), nonce: nonce(n), text: "ich".into(), reply_to: Some(reply.into()), files: vec![], gif: None };
        let req = w.m[1].0.send(send(&first.id, 1)).await;
        let answer = match w.m[1].0.next().await {
            ServerMsg::MsgSent { req: r, message } if r == req => message,
            other => panic!("{other:?}"),
        };
        let reply = answer.reply.clone().expect("the answer names what it answers");
        assert_eq!((reply.id.as_str(), reply.seq, reply.author.as_str(), reply.excerpt.as_deref()), (first.id.as_str(), 1, a_id.as_str(), Some("Wer übernimmt die Wache?")));
        assert_eq!(posted(w.m[0].0.next().await), answer);
        assert_eq!(posted(w.o.next().await), answer);
        assert_eq!(page(&mut w.o, &log, None, 50).await.0, vec![first.clone(), answer]);
        // Nothing can be answered that is not a message of this channel.
        assert_eq!(code(&ask(&mut w.m[1].0, send("nope", 2)).await), ERR_NOT_FOUND);
        assert_eq!(code(&ask(&mut w.m[1].0, send("", 3)).await), ERR_INVALID);
        assert_eq!(code(&ask(&mut w.m[1].0, send(&"x".repeat(200), 4)).await), ERR_INVALID);
    }

    #[tokio::test]
    async fn the_chat_of_a_voice_channel_needs_no_voice_session() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let funk = w.v1.id.clone();
        let sent = say(&mut w.m[0].0, &funk, 1, "wer kommt in den Funk?").await;
        assert_eq!(posted(w.m[1].0.next().await), sent);
        assert_eq!(page(&mut w.m[1].0, &funk, None, 10).await.0, vec![sent]);
        // The text channel is another history.
        assert!(page(&mut w.m[1].0, &w.text.id, None, 10).await.0.is_empty());
    }

    #[tokio::test]
    async fn edits_and_deletions_are_announced_to_everyone() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let log = w.text.id.clone();
        let m = say(&mut w.m[0].0, &log, 1, "Tipfehler").await;
        w.m[1].0.next().await;
        w.o.next().await;
        // Only the author edits.
        assert_eq!(code(&ask(&mut w.m[1].0, ClientMsg::MsgEdit { channel_id: log.clone(), id: m.id.clone(), text: "x".into() }).await), ERR_FORBIDDEN);
        let req = w.m[0].0.send(ClientMsg::MsgEdit { channel_id: log.clone(), id: m.id.clone(), text: "Tippfehler".into() }).await;
        // The actor gets its `Ok` and the event, in that order.
        assert_eq!(w.m[0].0.next().await, ServerMsg::Ok { req });
        let e = changed(w.m[0].0.next().await);
        assert_eq!((e.text.as_deref(), e.seq, e.edited_at.is_some()), (Some("Tippfehler"), 1, true));
        assert_eq!(changed(w.m[1].0.next().await), e);
        assert_eq!(changed(w.o.next().await), e);
        // Another member cannot delete it; the owner (MANAGE_MESSAGES) can.
        assert_eq!(code(&ask(&mut w.m[1].0, ClientMsg::MsgDelete { channel_id: log.clone(), id: m.id.clone() }).await), ERR_FORBIDDEN);
        assert!(is_ok(&ask(&mut w.o, ClientMsg::MsgDelete { channel_id: log.clone(), id: m.id.clone() }).await));
        let d = changed(w.m[0].0.next().await);
        assert_eq!((d.text, d.seq), (None, 1));
        changed(w.m[1].0.next().await);
        // Gone from every later page, and it cannot be deleted or edited again.
        assert_eq!(page(&mut w.m[1].0, &log, None, 50).await.0.iter().map(|m| m.text.clone()).collect::<Vec<_>>(), vec![None]);
        assert_eq!(code(&ask(&mut w.m[0].0, ClientMsg::MsgDelete { channel_id: log.clone(), id: m.id.clone() }).await), ERR_NOT_FOUND);
        assert_eq!(code(&ask(&mut w.m[0].0, ClientMsg::MsgEdit { channel_id: log, id: m.id, text: "zurück".into() }).await), ERR_NOT_FOUND);
    }

    #[tokio::test]
    async fn a_moderator_does_not_delete_the_owners_message() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let log = w.text.id.clone();
        let a_id = w.m[0].1.clone();
        assert!(is_ok(&ask(&mut w.o, ClientMsg::SetMemberRoles { user_id: a_id, roles: vec![ROLE_MODERATOR.into()] }).await));
        let top = say(&mut w.o, &log, 1, "vom Besitzer").await;
        let low = say(&mut w.m[1].0, &log, 2, "vom Mitglied").await;
        let del = |id: &str| ClientMsg::MsgDelete { channel_id: log.clone(), id: id.into() };
        assert_eq!(code(&ask(&mut w.m[0].0, del(&top.id)).await), ERR_FORBIDDEN);
        assert!(is_ok(&ask(&mut w.m[0].0, del(&low.id)).await));
        let (msgs, _) = page(&mut w.m[1].0, &log, None, 10).await;
        assert_eq!(msgs.iter().map(|m| m.text.as_deref()).collect::<Vec<_>>(), vec![Some("vom Besitzer"), None]);
    }

    #[tokio::test]
    async fn bad_text_commands_are_refused() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let log = w.text.id.clone();
        let send = |channel: &str, n: &str, text: &str| ClientMsg::MsgSend { channel_id: channel.into(), nonce: n.into(), text: text.into(), reply_to: None, files: vec![], gif: None };
        assert_eq!(code(&ask(&mut w.m[0].0, send(&log, &nonce(1), "   ")).await), ERR_INVALID);
        assert_eq!(code(&ask(&mut w.m[0].0, send(&log, &nonce(1), &"x".repeat(4001))).await), ERR_INVALID);
        assert_eq!(code(&ask(&mut w.m[0].0, send(&log, "kurz", "x")).await), ERR_INVALID);
        assert_eq!(code(&ask(&mut w.m[0].0, send("nope", &nonce(1), "x")).await), ERR_NOT_FOUND);
        assert_eq!(code(&ask(&mut w.m[0].0, send("", &nonce(1), "x")).await), ERR_INVALID);
        // The burst is used up now: the limit answers, and the socket stays.
        assert_eq!(code(&ask(&mut w.m[0].0, send(&log, &nonce(2), "x")).await), ERR_LIMIT);
        assert_eq!(code(&ask(&mut w.m[0].0, ClientMsg::MsgEdit { channel_id: log.clone(), id: "m".into(), text: "x".into() }).await), ERR_LIMIT);
        // Reading and deleting are not limited by it.
        assert!(page(&mut w.m[0].0, &log, None, 0).await.0.is_empty());
        assert_eq!(code(&ask(&mut w.m[0].0, ClientMsg::MsgDelete { channel_id: log.clone(), id: "nope".into() }).await), ERR_NOT_FOUND);
        let req = w.m[0].0.send(ClientMsg::MsgHistory { channel_id: "nope".into(), before: None, limit: 5 }).await;
        assert_eq!(code(&until(&mut w.m[0].0, |m| matches!(m, ServerMsg::Error { req: Some(r), .. } if *r == req)).await), ERR_NOT_FOUND);
        // A forum channel takes no messages yet.
        let cat = w.text.category_id.clone();
        let req = w.o.send(ClientMsg::CreateChannel { category_id: cat, kind: ChannelKind::Forum, name: "Forum".into(), access: Access::Inherit }).await;
        ok(&mut w.o, req).await;
        let forum = match until(&mut w.o, |m| matches!(m, ServerMsg::ChannelUpserted { .. })).await {
            ServerMsg::ChannelUpserted { channel } => channel.id,
            other => panic!("{other:?}"),
        };
        assert_eq!(code(&ask(&mut w.o, send(&forum, &nonce(9), "x")).await), ERR_INVALID);
    }

    #[tokio::test]
    async fn without_the_right_nobody_writes_and_nobody_without_sight_is_told() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let log = w.text.id.clone();
        run.db().call(|c| Ok(c.execute("UPDATE roles SET perms = ?1 WHERE id = 'member'", [(perm::SEE_CHANNEL | perm::JOIN) as i64])?)).await.unwrap();
        assert_eq!(code(&ask(&mut w.m[0].0, ClientMsg::MsgSend { channel_id: log.clone(), nonce: nonce(1), text: "x".into(), reply_to: None, files: vec![], gif: None }).await), ERR_FORBIDDEN);
        // The owner writes; members that may see the channel read it.
        let m = say(&mut w.o, &log, 1, "nur lesen").await;
        assert_eq!(posted(w.m[0].0.next().await), m);
        assert_eq!(page(&mut w.m[1].0, &log, None, 5).await.0, vec![m]);
        // Without sight: no event and no history.
        run.db().call(|c| Ok(c.execute("UPDATE roles SET perms = 0 WHERE id = 'member'", [])?)).await.unwrap();
        say(&mut w.o, &log, 2, "unter uns").await;
        assert!(w.m[0].0.quiet(200).await);
        let req = w.m[0].0.send(ClientMsg::MsgHistory { channel_id: log, before: None, limit: 5 }).await;
        assert_eq!(code(&until(&mut w.m[0].0, |m| matches!(m, ServerMsg::Error { req: Some(r), .. } if *r == req)).await), ERR_FORBIDDEN);
    }

    #[tokio::test]
    async fn the_history_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let run = start(config(&dir, None)).await.unwrap();
        let (mut o, oid, mut m, _mid) = owner_and_member(&run).await;
        let cat = make_category(&mut o, &mut m, "Einsatz").await;
        let log = make_channel(&mut o, &mut m, &cat.id, ChannelKind::Text, "Log").await;
        let first = say(&mut o, &log.id, 1, "vor dem Neustart").await;
        let osign = o.sign.clone();
        run.shutdown().await;
        drop((o, m));
        let run2 = start(config(&dir, None)).await.unwrap();
        let (mut o, reply) = login(&run2, &osign, &oid).await;
        match reply {
            ServerMsg::Welcome { snapshot, .. } => assert_eq!(snapshot.text_heads.iter().map(|h| h.last_seq).collect::<Vec<_>>(), vec![1]),
            other => panic!("{other:?}"),
        }
        assert_eq!(page(&mut o, &log.id, None, 50).await, (vec![first], false));
        // The sequence goes on where it was.
        assert_eq!(say(&mut o, &log.id, 2, "danach").await.seq, 2);
        run2.shutdown().await;
    }

    // --- reactions ---

    fn react(channel: &str, id: &str, emoji: &str, on: bool) -> ClientMsg {
        ClientMsg::MsgReact { channel_id: channel.into(), id: id.into(), emoji: emoji.into(), on }
    }

    fn reaction(channel: &str, id: &str, emoji: &str, user: &str, on: bool) -> ServerMsg {
        ServerMsg::MsgReaction { channel_id: channel.into(), id: id.into(), emoji: emoji.into(), user_id: user.into(), on }
    }

    fn reactions_of(m: &TextMessage) -> Vec<(&str, Vec<&str>)> {
        m.reactions.iter().map(|r| (r.emoji.as_str(), r.users.iter().map(String::as_str).collect())).collect()
    }

    #[tokio::test]
    async fn a_reaction_reaches_every_reader_and_stays_with_the_message() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let log = w.text.id.clone();
        let (a_id, b_id) = (w.m[0].1.clone(), w.m[1].1.clone());
        let m = say(&mut w.m[1].0, &log, 1, "wer kommt?").await;
        posted(w.m[0].0.next().await);
        posted(w.o.next().await);
        // The actor gets its `Ok` and then the event, like everyone that reads the channel.
        let req = w.m[0].0.send(react(&log, &m.id, "👍", true)).await;
        assert_eq!(w.m[0].0.next().await, ServerMsg::Ok { req });
        let on = reaction(&log, &m.id, "👍", &a_id, true);
        assert_eq!(w.m[0].0.next().await, on);
        assert_eq!(w.m[1].0.next().await, on);
        assert_eq!(w.o.next().await, on);
        // The same again: `Ok`, and nobody is told twice.
        assert!(is_ok(&ask(&mut w.m[0].0, react(&log, &m.id, "👍", true)).await));
        assert!(is_ok(&ask(&mut w.m[1].0, react(&log, &m.id, "🎉", true)).await));
        assert_eq!(w.o.next().await, reaction(&log, &m.id, "🎉", &b_id, true));
        assert!(w.o.quiet(150).await);
        // The next page carries them, and so does a later change of the message.
        let (msgs, _) = page(&mut w.o, &log, None, 10).await;
        assert_eq!(reactions_of(&msgs[0]), vec![("👍", vec![a_id.as_str()]), ("🎉", vec![b_id.as_str()])]);
        for (c, _) in &mut w.m {
            settle(c).await;
        }
        assert!(is_ok(&ask(&mut w.m[1].0, ClientMsg::MsgEdit { channel_id: log.clone(), id: m.id.clone(), text: "wer kommt heute?".into() }).await));
        assert_eq!(changed(w.m[0].0.next().await).reactions.len(), 2);
        // Taken back: everyone hears it, and it is gone from the page.
        let req = w.m[0].0.send(react(&log, &m.id, "👍", false)).await;
        assert_eq!(w.m[0].0.next().await, ServerMsg::Ok { req });
        let off = reaction(&log, &m.id, "👍", &a_id, false);
        assert_eq!(w.m[0].0.next().await, off);
        assert_eq!(until(&mut w.m[1].0, |m| matches!(m, ServerMsg::MsgReaction { .. })).await, off);
        assert!(is_ok(&ask(&mut w.m[0].0, react(&log, &m.id, "👍", false)).await), "taking back twice is fine");
        assert!(w.m[1].0.quiet(150).await);
        let (msgs, _) = page(&mut w.m[1].0, &log, None, 10).await;
        assert_eq!(reactions_of(&msgs[0]), vec![("🎉", vec![b_id.as_str()])]);
        // A deleted message loses them: the event of the deletion carries none.
        settle(&mut w.o).await;
        assert!(is_ok(&ask(&mut w.m[1].0, ClientMsg::MsgDelete { channel_id: log.clone(), id: m.id.clone() }).await));
        let gone = changed(until(&mut w.o, |m| matches!(m, ServerMsg::MsgChanged { .. })).await);
        assert!(gone.text.is_none() && gone.reactions.is_empty());
        assert!(page(&mut w.o, &log, None, 10).await.0[0].reactions.is_empty());
        assert_eq!(code(&answer(&mut w.o, react(&log, &m.id, "👍", true)).await), ERR_NOT_FOUND);
    }

    #[tokio::test]
    async fn reactions_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let run = start(config(&dir, None)).await.unwrap();
        let (mut o, oid, mut m, _mid) = owner_and_member(&run).await;
        let cat = make_category(&mut o, &mut m, "Einsatz").await;
        let log = make_channel(&mut o, &mut m, &cat.id, ChannelKind::Text, "Log").await;
        let first = say(&mut o, &log.id, 1, "vor dem Neustart").await;
        assert!(is_ok(&answer(&mut o, react(&log.id, &first.id, "👍", true)).await));
        let osign = o.sign.clone();
        run.shutdown().await;
        drop((o, m));
        let run2 = start(config(&dir, None)).await.unwrap();
        let (mut o, _) = login(&run2, &osign, &oid).await;
        assert_eq!(reactions_of(&page(&mut o, &log.id, None, 50).await.0[0]), vec![("👍", vec![oid.as_str()])]);
        run2.shutdown().await;
    }

    #[tokio::test]
    async fn bad_reactions_are_refused() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let log = w.text.id.clone();
        let m = say(&mut w.o, &log, 1, "x").await;
        let b = &mut w.m[1].0;
        // No emoji, an id that is none, an unknown message, an unknown channel.
        assert_eq!(code(&answer(b, react(&log, &m.id, "ok", true)).await), ERR_INVALID);
        assert_eq!(code(&answer(b, react(&log, &m.id, &"👍".repeat(17), true)).await), ERR_INVALID);
        assert_eq!(code(&answer(b, react(&log, "", "👍", true)).await), ERR_INVALID);
        assert_eq!(code(&answer(b, react(&log, "nope", "👍", true)).await), ERR_NOT_FOUND);
        assert_eq!(code(&answer(b, react("nope", &m.id, "👍", true)).await), ERR_NOT_FOUND);
        // The burst of the text rate is used up now: the limit answers, and the socket stays.
        assert_eq!(code(&answer(b, react(&log, &m.id, "👍", true)).await), ERR_LIMIT);
        assert!(page(b, &log, None, 10).await.0[0].reactions.is_empty());
        // Without the right to write nobody reacts.
        run.db().call(|c| Ok(c.execute("UPDATE roles SET perms = ?1 WHERE id = 'member'", [(perm::SEE_CHANNEL | perm::JOIN) as i64])?)).await.unwrap();
        assert_eq!(code(&answer(&mut w.m[0].0, react(&log, &m.id, "👍", true)).await), ERR_FORBIDDEN);
        // The moderator's command without the right.
        assert_eq!(code(&answer(&mut w.m[0].0, ClientMsg::MsgReactionRemove { channel_id: log.clone(), id: m.id.clone(), emoji: "👍".into() }).await), ERR_FORBIDDEN);
        assert_eq!(code(&answer(&mut w.o, ClientMsg::MsgReactionRemove { channel_id: log.clone(), id: m.id.clone(), emoji: "ok".into() }).await), ERR_INVALID);
        assert_eq!(code(&answer(&mut w.o, ClientMsg::MsgReactionRemove { channel_id: log.clone(), id: "".into(), emoji: "👍".into() }).await), ERR_INVALID);
    }

    #[tokio::test]
    async fn reactions_in_a_hidden_channel_reach_nobody_outside() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let cat = w.text.category_id.clone();
        let stab = channel_with(&mut w.o, &cat, ChannelKind::Text, "Stabsraum", only_users(&[&a_id])).await;
        let m = say(&mut a, &stab.id, 1, "streng geheim").await;
        // Reactions come and go, and a moderator removes one.
        assert!(is_ok(&answer(&mut a, react(&stab.id, &m.id, "👍", true)).await));
        assert!(is_ok(&answer(&mut w.o, react(&stab.id, &m.id, "🎉", true)).await));
        assert!(is_ok(&answer(&mut a, react(&stab.id, &m.id, "👍", false)).await));
        assert!(is_ok(&answer(&mut a, react(&stab.id, &m.id, "💩", true)).await));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::MsgReactionRemove { channel_id: stab.id.clone(), id: m.id.clone(), emoji: "💩".into() }).await));
        // Who sees the channel heard of it, the moderator's removal included ...
        assert!(heard(&mut a).await.contains(&reaction(&stab.id, &m.id, "💩", &a_id, false)));
        // ... who does not: not a word, and its own reaction finds no such channel.
        assert_eq!(code(&answer(&mut b, react(&stab.id, &m.id, "👍", true)).await), ERR_NOT_FOUND);
        assert_eq!(code(&answer(&mut b, react(&stab.id, &m.id, "👍", false)).await), ERR_NOT_FOUND);
        let b_heard = heard(&mut b).await;
        assert!(b_heard.is_empty(), "{b_heard:?}");
        // Access given: the history shows what is there; taken: the next reaction is not told.
        set_access(&mut w.o, of_channel(&stab.id), only_users(&[&a_id, &b_id])).await;
        assert_eq!(reactions_of(&page(&mut b, &stab.id, None, 10).await.0[0]), vec![("🎉", vec![w.oid.as_str()])]);
        set_access(&mut w.o, of_channel(&stab.id), only_users(&[&a_id])).await;
        settle(&mut b).await;
        assert!(is_ok(&answer(&mut a, react(&stab.id, &m.id, "👍", true)).await));
        assert_knows_nothing(&heard(&mut b).await, &[&stab.id, &m.id, "👍"]);
    }

    #[tokio::test]
    async fn a_moderator_removes_the_reactions_of_members_and_not_the_owners() {
        let (run, _d) = spawn(None).await;
        // (The first member of the world is called "Member" whatever is asked for.)
        let mut w = world(&run, &["Member", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut moderator, mod_id) = w.m.pop().unwrap();
        let log = w.text.id.clone();
        give_roles(&mut w.o, &mod_id, &[ROLE_MODERATOR]).await;
        let m = say(&mut w.o, &log, 1, "Abstimmung").await;
        for c in [&mut w.o, &mut b, &mut moderator] {
            assert!(is_ok(&answer(c, react(&log, &m.id, "💩", true)).await));
        }
        for c in [&mut w.o, &mut b, &mut moderator] {
            settle(c).await;
        }
        let remove = || ClientMsg::MsgReactionRemove { channel_id: log.clone(), id: m.id.clone(), emoji: "💩".into() };
        // A member may not; nothing happens and nobody is told.
        assert_eq!(code(&answer(&mut b, remove()).await), ERR_FORBIDDEN);
        assert!(w.o.quiet(150).await);
        // The moderator: the member's goes, the owner's and its own stay.
        let req = moderator.send(remove()).await;
        assert_eq!(moderator.next().await, ServerMsg::Ok { req });
        let off = reaction(&log, &m.id, "💩", &b_id, false);
        assert_eq!(moderator.next().await, off);
        assert_eq!(b.next().await, off);
        assert_eq!(w.o.next().await, off);
        assert!(w.o.quiet(150).await, "one event per removed reaction and no more");
        assert_eq!(reactions_of(&page(&mut b, &log, None, 10).await.0[0]), vec![("💩", vec![w.oid.as_str(), mod_id.as_str()])]);
        // Nothing below the moderator is left: refused.
        assert_eq!(code(&answer(&mut moderator, remove()).await), ERR_FORBIDDEN);
        // The owner removes the moderator's; the log names who did what, in which channel.
        assert!(is_ok(&answer(&mut w.o, remove()).await));
        assert_eq!(until(&mut b, |m| matches!(m, ServerMsg::MsgReaction { .. })).await, reaction(&log, &m.id, "💩", &mod_id, false));
        match answer(&mut w.o, ClientMsg::ListAudit).await {
            ServerMsg::Audit { entries, .. } => {
                let lines: Vec<(&str, &str, &str)> = entries.iter().filter(|e| e.action == "reaction-remove").map(|e| (e.actor_name.as_str(), e.target.as_str(), e.detail.as_str())).collect();
                assert_eq!(lines, vec![("Owner", "Log", "💩"), ("Member", "Log", "💩")]);
            }
            other => panic!("{other:?}"),
        }
    }

    // --- mentions ---

    fn at(user: &str) -> String {
        format!("<@{user}>")
    }

    fn at_role(role: &str) -> String {
        format!("<@&{role}>")
    }

    fn head(channel: &str, direct: u32, broad: u32) -> MentionHead {
        MentionHead { channel_id: channel.into(), direct, broad }
    }

    fn is_mention(m: &ServerMsg) -> bool {
        matches!(m, ServerMsg::Mentioned { .. } | ServerMsg::MentionsChanged { .. })
    }

    /// The next message, which must be `Mentioned`: (message id, broad, head).
    async fn mentioned(c: &mut TestClient) -> (String, bool, MentionHead) {
        match c.next().await {
            ServerMsg::Mentioned { id, broad, head, .. } => (id, broad, head),
            other => panic!("expected Mentioned, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_mention_by_name_is_counted_until_it_is_read() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let log = w.text.id.clone();
        let m = say(&mut a, &log, 1, &format!("{} kommst du?", at(&b_id))).await;
        assert!(m.mentions.is_empty(), "a name is no broad mention");
        // The mentioned member gets the message and then the mention, with its count.
        assert_eq!(posted(b.next().await), m);
        assert_eq!(b.next().await, ServerMsg::Mentioned { channel_id: log.clone(), id: m.id.clone(), seq: 1, author: a_id.clone(), broad: false, head: head(&log, 1, 0) });
        // Nobody else hears of it: not the author, not a reader that was not named.
        assert_eq!(posted(w.o.next().await), m);
        assert!(w.o.quiet(150).await && a.quiet(150).await);
        let m2 = say(&mut w.o, &log, 1, &format!("{0} {0} und {1}", at(&b_id), at(&w.oid))).await;
        posted(b.next().await);
        assert_eq!(mentioned(&mut b).await, (m2.id.clone(), false, head(&log, 2, 0)));
        assert!(w.o.quiet(150).await, "nobody mentions itself");
        // It is still there after a reconnect: the snapshot carries the count.
        let sign = b.sign.clone();
        drop(b);
        let (mut b, snap) = snapshot_of(&run, &sign, &b_id).await;
        assert_eq!(snap.mentions, vec![head(&log, 2, 0)]);
        let (_a2, snap_a) = snapshot_of(&run, &a.sign.clone(), &a_id).await;
        assert!(snap_a.mentions.is_empty(), "the counts are nobody else's business");
        // Read up to the first message, then all: `Ok`, then what is left.
        let req = b.send(ClientMsg::MentionsRead { channel_id: log.clone(), upto: 1 }).await;
        assert_eq!(b.next().await, ServerMsg::Ok { req });
        assert_eq!(b.next().await, ServerMsg::MentionsChanged { head: head(&log, 1, 0) });
        let req = b.send(ClientMsg::MentionsRead { channel_id: log.clone(), upto: 2 }).await;
        assert_eq!(b.next().await, ServerMsg::Ok { req });
        assert_eq!(b.next().await, ServerMsg::MentionsChanged { head: head(&log, 0, 0) });
        assert!(heard(&mut w.o).await.iter().all(|m| !is_mention(m)), "reading is told to the reader only");
        let (mut b, snap) = snapshot_of(&run, &sign, &b_id).await;
        assert!(snap.mentions.is_empty());
        // Bad ids.
        assert_eq!(code(&answer(&mut b, ClientMsg::MentionsRead { channel_id: "".into(), upto: 1 }).await), ERR_INVALID);
        assert_eq!(code(&answer(&mut b, ClientMsg::MentionsRead { channel_id: "nope".into(), upto: 1 }).await), ERR_NOT_FOUND);
    }

    #[tokio::test]
    async fn roles_and_everyone_reach_who_reads_the_channel_and_nobody_else() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["W", "C", "B"]).await;
        let (mut both, both_id) = w.m.pop().unwrap();
        let (mut cit, cit_id) = w.m.pop().unwrap();
        let (mut war, war_id) = w.m.pop().unwrap();
        // The game roles carry no rights of their own.
        let warcrafter = role_named(&mut w.o, "Warcrafter", 0).await;
        let citizen = role_named(&mut w.o, "Citizen", 0).await;
        give_roles(&mut w.o, &war_id, &[&warcrafter]).await;
        give_roles(&mut w.o, &cit_id, &[&citizen]).await;
        give_roles(&mut w.o, &both_id, &[&warcrafter, &citizen]).await;
        let wow = category_named(&mut w.o, "World of Warcraft").await;
        set_access(&mut w.o, of_category(&wow.id), only_roles(&[&warcrafter])).await;
        let raid = channel_with(&mut w.o, &wow.id, ChannelKind::Text, "Raid", Access::Inherit).await;
        for c in [&mut war, &mut cit, &mut both, &mut w.o] {
            settle(c).await;
        }
        // The owner calls a role in the raid channel: its holders there hear it.
        let m = say(&mut w.o, &raid.id, 1, &format!("{} Pull in 5", at_role(&warcrafter))).await;
        assert_eq!(m.mentions, BroadMentions { everyone: false, roles: vec![warcrafter.clone()] });
        for c in [&mut war, &mut both] {
            assert_eq!(posted(c.next().await), m);
            assert_eq!(mentioned(c).await, (m.id.clone(), true, head(&raid.id, 0, 1)));
        }
        // Everyone, the citizens' role and a citizen by name, in the raid
        // channel: the citizen is never told, in no way.
        let m = say(&mut w.o, &raid.id, 2, &format!("<@everyone> {} {} {}", at_role(&citizen), at(&cit_id), at(&both_id))).await;
        assert_eq!(m.mentions, BroadMentions { everyone: true, roles: vec![citizen.clone()] });
        posted(war.next().await);
        assert_eq!(mentioned(&mut war).await, (m.id.clone(), true, head(&raid.id, 0, 2)));
        posted(both.next().await);
        assert_eq!(mentioned(&mut both).await, (m.id.clone(), false, head(&raid.id, 1, 1)), "named and through a role: the direct one");
        let heard_c = heard(&mut cit).await;
        assert_knows_nothing(&heard_c, &[&raid.id, &wow.id, "Raid", "Pull"]);
        assert!(heard_c.is_empty(), "{heard_c:?}");
        let (_c, snap) = snapshot_of(&run, &cit.sign.clone(), &cit_id).await;
        assert!(snap.mentions.is_empty());
        // Every member holds the right from the start: a plain member's
        // everyone is honoured, and reaches the readers of that channel.
        let m = say(&mut war, &raid.id, 1, "<@everyone> bin da").await;
        assert!(m.mentions.everyone);
        posted(both.next().await);
        assert_eq!(mentioned(&mut both).await.2, head(&raid.id, 1, 2));
        posted(w.o.next().await);
        assert_eq!(mentioned(&mut w.o).await, (m.id.clone(), true, head(&raid.id, 0, 1)));
        assert!(war.quiet(150).await);
        // An admin takes the right from the members: the same text is
        // stored as it is, honoured for nobody, and nobody is told.
        let r = answer(&mut w.o, ClientMsg::UpdateRole { id: ROLE_MEMBER.into(), name: "Mitglied".into(), perms: perm::MEMBER_DEFAULT & !perm::MENTION_ROLES, rank: 0 }).await;
        assert!(is_ok(&r), "{r:?}");
        for c in [&mut war, &mut both, &mut w.o] {
            settle(c).await;
        }
        let text = format!("<@everyone> {} hört mich wer?", at_role(&warcrafter));
        let m = say(&mut war, &raid.id, 2, &text).await;
        assert_eq!((m.text.as_deref(), m.mentions.is_empty()), (Some(text.as_str()), true));
        assert_eq!(posted(both.next().await).mentions, BroadMentions::default());
        assert!(both.quiet(150).await);
        posted(w.o.next().await);
        assert!(w.o.quiet(150).await);
        // A name still works without the right.
        let m = say(&mut war, &raid.id, 3, &at(&both_id)).await;
        posted(both.next().await);
        assert_eq!(mentioned(&mut both).await, (m.id, false, head(&raid.id, 2, 2)));
    }

    #[test]
    fn broad_mentions_are_limited_to_three_at_once_and_six_a_minute() {
        assert_eq!((BROAD_BURST, BROAD_PER_MINUTE, BROAD_BURST_WINDOW, BROAD_MINUTE), (3, 6, Duration::from_secs(10), Duration::from_secs(60)));
        let t0 = Instant::now();
        let at = |secs: u64| t0 + Duration::from_secs(secs);
        // Three at once, the fourth not; a different sender is not affected.
        let limit = BroadLimit::default();
        for _ in 0..3 {
            assert!(limit.ready("a", at(0)));
            limit.spend("a", at(0));
        }
        assert!(!limit.ready("a", at(0)) && !limit.ready("a", at(9)));
        assert!(limit.ready("b", at(0)));
        // Ten seconds later three more: six in this minute.
        for _ in 0..3 {
            assert!(limit.ready("a", at(10)));
            limit.spend("a", at(10));
        }
        // The seventh within the minute is refused, however long the pause before it.
        for secs in [10, 19, 20, 30, 45, 59] {
            assert!(!limit.ready("a", at(secs)), "{secs}");
        }
        // The first three are a minute old: three fit again, and not more.
        for _ in 0..3 {
            assert!(limit.ready("a", at(60)));
            limit.spend("a", at(60));
        }
        assert!(!limit.ready("a", at(60)) && !limit.ready("a", at(69)));
        assert!(limit.ready("a", at(70)));
        // One every ten seconds: never more than six in any minute.
        let limit = BroadLimit::default();
        let mut honoured = Vec::new();
        for secs in 0..300 {
            if limit.ready("a", at(secs)) {
                limit.spend("a", at(secs));
                honoured.push(secs);
            }
        }
        for start in 0..240 {
            assert!(honoured.iter().filter(|s| (start..start + 60).contains(*s)).count() <= BROAD_PER_MINUTE, "{start}");
        }
        for start in 0..290 {
            assert!(honoured.iter().filter(|s| (start..start + 10).contains(*s)).count() <= BROAD_BURST, "{start}");
        }
        assert_eq!(honoured.len(), 30, "six a minute for five minutes");
        // What a sender spent is forgotten after a minute (and takes no room).
        limit.spend("gone", at(0));
        limit.spend("a", at(400));
        assert_eq!(limit.spent.lock().unwrap().keys().cloned().collect::<Vec<_>>(), vec!["a".to_string()]);
        // The pure rule, at its edges.
        assert!(broad_fits(&[], t0));
        assert!(!broad_fits(&[t0, t0, t0], t0 + Duration::from_millis(9_999)));
        assert!(broad_fits(&[t0, t0, t0], t0 + BROAD_BURST_WINDOW));
        let six = [t0, t0, t0, at(20), at(20), at(20)];
        assert!(!broad_fits(&six, at(59)));
        assert!(broad_fits(&six, at(60)));
    }

    #[tokio::test]
    async fn the_rate_of_broad_mentions_holds_across_connections() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, _b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let log = w.text.id.clone();
        let mut n = 0;
        let mut honoured = 0;
        // Sends "<@everyone>", checks whether it was honoured, and that B
        // was told exactly then.
        macro_rules! call {
            ($who:expr, $want:expr, $why:expr) => {{
                n += 1;
                let m = say($who, &log, n, "<@everyone> antreten").await;
                assert_eq!(m.text.as_deref(), Some("<@everyone> antreten"), "stored as it was sent, honoured or not");
                assert_eq!(m.mentions.everyone, $want, "{}", $why);
                assert_eq!(posted(until(&mut b, |m| matches!(m, ServerMsg::MsgPosted { .. })).await), m);
                if $want {
                    honoured += 1;
                    assert_eq!(mentioned(&mut b).await, (m.id.clone(), true, head(&log, 0, honoured)));
                } else {
                    assert!(b.quiet(100).await, "{}", $why);
                }
            }};
        }
        call!(&mut a, true, "the first");
        call!(&mut a, true, "the second");
        call!(&mut a, true, "the third");
        call!(&mut a, false, "the fourth at once");
        // Ten seconds later (the limit's clock is moved, nobody waits).
        run.broad.age(&a_id, Duration::from_secs(11));
        call!(&mut a, true, "the fourth of the minute");
        // A new connection of the same member does not start afresh.
        let sign = a.sign.clone();
        drop(a);
        let (mut a, _) = snapshot_of(&run, &sign, &a_id).await;
        call!(&mut a, true, "the fifth of the minute");
        call!(&mut a, true, "the sixth of the minute");
        call!(&mut a, false, "three within ten seconds again");
        run.broad.age(&a_id, Duration::from_secs(11));
        call!(&mut a, false, "the seventh within a minute");
        // The owner is another sender.
        let m = say(&mut w.o, &log, 1, "<@everyone>").await;
        assert!(m.mentions.everyone);
        // A minute after the first ones there is room again.
        let sign = a.sign.clone();
        drop(a);
        let (mut a, _) = snapshot_of(&run, &sign, &a_id).await;
        run.broad.age(&a_id, Duration::from_secs(40));
        honoured += 1; // the owner's, which B counted too
        settle(&mut b).await;
        call!(&mut a, true, "a minute later");
        assert_eq!(honoured, 8);
        // Only honoured mentions count against the rate, and only for a
        // minute: the first three are forgotten, the four after them and
        // none of the refused ones are held.
        assert_eq!(run.broad.spent.lock().unwrap().get(&a_id).map(Vec::len), Some(4));
    }

    #[tokio::test]
    async fn an_edit_and_a_deletion_take_the_mention_back() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, _a_id) = w.m.pop().unwrap();
        let log = w.text.id.clone();
        let m = say(&mut a, &log, 1, &format!("{} <@everyone>", at(&b_id))).await;
        posted(b.next().await);
        assert_eq!(mentioned(&mut b).await, (m.id.clone(), false, head(&log, 1, 0)));
        posted(w.o.next().await);
        assert_eq!(mentioned(&mut w.o).await, (m.id.clone(), true, head(&log, 0, 1)));
        // The name goes, everyone stays: B's mention is a broad one now, the owner's is as it was.
        assert!(is_ok(&answer(&mut a, ClientMsg::MsgEdit { channel_id: log.clone(), id: m.id.clone(), text: "<@everyone> nur noch alle".into() }).await));
        assert!(changed(b.next().await).mentions.everyone);
        assert_eq!(b.next().await, ServerMsg::MentionsChanged { head: head(&log, 0, 1) });
        changed(w.o.next().await);
        assert!(w.o.quiet(150).await, "the owner's count did not change");
        // An edit that names someone tells nobody.
        assert!(is_ok(&answer(&mut a, ClientMsg::MsgEdit { channel_id: log.clone(), id: m.id.clone(), text: format!("<@everyone> {} {}", at(&b_id), at(&w.oid)) }).await));
        changed(b.next().await);
        changed(w.o.next().await);
        assert!(b.quiet(150).await && w.o.quiet(150).await);
        // Deleted: both counts go back, each member hears of its own only.
        assert!(is_ok(&answer(&mut a, ClientMsg::MsgDelete { channel_id: log.clone(), id: m.id.clone() }).await));
        for c in [&mut b, &mut w.o] {
            let gone = changed(c.next().await);
            assert!(gone.text.is_none() && gone.mentions.is_empty());
            assert_eq!(c.next().await, ServerMsg::MentionsChanged { head: head(&log, 0, 0) });
        }
        assert!(heard(&mut a).await.iter().all(|m| !is_mention(m)), "the author had no mention");
    }

    #[tokio::test]
    async fn mentions_of_a_hidden_channel_are_nobodys_business() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let cat = w.text.category_id.clone();
        let stab = channel_with(&mut w.o, &cat, ChannelKind::Text, "Stabsraum", only_users(&[&a_id, &b_id])).await;
        for c in [&mut a, &mut b] {
            settle(c).await;
        }
        let m = say(&mut a, &stab.id, 1, &format!("{} streng geheim", at(&b_id))).await;
        posted(b.next().await);
        assert_eq!(mentioned(&mut b).await.2, head(&stab.id, 1, 0));
        // B loses the channel: it is gone for it, with its count.
        set_access(&mut w.o, of_channel(&stab.id), only_users(&[&a_id])).await;
        assert_eq!(tree(&heard(&mut b).await), [format!("-ch {}", stab.id)]);
        // Reading it, like everything else there: no such channel.
        assert_eq!(code(&answer(&mut b, ClientMsg::MentionsRead { channel_id: stab.id.clone(), upto: 9 }).await), ERR_NOT_FOUND);
        // Named again, called by everyone, edited, deleted: B hears nothing of any of it.
        say(&mut a, &stab.id, 2, &format!("{} <@everyone>", at(&b_id))).await;
        say(&mut w.o, &stab.id, 1, &format!("{} <@everyone>", at(&b_id))).await;
        assert!(is_ok(&answer(&mut a, ClientMsg::MsgEdit { channel_id: stab.id.clone(), id: m.id.clone(), text: "ohne Namen".into() }).await));
        assert!(is_ok(&answer(&mut a, ClientMsg::MsgDelete { channel_id: stab.id.clone(), id: m.id.clone() }).await));
        let b_heard = heard(&mut b).await;
        assert!(b_heard.is_empty(), "{b_heard:?}");
        let (_b2, snap) = snapshot_of(&run, &b.sign.clone(), &b_id).await;
        assert!(snap.mentions.is_empty());
        assert!(!serde_json::to_string(&snap).unwrap().contains(&stab.id));
    }

    // --- files ---

    /// One HTTP/1.1 request to the test server over a fresh connection:
    /// (status, response headers in lower case, body).
    async fn http(run: &Running, method: &str, path: &str, body: &[u8]) -> (u16, String, Vec<u8>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", run.addr.port())).await.unwrap();
        let head = format!("{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", body.len());
        s.write_all(head.as_bytes()).await.unwrap();
        s.write_all(body).await.unwrap();
        let mut raw = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(10), s.read_to_end(&mut raw)).await.expect("no HTTP answer");
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("no header end");
        let head = String::from_utf8_lossy(&raw[..split]).to_lowercase();
        let status: u16 = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, head, raw[split + 4..].to_vec())
    }

    /// Announces a file and returns (file id, upload token).
    async fn begin(c: &mut TestClient, channel: &str, name: &str, size: u64) -> (String, String) {
        let req = c.send(ClientMsg::FileBegin { channel_id: channel.into(), name: name.into(), size }).await;
        match until(c, |m| matches!(m, ServerMsg::FileTicket { req: r, .. } if *r == req) || matches!(m, ServerMsg::Error { req: Some(r), .. } if *r == req)).await {
            ServerMsg::FileTicket { file_id, token, .. } => (file_id, token),
            other => panic!("{other:?}"),
        }
    }

    async fn ticket(c: &mut TestClient, channel: &str, file: &str) -> ServerMsg {
        let req = c.send(ClientMsg::FileGet { channel_id: channel.into(), file_id: file.into() }).await;
        until(c, |m| matches!(m, ServerMsg::FileTicket { req: r, .. } if *r == req) || matches!(m, ServerMsg::Error { req: Some(r), .. } if *r == req)).await
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR and some more bytes that are not a real picture";

    #[tokio::test]
    async fn a_file_travels_from_one_member_to_another_and_goes_with_its_message() {
        let (run, d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let log = w.text.id.clone();
        let (file, up) = begin(&mut w.m[0].0, &log, "C:\\Bilder\\Lage.png", PNG.len() as u64).await;
        // Nothing can be fetched or attached before the bytes are there.
        assert_eq!(code(&ticket(&mut w.m[1].0, &log, &file).await), ERR_NOT_FOUND);
        let (status, _, _) = http(&run, "PUT", &format!("/files/up/{up}"), PNG).await;
        assert_eq!(status, 204);
        // The ticket worked once.
        assert_eq!(http(&run, "PUT", &format!("/files/up/{up}"), PNG).await.0, 404);
        let req = w.m[0].0.send(ClientMsg::MsgSend { channel_id: log.clone(), nonce: nonce(1), text: String::new(), reply_to: None, files: vec![file.clone()], gif: None }).await;
        let sent = match w.m[0].0.next().await {
            ServerMsg::MsgSent { req: r, message } if r == req => message,
            other => panic!("{other:?}"),
        };
        assert_eq!(sent.text.as_deref(), Some(""));
        assert_eq!(sent.files.len(), 1);
        let f = &sent.files[0];
        assert_eq!((f.id.as_str(), f.name.as_str(), f.size, f.image.as_deref()), (file.as_str(), "Lage.png", PNG.len() as u64, Some("image/png")));
        assert_eq!(posted(w.m[1].0.next().await), sent);
        // B fetches it: the same bytes, as an attachment of an opaque type.
        let token = match ticket(&mut w.m[1].0, &log, &file).await {
            ServerMsg::FileTicket { token, file_id, .. } => {
                assert_eq!(file_id, file);
                token
            }
            other => panic!("{other:?}"),
        };
        let (status, head, body) = http(&run, "GET", &format!("/files/dl/{token}"), b"").await;
        assert_eq!((status, body.as_slice()), (200, PNG));
        assert!(head.contains("content-type: application/octet-stream") && head.contains("content-disposition: attachment") && head.contains("x-content-type-options: nosniff"), "{head}");
        assert_eq!(http(&run, "GET", &format!("/files/dl/{token}"), b"").await.0, 404, "once");
        // An upload token is no download token and the other way round.
        let (_, up2) = begin(&mut w.m[0].0, &log, "x", 3).await;
        assert_eq!(http(&run, "GET", &format!("/files/dl/{up2}"), b"").await.0, 404);
        // On disk the content is sealed.
        let on_disk = std::fs::read(d.path().join("files").join(&file)).unwrap();
        assert!(!on_disk.windows(4).any(|x| x == b"IHDR"));
        // The message is deleted: no ticket any more, and the bytes leave the disk.
        assert!(is_ok(&ask(&mut w.m[0].0, ClientMsg::MsgDelete { channel_id: log.clone(), id: sent.id.clone() }).await));
        assert_eq!(code(&ticket(&mut w.m[1].0, &log, &file).await), ERR_NOT_FOUND);
        let t0 = std::time::Instant::now();
        while d.path().join("files").join(&file).exists() {
            assert!(t0.elapsed() < Duration::from_secs(5), "the deleted file is still on disk");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    #[tokio::test]
    async fn uploads_are_bounded_and_need_a_ticket() {
        let (run, d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let log = w.text.id.clone();
        assert_eq!(http(&run, "PUT", "/files/up/nope", b"x").await.0, 404);
        assert_eq!(http(&run, "GET", "/files/dl/nope", b"").await.0, 404);
        assert_eq!(http(&run, "GET", &format!("/files/dl/{}", "0".repeat(64)), b"").await.0, 404);
        // Too few and too many bytes: nothing is stored, and the ticket is used up.
        let (short, up) = begin(&mut w.m[0].0, &log, "kurz", 10).await;
        assert_eq!(http(&run, "PUT", &format!("/files/up/{up}"), b"abc").await.0, 400);
        let (long, up) = begin(&mut w.m[0].0, &log, "lang", 3).await;
        assert_eq!(http(&run, "PUT", &format!("/files/up/{up}"), b"abcdefgh").await.0, 413);
        for id in [&short, &long] {
            assert!(!d.path().join("files").join(id).exists());
            let send = ClientMsg::MsgSend { channel_id: log.clone(), nonce: nonce(7), text: "x".into(), reply_to: None, files: vec![(*id).clone()], gif: None };
            assert_eq!(code(&ask(&mut w.m[0].0, send).await), ERR_NOT_FOUND);
        }
        // What the announcement refuses.
        let begin_code = |name: &str, size: u64| ClientMsg::FileBegin { channel_id: log.clone(), name: name.into(), size };
        // (The burst of five announcements per second is used up by now.)
        tokio::time::sleep(Duration::from_millis(2100)).await;
        assert_eq!(code(&ask(&mut w.m[0].0, begin_code("x", 0)).await), ERR_INVALID);
        assert_eq!(code(&ask(&mut w.m[0].0, begin_code("x", (25 << 20) + 1)).await), ERR_LIMIT);
        tokio::time::sleep(Duration::from_millis(2100)).await;
        assert_eq!(code(&ask(&mut w.m[0].0, ClientMsg::FileBegin { channel_id: "nope".into(), name: "x".into(), size: 1 }).await), ERR_NOT_FOUND);
        assert_eq!(code(&ask(&mut w.m[0].0, ClientMsg::FileGet { channel_id: log.clone(), file_id: "nope".into() }).await), ERR_NOT_FOUND);
        // A text file that claims to be a picture is no image.
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let (fake, up) = begin(&mut w.m[0].0, &log, "bild.png", 5).await;
        assert_eq!(http(&run, "PUT", &format!("/files/up/{up}"), b"<svg>").await.0, 204);
        let req = w.m[0].0.send(ClientMsg::MsgSend { channel_id: log.clone(), nonce: nonce(8), text: "x".into(), reply_to: None, files: vec![fake], gif: None }).await;
        match until(&mut w.m[0].0, |m| matches!(m, ServerMsg::MsgSent { req: r, .. } if *r == req)).await {
            ServerMsg::MsgSent { message, .. } => assert_eq!(message.files[0].image, None),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn the_server_adds_a_preview_to_a_message_with_a_link() {
        use crate::preview::tests::{html, serve};
        let page = serve(|path| match path {
            "/seite" => html(r#"<meta property="og:title" content="Der &lt;Titel&gt;"><meta property="og:description" content="Worum es geht"><meta property="og:image" content="/bild.png">"#),
            "/bild.png" => (200, vec![("Content-Type", "image/png".into())], PNG.to_vec()),
            _ => (404, vec![], Vec::new()),
        })
        .await;
        let dir = tempfile::tempdir().unwrap();
        let run = start(crate::config::Config { link_preview: true, ..config(&dir, None) }).await.unwrap();
        let mut w = world(&run, &["A", "B"]).await;
        let log = w.text.id.clone();
        let link = format!("{page}/seite");
        // The message is out at once, without a preview.
        let sent = say(&mut w.m[0].0, &log, 1, &format!("schaut mal: {link}")).await;
        assert!(sent.previews.is_empty());
        assert!(posted(w.m[1].0.next().await).previews.is_empty());
        // Then everyone, the sender included, gets the same message with it.
        let with = changed(until(&mut w.m[1].0, |m| matches!(m, ServerMsg::MsgChanged { .. })).await);
        assert_eq!(changed(until(&mut w.m[0].0, |m| matches!(m, ServerMsg::MsgChanged { .. })).await), with);
        assert_eq!((with.id.as_str(), with.seq, with.text.as_deref(), with.edited_at), (sent.id.as_str(), 1, sent.text.as_deref(), None));
        assert_eq!(with.previews.len(), 1);
        let p = &with.previews[0];
        assert_eq!((p.url.as_str(), p.title.as_deref(), p.description.as_deref(), p.site.as_deref()), (link.as_str(), Some("Der <Titel>"), Some("Worum es geht"), None));
        // Its picture is a file of the channel: B fetches it with a ticket.
        let image = p.image.clone().expect("the page names a picture");
        let token = match ticket(&mut w.m[1].0, &log, &image).await {
            ServerMsg::FileTicket { token, .. } => token,
            other => panic!("{other:?}"),
        };
        let (status, _, body) = http(&run, "GET", &format!("/files/dl/{token}"), b"").await;
        assert_eq!((status, body.as_slice()), (200, PNG));
        // A link that leads nowhere changes nothing; the history has the preview.
        say(&mut w.m[0].0, &log, 2, &format!("{page}/nichts")).await;
        posted(w.m[1].0.next().await);
        assert!(w.m[1].0.quiet(700).await, "no change is announced for a link without a preview");
        assert_eq!(page_of(&mut w.m[1].0, &log).await[0].previews, with.previews);
        // The text is edited to another link: the old preview goes with the edit.
        let req = w.m[0].0.send(ClientMsg::MsgEdit { channel_id: log.clone(), id: sent.id.clone(), text: "doch nicht".into() }).await;
        assert_eq!(w.m[0].0.next().await, ServerMsg::Ok { req });
        let edited = changed(until(&mut w.m[1].0, |m| matches!(m, ServerMsg::MsgChanged { .. })).await);
        assert!(edited.previews.is_empty() && edited.text.as_deref() == Some("doch nicht"));
        assert_eq!(code(&ticket(&mut w.m[1].0, &log, &image).await), ERR_NOT_FOUND);
        run.shutdown().await;
    }

    async fn page_of(c: &mut TestClient, channel: &str) -> Vec<TextMessage> {
        page(c, channel, None, 50).await.0
    }

    #[tokio::test]
    async fn a_gif_is_a_reference_that_only_a_server_with_a_key_takes() {
        let gif = singularity_protocol::GifRef { provider: "klipy".into(), id: "42".into(), title: "Hallo".into(), url: "https://static.klipy.com/ii/ab/x.webp".into(), width: 320, height: 240 };
        let send = |log: &str, n: u32, g: &singularity_protocol::GifRef| ClientMsg::MsgSend { channel_id: log.into(), nonce: nonce(n), text: String::new(), reply_to: None, files: vec![], gif: Some(g.clone()) };
        // Without a key the server offers no GIF search and takes no GIF.
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        assert_eq!(code(&ask(&mut w.m[0].0, send(&w.text.id, 1, &gif)).await), ERR_INVALID);
        // With one: members learn the key at login, and a GIF reaches the others as it was sent.
        let dir = tempfile::tempdir().unwrap();
        let key = "0123456789abcdefKEY0".to_string();
        let run = start(crate::config::Config { gif_key: Some(key.clone()), ..config(&dir, None) }).await.unwrap();
        let mut w = world(&run, &["A", "B"]).await;
        let log = w.text.id.clone();
        let code_ = invite(&run).await;
        let (mut n, ch) = hello(&run).await;
        match n.register(&ch, &code_, None, "Neu").await {
            ServerMsg::Welcome { snapshot, .. } => assert_eq!(snapshot.gif_key, Some(key)),
            other => panic!("{other:?}"),
        }
        let req = w.m[0].0.send(send(&log, 1, &gif)).await;
        let sent = match until(&mut w.m[0].0, |m| matches!(m, ServerMsg::MsgSent { req: r, .. } if *r == req)).await {
            ServerMsg::MsgSent { message, .. } => message,
            other => panic!("{other:?}"),
        };
        assert_eq!((sent.text.as_deref(), sent.gif.as_ref()), (Some(""), Some(&gif)));
        assert_eq!(posted(until(&mut w.m[1].0, |m| matches!(m, ServerMsg::MsgPosted { .. })).await), sent);
        // A reference that points elsewhere is refused, whatever it claims to be.
        let evil = singularity_protocol::GifRef { url: "https://evil.example/x.gif".into(), ..gif.clone() };
        assert_eq!(code(&ask(&mut w.m[0].0, send(&log, 2, &evil)).await), ERR_INVALID);
        run.shutdown().await;
    }

    #[tokio::test]
    async fn search_over_the_wire() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (log, funk) = (w.text.id.clone(), w.v1.id.clone());
        say(&mut w.m[0].0, &log, 1, "Wache Nord meldet Ruhe").await;
        say(&mut w.m[0].0, &funk, 2, "die WACHE Süd auch").await;
        let find = |query: &str, channel: Option<&str>| ClientMsg::MsgSearch { query: query.into(), channel_id: channel.map(String::from) };
        let found = |m: ServerMsg| match m {
            ServerMsg::MsgFound { messages, more, .. } => (messages.into_iter().map(|m| m.text.unwrap()).collect::<Vec<_>>(), more),
            other => panic!("{other:?}"),
        };
        let is_found = |m: &ServerMsg| matches!(m, ServerMsg::MsgFound { .. } | ServerMsg::Error { .. });
        w.m[1].0.send(find("wache", None)).await;
        assert_eq!(found(until(&mut w.m[1].0, is_found).await), (vec!["die WACHE Süd auch".to_string(), "Wache Nord meldet Ruhe".to_string()], false));
        w.m[1].0.send(find("wache", Some(&log))).await;
        assert_eq!(found(until(&mut w.m[1].0, is_found).await).0, ["Wache Nord meldet Ruhe"]);
        w.m[1].0.send(find("x", None)).await;
        assert_eq!(code(&until(&mut w.m[1].0, is_found).await), ERR_INVALID);
        w.m[1].0.send(find("wache", Some("nope"))).await;
        assert_eq!(code(&until(&mut w.m[1].0, is_found).await), ERR_NOT_FOUND);
    }

    #[test]
    fn the_text_bucket_refills_one_per_second() {
        let t0 = Instant::now();
        let mut b = TextBucket::new(t0);
        assert!((0..5).all(|_| b.take(t0)));
        assert!(!b.take(t0));
        assert!(!b.take(t0 + Duration::from_millis(900)));
        assert!(b.take(t0 + Duration::from_millis(1000)));
        assert!(!b.take(t0 + Duration::from_millis(1100)));
        // Never more than the burst, however long the pause.
        let later = t0 + Duration::from_secs(3600);
        assert!((0..5).all(|_| b.take(later)));
        assert!(!b.take(later));
    }

    // ---------------------------------------------------------- visibility

    /// Everything that arrives until the socket has been quiet for 200 ms.
    async fn heard(c: &mut TestClient) -> Vec<ServerMsg> {
        use futures::StreamExt;
        use tokio_tungstenite::tungstenite::Message as WsMsg;
        let mut out = Vec::new();
        loop {
            match tokio::time::timeout(Duration::from_millis(200), c.ws.next()).await {
                Err(_) => return out,
                Ok(Some(Ok(WsMsg::Text(t)))) => out.push(serde_json::from_str(&t).unwrap()),
                Ok(Some(Ok(_))) => continue,
                Ok(_) => panic!("socket closed"),
            }
        }
    }

    /// Sends `msg` and returns the answer to it, of whatever kind.
    async fn answer(c: &mut TestClient, msg: ClientMsg) -> ServerMsg {
        let req = c.send(msg).await;
        until(c, |m| serde_json::to_value(m).unwrap().get("req").and_then(|r| r.as_u64()) == Some(u64::from(req))).await
    }

    fn only_users(users: &[&str]) -> Access {
        Access::Only { roles: vec![], users: users.iter().map(|u| u.to_string()).collect() }
    }

    fn only_roles(roles: &[&str]) -> Access {
        Access::Only { roles: roles.iter().map(|r| r.to_string()).collect(), users: vec![] }
    }

    fn of_channel(id: &str) -> AccessTarget {
        AccessTarget::Channel { id: id.into() }
    }

    fn of_category(id: &str) -> AccessTarget {
        AccessTarget::Category { id: id.into() }
    }

    async fn set_access(o: &mut TestClient, target: AccessTarget, access: Access) {
        let r = answer(o, ClientMsg::SetAccess { target, access }).await;
        assert!(is_ok(&r), "{r:?}");
    }

    /// The owner creates a channel with `access` and reads it back.
    async fn channel_with(o: &mut TestClient, category: &str, kind: ChannelKind, name: &str, access: Access) -> Channel {
        let r = answer(o, ClientMsg::CreateChannel { category_id: category.into(), kind, name: name.into(), access }).await;
        assert!(is_ok(&r), "{r:?}");
        match until(o, |m| matches!(m, ServerMsg::ChannelUpserted { channel } if channel.name == name)).await {
            ServerMsg::ChannelUpserted { channel } => channel,
            other => panic!("{other:?}"),
        }
    }

    async fn category_named(o: &mut TestClient, name: &str) -> Category {
        assert!(is_ok(&answer(o, ClientMsg::CreateCategory { name: name.into() }).await));
        match until(o, |m| matches!(m, ServerMsg::CategoryUpserted { category } if category.name == name)).await {
            ServerMsg::CategoryUpserted { category } => category,
            other => panic!("{other:?}"),
        }
    }

    async fn role_named(o: &mut TestClient, name: &str, perms: u64) -> String {
        assert!(is_ok(&answer(o, ClientMsg::CreateRole { name: name.into(), perms, rank: 100 }).await));
        match until(o, |m| matches!(m, ServerMsg::RoleUpserted { role } if role.name == name)).await {
            ServerMsg::RoleUpserted { role } => role.id,
            other => panic!("{other:?}"),
        }
    }

    async fn give_roles(o: &mut TestClient, user: &str, roles: &[&str]) {
        let r = answer(o, ClientMsg::SetMemberRoles { user_id: user.into(), roles: roles.iter().map(|r| r.to_string()).collect() }).await;
        assert!(is_ok(&r), "{r:?}");
    }

    /// What a member is told about the tree, in short: "+ch Name", "-ch id",
    /// "+cat Name", "-cat id", "voice user channel|-", "ended reason".
    fn tree(msgs: &[ServerMsg]) -> Vec<String> {
        msgs.iter()
            .filter_map(|m| match m {
                ServerMsg::ChannelUpserted { channel } => Some(format!("+ch {}", channel.name)),
                ServerMsg::ChannelDeleted { id } => Some(format!("-ch {id}")),
                ServerMsg::CategoryUpserted { category } => Some(format!("+cat {}", category.name)),
                ServerMsg::CategoryDeleted { id } => Some(format!("-cat {id}")),
                ServerMsg::VoiceState { user_id, state } => Some(format!("voice {user_id} {}", state.as_ref().map_or("-", |s| s.channel_id.as_str()))),
                ServerMsg::VoiceEnded { reason } => Some(format!("ended {reason}")),
                _ => None,
            })
            .collect()
    }

    /// Nothing in `msgs` is about a channel, a category or someone in voice,
    /// and none of `secrets` (ids, names, texts) stands anywhere in them.
    fn assert_knows_nothing(msgs: &[ServerMsg], secrets: &[&str]) {
        for m in msgs {
            assert!(crate::hub::for_everyone(m), "not for someone without access: {m:?}");
            let text = serde_json::to_string(m).unwrap();
            for secret in secrets {
                assert!(!text.contains(secret), "{secret} leaked in {text}");
            }
        }
    }

    /// The snapshot `sign` gets at a fresh login.
    async fn snapshot_of(run: &Running, sign: &SigningKey, user_id: &str) -> (TestClient, Snapshot) {
        match login(run, sign, user_id).await {
            (c, ServerMsg::Welcome { snapshot, .. }) => (c, snapshot),
            (_, other) => panic!("{other:?}"),
        }
    }

    fn names(s: &Snapshot) -> Vec<String> {
        let mut v: Vec<String> = s.categories.iter().map(|k| k.name.clone()).chain(s.channels.iter().map(|c| c.name.clone())).collect();
        v.sort();
        v
    }

    #[tokio::test]
    async fn a_member_without_access_hears_nothing_of_a_hidden_channel() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, _b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let cat = w.text.category_id.clone();
        // Created with their access: they were never open, not for a moment.
        let stab = channel_with(&mut w.o, &cat, ChannelKind::Text, "Stabsraum", only_users(&[&a_id])).await;
        let lage = channel_with(&mut w.o, &cat, ChannelKind::Voice, "Lagezentrum", only_users(&[&a_id])).await;
        assert!(stab.restricted && lage.restricted && !w.text.restricted);
        assert_eq!(tree(&heard(&mut a).await), ["+ch Stabsraum", "+ch Lagezentrum"]);
        // Written in, edited, deleted.
        let m = say(&mut a, &stab.id, 1, "streng geheim").await;
        assert!(is_ok(&answer(&mut a, ClientMsg::MsgEdit { channel_id: stab.id.clone(), id: m.id.clone(), text: "noch geheimer".into() }).await));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::MsgDelete { channel_id: stab.id.clone(), id: m.id.clone() }).await));
        // Spoken in: joined, muted, commander, muted by a moderator, mode switched, left.
        joined(voice_join(&mut a, &lage.id).await);
        assert!(is_ok(&answer(&mut a, ClientMsg::VoiceSetState { muted: true, deafened: true }).await));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::VoiceCommander { user_id: a_id.clone(), on: true }).await));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::VoiceServerMute { user_id: a_id.clone(), on: true }).await));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::VoiceServerMute { user_id: a_id.clone(), on: false }).await));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::SetVoiceEncryption { channel_id: lage.id.clone(), on: true }).await));
        assert!(is_ok(&answer(&mut a, ClientMsg::VoiceLeave).await));
        joined(voice_join(&mut a, &lage.id).await);
        // Renamed, moved to the top, moved again, deleted (with someone in it).
        assert!(is_ok(&answer(&mut w.o, ClientMsg::RenameChannel { id: stab.id.clone(), name: "Stabsraum 2".into() }).await));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::MoveChannel { id: stab.id.clone(), category_id: cat.clone(), position: 0 }).await));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::MoveChannel { id: lage.id.clone(), category_id: cat.clone(), position: 1 }).await));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::DeleteChannel { id: lage.id.clone() }).await));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::DeleteChannel { id: stab.id.clone() }).await));
        // The one with access heard all of it ...
        let a_heard = tree(&heard(&mut a).await);
        assert!(a_heard.contains(&"+ch Stabsraum 2".to_string()) && a_heard.contains(&format!("-ch {}", stab.id)) && a_heard.contains(&"ended channel-deleted".to_string()), "{a_heard:?}");
        // ... the one without: only that a moderator muted A, which is a
        // matter of the member list. Not a channel, not a position, not a
        // voice state, not a word.
        let b_heard = heard(&mut b).await;
        assert_knows_nothing(&b_heard, &[&stab.id, &lage.id, "Stabsraum", "Lagezentrum", "geheim"]);
        assert_eq!(b_heard.len(), 2, "{b_heard:?}");
        assert!(b_heard.iter().all(|m| matches!(m, ServerMsg::MemberUpserted { member } if member.user_id == a_id)));
    }

    #[tokio::test]
    async fn every_command_on_a_hidden_channel_answers_like_on_none() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C"]).await;
        let (mut c, c_id) = w.m.pop().unwrap();
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let cat = w.text.category_id.clone();
        let stab = channel_with(&mut w.o, &cat, ChannelKind::Text, "Stabsraum", only_users(&[&a_id])).await;
        let lage = channel_with(&mut w.o, &cat, ChannelKind::Voice, "Lagezentrum", only_users(&[&a_id])).await;
        let m = say(&mut a, &stab.id, 1, "streng geheim").await;
        joined(voice_join(&mut a, &lage.id).await);
        settle(&mut a).await;
        let unknown = "5f0c2a1e-0000-4000-8000-000000000000";
        // Text and files: B asks for the hidden channel, C for one that
        // does not exist (two connections, for the text rate).
        for (who, id) in [(&mut b, stab.id.as_str()), (&mut c, unknown)] {
            let channel_id = id.to_string();
            for msg in [
                ClientMsg::MsgSend { channel_id: channel_id.clone(), nonce: nonce(7), text: "x".into(), reply_to: None, files: vec![], gif: None },
                ClientMsg::MsgEdit { channel_id: channel_id.clone(), id: m.id.clone(), text: "x".into() },
                ClientMsg::MsgDelete { channel_id: channel_id.clone(), id: m.id.clone() },
                ClientMsg::MsgHistory { channel_id: channel_id.clone(), before: None, limit: 10 },
                ClientMsg::MsgSearch { query: "geheim".into(), channel_id: Some(channel_id.clone()) },
                ClientMsg::FileBegin { channel_id: channel_id.clone(), name: "x.txt".into(), size: 1 },
                ClientMsg::FileGet { channel_id: channel_id.clone(), file_id: m.id.clone() },
                ClientMsg::MsgReactionRemove { channel_id: channel_id.clone(), id: m.id.clone(), emoji: "👍".into() },
                ClientMsg::MentionsRead { channel_id: channel_id.clone(), upto: 99 },
            ] {
                let shown = format!("{msg:?}");
                assert_eq!(code(&answer(who, msg).await), ERR_NOT_FOUND, "{shown}");
            }
        }
        // A reaction (B's fifth text command: its burst; an unknown
        // channel is in `bad_reactions_are_refused`).
        assert_eq!(code(&answer(&mut b, ClientMsg::MsgReact { channel_id: stab.id.clone(), id: m.id.clone(), emoji: "👍".into(), on: true }).await), ERR_NOT_FOUND);
        // Voice.
        for id in [lage.id.as_str(), unknown] {
            assert_eq!(code(&voice_join(&mut b, id).await), ERR_NOT_FOUND);
        }
        // The search over everything finds nothing of it.
        match answer(&mut c, ClientMsg::MsgSearch { query: "geheim".into(), channel_id: None }).await {
            ServerMsg::MsgFound { messages, more, .. } => assert!(messages.is_empty() && !more),
            other => panic!("{other:?}"),
        }
        // Without the right to manage channels, every structure command is
        // refused the same way, whether the target exists or not.
        for id in [stab.id.as_str(), unknown] {
            let id = id.to_string();
            for msg in [
                ClientMsg::RenameChannel { id: id.clone(), name: "x".into() },
                ClientMsg::MoveChannel { id: id.clone(), category_id: cat.clone(), position: 0 },
                ClientMsg::DeleteChannel { id: id.clone() },
                ClientMsg::SetAccess { target: of_channel(&id), access: Access::Everyone },
                ClientMsg::GetAccess { target: of_channel(&id) },
                ClientMsg::GetAccess { target: of_category(&id) },
                ClientMsg::RenameCategory { id: id.clone(), name: "x".into() },
                ClientMsg::DeleteCategory { id: id.clone() },
            ] {
                let shown = format!("{msg:?}");
                assert_eq!(code(&answer(&mut b, msg).await), ERR_FORBIDDEN, "{shown}");
            }
        }
        // Rights that do not come with managing channels: B may switch the
        // voice mode, move members, appoint commanders and whisper into
        // channels, and still learns nothing.
        let helper = role_named(&mut w.o, "Helfer", perm::MEMBER_DEFAULT | perm::MANAGE_VOICE_ENCRYPTION | perm::MOVE_MEMBERS | perm::MANAGE_COMMANDERS | perm::WHISPER_CHANNEL).await;
        give_roles(&mut w.o, &b_id, &[&helper]).await;
        for id in [lage.id.as_str(), unknown] {
            assert_eq!(code(&answer(&mut b, ClientMsg::SetVoiceEncryption { channel_id: id.into(), on: true }).await), ERR_NOT_FOUND);
        }
        joined(voice_join(&mut c, &w.v1.id).await);
        for id in [lage.id.as_str(), unknown] {
            assert_eq!(code(&answer(&mut b, ClientMsg::VoiceMove { user_id: c_id.clone(), channel_id: id.into() }).await), ERR_NOT_FOUND);
        }
        // A stands in the hidden channel: to B it is not in voice at all.
        assert_eq!(code(&answer(&mut b, ClientMsg::VoiceMove { user_id: a_id.clone(), channel_id: w.v2.id.clone() }).await), ERR_NOT_IN_VOICE);
        assert_eq!(code(&answer(&mut b, ClientMsg::VoiceCommander { user_id: a_id.clone(), on: true }).await), ERR_NOT_IN_VOICE);
        // The owner sees the channel, but C does not: it is not moved there.
        assert_eq!(code(&answer(&mut w.o, ClientMsg::VoiceMove { user_id: c_id.clone(), channel_id: lage.id.clone() }).await), ERR_FORBIDDEN);
        // A whisper list that names the hidden channel reaches nobody in it.
        joined(voice_join(&mut b, &w.v2.id).await);
        settle(&mut a).await;
        match answer(&mut b, ClientMsg::VoiceTargetSet { slot: 1, channels: vec![lage.id.clone(), unknown.into()], users: vec![] }).await {
            ServerMsg::VoiceTarget { members, dropped, .. } => assert!(members.is_empty() && dropped.is_empty()),
            other => panic!("{other:?}"),
        }
        assert!(none_of(&mut a, is_target_msg).await, "the hidden channel's occupant hears of no whisper source");
        // Nothing of all this told B anything, and a fresh login shows it nothing.
        assert_knows_nothing(&heard(&mut b).await.into_iter().filter(|m| !matches!(m, ServerMsg::VoiceState { state: Some(s), .. } if s.channel_id == w.v1.id || s.channel_id == w.v2.id) && !is_target_msg(m)).collect::<Vec<_>>(), &[&stab.id, &lage.id, "Stabsraum", "Lagezentrum", "geheim"]);
        let sign = b.sign.clone();
        drop(b);
        let (_b, snap) = snapshot_of(&run, &sign, &b_id).await;
        assert_eq!(names(&snap), ["Brücke", "Einsatz", "Hangar", "Log"]);
        assert!(snap.voice.iter().all(|v| v.user_id != a_id), "A is not in voice for B");
        assert!(snap.text_heads.iter().all(|h| h.channel_id != stab.id));
        let text = serde_json::to_string(&snap).unwrap();
        assert!(!text.contains(&stab.id) && !text.contains(&lage.id));
        // The owner's snapshot has it all.
        let sign = w.o.sign.clone();
        let (_o, snap) = snapshot_of(&run, &sign, &w.oid).await;
        assert_eq!(names(&snap), ["Brücke", "Einsatz", "Hangar", "Lagezentrum", "Log", "Stabsraum"]);
        assert!(snap.voice.iter().any(|v| v.user_id == a_id && v.channel_id == lage.id));
        assert!(snap.text_heads.iter().any(|h| h.channel_id == stab.id));
    }

    #[tokio::test]
    async fn giving_and_taking_access_shows_and_hides_at_once() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let (v1, v2, log, cat) = (w.v1.id.clone(), w.v2.id.clone(), w.text.id.clone(), w.text.category_id.clone());
        joined(voice_join(&mut a, &v1).await);
        joined(voice_join(&mut b, &v1).await);
        say(&mut a, &log, 1, "hallo").await;
        for c in [&mut a, &mut b, &mut w.o] {
            settle(c).await;
        }
        // B loses the channel it stands in: out of voice, then the channel is gone.
        set_access(&mut w.o, of_channel(&v1), only_users(&[&a_id])).await;
        // (The channels below it move up for B, as after a deletion.)
        assert_eq!(tree(&heard(&mut b).await), ["ended no-access".to_string(), format!("voice {b_id} -"), format!("-ch {v1}"), "+ch Hangar".into(), "+ch Log".into()]);
        let a_heard = heard(&mut a).await;
        assert!(a_heard.contains(&ServerMsg::VoicePeerLeft { user_id: b_id.clone() }), "{a_heard:?}");
        assert_eq!(tree(&a_heard), [format!("voice {b_id} -"), "+ch Brücke".to_string()], "B left, and the channel carries a lock now");
        assert!(a_heard.iter().any(|m| matches!(m, ServerMsg::ChannelUpserted { channel } if channel.restricted)));
        assert_eq!(code(&voice_join(&mut b, &v1).await), ERR_NOT_FOUND);
        // Access back: the channel appears, with who is in voice there.
        set_access(&mut w.o, of_channel(&v1), only_users(&[&a_id, &b_id])).await;
        assert_eq!(tree(&heard(&mut b).await), ["+ch Brücke".to_string(), "+ch Hangar".into(), "+ch Log".into(), format!("voice {a_id} {v1}")]);
        assert_eq!(heard(&mut a).await, vec![ServerMsg::ViewersChanged { channel_id: v1.clone() }], "A's tree is as it was; one more member sees the channel");
        joined(voice_join(&mut b, &v1).await);
        // Open again: the lock comes off for those who see it.
        set_access(&mut w.o, of_channel(&v1), Access::Inherit).await;
        for c in [&mut a, &mut b] {
            let got = heard(c).await;
            assert!(got.iter().any(|m| matches!(m, ServerMsg::ChannelUpserted { channel } if channel.id == v1 && !channel.restricted)), "{got:?}");
        }
        // A role decides: the whole category for holders of "Stabsraum" only.
        let stab = role_named(&mut w.o, "Stabsraum", perm::MEMBER_DEFAULT).await;
        give_roles(&mut w.o, &a_id, &[&stab]).await;
        for c in [&mut a, &mut b, &mut w.o] {
            settle(c).await;
        }
        set_access(&mut w.o, of_category(&cat), only_roles(&[&stab])).await;
        let mut gone = vec![format!("-ch {v1}"), format!("-ch {v2}"), format!("-ch {log}")];
        gone.sort();
        let b_heard = tree(&heard(&mut b).await);
        assert_eq!(b_heard[..2], ["ended no-access".to_string(), format!("voice {b_id} -")]);
        let mut hidden = b_heard[2..5].to_vec();
        hidden.sort();
        assert_eq!(hidden, gone);
        assert_eq!(b_heard[5..], [format!("-cat {cat}")], "the channels go first, then their category");
        // History, search and voice of what is hidden now: not found.
        assert_eq!(code(&answer(&mut b, ClientMsg::MsgHistory { channel_id: log.clone(), before: None, limit: 10 }).await), ERR_NOT_FOUND);
        assert_eq!(code(&answer(&mut b, ClientMsg::MsgSearch { query: "hallo".into(), channel_id: Some(log.clone()) }).await), ERR_NOT_FOUND);
        // The role is given: everything appears; taken: everything goes.
        give_roles(&mut w.o, &b_id, &[&stab]).await;
        assert_eq!(tree(&heard(&mut b).await), ["+cat Einsatz".to_string(), "+ch Brücke".into(), "+ch Hangar".into(), "+ch Log".into(), format!("voice {a_id} {v1}")]);
        assert_eq!(page(&mut b, &log, None, 10).await.0.len(), 1);
        give_roles(&mut w.o, &b_id, &[]).await;
        assert_eq!(tree(&heard(&mut b).await).len(), 4);
        // The role is deleted: nobody but who manages channels sees the category.
        give_roles(&mut w.o, &b_id, &[&stab]).await;
        settle(&mut b).await;
        settle(&mut a).await;
        assert!(is_ok(&answer(&mut w.o, ClientMsg::DeleteRole { id: stab.clone() }).await));
        for c in [&mut a, &mut b] {
            let got = tree(&heard(c).await);
            assert!(got.contains(&format!("-cat {cat}")) && got.contains(&format!("-ch {log}")), "{got:?}");
        }
        assert!(a_heard_ended(&mut w.o, &a_id).await, "A stood in the channel and is out of voice for the owner too");
        // What exists stays visible to who manages channels.
        let sign = w.o.sign.clone();
        let (_o, snap) = snapshot_of(&run, &sign, &w.oid).await;
        assert_eq!(names(&snap), ["Brücke", "Einsatz", "Hangar", "Log"]);
        assert!(snap.categories[0].restricted && snap.channels.iter().all(|c| c.restricted));
    }

    /// Whether `c` was told that `user` left voice (reads until quiet).
    async fn a_heard_ended(c: &mut TestClient, user: &str) -> bool {
        heard(c).await.contains(&gone(user))
    }

    #[tokio::test]
    async fn warcrafter_and_citizen_see_their_game_and_both_see_both() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["W", "C", "B"]).await;
        let (mut both, both_id) = w.m.pop().unwrap();
        let (mut cit, cit_id) = w.m.pop().unwrap();
        let (mut war, war_id) = w.m.pop().unwrap();
        let warcrafter = role_named(&mut w.o, "Warcrafter", perm::MEMBER_DEFAULT).await;
        let citizen = role_named(&mut w.o, "Citizen", perm::MEMBER_DEFAULT).await;
        give_roles(&mut w.o, &war_id, &[&warcrafter]).await;
        give_roles(&mut w.o, &cit_id, &[&citizen]).await;
        give_roles(&mut w.o, &both_id, &[&warcrafter, &citizen]).await;
        let wow = category_named(&mut w.o, "World of Warcraft").await;
        let sc = category_named(&mut w.o, "Star Citizen").await;
        set_access(&mut w.o, of_category(&wow.id), only_roles(&[&warcrafter])).await;
        set_access(&mut w.o, of_category(&sc.id), only_roles(&[&citizen])).await;
        for c in [&mut war, &mut cit, &mut both] {
            settle(c).await;
        }
        // Channels made afterwards follow their category.
        let raid = channel_with(&mut w.o, &wow.id, ChannelKind::Text, "Raid", Access::Inherit).await;
        let hangar = channel_with(&mut w.o, &sc.id, ChannelKind::Voice, "Hangar 2", Access::Inherit).await;
        assert!(raid.restricted && hangar.restricted);
        assert_eq!(tree(&heard(&mut war).await), ["+ch Raid"]);
        assert_eq!(tree(&heard(&mut cit).await), ["+ch Hangar 2"]);
        assert_eq!(tree(&heard(&mut both).await), ["+ch Raid", "+ch Hangar 2"]);
        // A message in the raid reaches the warcrafters, a voice state in the hangar the citizens.
        say(&mut war, &raid.id, 1, "Pull in 5").await;
        joined(voice_join(&mut cit, &hangar.id).await);
        assert_eq!(posted(until(&mut both, |m| matches!(m, ServerMsg::MsgPosted { .. })).await).text.as_deref(), Some("Pull in 5"));
        assert_eq!(tree(&heard(&mut both).await), [format!("voice {cit_id} {}", hangar.id)]);
        assert!(heard(&mut cit).await.iter().all(|m| !matches!(m, ServerMsg::MsgPosted { .. })));
        assert!(heard(&mut war).await.is_empty());
        assert_eq!(code(&answer(&mut cit, ClientMsg::MsgHistory { channel_id: raid.id.clone(), before: None, limit: 5 }).await), ERR_NOT_FOUND);
        assert_eq!(code(&voice_join(&mut war, &hangar.id).await), ERR_NOT_FOUND);
        // And what each of them gets at login.
        let base = ["Brücke", "Einsatz", "Hangar", "Log"];
        let want = |extra: &[&str]| {
            let mut v: Vec<String> = base.iter().chain(extra).map(|s| s.to_string()).collect();
            v.sort();
            v
        };
        for (c, id, extra) in [
            (&war, &war_id, &["World of Warcraft", "Raid"][..]),
            (&cit, &cit_id, &["Star Citizen", "Hangar 2"][..]),
            (&both, &both_id, &["World of Warcraft", "Raid", "Star Citizen", "Hangar 2"][..]),
        ] {
            let (_c, snap) = snapshot_of(&run, &c.sign.clone(), id).await;
            assert_eq!(names(&snap), want(extra));
            // Everyone sees everyone and every role, whatever they see of the channels.
            assert_eq!((snap.members.len(), snap.roles.len()), (4, 6));
            // No holes where hidden things stand.
            let mut positions: Vec<u32> = snap.categories.iter().map(|k| k.position).collect();
            positions.sort();
            assert_eq!(positions, (0..snap.categories.len() as u32).collect::<Vec<_>>());
        }
    }

    fn viewers(m: ServerMsg, channel: &str) -> Vec<String> {
        match m {
            ServerMsg::Viewers { channel_id, users, .. } => {
                assert_eq!(channel_id, channel);
                users
            }
            other => panic!("expected Viewers, got {other:?}"),
        }
    }

    fn sorted_ids(ids: &[&String]) -> Vec<String> {
        let mut v: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
        v.sort();
        v
    }

    fn viewers_changed(msgs: &[ServerMsg]) -> Vec<String> {
        msgs.iter().filter_map(|m| if let ServerMsg::ViewersChanged { channel_id } = m { Some(channel_id.clone()) } else { None }).collect()
    }

    #[tokio::test]
    async fn who_sees_a_restricted_channel_learns_who_else_does() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C", "D"]).await;
        let (mut d, d_id) = w.m.pop().unwrap();
        let (mut c, c_id) = w.m.pop().unwrap();
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let o_id = w.oid.clone();
        let cat = w.text.category_id.clone();
        let stab = channel_with(&mut w.o, &cat, ChannelKind::Text, "Stabsraum", only_users(&[&a_id, &b_id])).await;
        let ask_viewers = |id: &str| ClientMsg::GetViewers { channel_id: id.into() };
        // A listed member gets the listed members and who manages channels, sorted.
        let want = sorted_ids(&[&a_id, &b_id, &o_id]);
        assert_eq!(viewers(answer(&mut a, ask_viewers(&stab.id)).await, &stab.id), want);
        assert_eq!(viewers(answer(&mut w.o, ask_viewers(&stab.id)).await, &stab.id), want);
        // Who does not see the channel: no such channel, as for an id that names none.
        let unknown = "5f0c2a1e-0000-4000-8000-000000000000";
        for id in [stab.id.as_str(), unknown] {
            assert_eq!(code(&answer(&mut c, ask_viewers(id)).await), ERR_NOT_FOUND);
        }
        assert_eq!(code(&answer(&mut c, ask_viewers("")).await), ERR_INVALID);
        // An open channel answers with every member, to every member.
        let everyone = sorted_ids(&[&a_id, &b_id, &c_id, &d_id, &o_id]);
        assert_eq!(viewers(answer(&mut d, ask_viewers(&w.text.id)).await, &w.text.id), everyone);
        assert_eq!(viewers(answer(&mut c, ask_viewers(&w.v1.id)).await, &w.v1.id), everyone);
        for x in [&mut a, &mut b, &mut c, &mut d, &mut w.o] {
            settle(x).await;
        }
        // C is added to the list: who saw the channel before is told that the
        // set changed; C gets the channel and nothing more; D, who never saw
        // it, hears nothing at all.
        set_access(&mut w.o, of_channel(&stab.id), only_users(&[&a_id, &b_id, &c_id])).await;
        for x in [&mut a, &mut b, &mut w.o] {
            assert_eq!(viewers_changed(&heard(x).await), vec![stab.id.clone()]);
        }
        let c_heard = heard(&mut c).await;
        assert_eq!(tree(&c_heard), ["+ch Stabsraum"]);
        assert!(viewers_changed(&c_heard).is_empty());
        let d_heard = heard(&mut d).await;
        assert!(d_heard.is_empty(), "{d_heard:?}");
        assert_eq!(viewers(answer(&mut c, ask_viewers(&stab.id)).await, &stab.id), sorted_ids(&[&a_id, &b_id, &c_id, &o_id]));
        // B is taken off: the others are told, B loses the channel and is told nothing else.
        set_access(&mut w.o, of_channel(&stab.id), only_users(&[&a_id, &c_id])).await;
        for x in [&mut a, &mut c, &mut w.o] {
            assert_eq!(viewers_changed(&heard(x).await), vec![stab.id.clone()]);
        }
        let b_heard = heard(&mut b).await;
        assert_eq!(tree(&b_heard), [format!("-ch {}", stab.id)]);
        assert!(viewers_changed(&b_heard).is_empty());
        assert_eq!(code(&answer(&mut b, ask_viewers(&stab.id)).await), ERR_NOT_FOUND);
        // A role on the list, given to D: the same.
        let staff = role_named(&mut w.o, "Stab", 0).await;
        for x in [&mut a, &mut b, &mut c, &mut d] {
            settle(x).await;
        }
        assert!(is_ok(&answer(&mut w.o, ClientMsg::SetAccess { target: of_channel(&stab.id), access: Access::Only { roles: vec![staff.clone()], users: vec![a_id.clone(), c_id.clone()] } }).await));
        for x in [&mut a, &mut c, &mut w.o] {
            assert!(viewers_changed(&heard(x).await).is_empty(), "nobody holds the role yet: the same members see it");
        }
        give_roles(&mut w.o, &d_id, &[&staff]).await;
        for x in [&mut a, &mut c, &mut w.o] {
            assert_eq!(viewers_changed(&heard(x).await), vec![stab.id.clone()]);
        }
        let d_heard = heard(&mut d).await;
        assert_eq!(tree(&d_heard), ["+ch Stabsraum"]);
        assert!(viewers_changed(&d_heard).is_empty());
        assert!(viewers_changed(&heard(&mut b).await).is_empty());
        assert_eq!(viewers(answer(&mut d, ask_viewers(&stab.id)).await, &stab.id), sorted_ids(&[&a_id, &c_id, &d_id, &o_id]));
        for x in [&mut a, &mut b, &mut c, &mut d, &mut w.o] {
            settle(x).await;
        }
        // A newcomer is on no list: the open channels gain a member (the
        // member list says so), the restricted one does not, and nobody
        // is told that anything about access changed.
        let (mut n, n_id) = member(&run, "Neu").await;
        for x in [&mut a, &mut c, &mut d, &mut w.o] {
            let got = heard(x).await;
            assert!(viewers_changed(&got).is_empty(), "{got:?}");
        }
        assert!(viewers(answer(&mut n, ask_viewers(&w.text.id)).await, &w.text.id).contains(&n_id));
        assert_eq!(code(&answer(&mut n, ask_viewers(&stab.id)).await), ERR_NOT_FOUND);
        assert_eq!(viewers(answer(&mut a, ask_viewers(&stab.id)).await, &stab.id).len(), 4);
        // The newcomer leaves again: still nothing. A listed member is kicked: told.
        assert!(is_ok(&answer(&mut n, ClientMsg::Leave).await));
        for x in [&mut a, &mut c, &mut d, &mut w.o] {
            assert!(viewers_changed(&heard(x).await).is_empty());
        }
        assert!(is_ok(&answer(&mut w.o, ClientMsg::Kick { user_id: c_id.clone(), reason: "".into() }).await));
        for x in [&mut a, &mut d, &mut w.o] {
            assert_eq!(viewers_changed(&heard(x).await), vec![stab.id.clone()]);
        }
        assert_eq!(viewers(answer(&mut a, ask_viewers(&stab.id)).await, &stab.id), sorted_ids(&[&a_id, &d_id, &o_id]));
        // The lock comes off: everyone sees it. Who saw it before hears that
        // the set changed (and gets the channel without its lock).
        set_access(&mut w.o, of_channel(&stab.id), Access::Inherit).await;
        for x in [&mut a, &mut d, &mut w.o] {
            assert_eq!(viewers_changed(&heard(x).await), vec![stab.id.clone()]);
        }
        assert!(viewers_changed(&heard(&mut b).await).is_empty(), "B sees it only now");
        // From now on it is an open channel: a role given or taken changes nothing about it.
        give_roles(&mut w.o, &b_id, &[&staff]).await;
        for x in [&mut a, &mut b, &mut d, &mut w.o] {
            assert!(viewers_changed(&heard(x).await).is_empty());
        }
        assert_eq!(viewers(answer(&mut b, ask_viewers(&stab.id)).await, &stab.id), sorted_ids(&[&a_id, &b_id, &d_id, &o_id]));
    }

    #[tokio::test]
    async fn who_manages_channels_sees_everything() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C"]).await;
        let (mut c, c_id) = w.m.pop().unwrap();
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let cat = w.text.category_id.clone();
        let stab = channel_with(&mut w.o, &cat, ChannelKind::Text, "Stabsraum", only_users(&[])).await;
        assert!(heard(&mut a).await.is_empty() && heard(&mut b).await.is_empty());
        // The lists are for managers only.
        match answer(&mut w.o, ClientMsg::GetAccess { target: of_channel(&stab.id) }).await {
            ServerMsg::Access { target, access, .. } => assert_eq!((target, access), (of_channel(&stab.id), only_users(&[]))),
            other => panic!("{other:?}"),
        }
        // A role with the right, given: the channel appears. The right taken from the role: it goes.
        let manager = role_named(&mut w.o, "Verwalter", perm::MEMBER_DEFAULT | perm::MANAGE_CHANNELS).await;
        give_roles(&mut w.o, &b_id, &[&manager]).await;
        assert_eq!(tree(&heard(&mut b).await), ["+ch Stabsraum"]);
        assert!(matches!(answer(&mut b, ClientMsg::GetAccess { target: of_channel(&stab.id) }).await, ServerMsg::Access { .. }));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::UpdateRole { id: manager.clone(), name: "Verwalter".into(), perms: perm::MEMBER_DEFAULT, rank: 100 }).await));
        assert_eq!(tree(&heard(&mut b).await), [format!("-ch {}", stab.id)]);
        assert_eq!(code(&answer(&mut b, ClientMsg::GetAccess { target: of_channel(&stab.id) }).await), ERR_FORBIDDEN);
        // An admin sees it too.
        give_roles(&mut w.o, &c_id, &[ROLE_ADMIN]).await;
        assert_eq!(tree(&heard(&mut c).await), ["+ch Stabsraum"]);
        // The owner hands over: the new owner sees everything, the old one stays admin.
        assert!(heard(&mut a).await.iter().all(crate::hub::for_everyone));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::TransferOwner { user_id: a_id.clone() }).await));
        assert_eq!(tree(&heard(&mut a).await), ["+ch Stabsraum"]);
        assert!(tree(&heard(&mut w.o).await).is_empty());
        // Nobody else learned anything on the way.
        assert_knows_nothing(&heard(&mut b).await, &[&stab.id, "Stabsraum"]);
    }

    #[tokio::test]
    async fn claiming_the_server_shows_everything() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let (mut a, _a_id) = w.m.pop().unwrap();
        let stab = channel_with(&mut w.o, &w.text.category_id.clone(), ChannelKind::Text, "Stabsraum", only_users(&[])).await;
        assert!(heard(&mut a).await.is_empty());
        let code = run.new_owner_code().await.unwrap();
        assert!(is_ok(&answer(&mut a, ClientMsg::ClaimOwner { code }).await));
        let got = heard(&mut a).await;
        assert!(got.contains(&ServerMsg::ChannelUpserted { channel: stab }), "{got:?}");
    }

    #[tokio::test]
    async fn going_into_a_hidden_voice_channel_looks_like_leaving_voice() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let lage = channel_with(&mut w.o, &w.text.category_id.clone(), ChannelKind::Voice, "Lagezentrum", only_users(&[&a_id])).await;
        settle(&mut a).await;
        joined(voice_join(&mut a, &w.v1.id).await);
        assert_eq!(tree(&heard(&mut b).await), [format!("voice {a_id} {}", w.v1.id)]);
        settle(&mut w.o).await;
        // From the visible channel into the hidden one.
        joined(voice_join(&mut a, &lage.id).await);
        assert_eq!(heard(&mut b).await, [gone(&a_id)]);
        assert_eq!(tree(&heard(&mut w.o).await), [format!("voice {a_id} {}", lage.id)], "who sees both sees the switch");
        // Everything in there stays in there.
        assert!(is_ok(&answer(&mut a, ClientMsg::VoiceSetState { muted: true, deafened: false }).await));
        assert!(heard(&mut b).await.is_empty());
        // A newcomer's snapshot agrees: nobody is in voice.
        let (mut n, _n_id) = member(&run, "N").await;
        let sign = b.sign.clone();
        drop(b);
        let (mut b, snap) = snapshot_of(&run, &sign, &b_id).await;
        assert!(snap.voice.is_empty());
        settle(&mut n).await;
        // Back into the visible channel: there it is again; and out.
        joined(voice_join(&mut a, &w.v1.id).await);
        for c in [&mut b, &mut n] {
            let got = tree(&heard(c).await);
            assert_eq!(got, [format!("voice {a_id} {}", w.v1.id)]);
        }
        joined(voice_join(&mut a, &lage.id).await);
        assert!(is_ok(&answer(&mut a, ClientMsg::VoiceLeave).await));
        for c in [&mut b, &mut n] {
            assert_eq!(heard(c).await, [gone(&a_id)], "told once, when it went out of sight; not again when it left");
        }
    }

    #[tokio::test]
    async fn a_channel_moved_into_a_hidden_category_is_hidden_with_it() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let stab = category_named(&mut w.o, "Stabsraum").await;
        set_access(&mut w.o, of_category(&stab.id), only_users(&[&a_id])).await;
        // Both saw the category appear; then A saw its lock, and B saw it go.
        assert_eq!(tree(&heard(&mut a).await), ["+cat Stabsraum", "+cat Stabsraum"]);
        assert_eq!(tree(&heard(&mut b).await), ["+cat Stabsraum".to_string(), format!("-cat {}", stab.id)]);
        joined(voice_join(&mut b, &w.v2.id).await);
        settle(&mut a).await;
        settle(&mut b).await;
        // The voice channel B stands in follows its new category.
        assert!(is_ok(&answer(&mut w.o, ClientMsg::MoveChannel { id: w.v2.id.clone(), category_id: stab.id.clone(), position: 0 }).await));
        assert_eq!(tree(&heard(&mut b).await), ["ended no-access".to_string(), format!("voice {b_id} -"), format!("-ch {}", w.v2.id), "+ch Log".to_string()]);
        let got = tree(&heard(&mut a).await);
        assert!(got.contains(&format!("voice {b_id} -")) && got.contains(&"+ch Hangar".to_string()), "{got:?}");
        // With an access of its own it stays visible there, and the category with it.
        set_access(&mut w.o, of_channel(&w.v2.id), Access::Everyone).await;
        assert_eq!(tree(&heard(&mut b).await), ["+cat Stabsraum", "+ch Hangar"]);
    }

    #[tokio::test]
    async fn a_new_member_is_told_of_later_changes_like_everyone() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let stab = channel_with(&mut w.o, &w.text.category_id.clone(), ChannelKind::Text, "Stabsraum", only_users(&[])).await;
        // Registers after the channel was hidden: not in its snapshot.
        let code = invite(&run).await;
        let (mut n, ch) = hello(&run).await;
        let (n_id, snap) = match n.register(&ch, &code, None, "Neu").await {
            ServerMsg::Welcome { user_id, snapshot } => (user_id, snapshot),
            other => panic!("{other:?}"),
        };
        assert_eq!(names(&snap), ["Brücke", "Einsatz", "Hangar", "Log"]);
        // The very next change of the tree reaches it: an open channel is hidden ...
        set_access(&mut w.o, of_channel(&w.text.id), only_users(&[])).await;
        assert_eq!(tree(&heard(&mut n).await), [format!("-ch {}", w.text.id)]);
        // ... and a hidden one is opened for it by name.
        set_access(&mut w.o, of_channel(&stab.id), only_users(&[&n_id])).await;
        assert_eq!(tree(&heard(&mut n).await), ["+ch Stabsraum"]);
        // It leaves: its entry leaves the list.
        assert!(is_ok(&answer(&mut n, ClientMsg::Leave).await));
        match answer(&mut w.o, ClientMsg::GetAccess { target: of_channel(&stab.id) }).await {
            ServerMsg::Access { access, .. } => assert_eq!(access, only_users(&[])),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn commanders_form_a_circle_only_where_they_see_each_other() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        let lage = channel_with(&mut w.o, &w.text.category_id.clone(), ChannelKind::Voice, "Lagezentrum", only_users(&[&a_id])).await;
        joined(voice_join(&mut a, &lage.id).await);
        joined(voice_join(&mut b, &w.v1.id).await);
        joined(voice_join(&mut w.o, &w.v2.id).await);
        for c in [&mut a, &mut b, &mut w.o] {
            settle(c).await;
        }
        // The owner (sees everything) and B (does not see A's channel) and A, all commanders of one category.
        for id in [&a_id, &b_id, &w.oid] {
            let r = answer(&mut w.o, ClientMsg::VoiceCommander { user_id: id.clone(), on: true }).await;
            assert!(is_ok(&r), "{r:?}");
        }
        let circle = |msgs: &[ServerMsg]| {
            let mut v: Vec<String> = Vec::new();
            for m in msgs {
                match m {
                    ServerMsg::VoiceTarget { slot: 9, members, .. } => v.extend(members.iter().map(|m| m.user_id.clone())),
                    ServerMsg::VoiceTargetPeer { slot: 9, member, on: true } => v.push(member.user_id.clone()),
                    _ => {}
                }
            }
            v.sort();
            v.dedup();
            v
        };
        let (a_heard, b_heard) = (heard(&mut a).await, heard(&mut b).await);
        assert_eq!(circle(&a_heard), vec![w.oid.clone()], "A reaches the owner, not B");
        assert_eq!(circle(&b_heard), vec![w.oid.clone()], "B reaches the owner, not A");
        let text = serde_json::to_string(&b_heard).unwrap();
        assert!(!text.contains(&lage.id) && !text.contains(&a_id), "B learned nothing of A or its channel: {text}");
        // B is let in: the circle closes.
        set_access(&mut w.o, of_channel(&lage.id), only_users(&[&a_id, &b_id])).await;
        assert_eq!(circle(&heard(&mut b).await), vec![a_id.clone()]);
        assert_eq!(circle(&heard(&mut a).await), vec![b_id.clone()]);
    }

    // ---------------------------------------------------------- interests

    /// A role members may give themselves: rank 0, no right of its own.
    async fn interest_role(o: &mut TestClient, name: &str) -> String {
        let r = answer(o, ClientMsg::CreateRole { name: name.into(), perms: 0, rank: 0 }).await;
        assert!(is_ok(&r), "{r:?}");
        let id = match until(o, |m| matches!(m, ServerMsg::RoleUpserted { role } if role.name == name)).await {
            ServerMsg::RoleUpserted { role } => role.id,
            other => panic!("{other:?}"),
        };
        let r = answer(o, ClientMsg::SetRoleSelfAssign { id: id.clone(), on: true }).await;
        assert!(is_ok(&r), "{r:?}");
        id
    }

    fn one_question(answers: &[(&str, &str)]) -> Vec<QuestionDraft> {
        vec![QuestionDraft {
            id: None,
            title: "Was spielst du?".into(),
            hint: String::new(),
            multi: false,
            at_join: true,
            required: false,
            answers: answers.iter().map(|(title, role)| AnswerDraft { id: None, title: (*title).into(), hint: String::new(), roles: vec![(*role).into()] }).collect(),
        }]
    }

    /// `GetQuestions`: the revision, the questions and my choice.
    async fn get_questions(c: &mut TestClient) -> (u64, Vec<Question>, Vec<Id>) {
        match answer(c, ClientMsg::GetQuestions).await {
            ServerMsg::Questions { rev, questions, chosen, .. } => (rev, questions, chosen),
            other => panic!("{other:?}"),
        }
    }

    /// The roles beside the built-in member role that the last
    /// `MemberUpserted` of `user` in `msgs` shows.
    fn roles_in(msgs: &[ServerMsg], user: &str) -> Option<Vec<String>> {
        msgs.iter().rev().find_map(|m| match m {
            ServerMsg::MemberUpserted { member } if member.user_id == user => Some(member.roles.iter().filter(|r| *r != ROLE_MEMBER).cloned().collect()),
            _ => None,
        })
    }

    fn sorted(mut v: Vec<String>) -> Vec<String> {
        v.sort();
        v
    }

    #[tokio::test]
    async fn an_answer_opens_its_category_and_the_next_one_closes_it() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let (mut a, a_id) = w.m.pop().unwrap();
        let warcrafter = interest_role(&mut w.o, "Warcrafter").await;
        let citizen = interest_role(&mut w.o, "Citizen").await;
        // Two categories, each for the holders of one role.
        let wow = category_named(&mut w.o, "World of Warcraft").await;
        set_access(&mut w.o, of_category(&wow.id), only_roles(&[&warcrafter])).await;
        let sc = category_named(&mut w.o, "Star Citizen").await;
        set_access(&mut w.o, of_category(&sc.id), only_roles(&[&citizen])).await;
        let raid = channel_with(&mut w.o, &wow.id, ChannelKind::Voice, "Raid", Access::Inherit).await;
        let gilde = channel_with(&mut w.o, &wow.id, ChannelKind::Text, "Gilde", Access::Inherit).await;
        let funk = channel_with(&mut w.o, &sc.id, ChannelKind::Voice, "Funk", Access::Inherit).await;
        let org = channel_with(&mut w.o, &sc.id, ChannelKind::Text, "Org", Access::Inherit).await;
        settle(&mut a).await;
        settle(&mut w.o).await;
        // Who manages the questions sees what a role opens.
        match answer(&mut w.o, ClientMsg::RoleOpens { id: citizen.clone() }).await {
            ServerMsg::RoleOpens { categories, channels, more, .. } => assert_eq!((categories, channels, more), (vec![sc.id.clone()], vec![], false)),
            other => panic!("{other:?}"),
        }
        // The question, made from revision 0; once more from 0 is stale.
        let draft = one_question(&[("World of Warcraft", &warcrafter), ("Star Citizen", &citizen)]);
        assert!(is_ok(&answer(&mut w.o, ClientMsg::SetQuestions { rev: 0, questions: draft.clone() }).await));
        assert_eq!(code(&answer(&mut w.o, ClientMsg::SetQuestions { rev: 0, questions: draft }).await), ERR_STALE);
        let a_heard = heard(&mut a).await;
        assert!(a_heard.contains(&ServerMsg::OnboardingChanged { info: OnboardingInfo { questions_rev: 1, has_questions: true, rules_version: None, start_channel: Some(w.text.id.clone()) } }), "{a_heard:?}");
        let (rev, questions, chosen) = get_questions(&mut a).await;
        assert_eq!((rev, questions.len(), chosen.len()), (1, 1, 0));
        let (wow_answer, sc_answer) = (questions[0].answers[0].id.clone(), questions[0].answers[1].id.clone());
        settle(&mut w.o).await;

        // "World of Warcraft": its category and its channels appear, nothing else.
        assert!(is_ok(&answer(&mut a, ClientMsg::SetAnswers { answers: vec![wow_answer.clone()] }).await));
        let got = heard(&mut a).await;
        assert_eq!(roles_in(&got, &a_id).unwrap(), vec![warcrafter.clone()]);
        assert_eq!(sorted(tree(&got)), ["+cat World of Warcraft", "+ch Gilde", "+ch Raid"]);
        assert_eq!(get_questions(&mut a).await.2, vec![wow_answer.clone()]);
        // The other answer: the first category goes, the second comes.
        assert!(is_ok(&answer(&mut a, ClientMsg::SetAnswers { answers: vec![sc_answer.clone()] }).await));
        let got = heard(&mut a).await;
        assert_eq!(roles_in(&got, &a_id).unwrap(), vec![citizen.clone()]);
        assert_eq!(sorted(tree(&got)), sorted(vec![format!("-ch {}", raid.id), format!("-ch {}", gilde.id), format!("-cat {}", wow.id), "+cat Star Citizen".into(), "+ch Funk".into(), "+ch Org".into()]));
        // The editor gives the chosen answer one more role: who chose it gets
        // the role at once, and everyone hears of the new revision.
        let mut draft = one_question(&[("World of Warcraft", &warcrafter), ("Star Citizen", &citizen)]);
        draft[0].id = Some(questions[0].id.clone());
        draft[0].answers[0].id = Some(wow_answer.clone());
        draft[0].answers[1].id = Some(sc_answer.clone());
        draft[0].answers[1].roles.push(warcrafter.clone());
        assert!(is_ok(&answer(&mut w.o, ClientMsg::SetQuestions { rev: 1, questions: draft }).await));
        let got = heard(&mut a).await;
        assert_eq!(sorted(roles_in(&got, &a_id).unwrap()), sorted(vec![warcrafter.clone(), citizen.clone()]));
        assert!(got.contains(&ServerMsg::OnboardingChanged { info: OnboardingInfo { questions_rev: 2, has_questions: true, rules_version: None, start_channel: Some(w.text.id.clone()) } }), "{got:?}");
        // (Star Citizen moves down one place for A: positions count per viewer.)
        assert_eq!(sorted(tree(&got)), ["+cat Star Citizen", "+cat World of Warcraft", "+ch Gilde", "+ch Raid"]);
        // Standing in a voice channel of a category it deselects: out of voice first.
        joined(voice_join(&mut a, &raid.id).await);
        settle(&mut a).await;
        assert!(is_ok(&answer(&mut a, ClientMsg::SetAnswers { answers: vec![] }).await));
        let got = tree(&heard(&mut a).await);
        assert_eq!(got[..2], ["ended no-access".to_string(), format!("voice {a_id} -")]);
        let gone: Vec<String> = [&raid.id, &gilde.id, &funk.id, &org.id].iter().map(|id| format!("-ch {id}")).chain([&wow.id, &sc.id].iter().map(|id| format!("-cat {id}"))).collect();
        assert_eq!(sorted(got[2..].to_vec()), sorted(gone));
        // A role whose mark was taken away is given by no answer.
        assert!(is_ok(&answer(&mut w.o, ClientMsg::SetRoleSelfAssign { id: warcrafter.clone(), on: false }).await));
        settle(&mut a).await;
        assert!(is_ok(&answer(&mut a, ClientMsg::SetAnswers { answers: vec![wow_answer.clone()] }).await));
        let got = heard(&mut a).await;
        assert!(tree(&got).is_empty(), "{got:?}");
        assert!(!roles_in(&got, &a_id).unwrap().contains(&warcrafter));
        // Without the right: forbidden, whatever is named.
        for msg in [
            ClientMsg::SetQuestions { rev: 2, questions: vec![] },
            ClientMsg::SetRoleSelfAssign { id: citizen.clone(), on: false },
            ClientMsg::RoleOpens { id: citizen.clone() },
        ] {
            let shown = format!("{msg:?}");
            assert_eq!(code(&answer(&mut a, msg).await), ERR_FORBIDDEN, "{shown}");
        }
        // Malformed ids are refused before the store.
        assert_eq!(code(&answer(&mut a, ClientMsg::DropSelfRole { role_id: String::new() }).await), ERR_INVALID);
        assert_eq!(code(&answer(&mut a, ClientMsg::SetAnswers { answers: vec!["x".repeat(200)] }).await), ERR_INVALID);
    }

    #[tokio::test]
    async fn a_role_no_answer_names_is_dropped_by_its_holder() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let (mut a, a_id) = w.m.pop().unwrap();
        let extra = interest_role(&mut w.o, "Extra").await;
        give_roles(&mut w.o, &a_id, &[&extra]).await;
        settle(&mut a).await;
        assert!(is_ok(&answer(&mut a, ClientMsg::DropSelfRole { role_id: extra.clone() }).await));
        let got = heard(&mut a).await;
        assert_eq!(roles_in(&got, &a_id).unwrap(), Vec::<String>::new());
        // Everyone else hears it too.
        assert_eq!(roles_in(&heard(&mut w.o).await, &a_id).unwrap(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn the_eleventh_change_of_interests_in_a_minute_is_refused() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let (mut a, _) = w.m.pop().unwrap();
        for i in 0..10 {
            let r = answer(&mut a, ClientMsg::SetAnswers { answers: vec![] }).await;
            assert!(is_ok(&r), "{i}: {r:?}");
        }
        // Dropping a role counts the same.
        assert_eq!(code(&answer(&mut a, ClientMsg::DropSelfRole { role_id: "r".into() }).await), ERR_LIMIT);
        assert_eq!(code(&answer(&mut a, ClientMsg::SetAnswers { answers: vec![] }).await), ERR_LIMIT);
    }

    #[test]
    fn the_answer_bucket_refills_one_per_six_seconds() {
        let t0 = Instant::now();
        let mut b = AnswerBucket::new(t0);
        assert!((0..10).all(|_| b.take(t0)));
        assert!(!b.take(t0));
        assert!(!b.take(t0 + Duration::from_secs(5)));
        assert!(b.take(t0 + Duration::from_secs(6)));
        let later = t0 + Duration::from_secs(3600);
        assert!((0..10).all(|_| b.take(later)));
        assert!(!b.take(later));
    }

    // ---------------------------------------------------------- admission

    /// Registers a newcomer with a fresh invite: its client, its id and the
    /// snapshot of its `Welcome`.
    async fn newcomer(run: &Running, name: &str) -> (TestClient, String, Snapshot) {
        let code = invite(run).await;
        let (mut c, ch) = hello(run).await;
        match c.register(&ch, &code, None, name).await {
            ServerMsg::Welcome { user_id, snapshot } => (c, user_id, snapshot),
            other => panic!("expected Welcome, got {other:?}"),
        }
    }

    /// The next `Snapshot` that arrives.
    async fn next_snapshot(c: &mut TestClient) -> Snapshot {
        match until(c, |m| matches!(m, ServerMsg::Snapshot { .. })).await {
            ServerMsg::Snapshot { snapshot } => snapshot,
            other => panic!("{other:?}"),
        }
    }

    fn me_in(s: &Snapshot) -> &Member {
        s.members.iter().find(|m| m.user_id == s.me).expect("me in the snapshot")
    }

    /// Whether `msgs` hold a `MemberUpserted` of `user` with `pending`.
    fn heard_pending(msgs: &[ServerMsg], user: &str, pending: bool) -> bool {
        msgs.iter().any(|m| matches!(m, ServerMsg::MemberUpserted { member } if member.user_id == user && member.pending == pending))
    }

    async fn publish_rules(o: &mut TestClient, text: &str) {
        let r = answer(o, ClientMsg::PublishRules { text: text.into(), ask: RulesAsk::NewMembers }).await;
        assert!(is_ok(&r), "{r:?}");
    }

    #[test]
    fn a_waiting_member_may_send_only_what_gets_it_in() {
        use super::allowed_while_pending as ok;
        for msg in [
            ClientMsg::Ping,
            ClientMsg::SetName { name: "N".into() },
            ClientMsg::Leave,
            ClientMsg::ClaimOwner { code: "c".into() },
            ClientMsg::GetRules,
            ClientMsg::AcceptRules { version: 1 },
            ClientMsg::GetQuestions,
            ClientMsg::SetAnswers { answers: vec![] },
        ] {
            assert!(ok(&msg), "{msg:?}");
        }
        for msg in [
            ClientMsg::ListInvites,
            ClientMsg::SetWhisperBlock { user_id: "u".into(), on: true },
            ClientMsg::MsgHistory { channel_id: "c".into(), before: None, limit: 5 },
            ClientMsg::DropSelfRole { role_id: "r".into() },
            ClientMsg::GetOnboarding,
            ClientMsg::PublishRules { text: "R".into(), ask: RulesAsk::NewMembers },
            ClientMsg::GetConsents { user_id: "u".into() },
            ClientMsg::VoiceLeave,
        ] {
            assert!(!ok(&msg), "{msg:?}");
        }
    }

    #[tokio::test]
    async fn a_waiting_member_sees_nothing_but_the_admission() {
        let (run, _d) = spawn_cfg(|c| c.gif_key = Some("gif-key".into())).await;
        let mut w = world(&run, &["A"]).await;
        let (mut a, a_id) = w.m.pop().unwrap();
        let pilot = interest_role(&mut w.o, "Pilot").await;
        assert!(is_ok(&answer(&mut w.o, ClientMsg::SetQuestions { rev: 0, questions: one_question(&[("Fliegen", &pilot)]) }).await));
        publish_rules(&mut w.o, "Sei freundlich.").await;
        settle(&mut w.o).await;
        settle(&mut a).await;

        // The Welcome: the server, itself, the admission. Nothing else.
        let (mut n, nid, snap) = newcomer(&run, "Neu").await;
        assert!(snap.categories.is_empty() && snap.channels.is_empty() && snap.roles.is_empty(), "{snap:?}");
        assert!(snap.voice.is_empty() && snap.whisper_blocks.is_empty() && snap.text_heads.is_empty() && snap.mentions.is_empty(), "{snap:?}");
        assert_eq!(snap.members.iter().map(|m| m.user_id.clone()).collect::<Vec<_>>(), vec![nid.clone()]);
        assert!(me_in(&snap).pending);
        assert_eq!(snap.gif_key, None, "the operator's key is for who is let in");
        assert_eq!(snap.onboarding.rules_version, Some(1));
        // The others see who waits.
        assert!(heard_pending(&heard(&mut w.o).await, &nid, true));
        settle(&mut a).await;

        // While it waits, the server goes on: it hears nothing of it.
        let (mut b, _b_id) = member(&run, "B").await;
        assert!(is_ok(&answer(&mut b, ClientMsg::SetName { name: "Bea".into() }).await));
        drop(b);
        let _ = role_named(&mut w.o, "Staffel", 0).await;
        say(&mut a, &w.text.id, 1, "hallo").await;
        joined(voice_join(&mut a, &w.v1.id).await);
        settle(&mut w.o).await;
        let got = heard(&mut n).await;
        assert!(got.is_empty(), "the waiting member heard: {got:?}");

        // Everything outside the admission is refused.
        let sign = n.sign.clone();
        for msg in [
            ClientMsg::MsgSend { channel_id: w.text.id.clone(), nonce: nonce(9), text: "x".into(), reply_to: None, files: vec![], gif: None },
            ClientMsg::MsgHistory { channel_id: w.text.id.clone(), before: None, limit: 5 },
            ClientMsg::MsgSearch { query: "hallo".into(), channel_id: None },
            ClientMsg::FileBegin { channel_id: w.text.id.clone(), name: "a.txt".into(), size: 3 },
            ClientMsg::FileGet { channel_id: w.text.id.clone(), file_id: "f".into() },
            join_msg(&w.v1.id, new_sid(), &sign),
            ClientMsg::SetWhisperBlock { user_id: a_id.clone(), on: true },
            ClientMsg::ListInvites,
            ClientMsg::DropSelfRole { role_id: pilot.clone() },
            ClientMsg::GetOnboarding,
        ] {
            let shown = format!("{msg:.60?}");
            assert_eq!(code(&answer(&mut n, msg).await), ERR_PENDING, "{shown}");
        }

        // A role given by hand changes nothing: it hears only itself.
        let boss = role_named(&mut w.o, "Boss", perm::MANAGE_CHANNELS | perm::MANAGE_INVITES).await;
        give_roles(&mut w.o, &nid, &[&boss]).await;
        let got = heard(&mut n).await;
        assert!(got.iter().all(|m| matches!(m, ServerMsg::MemberUpserted { member } if member.user_id == nid)), "{got:?}");
        assert_eq!(code(&answer(&mut n, ClientMsg::ListInvites).await), ERR_PENDING);

        // Its interests first: it still waits for the rules.
        let (_, questions, _) = get_questions(&mut n).await;
        assert!(is_ok(&answer(&mut n, ClientMsg::SetAnswers { answers: vec![questions[0].answers[0].id.clone()] }).await));
        let got = heard(&mut n).await;
        assert!(roles_in(&got, &nid).unwrap().contains(&pilot), "{got:?}");
        assert!(heard_pending(&got, &nid, true));
        match answer(&mut n, ClientMsg::GetRules).await {
            ServerMsg::Rules { rules: Some(r), mine, .. } => assert_eq!((r.version, r.text.as_str(), mine.len()), (1, "Sei freundlich.", 0)),
            other => panic!("{other:?}"),
        }
        settle(&mut w.o).await;
        settle(&mut a).await;
        assert_eq!(code(&answer(&mut n, ClientMsg::AcceptRules { version: 2 }).await), ERR_STALE);

        // The consent lets it in: the whole snapshot, its roles included.
        assert!(is_ok(&answer(&mut n, ClientMsg::AcceptRules { version: 1 }).await));
        let snap = next_snapshot(&mut n).await;
        assert_eq!(names(&snap), ["Brücke", "Einsatz", "Hangar", "Log"]);
        let me = me_in(&snap);
        assert!(!me.pending && me.roles.contains(&pilot) && me.roles.contains(&boss), "{me:?}");
        for id in [&w.oid, &a_id, &nid] {
            assert!(snap.members.iter().any(|m| &m.user_id == id), "{id} missing");
        }
        assert!(snap.roles.iter().any(|r| r.id == pilot) && snap.roles.iter().any(|r| r.id == boss));
        assert!(snap.voice.iter().any(|v| v.user_id == a_id && v.channel_id == w.v1.id), "{:?}", snap.voice);
        assert_eq!(snap.gif_key.as_deref(), Some("gif-key"));
        assert!(snap.text_heads.iter().any(|h| h.channel_id == w.text.id));
        assert!(heard_pending(&heard(&mut w.o).await, &nid, false));
        assert!(heard_pending(&heard(&mut a).await, &nid, false));
        settle(&mut n).await;

        // From now on it hears what everyone hears.
        assert!(is_ok(&answer(&mut w.o, ClientMsg::SetServerName { name: "Basis".into() }).await));
        say(&mut a, &w.text.id, 2, "willkommen").await;
        let got = heard(&mut n).await;
        assert!(got.contains(&ServerMsg::ServerRenamed { name: "Basis".into() }), "{got:?}");
        assert!(got.iter().any(|m| matches!(m, ServerMsg::MsgPosted { .. })), "{got:?}");
        assert!(matches!(answer(&mut n, ClientMsg::ListInvites).await, ServerMsg::Invites { .. }));
    }

    #[tokio::test]
    async fn an_owner_never_waits() {
        let (run, _d) = spawn(None).await;
        // The first member of a fresh server: there are no rules yet.
        let (mut first, first_id, snap) = newcomer(&run, "Erste").await;
        assert!(!me_in(&snap).pending);
        let code = run.new_owner_code().await.unwrap();
        assert!(is_ok(&answer(&mut first, ClientMsg::ClaimOwner { code }).await));
        publish_rules(&mut first, "Regel eins.").await;
        settle(&mut first).await;
        // A waiting member that is made owner by the code is let in.
        let (mut n, nid, snap) = newcomer(&run, "Zweite").await;
        assert!(me_in(&snap).pending);
        let code = run.new_owner_code().await.unwrap();
        assert!(is_ok(&answer(&mut n, ClientMsg::ClaimOwner { code }).await));
        let snap = next_snapshot(&mut n).await;
        let me = me_in(&snap);
        assert!(!me.pending && me.roles.iter().any(|r| r == ROLE_OWNER), "{me:?}");
        assert!(snap.members.iter().any(|m| m.user_id == first_id));
        assert!(heard_pending(&heard(&mut first).await, &nid, false));
        assert!(matches!(answer(&mut n, ClientMsg::ListInvites).await, ServerMsg::Invites { .. }));
        // So is one the owner hands its role to.
        let (mut t, tid, _) = newcomer(&run, "Dritte").await;
        settle(&mut first).await;
        settle(&mut n).await;
        assert!(is_ok(&answer(&mut first, ClientMsg::TransferOwner { user_id: tid.clone() }).await));
        let snap = next_snapshot(&mut t).await;
        assert!(!me_in(&snap).pending && me_in(&snap).roles.iter().any(|r| r == ROLE_OWNER));
        assert!(heard_pending(&heard(&mut n).await, &tid, false));
    }

    #[tokio::test]
    async fn the_clean_up_removes_a_member_that_waited_too_long() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let (mut a, _) = w.m.pop().unwrap();
        publish_rules(&mut w.o, "Regel.").await;
        settle(&mut w.o).await;
        settle(&mut a).await;
        let (mut n, nid, _) = newcomer(&run, "Neu").await;
        settle(&mut w.o).await;
        settle(&mut a).await;
        // Six days: not yet.
        run.onboarding_sweep(crate::unix_now() + 6 * 86400).await;
        assert!(heard(&mut n).await.is_empty());
        // Eight: removed like a kick.
        run.onboarding_sweep(crate::unix_now() + 8 * 86400).await;
        assert_eq!(code(&n.next().await), ERR_KICKED);
        n.expect_closed().await;
        assert!(matches!(until(&mut w.o, |m| matches!(m, ServerMsg::MemberLeft { .. })).await, ServerMsg::MemberLeft { user_id } if user_id == nid));
        // Who was let in stays.
        assert_eq!(answer(&mut a, ClientMsg::Ping).await, ServerMsg::Pong { req: a.req });
        let audit = match answer(&mut w.o, ClientMsg::ListAudit).await {
            ServerMsg::Audit { entries, .. } => entries,
            other => panic!("{other:?}"),
        };
        assert!(audit.iter().any(|e| e.action == "pending-removed"));
    }

    #[tokio::test]
    async fn switching_the_rules_off_lets_in_who_waited_for_them() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let (mut a, _) = w.m.pop().unwrap();
        publish_rules(&mut w.o, "Regel.").await;
        settle(&mut w.o).await;
        settle(&mut a).await;
        let (mut n, nid, _) = newcomer(&run, "Neu").await;
        settle(&mut w.o).await;
        settle(&mut a).await;
        // A new version reaches the waiting member too, by itself.
        publish_rules(&mut w.o, "Regel, neu.").await;
        let got = heard(&mut n).await;
        assert!(matches!(got.as_slice(), [ServerMsg::OnboardingChanged { info }] if info.rules_version == Some(2) && info.start_channel.is_none()), "{got:?}");
        assert!(heard(&mut a).await.iter().any(|m| matches!(m, ServerMsg::OnboardingChanged { info } if info.rules_version == Some(2))));
        // Off: who lacked only the consent is let in.
        assert!(is_ok(&answer(&mut w.o, ClientMsg::RetireRules).await));
        let snap = next_snapshot(&mut n).await;
        assert!(!me_in(&snap).pending && snap.onboarding.rules_version.is_none());
        assert!(!snap.channels.is_empty());
        assert!(heard_pending(&heard(&mut w.o).await, &nid, false));
        // What happens after the admission comes after the snapshot.
        let (_late, late_id) = member(&run, "Spät").await;
        let got = heard(&mut n).await;
        assert!(got.iter().any(|m| matches!(m, ServerMsg::MemberUpserted { member } if member.user_id == late_id && member.online)), "{got:?}");
        // Off already: nothing to do, and no error.
        assert!(is_ok(&answer(&mut w.o, ClientMsg::RetireRules).await));
    }

    /// `msgs` as their tags, for an order check.
    fn kinds(msgs: &[ServerMsg]) -> Vec<String> {
        msgs.iter().map(|m| serde_json::to_value(m).unwrap()["t"].as_str().unwrap().to_string()).collect()
    }

    #[tokio::test]
    async fn existing_members_consent_again_by_the_deadline() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (mut b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        // A has a role given by hand and an answer of its own.
        let pilot = interest_role(&mut w.o, "Pilot").await;
        assert!(is_ok(&answer(&mut w.o, ClientMsg::SetQuestions { rev: 0, questions: one_question(&[("Fliegen", &pilot)]) }).await));
        let staffel = role_named(&mut w.o, "Staffel", 0).await;
        give_roles(&mut w.o, &a_id, &[&staffel]).await;
        let (_, questions, _) = get_questions(&mut a).await;
        let fliegen = questions[0].answers[0].id.clone();
        assert!(is_ok(&answer(&mut a, ClientMsg::SetAnswers { answers: vec![fliegen.clone()] }).await));
        joined(voice_join(&mut a, &w.v1.id).await);
        joined(voice_join(&mut b, &w.v1.id).await);
        for c in [&mut w.o, &mut a, &mut b] {
            settle(c).await;
        }

        // Everyone is asked, with 14 days.
        let start = crate::unix_now();
        let r = answer(&mut w.o, ClientMsg::PublishRules { text: "Neue Regeln.".into(), ask: RulesAsk::Everyone { days: 14 } }).await;
        assert!(is_ok(&r), "{r:?}");
        for c in [&mut a, &mut b] {
            let got = heard(c).await;
            let due = got.iter().find_map(|m| match m {
                ServerMsg::ConsentDue { version: 1, due_at } => *due_at,
                _ => None,
            });
            let due = due.unwrap_or_else(|| panic!("no deadline in {got:?}"));
            assert!((due - start - 14 * 86400).abs() <= 2, "{due}");
            // The admission state first: its new version would clear the deadline.
            assert_eq!(kinds(&got), ["onboarding_changed", "consent_due"]);
        }
        // The owner who published it is asked nothing.
        assert!(!heard(&mut w.o).await.iter().any(|m| matches!(m, ServerMsg::ConsentDue { .. })));
        // B consents in time: nothing is due for it any more.
        assert!(is_ok(&answer(&mut b, ClientMsg::AcceptRules { version: 1 }).await));
        assert_eq!(heard(&mut b).await, [ServerMsg::ConsentDue { version: 1, due_at: None }]);
        settle(&mut a).await;
        settle(&mut w.o).await;

        // Thirteen days: everything as it was.
        run.rules_clock(start + 13 * 86400).await;
        assert!(heard(&mut a).await.is_empty());
        // Fifteen: A leaves voice for the rules, then loses the tree and the members.
        run.rules_clock(start + 15 * 86400).await;
        let got = heard(&mut a).await;
        assert_eq!(got.first(), Some(&ServerMsg::VoiceEnded { reason: "rules".into() }), "{got:?}");
        assert!(!got.iter().any(|m| matches!(m, ServerMsg::VoiceEnded { reason } if reason == "no-access")), "{got:?}");
        assert!(!got.iter().any(|m| matches!(m, ServerMsg::ChannelDeleted { .. } | ServerMsg::CategoryDeleted { .. })), "{got:?}");
        let snap = got
            .iter()
            .find_map(|m| match m {
                ServerMsg::Snapshot { snapshot } => Some(snapshot.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no snapshot in {got:?}"));
        assert!(snap.channels.is_empty() && snap.categories.is_empty() && snap.roles.is_empty() && snap.voice.is_empty(), "{snap:?}");
        assert_eq!(snap.members.iter().map(|m| m.user_id.clone()).collect::<Vec<_>>(), vec![a_id.clone()]);
        assert!(me_in(&snap).pending && snap.consent_due.is_none());
        // B: its peer left, A waits. Nothing else happens to B.
        let got = heard(&mut b).await;
        assert!(got.contains(&ServerMsg::VoicePeerLeft { user_id: a_id.clone() }), "{got:?}");
        assert!(heard_pending(&got, &a_id, true), "{got:?}");
        assert!(!got.iter().any(|m| matches!(m, ServerMsg::Snapshot { .. } | ServerMsg::VoiceEnded { .. } | ServerMsg::ChannelDeleted { .. })), "{got:?}");
        assert!(heard_pending(&heard(&mut w.o).await, &a_id, true));
        // A hears nothing about the others any more.
        assert!(is_ok(&answer(&mut w.o, ClientMsg::SetServerName { name: "Basis".into() }).await));
        say(&mut b, &w.text.id, 1, "hallo").await;
        let (_late, _) = member(&run, "Spät").await;
        settle(&mut w.o).await;
        let got = heard(&mut a).await;
        assert!(got.is_empty(), "the waiting member heard: {got:?}");
        assert_eq!(code(&answer(&mut a, ClientMsg::ListInvites).await), ERR_PENDING);
        settle(&mut b).await;
        // The clock again: done once.
        run.rules_clock(start + 16 * 86400).await;
        assert!(heard(&mut a).await.is_empty() && heard(&mut b).await.is_empty());

        // Its consent lets it in again, with its roles and answers.
        assert!(is_ok(&answer(&mut a, ClientMsg::AcceptRules { version: 1 }).await));
        let snap = next_snapshot(&mut a).await;
        assert_eq!(names(&snap), ["Brücke", "Einsatz", "Hangar", "Log"]);
        let me = me_in(&snap);
        assert!(!me.pending && me.roles.contains(&staffel) && me.roles.contains(&pilot), "{me:?}");
        assert!(snap.members.iter().any(|m| m.user_id == b_id) && snap.consent_due.is_none());
        let (_, _, chosen) = get_questions(&mut a).await;
        assert_eq!(chosen, [fliegen]);
        let (history, _) = page(&mut a, &w.text.id, None, 5).await;
        assert_eq!(history.iter().map(|m| m.text.as_deref()).collect::<Vec<_>>(), [Some("hallo")]);
        assert!(heard_pending(&heard(&mut b).await, &a_id, false));
    }

    #[tokio::test]
    async fn asking_everyone_at_once_takes_effect_at_the_publication() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let (mut a, a_id) = w.m.pop().unwrap();
        joined(voice_join(&mut a, &w.v1.id).await);
        settle(&mut a).await;
        settle(&mut w.o).await;
        assert!(is_ok(&answer(&mut w.o, ClientMsg::PublishRules { text: "Sofort.".into(), ask: RulesAsk::Everyone { days: 0 } }).await));
        let got = heard(&mut a).await;
        assert!(got.contains(&ServerMsg::VoiceEnded { reason: "rules".into() }), "{got:?}");
        let ended = got.iter().position(|m| matches!(m, ServerMsg::VoiceEnded { .. })).unwrap();
        let snap = got.iter().position(|m| matches!(m, ServerMsg::Snapshot { .. })).expect("a snapshot");
        assert!(ended < snap, "{got:?}");
        // No deadline that is over already.
        assert!(!got.iter().any(|m| matches!(m, ServerMsg::ConsentDue { .. })), "{got:?}");
        match &got[snap] {
            ServerMsg::Snapshot { snapshot } => assert!(me_in(snapshot).pending && snapshot.channels.is_empty()),
            _ => unreachable!(),
        }
        assert!(heard_pending(&heard(&mut w.o).await, &a_id, true));
        assert!(is_ok(&answer(&mut a, ClientMsg::AcceptRules { version: 1 }).await));
        assert!(!me_in(&next_snapshot(&mut a).await).pending);
    }

    #[tokio::test]
    async fn an_owner_that_hands_its_role_over_after_the_deadline_waits_from_the_next_tick() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let (mut a, a_id) = w.m.pop().unwrap();
        // The owner asks everyone, then makes A the owner: A never consents.
        let start = crate::unix_now();
        assert!(is_ok(&answer(&mut w.o, ClientMsg::PublishRules { text: "Neu.".into(), ask: RulesAsk::Everyone { days: 14 } }).await));
        assert!(is_ok(&answer(&mut w.o, ClientMsg::TransferOwner { user_id: a_id.clone() }).await));
        joined(voice_join(&mut a, &w.v1.id).await);
        for c in [&mut w.o, &mut a] {
            settle(c).await;
        }
        // The deadline passes: an owner never waits.
        run.rules_clock(start + 15 * 86400).await;
        assert!(heard(&mut a).await.is_empty());
        // A hands the role back: from the next tick on it waits like the others.
        assert!(is_ok(&answer(&mut a, ClientMsg::TransferOwner { user_id: w.oid.clone() }).await));
        for c in [&mut w.o, &mut a] {
            settle(c).await;
        }
        run.rules_clock(start + 15 * 86400 + 60).await;
        let got = heard(&mut a).await;
        assert_eq!(got.first(), Some(&ServerMsg::VoiceEnded { reason: "rules".into() }), "{got:?}");
        let snap = got
            .iter()
            .find_map(|m| match m {
                ServerMsg::Snapshot { snapshot } => Some(snapshot.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no snapshot in {got:?}"));
        assert!(me_in(&snap).pending && snap.channels.is_empty() && snap.consent_due.is_none(), "{snap:?}");
        assert!(heard_pending(&heard(&mut w.o).await, &a_id, true));
        // Another tick: nothing.
        run.rules_clock(start + 16 * 86400).await;
        assert!(heard(&mut a).await.is_empty() && heard(&mut w.o).await.is_empty());
        assert!(is_ok(&answer(&mut a, ClientMsg::AcceptRules { version: 1 }).await));
        assert!(!me_in(&next_snapshot(&mut a).await).pending);
    }

    #[tokio::test]
    async fn rules_for_new_members_ask_no_member() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let (mut a, _) = w.m.pop().unwrap();
        publish_rules(&mut w.o, "Nur neu.").await;
        let got = heard(&mut a).await;
        assert_eq!(kinds(&got), ["onboarding_changed"]);
        run.rules_clock(crate::unix_now() + 100 * 86400).await;
        assert!(heard(&mut a).await.is_empty());
        // Consenting without a deadline: no word about one.
        assert!(is_ok(&answer(&mut a, ClientMsg::AcceptRules { version: 1 }).await));
        assert!(heard(&mut a).await.is_empty());
    }

    #[tokio::test]
    async fn a_required_question_that_goes_lets_in_who_lacked_its_answer() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let pilot = interest_role(&mut w.o, "Pilot").await;
        let mut required = one_question(&[("Fliegen", &pilot)]);
        required[0].required = true;
        assert!(is_ok(&answer(&mut w.o, ClientMsg::SetQuestions { rev: 0, questions: required }).await));
        settle(&mut w.o).await;
        let (mut n, nid, snap) = newcomer(&run, "Neu").await;
        assert!(me_in(&snap).pending);
        settle(&mut w.o).await;
        assert!(is_ok(&answer(&mut w.o, ClientMsg::SetQuestions { rev: 1, questions: vec![] }).await));
        let snap = next_snapshot(&mut n).await;
        assert!(!me_in(&snap).pending && !snap.channels.is_empty());
        assert!(heard_pending(&heard(&mut w.o).await, &nid, false));
    }

    #[tokio::test]
    async fn the_start_channel_is_the_set_one_for_who_sees_it_and_the_first_text_channel_otherwise() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let (b, b_id) = w.m.pop().unwrap();
        let (mut a, a_id) = w.m.pop().unwrap();
        // Without a setting: the first text channel ("Log").
        let sign = b.sign.clone();
        drop(b);
        let (mut b, snap) = snapshot_of(&run, &sign, &b_id).await;
        assert_eq!(snap.onboarding.start_channel, Some(w.text.id.clone()));
        let zweit = channel_with(&mut w.o, &w.text.category_id, ChannelKind::Text, "Zweit", only_users(&[&w.oid, &a_id])).await;
        for c in [&mut w.o, &mut a, &mut b] {
            settle(c).await;
        }
        let start_in = |msgs: &[ServerMsg]| {
            msgs.iter().rev().find_map(|m| match m {
                ServerMsg::OnboardingChanged { info } => Some(info.start_channel.clone()),
                _ => None,
            })
        };
        let set = |start: Option<&str>| ClientMsg::SetOnboarding { welcome: "Willkommen".into(), start_channel: start.map(String::from), pending_days: 7 };
        let configured = |m: ServerMsg| match m {
            ServerMsg::Onboarding { start_channel, .. } => start_channel,
            other => panic!("{other:?}"),
        };
        // Set to the second: who sees it gets it, who does not keeps the first.
        assert!(is_ok(&answer(&mut w.o, set(Some(&zweit.id))).await));
        assert_eq!(start_in(&heard(&mut w.o).await), Some(Some(zweit.id.clone())));
        assert_eq!(start_in(&heard(&mut a).await), Some(Some(zweit.id.clone())));
        let b_heard = heard(&mut b).await;
        assert_eq!(start_in(&b_heard), Some(Some(w.text.id.clone())));
        assert!(!serde_json::to_string(&b_heard).unwrap().contains(&zweit.id));
        assert_eq!(configured(answer(&mut w.o, ClientMsg::GetOnboarding).await), Some(zweit.id.clone()));
        // Back to the default.
        assert!(is_ok(&answer(&mut w.o, set(None)).await));
        assert_eq!(start_in(&heard(&mut a).await), Some(Some(w.text.id.clone())));
        assert_eq!(start_in(&heard(&mut b).await), Some(Some(w.text.id.clone())));
        assert_eq!(configured(answer(&mut w.o, ClientMsg::GetOnboarding).await), None);
        // The set channel is deleted: who had it falls back, after hearing of the deletion.
        assert!(is_ok(&answer(&mut w.o, set(Some(&zweit.id))).await));
        for c in [&mut w.o, &mut a, &mut b] {
            settle(c).await;
        }
        assert!(is_ok(&answer(&mut w.o, ClientMsg::DeleteChannel { id: zweit.id.clone() }).await));
        let got = heard(&mut a).await;
        let deleted = got.iter().position(|m| matches!(m, ServerMsg::ChannelDeleted { id } if *id == zweit.id)).expect("deleted");
        let told = got.iter().position(|m| matches!(m, ServerMsg::OnboardingChanged { .. })).expect("told");
        assert!(deleted < told, "{got:?}");
        assert_eq!(start_in(&got), Some(Some(w.text.id.clone())));
        assert!(heard(&mut b).await.is_empty(), "nothing changed for B");
        // No text channel left: none.
        assert!(is_ok(&answer(&mut w.o, ClientMsg::DeleteChannel { id: w.text.id.clone() }).await));
        assert_eq!(start_in(&heard(&mut b).await), Some(None));
    }

    /// Every way a category, a channel or a voice state leaves the server
    /// goes through `resync` and `tell_voice_state`. Whoever adds another
    /// sender has to come past this test (and past the hub, which refuses
    /// to broadcast them).
    #[test]
    fn the_tree_and_voice_states_leave_through_one_door() {
        let source = include_str!("ws.rs");
        let code = &source[..source.find("#[cfg(test)]\npub(crate) mod tests").expect("the test module")];
        // Lines of code that build one of these messages (comments aside).
        let senders = |needle: &str| -> Vec<&str> { code.lines().map(str::trim).filter(|l| !l.starts_with("//") && l.contains(needle)).collect() };
        for kind in ["CategoryUpserted", "CategoryDeleted", "ChannelUpserted", "ChannelDeleted"] {
            assert!(senders(&format!("ServerMsg::{kind}")).is_empty(), "{kind} is built outside view::shift: {:?}", senders(&format!("ServerMsg::{kind}")));
        }
        let fn_body = |name: &str| -> &str {
            let start = code.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("fn {name}"));
            let end = code[start..].find("\n}\n").expect("end of fn") + start;
            &code[start..end]
        };
        let allowed: usize = ["resync", "tell_voice_state"].iter().map(|f| fn_body(f).matches("ServerMsg::VoiceState {").count()).sum();
        assert_eq!(senders("ServerMsg::VoiceState {").len(), allowed, "a VoiceState is sent outside resync and tell_voice_state");
        assert_eq!(allowed, 4);
        // `view::shift` results are sent in `resync` only.
        assert_eq!(code.matches("view::shift(").count(), 1);
        assert!(fn_body("resync").contains("view::shift("));
        // Text events go to `store::text_readers`, five times: posted,
        // changed, previews, a reaction, reactions a moderator removed.
        assert_eq!(code.matches("store::text_readers(").count(), 5);
        assert_eq!(senders("ServerMsg::MsgPosted {").len() + senders("ServerMsg::MsgChanged {").len(), 3);
        // A reaction is told by the two commands that change one, to those readers.
        let built = |name: &str, kind: &str| fn_body(name).matches(kind).count();
        assert_eq!(senders("ServerMsg::MsgReaction {").len(), 2);
        assert_eq!((built("msg_react", "ServerMsg::MsgReaction {"), built("msg_reaction_remove", "ServerMsg::MsgReaction {")), (1, 1));
        assert_eq!((built("msg_react", "store::text_readers("), built("msg_reaction_remove", "store::text_readers(")), (1, 1));
        // A mention is told by the command that writes one, to the member
        // it is for; a changed count by the three that change one.
        assert_eq!((senders("ServerMsg::Mentioned {").len(), built("msg_send", "ServerMsg::Mentioned {")), (1, 1));
        assert_eq!(senders("ServerMsg::MentionsChanged {").len(), 2);
        assert_eq!((built("msg_change", "ServerMsg::MentionsChanged {"), built("mentions_read", "ServerMsg::MentionsChanged {")), (1, 1));
        // Who sees a channel is told by `Visibility` alone: the answer in
        // `mutate_locked`, the event in `resync` only.
        assert_eq!((senders("ServerMsg::ViewersChanged {").len(), built("resync", "ServerMsg::ViewersChanged {")), (1, 1));
        assert_eq!((code.matches("view::viewer_changes(").count(), built("resync", "view::viewer_changes(")), (1, 1));
        assert_eq!((senders("ServerMsg::Viewers {").len(), built("mutate_locked", "ServerMsg::Viewers {")), (1, 1));
        // The state of the admission names the start channel: told per
        // member by `tell_onboarding`, never broadcast.
        assert_eq!((senders("ServerMsg::OnboardingChanged {").len(), built("onboarding_for", "ServerMsg::OnboardingChanged {")), (1, 1));
        assert!(fn_body("onboarding_for").contains("seen.start_channel("));
        // The whole snapshot is read in one place, for `Welcome`, admission
        // and a member that waits again alike.
        assert_eq!(code.matches("store::snapshot(").count(), 1);
        assert!(fn_body("read_snapshot").contains("store::snapshot("));
        assert_eq!(code.matches("read_snapshot(c,").count(), 3, "Welcome, admission and waiting again");
        // What is still broadcast is for everyone (the hub checks each one again).
        for line in senders(".broadcast(") {
            assert!(
                ["broadcast(&ServerMsg::RoleUpserted", "broadcast(&ServerMsg::RoleDeleted", "broadcast(&ServerMsg::ServerPasswordChanged", "broadcast(e)"].iter().any(|ok| line.contains(ok)),
                "unexpected broadcast: {line}"
            );
        }
    }
}
