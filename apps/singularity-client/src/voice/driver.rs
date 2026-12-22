//! IO around one [`VoiceCore`]: the UDP socket with its address-validation
//! handshake, the fallback to the WebSocket and the way back, and the
//! timers. Embeddable: it owns no WebSocket and spawns no task, so the
//! client `Manager`'s per-server actor and a bare [`crate::conn::Socket`]
//! loop (the load tool) drive it the same way.
//!
//! # Contract
//!
//! 1. [`VoiceDriver::start`] returns the driver and the `VoiceJoin` to send
//!    over the WebSocket (with any request id the caller likes).
//! 2. The caller feeds every `ServerMsg` of that WebSocket to
//!    [`VoiceDriver::on_server`] (the `VoiceJoined` reply included; it is
//!    taken only if it names this session) and every binary WebSocket
//!    message to [`VoiceDriver::on_ws_body`]. Matching the join's reply or
//!    error by request id is the caller's business.
//! 3. The caller polls [`VoiceDriver::next`] in its `select!` loop (it is
//!    cancel-safe) and does what it says: [`DriverOut::Send`] → a control
//!    frame on the WebSocket, [`DriverOut::SendBody`] → a binary WebSocket
//!    message, [`DriverOut::Event`] → show it.
//! 4. After `Event(Left)` (or once [`VoiceDriver::left`] is `Some`) the
//!    session is over: drop the driver. Dropping it at any time ends
//!    everything: the UDP socket closes and the session keys are wiped.
//!
//! Audio never passes through the caller: captured frames come from
//! [`VoiceIo::opus_rx`], played ones go to [`VoiceIo::play_tx`], the wanted
//! bitrate is stored in [`VoiceIo::bitrate`].
//!
//! # Transport
//!
//! After `VoiceJoined` the driver binds `0.0.0.0:0`, resolves the server
//! URL's host (IPv4 preferred; the server binds IPv4 only) with the
//! session's `udp_port`, and sends a `Probe` every 250 ms. A `Cookie` is
//! echoed; `Ready` means the server confirmed this address and sends voice
//! over UDP from then on. Without `Ready` within 2 s the session runs on
//! the fallback: frames go as binary WebSocket bodies, a `Ping` body `[0x05]`
//! tells the server to deliver over the WebSocket (once at the switch and
//! every 5 s while on the fallback), and a probe goes out every 15 s; `Ready`
//! switches back. On UDP a `Ping` datagram goes out after 5 s of send
//! silence (NAT mapping, the server's 12 s consent) and after 1 s of
//! receive silence (so a live path always answers within the 3 s below);
//! 3 s without any datagram from the server switches to the fallback.
//! `Event(Transport)` is emitted when the path is first decided and on
//! every change.

use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use bytes::Bytes;
use singularity_protocol::voice::{encode_body, open_datagram, parse_body, seal_datagram, Body, ReplayWindow, MAX_DATAGRAM_BYTES};
use singularity_protocol::{Channel, ClientMsg, Id, ServerMsg};
use tokio::net::UdpSocket;
use zeroize::Zeroizing;

use super::core::{Out, VoiceCore, INITIAL_BITRATE};
use super::{VoiceEvent, VoiceIo};
use crate::identity::Identity;
use crate::tls::url_host;

/// Probe interval while the path is being decided.
const PROBE_EVERY: Duration = Duration::from_millis(250);
/// No `Ready` this long after the join: fallback.
const DECIDE_AFTER: Duration = Duration::from_secs(2);
/// Probe interval while on the fallback.
pub const REPROBE_EVERY: Duration = Duration::from_secs(15);
/// No datagram from the server this long while on UDP: fallback.
const UDP_SILENCE: Duration = Duration::from_secs(3);
/// On UDP, a `Ping` after this much receive silence (at most this often).
const LIVENESS_PING: Duration = Duration::from_secs(1);
/// On UDP, a `Ping` after this much send silence.
const KEEPALIVE: Duration = Duration::from_secs(5);
/// On the fallback, the WebSocket `Ping` body repeats this often.
const WS_PING_EVERY: Duration = Duration::from_secs(5);
/// The core's timer period.
const TICK: Duration = Duration::from_millis(20);

/// What the caller must do for the driver.
#[derive(Debug, Clone, PartialEq)]
pub enum DriverOut {
    /// A control message for the WebSocket.
    Send(ClientMsg),
    /// A binary WebSocket message (a fallback voice body or the `Ping` body).
    SendBody(Vec<u8>),
    /// For the UI. After `Left` the driver is finished: drop it.
    Event(VoiceEvent),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Path {
    /// Probing after the join, until `Ready` or the deadline.
    Probing { until: Instant },
    Udp,
    Fallback,
}

type Lookup = Pin<Box<dyn Future<Output = Option<SocketAddr>> + Send>>;

/// The UDP side of a joined session. No `Debug`: it holds the session keys.
struct Link {
    sid: [u8; 8],
    key_c2s: Zeroizing<[u8; 32]>,
    key_s2c: Zeroizing<[u8; 32]>,
    port: u16,
    socket: Option<UdpSocket>,
    target: Option<SocketAddr>,
    lookup: Option<Lookup>,
    /// Next outbound counter (the nonce): only goes up.
    ctr: u64,
    replay: ReplayWindow,
    path: Path,
    next_probe: Instant,
    last_rx: Instant,
    last_tx: Instant,
    last_liveness: Instant,
    next_ws_ping: Instant,
}

/// One voice session's IO. Deliberately no `Debug`: it owns the identity,
/// the core (key ring) and the session keys.
pub struct VoiceDriver {
    identity: Identity,
    core: Option<VoiceCore>,
    io: VoiceIo,
    host: Option<String>,
    link: Option<Link>,
    queue: VecDeque<DriverOut>,
    announced: Option<bool>,
    left: Option<String>,
    opus_open: bool,
    tick: tokio::time::Interval,
    buf: Box<[u8; MAX_DATAGRAM_BYTES + 1]>,
    reprobe_every: Duration,
}

fn decode_key(b64: &str) -> Option<Zeroizing<[u8; 32]>> {
    let v = Zeroizing::new(B64.decode(b64).ok()?);
    let mut k = Zeroizing::new([0u8; 32]);
    if v.len() != 32 {
        return None;
    }
    k.copy_from_slice(&v);
    Some(k)
}

/// Resolves `host:port`, preferring IPv4 (the socket is IPv4).
fn lookup(host: String, port: u16) -> Lookup {
    Box::pin(async move {
        let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port)).await.ok()?.collect();
        addrs.iter().find(|a| a.is_ipv4()).copied()
    })
}

fn body_of(b: &Body) -> Vec<u8> {
    let mut v = Vec::new();
    encode_body(b, &mut v);
    v
}

async fn recv_udp(socket: &Option<UdpSocket>, buf: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
    match socket {
        Some(s) => s.recv_from(buf).await,
        None => std::future::pending().await,
    }
}

async fn poll_lookup(l: &mut Option<Lookup>) -> Option<SocketAddr> {
    match l {
        Some(f) => f.await,
        None => std::future::pending().await,
    }
}

impl VoiceDriver {
    /// A new session for `channel` on the server at `server_url` (its host
    /// is the UDP target). Returns the `VoiceJoin` to send.
    pub fn start(identity: Identity, me: Id, channel: &Channel, server_url: &str, io: VoiceIo) -> (VoiceDriver, ClientMsg) {
        let (core, join) = VoiceCore::start(&identity, me, channel, Instant::now());
        io.bitrate.store(INITIAL_BITRATE, Ordering::Relaxed);
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let d = VoiceDriver {
            identity,
            core: Some(core),
            io,
            host: url_host(server_url),
            link: None,
            queue: VecDeque::new(),
            announced: None,
            left: None,
            opus_open: true,
            tick,
            buf: Box::new([0u8; MAX_DATAGRAM_BYTES + 1]),
            reprobe_every: REPROBE_EVERY,
        };
        (d, join)
    }

    /// Shorter fallback re-probe interval (tests only; production uses
    /// [`REPROBE_EVERY`]).
    #[cfg(test)]
    pub(crate) fn with_reprobe(mut self, d: Duration) -> Self {
        self.reprobe_every = d;
        self
    }

    /// The session id of this driver's `VoiceJoin`.
    pub fn sid(&self) -> Option<[u8; 8]> {
        self.core.as_ref().map(|c| c.sid())
    }

    /// True once the server accepted this session (`VoiceJoined` taken).
    pub fn joined(&self) -> bool {
        self.link.is_some() && self.left.is_none()
    }

    /// `Some(reason)` once the session ended (the core reported `Left`).
    pub fn left(&self) -> Option<&str> {
        self.left.as_deref()
    }

    /// Whether the current path is UDP (false while deciding or on the fallback).
    pub fn on_udp(&self) -> bool {
        self.link.as_ref().is_some_and(|l| l.path == Path::Udp)
    }

    /// Ends the session and hands the audio side back (for a rejoin on a
    /// new connection). Everything else is dropped.
    pub fn into_io(self) -> VoiceIo {
        self.io
    }

    /// A server message of the WebSocket this session was joined on.
    /// Everything is passed on to the core, which ignores what does not
    /// concern it.
    pub fn on_server(&mut self, msg: &ServerMsg, sign_pub_of: &dyn Fn(&str) -> Option<[u8; 32]>) {
        let now = Instant::now();
        let Some(core) = self.core.as_mut() else { return };
        let outs = match msg {
            ServerMsg::VoiceJoined { session, peers, secret, .. } => {
                let outs = core.on_joined(&self.identity, session, peers, secret.as_ref(), sign_pub_of, now);
                if outs.iter().any(|o| matches!(o, Out::Event(VoiceEvent::Joined { .. }))) {
                    let sid = core.sid();
                    self.link_up(sid, &session.key_c2s, &session.key_s2c, session.udp_port, now);
                }
                outs
            }
            m => core.on_server(&self.identity, m, sign_pub_of, now),
        };
        self.handle(outs, now);
    }

    /// A binary WebSocket message (a voice body without the outer layer).
    pub fn on_ws_body(&mut self, body: &[u8]) {
        let now = Instant::now();
        let Some(core) = self.core.as_mut() else { return };
        let outs = core.on_body(body, now);
        self.handle(outs, now);
    }

    /// The next thing the caller must do. Cancel-safe. Pending forever once
    /// the session ended (drop the driver then).
    pub async fn next(&mut self) -> DriverOut {
        loop {
            if let Some(a) = self.queue.pop_front() {
                return a;
            }
            if self.left.is_some() {
                return std::future::pending().await;
            }
            let (no_socket, mut no_lookup) = (None, None);
            let (socket, lookup_fut) = match self.link.as_mut() {
                Some(l) => (&l.socket, &mut l.lookup),
                None => (&no_socket, &mut no_lookup),
            };
            tokio::select! {
                _ = self.tick.tick() => self.on_tick(),
                r = recv_udp(socket, &mut self.buf[..]) => self.on_recv(r),
                a = poll_lookup(lookup_fut) => {
                    if let Some(l) = self.link.as_mut() {
                        l.lookup = None;
                        l.target = a;
                    }
                },
                f = self.io.opus_rx.recv(), if self.opus_open => match f {
                    Some(opus) => {
                        let now = Instant::now();
                        if let Some(core) = self.core.as_mut() {
                            let outs = core.on_opus(&opus, now);
                            self.handle(outs, now);
                        }
                    }
                    None => self.opus_open = false,
                },
            }
        }
    }

    // --- internals ---

    fn link_up(&mut self, sid: [u8; 8], c2s: &str, s2c: &str, port: u16, now: Instant) {
        let (Some(key_c2s), Some(key_s2c)) = (decode_key(c2s), decode_key(s2c)) else {
            // Unusable keys: no UDP. The path is decided as fallback.
            self.link = Some(Link::new(sid, Zeroizing::new([0; 32]), Zeroizing::new([0; 32]), port, None, None, now));
            return;
        };
        let socket = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|s| {
                s.set_nonblocking(true)?;
                UdpSocket::from_std(s)
            })
            .map_err(|e| tracing::debug!("voice: no UDP socket: {e}"))
            .ok();
        let lookup = match (&socket, &self.host) {
            (Some(_), Some(h)) => Some(lookup(h.clone(), port)),
            _ => None,
        };
        self.link = Some(Link::new(sid, key_c2s, key_s2c, port, socket, lookup, now));
    }

    fn handle(&mut self, outs: Vec<Out>, now: Instant) {
        for o in outs {
            match o {
                Out::Control(m) => self.queue.push_back(DriverOut::Send(m)),
                Out::Frame(body) => self.send_frame(body, now),
                Out::Play { user_id, opus } => {
                    let _ = self.io.play_tx.send((user_id, opus.map(Bytes::from).unwrap_or_default()));
                }
                Out::Bitrate(b) => self.io.bitrate.store(b, Ordering::Relaxed),
                Out::Event(VoiceEvent::Left { reason }) => {
                    // Finished: wipe the core's keys and close the socket now.
                    self.core = None;
                    self.link = None;
                    self.left = Some(reason.clone());
                    self.queue.push_back(DriverOut::Event(VoiceEvent::Left { reason }));
                }
                Out::Event(e) => self.queue.push_back(DriverOut::Event(e)),
            }
        }
    }

    fn send_frame(&mut self, body: Vec<u8>, now: Instant) {
        match self.link.as_mut() {
            Some(l) if l.path == Path::Udp => l.send(&body, now),
            _ => self.queue.push_back(DriverOut::SendBody(body)),
        }
    }

    fn announce(&mut self, udp: bool) {
        if self.announced != Some(udp) {
            self.announced = Some(udp);
            self.queue.push_back(DriverOut::Event(VoiceEvent::Transport { udp }));
        }
    }

    fn switch_to_fallback(&mut self, now: Instant) {
        let reprobe = self.reprobe_every;
        let Some(l) = self.link.as_mut() else { return };
        l.path = Path::Fallback;
        l.next_ws_ping = now + WS_PING_EVERY;
        l.next_probe = now + reprobe;
        self.queue.push_back(DriverOut::SendBody(body_of(&Body::Ping)));
        self.announce(false);
    }

    fn switch_to_udp(&mut self, now: Instant) {
        let Some(l) = self.link.as_mut() else { return };
        if l.path == Path::Udp {
            return;
        }
        l.path = Path::Udp;
        l.last_rx = now;
        l.last_tx = now;
        l.last_liveness = now;
        self.announce(true);
    }

    fn on_tick(&mut self) {
        let now = Instant::now();
        if let Some(core) = self.core.as_mut() {
            let outs = core.tick(&self.identity, now);
            self.handle(outs, now);
        }
        let reprobe = self.reprobe_every;
        let host = self.host.clone();
        let Some(l) = self.link.as_mut() else { return };
        match l.path {
            Path::Probing { until } if now >= until => self.switch_to_fallback(now),
            Path::Probing { .. } => {
                if now >= l.next_probe {
                    l.next_probe = now + PROBE_EVERY;
                    l.send(&body_of(&Body::Probe), now);
                }
            }
            Path::Udp => {
                if now.saturating_duration_since(l.last_rx) >= UDP_SILENCE {
                    self.switch_to_fallback(now);
                } else if (now.saturating_duration_since(l.last_rx) >= LIVENESS_PING
                    && now.saturating_duration_since(l.last_liveness) >= LIVENESS_PING)
                    || now.saturating_duration_since(l.last_tx) >= KEEPALIVE
                {
                    l.last_liveness = now;
                    l.send(&body_of(&Body::Ping), now);
                }
            }
            Path::Fallback => {
                if now >= l.next_ws_ping {
                    l.next_ws_ping = now + WS_PING_EVERY;
                    self.queue.push_back(DriverOut::SendBody(body_of(&Body::Ping)));
                }
                let Some(l) = self.link.as_mut() else { return };
                if now >= l.next_probe {
                    l.next_probe = now + reprobe;
                    if l.target.is_none() && l.lookup.is_none() && l.socket.is_some() {
                        if let Some(h) = host {
                            l.lookup = Some(lookup(h, l.port));
                        }
                    }
                    l.send(&body_of(&Body::Probe), now);
                }
            }
        }
    }

    fn on_recv(&mut self, r: io::Result<(usize, SocketAddr)>) {
        let now = Instant::now();
        let (n, from) = match r {
            Ok(x) => x,
            // Windows reports an ICMP port-unreachable for an earlier send
            // this way; the socket is fine.
            Err(e) if matches!(e.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => return,
            Err(e) => {
                tracing::debug!("voice: UDP receive failed, staying on the WebSocket: {e}");
                if let Some(l) = self.link.as_mut() {
                    l.socket = None;
                }
                if self.on_udp() {
                    self.switch_to_fallback(now);
                }
                return;
            }
        };
        let Some(l) = self.link.as_mut() else { return };
        // Too long (truncated), or not from the server: dropped.
        if n > MAX_DATAGRAM_BYTES || l.target != Some(from) {
            return;
        }
        let Some((sid, ctr, body)) = open_datagram(&l.key_s2c, &self.buf[..n]) else { return };
        if sid != l.sid || !l.replay.check_and_set(ctr) {
            return;
        }
        l.last_rx = now;
        match parse_body(&body) {
            Some(Body::Cookie(c)) => l.send(&body_of(&Body::CookieEcho(c)), now),
            Some(Body::Ready) => self.switch_to_udp(now),
            Some(Body::Bundle(_)) => {
                if let Some(core) = self.core.as_mut() {
                    let outs = core.on_body(&body, now);
                    self.handle(outs, now);
                }
            }
            _ => {}
        }
    }
}

impl Link {
    fn new(
        sid: [u8; 8],
        key_c2s: Zeroizing<[u8; 32]>,
        key_s2c: Zeroizing<[u8; 32]>,
        port: u16,
        socket: Option<UdpSocket>,
        lookup: Option<Lookup>,
        now: Instant,
    ) -> Link {
        Link {
            sid,
            key_c2s,
            key_s2c,
            port,
            socket,
            target: None,
            lookup,
            ctr: 0,
            replay: ReplayWindow::new(),
            path: Path::Probing { until: now + DECIDE_AFTER },
            next_probe: now,
            last_rx: now,
            last_tx: now,
            last_liveness: now,
            next_ws_ping: now,
        }
    }

    /// Seals and sends one body to the server; dropped if there is no
    /// socket or target yet, or the socket is busy (voice is realtime).
    fn send(&mut self, body: &[u8], now: Instant) {
        let (Some(s), Some(to)) = (&self.socket, self.target) else { return };
        let d = seal_datagram(&self.key_c2s, &self.sid, self.ctr, body);
        // Never reused, sent or not.
        self.ctr += 1;
        if s.try_send_to(&d, to).is_ok() {
            self.last_tx = now;
        }
    }
}

#[cfg(test)]
mod tests {
    //! The driver on bare sockets, the way a tool without the `Manager`
    //! (the load generator) runs it.
    use std::sync::atomic::{AtomicU32, AtomicUsize};
    use std::sync::{Arc, Mutex};

    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
    use singularity_protocol::voice::{frame_aad, parse_inner, parse_sid, Inner};
    use singularity_protocol::{ChannelKind, ClientFrame, Snapshot, VoiceSession};
    use subraum_singularity::Running;
    use tokio::sync::mpsc;

    use super::*;
    use crate::conn::{Incoming, Socket};
    use crate::kem::SessionKem;
    use crate::test_util::{member, server};
    use crate::voice::keys::{KeyRing, Peer};

    /// One member with a driver, served by its own task over a bare socket.
    struct Bare {
        user_id: String,
        events: mpsc::UnboundedReceiver<VoiceEvent>,
        opus_tx: mpsc::UnboundedSender<Bytes>,
        played: mpsc::UnboundedReceiver<(String, Bytes)>,
        /// The session from `VoiceJoined` (test eyes only).
        session: Arc<Mutex<Option<VoiceSession>>>,
        /// Countdown over the frame bodies handed to the WebSocket: the one at
    /// which it reaches zero is dropped (0 = drop nothing).
        drop_ws_frame: Arc<AtomicUsize>,
        task: tokio::task::AbortHandle,
    }

    impl Drop for Bare {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    /// Owner + one channel per `e2e` flag in `modes`; returns the owner's socket parts and channels.
    async fn setup(run: &Running, modes: &[bool]) -> Vec<Channel> {
        let (mut sock, _, _, _) = member(run, "Owner").await;
        let mut req = 0;
        let mut ask = async |sock: &mut Socket, msg: ClientMsg| -> Vec<ServerMsg> {
            req += 1;
            sock.send(&ClientFrame { req, msg }).await.unwrap();
            let mut seen = Vec::new();
            loop {
                let m = sock.recv_timeout().await.unwrap();
                let done = matches!(&m, ServerMsg::Ok { req: r } if *r == req);
                assert!(!matches!(&m, ServerMsg::Error { .. }), "{m:?}");
                seen.push(m);
                if done {
                    return seen;
                }
            }
        };
        ask(&mut sock, ClientMsg::ClaimOwner { code: run.owner_code.clone().unwrap() }).await;
        let cat = ask(&mut sock, ClientMsg::CreateCategory { name: "Einsatz".into() }).await;
        let cat_id = find_event(&mut sock, cat, |m| if let ServerMsg::CategoryUpserted { category } = m { Some(category.id.clone()) } else { None }).await;
        let mut out = Vec::new();
        for (i, e2e) in modes.iter().enumerate() {
            let seen = ask(&mut sock, ClientMsg::CreateChannel { category_id: cat_id.clone(), kind: ChannelKind::Voice, name: format!("Funk {i}") }).await;
            let name = format!("Funk {i}");
            let mut ch = find_event(&mut sock, seen, |m| match m {
                ServerMsg::ChannelUpserted { channel } if channel.name == name => Some(channel.clone()),
                _ => None,
            })
            .await;
            if *e2e {
                ask(&mut sock, ClientMsg::SetVoiceEncryption { channel_id: ch.id.clone(), on: true }).await;
                ch.e2e = true;
            }
            out.push(ch);
        }
        sock.close().await;
        out
    }

    /// The first message (already `seen`, or read next) `pick` accepts.
    async fn find_event<T>(sock: &mut Socket, seen: Vec<ServerMsg>, pick: impl Fn(&ServerMsg) -> Option<T>) -> T {
        if let Some(t) = seen.iter().find_map(&pick) {
            return t;
        }
        loop {
            if let Some(t) = pick(&sock.recv_timeout().await.unwrap()) {
                return t;
            }
        }
    }

    async fn bare(run: &Running, name: &str, channel: &Channel) -> Bare {
        let (mut sock, identity, user_id, mut snapshot) = member(run, name).await;
        let (opus_tx, opus_rx) = mpsc::unbounded_channel();
        let (play_tx, played) = mpsc::unbounded_channel();
        let io = VoiceIo { opus_rx, play_tx, bitrate: Arc::new(AtomicU32::new(0)) };
        let (mut driver, join) = VoiceDriver::start(identity, user_id.clone(), channel, &run.local_url(), io);
        sock.send(&ClientFrame { req: 1, msg: join }).await.unwrap();
        let (ev_tx, events) = mpsc::unbounded_channel();
        let session = Arc::new(Mutex::new(None));
        let drop_ws_frame = Arc::new(AtomicUsize::new(0));
        let (s2, d2) = (session.clone(), drop_ws_frame.clone());
        let task = tokio::spawn(async move {
            let mut req = 1;
            loop {
                tokio::select! {
                    m = sock.recv_any() => match m {
                        Err(_) => return,
                        Ok(Incoming::Voice(b)) => driver.on_ws_body(&b),
                        Ok(Incoming::Msg(m)) => {
                            if let ServerMsg::VoiceJoined { session, .. } = &m {
                                *s2.lock().unwrap() = Some(session.clone());
                            }
                            snapshot.apply(&m);
                            let snap: &Snapshot = &snapshot;
                            let sign_pub_of = |u: &str| -> Option<[u8; 32]> {
                                let m = snap.members.iter().find(|m| m.user_id == u)?;
                                B64.decode(&m.sign_pub).ok()?.try_into().ok()
                            };
                            driver.on_server(&m, &sign_pub_of);
                        }
                    },
                    out = driver.next() => match out {
                        DriverOut::Send(msg) => {
                            req += 1;
                            if sock.send(&ClientFrame { req, msg }).await.is_err() { return }
                        }
                        DriverOut::SendBody(b) => {
                            // Countdown: 1 = drop this frame body.
                            if b.first() == Some(&0x10) {
                                let k = d2.load(Ordering::SeqCst);
                                if k > 0 {
                                    d2.store(k - 1, Ordering::SeqCst);
                                    if k == 1 {
                                        continue;
                                    }
                                }
                            }
                            if sock.send_voice(&b).await.is_err() { return }
                        }
                        DriverOut::Event(e) => { let _ = ev_tx.send(e); }
                    },
                }
            }
        })
        .abort_handle();
        Bare { user_id, events, opus_tx, played, session, drop_ws_frame, task }
    }

    async fn wait_event(b: &mut Bare, secs: u64, pred: impl Fn(&VoiceEvent) -> bool) -> VoiceEvent {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        loop {
            match tokio::time::timeout_at(deadline, b.events.recv()).await {
                Ok(Some(e)) if pred(&e) => return e,
                Ok(Some(_)) => continue,
                _ => panic!("no matching voice event within {secs} s"),
            }
        }
    }

    fn opus(i: u8) -> Bytes {
        Bytes::from(vec![i; 60])
    }

    /// `from` sends a frame every 20 ms until `to` played one of it.
    async fn until_heard(from: &Bare, to: &mut Bare) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    assert!(tokio::time::Instant::now() < deadline, "never heard");
                    from.opus_tx.send(opus(1)).unwrap();
                }
                p = to.played.recv() => if p.unwrap().0 == from.user_id { break },
            }
        }
        // Let the stragglers through, then start clean.
        tokio::time::sleep(Duration::from_millis(200)).await;
        while to.played.try_recv().is_ok() {}
    }

    #[tokio::test]
    async fn lost_frames_are_delivered_as_empty_markers() {
        let (run, _d) = server(false).await;
        let hooks = run.voice_hooks();
        // On the fallback every frame passes the caller, which drops one.
        hooks.set_udp_paused(true);
        let ch = setup(&run, &[false]).await.remove(0);
        let mut a = bare(&run, "A", &ch).await;
        let mut b = bare(&run, "B", &ch).await;
        for p in [&mut a, &mut b] {
            wait_event(p, 5, |e| matches!(e, VoiceEvent::Transport { udp: false })).await;
        }
        until_heard(&a, &mut b).await;
        // Of the next six frames the third is lost on the way.
        a.drop_ws_frame.store(3, Ordering::SeqCst);
        for i in 0..6 {
            a.opus_tx.send(opus(10 + i)).unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let (mut heard, mut lost) = (Vec::new(), 0);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while heard.len() < 5 || lost == 0 {
            let (u, o) = tokio::time::timeout_at(deadline, b.played.recv()).await.expect("frames missing").unwrap();
            assert_eq!(u, a.user_id);
            if o.is_empty() {
                lost += 1;
            } else {
                heard.push(o[0]);
            }
        }
        assert_eq!(heard, vec![10, 11, 13, 14, 15]);
        assert_eq!(lost, 1, "exactly one lost-frame marker");
        run.shutdown().await;
    }

    /// Whether anything the server holds opens `inner` (spoken by `speaker`
    /// with session `sid` at `index`): each candidate as a standard-mode
    /// secret through the client's own key ring (as sent, and relabelled as
    /// a standard frame), and each candidate directly as the frame key.
    fn opens_with_any(channel_id: &str, speaker: &str, sid: [u8; 8], index: u16, inner: &[u8], candidates: &[[u8; 32]]) -> bool {
        let inner = parse_inner(inner).expect("routed frames parse");
        let now = Instant::now();
        for c in candidates {
            let mut ring = KeyRing::new(channel_id.into(), "observer".into(), [0xee; 8], SessionKem::generate(), false, now);
            ring.set_secret(inner.epoch, *c, now).unwrap();
            ring.add_peer(Peer { user_id: speaker.into(), index, sid, sign_pub: [0; 32], kem_pub: Vec::new() });
            for e2e in [inner.e2e, false] {
                if ring.open(index, &Inner { e2e, ..inner.clone() }, now).is_ok() {
                    return true;
                }
            }
            let aad = frame_aad(channel_id, speaker, &sid, inner.e2e, inner.epoch);
            let mut nonce = [0u8; 12];
            nonce[8..].copy_from_slice(&inner.counter.to_be_bytes());
            let cipher = ChaCha20Poly1305::new(Key::from_slice(c));
            if cipher.decrypt(Nonce::from_slice(&nonce), Payload { msg: inner.sealed, aad: &aad }).is_ok() {
                return true;
            }
        }
        false
    }

    /// Runs a/b in `ch`, taps a's routed frames and tries to open them with
    /// every secret the server issued and every session key it handed out.
    async fn server_opens(run: &Running, ch: &Channel) -> bool {
        let hooks = run.voice_hooks();
        let mut a = bare(run, "A", ch).await;
        let mut b = bare(run, "B", ch).await;
        for p in [&mut a, &mut b] {
            wait_event(p, 5, |e| matches!(e, VoiceEvent::Joined { .. })).await;
        }
        let _ = hooks.take_frames();
        until_heard(&a, &mut b).await;
        let frames: Vec<_> = hooks.take_frames().into_iter().filter(|f| f.channel_id == ch.id && f.speaker == a.user_id).collect();
        assert!(!frames.is_empty(), "the tap saw a's frames");
        let sa = a.session.lock().unwrap().clone().unwrap();
        let sb = b.session.lock().unwrap().clone().unwrap();
        let mut candidates: Vec<[u8; 32]> = hooks.secrets().into_iter().map(|(_, _, s)| s).collect();
        for s in [&sa, &sb] {
            for k in [&s.key_c2s, &s.key_s2c] {
                candidates.push(B64.decode(k).unwrap().try_into().unwrap());
            }
        }
        let sid = parse_sid(&sa.sid).unwrap();
        let opened = frames.iter().take(5).any(|f| opens_with_any(&ch.id, &a.user_id, sid, sa.index, &f.inner, &candidates));
        drop((a, b));
        opened
    }

    #[tokio::test]
    async fn server_cannot_open_e2e_frames() {
        let (run, _d) = server(false).await;
        let chans = setup(&run, &[true, false]).await;
        assert!(!server_opens(&run, &chans[0]).await, "the server opened an end-to-end frame");
        // The same procedure on a standard-mode channel succeeds: the test
        // can tell the difference.
        assert!(server_opens(&run, &chans[1]).await, "the procedure fails even where the server holds the key");
        run.shutdown().await;
    }
}
