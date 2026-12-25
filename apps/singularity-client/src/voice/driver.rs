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
//! tells the server to deliver over the WebSocket (in the same step as the
//! switch, then every 5 s while on the fallback), and a probe goes out
//! every 15 s; `Ready` switches back. While such a probe round is in flight
//! (until `Ready`, at most 2 s) no `[0x05]` goes out, and the next one
//! follows 5 s after the probe: it would make the server drop the cookie
//! or the address it just confirmed. A socket that failed (3 receive
//! errors in a row; an oversized datagram does not count) is bound anew at
//! the next probe round.
//!
//! On UDP the path counts as alive only while the server answers: a `Ping`
//! datagram goes out at least every 5 s (NAT mapping, the server's 12 s
//! consent) and after 1 s of receive silence; a `Ping` without a `Pong`
//! for 3 s, or 3 s without any datagram from the server, switches to the
//! fallback. So a path that only works server → client is noticed too.
//! `Event(Transport)` is emitted when the path is first decided and on
//! every change.
//!
//! Captured frames that arrive while the session is not live yet (before
//! `VoiceJoined`) are discarded, and so is whatever is still queued when it
//! goes live.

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
use singularity_protocol::{Channel, ClientMsg, Id, ServerMsg, VoiceStateInfo};
use tokio::net::UdpSocket;
use zeroize::Zeroizing;

use super::core::{Out, VoiceCore, INITIAL_BITRATE};
use super::{VoiceEvent, VoiceIo};
use crate::identity::Identity;
use crate::tls::url_host;

/// Probe interval while on the fallback.
pub const REPROBE_EVERY: Duration = Duration::from_secs(15);
/// The core's timer period.
const TICK: Duration = Duration::from_millis(20);
/// This many receive errors in a row drop the UDP socket.
const RECV_ERRORS_DROP: u32 = 3;
/// Windows' `WSAEMSGSIZE`: a datagram larger than the buffer (Linux
/// truncates it silently). Not a socket error.
const WSAEMSGSIZE: i32 = 10040;

/// The transport's intervals. Fixed in production ([`Timing::PRODUCTION`]);
/// only tests shorten them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Timing {
    /// Probe interval while the path is being decided.
    pub probe_every: Duration,
    /// No `Ready` this long after the join: fallback.
    pub decide_after: Duration,
    /// Probe interval while on the fallback.
    pub reprobe_every: Duration,
    /// No datagram from the server this long while on UDP: fallback.
    pub udp_silence: Duration,
    /// On UDP, a `Ping` after this much receive silence, and while an earlier
    /// `Ping` is unanswered (at most this often).
    pub liveness_ping: Duration,
    /// On UDP, a `Ping` at least this often, whatever else flows.
    pub ping_every: Duration,
    /// A `Ping` unanswered this long while on UDP: fallback.
    pub pong_timeout: Duration,
    /// On the fallback, the WebSocket `Ping` body repeats this often.
    pub ws_ping_every: Duration,
    /// On the fallback, a re-probe round (probe, cookie, echo, `Ready`) is
    /// given this long; no WebSocket `Ping` body goes out meanwhile.
    pub probe_round: Duration,
}

impl Timing {
    pub(crate) const PRODUCTION: Timing = Timing {
        probe_every: Duration::from_millis(250),
        decide_after: Duration::from_secs(2),
        reprobe_every: REPROBE_EVERY,
        udp_silence: Duration::from_secs(3),
        liveness_ping: Duration::from_secs(1),
        ping_every: Duration::from_secs(5),
        pong_timeout: Duration::from_secs(3),
        ws_ping_every: Duration::from_secs(5),
        probe_round: Duration::from_secs(2),
    };
}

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
    /// False when UDP is not used at all (the session keys did not decode,
    /// or the driver runs [`VoiceDriver::without_udp`]).
    keys_ok: bool,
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
    /// The last `Ping` datagram sent.
    last_ping: Instant,
    /// Since when a `Ping` waits for its `Pong`.
    unanswered: Option<Instant>,
    next_ws_ping: Instant,
    /// On the fallback: a re-probe round is in flight until then (no
    /// WebSocket `Ping` body may race it: the server would drop the cookie
    /// or the address it just confirmed).
    round_until: Option<Instant>,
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
    timing: Timing,
    /// Set by [`VoiceDriver::without_udp`].
    no_udp: bool,
    /// UDP receive errors since the last datagram.
    recv_errors: u32,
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

fn bind_udp() -> Option<UdpSocket> {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.set_nonblocking(true)?;
            UdpSocket::from_std(s)
        })
        .map_err(|e| tracing::debug!("voice: no UDP socket: {e}"))
        .ok()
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
            timing: Timing::PRODUCTION,
            no_udp: false,
            recv_errors: 0,
        };
        (d, join)
    }

    /// Shorter fallback re-probe interval (tests only; production uses
    /// [`REPROBE_EVERY`]).
    #[cfg(test)]
    pub(crate) fn with_reprobe(mut self, d: Duration) -> Self {
        self.timing.reprobe_every = d;
        self
    }

    /// Other intervals (tests only).
    #[cfg(test)]
    pub(crate) fn with_timing(mut self, t: Timing) -> Self {
        self.timing = t;
        self
    }

    /// Runs the session as if UDP were blocked (load tests): no socket is
    /// ever bound and nothing is probed. Once the join is accepted the path
    /// is decided as the fallback at once (`Transport { udp: false }`, after
    /// `Joined`, with the WebSocket `Ping` body `[0x05]` in the same step and
    /// every 5 s after), and the driver never tries UDP again. Call it right
    /// after [`VoiceDriver::start`].
    pub fn without_udp(mut self) -> Self {
        self.no_udp = true;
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

    /// A server message of the WebSocket this session was joined on, in
    /// the order it arrived. Everything is passed on to the core, which
    /// ignores what does not concern it. A caller that may still receive
    /// messages of an older session on the same socket (a channel switch)
    /// should hold back the session-only ones (`VoiceEnded`, peer, secret
    /// and key messages) until this session's `VoiceJoined` arrived.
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
        self.handle(outs);
        // Without UDP the path is decided right after `Joined`.
        if self.no_udp && self.link.as_ref().is_some_and(|l| matches!(l.path, Path::Probing { .. })) {
            self.switch_to_fallback(now);
        }
    }

    /// Sets, replaces or deletes (both empty) the whisper list in `slot`.
    /// Remembered by the session and announced once it is joined.
    pub fn set_list(&mut self, slot: u8, channels: Vec<Id>, users: Vec<Id>) {
        let now = Instant::now();
        let Some(core) = self.core.as_mut() else { return };
        let outs = core.set_list(&self.identity, slot, channels, users, now);
        self.handle(outs);
    }

    /// The server's member-visible state from the snapshot (who is in which
    /// voice channel, who is commander, each channel's category). Must be
    /// handed in after every join: without it no whisper recipient can be
    /// explained and none gets a key.
    pub fn set_view(&mut self, voice: &[VoiceStateInfo], channels: &[Channel]) {
        let now = Instant::now();
        let Some(core) = self.core.as_mut() else { return };
        let outs = core.set_view(&self.identity, voice, channels, now);
        self.handle(outs);
    }

    /// Replaces the set of members whose confirmed identity has changed:
    /// they get no whisper key until the user confirms them again.
    pub fn set_distrusted(&mut self, users: &[Id]) {
        let now = Instant::now();
        let Some(core) = self.core.as_mut() else { return };
        let outs = core.set_distrusted(&self.identity, users, now);
        self.handle(outs);
    }

    /// Nothing valid is known about whom the user trusts: no whisper key
    /// leaves this session until `set_distrusted` is called again.
    pub fn clear_trust(&mut self) {
        let now = Instant::now();
        let Some(core) = self.core.as_mut() else { return };
        let outs = core.clear_trust(&self.identity, now);
        self.handle(outs);
    }

    /// Switches "send end-to-end only" (see `VoiceCore::set_e2e_only`).
    pub fn set_e2e_only(&mut self, on: bool) {
        let Some(core) = self.core.as_mut() else { return };
        let outs = core.set_e2e_only(on);
        self.handle(outs);
    }

    /// The user agrees to send in the standard mode (see
    /// `VoiceCore::allow_standard`).
    pub fn allow_standard(&mut self) {
        let Some(core) = self.core.as_mut() else { return };
        let outs = core.allow_standard();
        self.handle(outs);
    }

    /// Blocks or allows the direct whisper of `user` on this session.
    pub fn set_blocked(&mut self, user: &str, on: bool) {
        if let Some(core) = self.core.as_mut() {
            core.set_blocked(user, on);
        }
    }

    /// A binary WebSocket message (a voice body without the outer layer).
    pub fn on_ws_body(&mut self, body: &[u8]) {
        let now = Instant::now();
        let Some(core) = self.core.as_mut() else { return };
        let outs = core.on_body(body, now);
        self.handle(outs);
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
                    // `slot ‖ opus`: the target was fixed when the frame was
                    // captured. An item without a slot the core knows is
                    // dropped there (never sent to another target).
                    Some(item) => {
                        let now = Instant::now();
                        if let (Some(core), Some((&slot, opus))) = (self.core.as_mut(), item.split_first()) {
                            let outs = core.on_opus_to(slot, opus, now);
                            self.handle(outs);
                        }
                    }
                    None => self.opus_open = false,
                },
            }
        }
    }

    // --- internals ---

    fn link_up(&mut self, sid: [u8; 8], c2s: &str, s2c: &str, port: u16, now: Instant) {
        // Frames captured before the session was live belong to nobody.
        while self.io.opus_rx.try_recv().is_ok() {}
        let mut link = match (decode_key(c2s), decode_key(s2c)) {
            (Some(c2s), Some(s2c)) => Link::new(sid, c2s, s2c, !self.no_udp, port, now, &self.timing),
            // Unusable keys: no UDP. The path is decided as fallback.
            _ => Link::new(sid, Zeroizing::new([0; 32]), Zeroizing::new([0; 32]), false, port, now, &self.timing),
        };
        link.ensure_socket(&self.host);
        self.link = Some(link);
    }

    fn handle(&mut self, outs: Vec<Out>) {
        for o in outs {
            match o {
                Out::Control(m) => self.queue.push_back(DriverOut::Send(m)),
                Out::Frame(body) => self.send_frame(body),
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

    fn send_frame(&mut self, body: Vec<u8>) {
        match self.link.as_mut() {
            Some(l) if l.path == Path::Udp => l.send(&body),
            _ => self.queue.push_back(DriverOut::SendBody(body)),
        }
    }

    fn announce(&mut self, udp: bool) {
        if self.announced != Some(udp) {
            self.announced = Some(udp);
            self.queue.push_back(DriverOut::Event(VoiceEvent::Transport { udp }));
        }
    }

    /// Onto the WebSocket: the `Ping` body that tells the server goes out
    /// in the same step as the `Transport` event.
    fn switch_to_fallback(&mut self, now: Instant) {
        let t = self.timing;
        let Some(l) = self.link.as_mut() else { return };
        l.path = Path::Fallback;
        l.unanswered = None;
        l.round_until = None;
        l.next_ws_ping = now + t.ws_ping_every;
        l.next_probe = now + t.reprobe_every;
        self.queue.push_back(DriverOut::SendBody(body_of(&Body::Ping)));
        self.announce(false);
    }

    fn switch_to_udp(&mut self, now: Instant) {
        let Some(l) = self.link.as_mut() else { return };
        if l.path == Path::Udp {
            return;
        }
        l.path = Path::Udp;
        l.round_until = None;
        l.last_rx = now;
        l.last_ping = now;
        l.unanswered = None;
        self.announce(true);
    }

    fn on_tick(&mut self) {
        let now = Instant::now();
        if let Some(core) = self.core.as_mut() {
            let outs = core.tick(&self.identity, now);
            self.handle(outs);
        }
        let t = self.timing;
        let Some(l) = self.link.as_mut() else { return };
        match l.path {
            Path::Probing { until } if now >= until => self.switch_to_fallback(now),
            Path::Probing { .. } => {
                if now >= l.next_probe {
                    l.next_probe = now + t.probe_every;
                    l.ensure_socket(&self.host);
                    l.send(&body_of(&Body::Probe));
                }
            }
            Path::Udp => {
                let silence = now.saturating_duration_since(l.last_rx);
                let since_ping = now.saturating_duration_since(l.last_ping);
                if silence >= t.udp_silence || l.unanswered.is_some_and(|p| now.saturating_duration_since(p) >= t.pong_timeout) {
                    self.switch_to_fallback(now);
                } else if since_ping >= t.ping_every || ((silence >= t.liveness_ping || l.unanswered.is_some()) && since_ping >= t.liveness_ping) {
                    // While a ping is unanswered, retry every `liveness_ping`
                    // whatever else flows: a fallback then needs about
                    // `pong_timeout / liveness_ping` lost round trips in a
                    // row, not one. `unanswered` keeps the first ping's time.
                    l.last_ping = now;
                    l.unanswered.get_or_insert(now);
                    l.send(&body_of(&Body::Ping));
                }
            }
            Path::Fallback => {
                // The probe first: a round in flight holds the WebSocket
                // `Ping` body back until it succeeded (`Ready`) or timed out,
                // and the next one comes a full interval after the probe.
                if now >= l.next_probe {
                    l.next_probe = now + t.reprobe_every;
                    l.round_until = Some(now + t.probe_round);
                    l.next_ws_ping = now + t.ws_ping_every;
                    l.ensure_socket(&self.host);
                    l.send(&body_of(&Body::Probe));
                } else if l.round_until.is_none_or(|r| now >= r) && now >= l.next_ws_ping {
                    l.round_until = None;
                    l.next_ws_ping = now + t.ws_ping_every;
                    self.queue.push_back(DriverOut::SendBody(body_of(&Body::Ping)));
                }
            }
        }
    }

    fn on_recv(&mut self, r: io::Result<(usize, SocketAddr)>) {
        let now = Instant::now();
        let (n, from) = match r {
            Ok(x) => {
                self.recv_errors = 0;
                x
            }
            // Windows reports an ICMP port-unreachable for an earlier send
            // this way, and an oversized datagram; the socket is fine.
            Err(e) if matches!(e.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => return,
            Err(e) if e.raw_os_error() == Some(WSAEMSGSIZE) => return,
            // A single error may be transient.
            Err(e) if self.recv_errors + 1 < RECV_ERRORS_DROP => {
                self.recv_errors += 1;
                tracing::debug!("voice: UDP receive failed: {e}");
                return;
            }
            Err(e) => {
                self.recv_errors = 0;
                // The next probe round binds a fresh socket.
                tracing::debug!("voice: UDP receive failed, rebinding at the next probe: {e}");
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
            Some(Body::Cookie(c)) => l.send(&body_of(&Body::CookieEcho(c))),
            Some(Body::Ready) => self.switch_to_udp(now),
            Some(Body::Pong) => l.unanswered = None,
            Some(Body::Bundle(_)) => {
                if let Some(core) = self.core.as_mut() {
                    let outs = core.on_body(&body, now);
                    self.handle(outs);
                }
            }
            _ => {}
        }
    }
}

impl Link {
    fn new(sid: [u8; 8], key_c2s: Zeroizing<[u8; 32]>, key_s2c: Zeroizing<[u8; 32]>, keys_ok: bool, port: u16, now: Instant, t: &Timing) -> Link {
        Link {
            sid,
            key_c2s,
            key_s2c,
            keys_ok,
            port,
            socket: None,
            target: None,
            lookup: None,
            ctr: 0,
            replay: ReplayWindow::new(),
            path: Path::Probing { until: now + t.decide_after },
            next_probe: now,
            last_rx: now,
            last_ping: now,
            unanswered: None,
            next_ws_ping: now,
            round_until: None,
        }
    }

    /// Binds a socket if there is none (at most once per call, i.e. per
    /// probe round) and starts resolving the target if it is unknown.
    fn ensure_socket(&mut self, host: &Option<String>) {
        if !self.keys_ok {
            return;
        }
        if self.socket.is_none() {
            self.socket = bind_udp();
        }
        if self.socket.is_some() && self.target.is_none() && self.lookup.is_none() {
            if let Some(h) = host {
                self.lookup = Some(lookup(h.clone(), self.port));
            }
        }
    }

    /// Seals and sends one body to the server; dropped if there is no
    /// socket or target yet, or the socket is busy (voice is realtime).
    fn send(&mut self, body: &[u8]) {
        let (Some(s), Some(to)) = (&self.socket, self.target) else { return };
        let d = seal_datagram(&self.key_c2s, &self.sid, self.ctr, body);
        // Never reused, sent or not.
        self.ctr += 1;
        let _ = s.try_send_to(&d, to);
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
        ask(&mut sock, ClientMsg::ClaimOwner { code: run.new_owner_code().await.unwrap() }).await;
        let cat = ask(&mut sock, ClientMsg::CreateCategory { name: "Einsatz".into() }).await;
        let cat_id = find_event(&mut sock, cat, |m| if let ServerMsg::CategoryUpserted { category } = m { Some(category.id.clone()) } else { None }).await;
        let mut out = Vec::new();
        for (i, e2e) in modes.iter().enumerate() {
            let seen = ask(&mut sock, ClientMsg::CreateChannel { category_id: cat_id.clone(), kind: ChannelKind::Voice, name: format!("Funk {i}"), access: singularity_protocol::Access::Inherit }).await;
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
        bare_with(run, name, channel, false).await
    }

    async fn bare_with(run: &Running, name: &str, channel: &Channel, no_udp: bool) -> Bare {
        let (mut sock, identity, user_id, mut snapshot) = member(run, name).await;
        let (opus_tx, opus_rx) = mpsc::unbounded_channel();
        let (play_tx, played) = mpsc::unbounded_channel();
        let io = VoiceIo { opus_rx, play_tx, bitrate: Arc::new(AtomicU32::new(0)) };
        let (driver, join) = VoiceDriver::start(identity, user_id.clone(), channel, &run.local_url(), io);
        let mut driver = if no_udp { driver.without_udp() } else { driver };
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
                            let m = *m;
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

    /// A captured frame for the own channel: `slot 0 ‖ opus`.
    fn opus(i: u8) -> Bytes {
        let mut v = vec![0u8];
        v.extend_from_slice(&[i; 60]);
        Bytes::from(v)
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
    async fn opus_items_carry_their_slot() {
        let (run, _d) = server(false).await;
        let hooks = run.voice_hooks();
        let ch = setup(&run, &[false]).await.remove(0);
        let a = bare(&run, "A", &ch).await;
        let mut b = bare(&run, "B", &ch).await;
        until_heard(&a, &mut b).await;
        while tokio::time::timeout(Duration::from_millis(200), b.played.recv()).await.is_ok() {}
        hooks.take_frames();
        // The byte in front is the slot, not part of the audio.
        a.opus_tx.send(opus(42)).unwrap();
        let (user, played) = tokio::time::timeout(Duration::from_secs(5), b.played.recv()).await.expect("played").unwrap();
        assert_eq!(user, a.user_id);
        assert_eq!(&played[..], &[42u8; 60][..], "the listener gets the frame without the slot byte");
        let tapped = hooks.take_frames();
        assert_eq!(tapped.len(), 1);
        assert_eq!(tapped[0].slot, 0, "sent to the slot the item named");
    }

    #[tokio::test]
    async fn an_item_with_a_bad_slot_is_dropped() {
        let (run, _d) = server(false).await;
        let hooks = run.voice_hooks();
        let ch = setup(&run, &[false]).await.remove(0);
        let a = bare(&run, "A", &ch).await;
        let mut b = bare(&run, "B", &ch).await;
        until_heard(&a, &mut b).await;
        while tokio::time::timeout(Duration::from_millis(200), b.played.recv()).await.is_ok() {}
        hooks.take_frames();
        // A whisper slot without a target, the circle without the status,
        // a slot that does not exist, and an item without any byte: none
        // of them is sent, and none of them lands in the channel instead.
        for slot in [1u8, 8, 9, 10, 255] {
            let mut item = vec![slot];
            item.extend_from_slice(&[9u8; 60]);
            a.opus_tx.send(Bytes::from(item)).unwrap();
        }
        a.opus_tx.send(Bytes::new()).unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(400), b.played.recv()).await.is_err(), "nothing was played");
        assert!(hooks.take_frames().is_empty(), "nothing reached the server's router");
        // The session is unharmed.
        a.opus_tx.send(opus(7)).unwrap();
        let (_, played) = tokio::time::timeout(Duration::from_secs(5), b.played.recv()).await.expect("played").unwrap();
        assert_eq!(&played[..], &[7u8; 60][..]);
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

    // --- a driver against a fake UDP server (no WebSocket at all) ---

    use std::sync::atomic::{AtomicBool, AtomicU64};

    const C2S: [u8; 32] = [1; 32];
    const S2C: [u8; 32] = [2; 32];

    /// What the fake server answers.
    #[derive(Default)]
    struct Fake {
        answer_probes: AtomicBool,
        answer_pings: AtomicBool,
        /// Sends an (empty) bundle every 100 ms once it knows the client.
        bundles: AtomicBool,
        /// This many pings are left unanswered before `answer_pings` applies.
        lose_pings: AtomicUsize,
        /// When each ping arrived.
        pings: Mutex<Vec<Instant>>,
        /// Every client address a datagram came from.
        seen: Mutex<Vec<SocketAddr>>,
        /// The server's address validation: a `CookieEcho` is taken only
        /// from the address with a pending cookie, and pings are answered
        /// and bundles sent only to the confirmed address.
        strict: AtomicBool,
        /// The cookie goes out this much after the probe (strict mode).
        cookie_delay_ms: AtomicU64,
        /// What the WebSocket `Ping` body `[0x05]` clears ([`Fake::unbind`]):
        /// the old server also dropped a pending cookie, the fixed one only
        /// the confirmed address.
        unbind_clears_pending: AtomicBool,
        pending: Mutex<Option<SocketAddr>>,
        confirmed: Mutex<Option<SocketAddr>>,
    }

    impl Fake {
        /// The server got `[0x05]` over the WebSocket.
        fn unbind(&self) {
            *self.confirmed.lock().unwrap() = None;
            if self.unbind_clears_pending.load(Ordering::SeqCst) {
                *self.pending.lock().unwrap() = None;
            }
        }
    }

    /// A joined standalone driver whose UDP target is a fake server.
    async fn standalone(timing: Timing, fake: Arc<Fake>) -> (VoiceDriver, tokio::task::AbortHandle) {
        standalone_with(timing, fake, false).await
    }

    async fn standalone_with(timing: Timing, fake: Arc<Fake>, no_udp: bool) -> (VoiceDriver, tokio::task::AbortHandle) {
        let sock = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let port = sock.local_addr().unwrap().port();
        let channel = Channel { id: "ch".into(), category_id: "cat".into(), kind: ChannelKind::Voice, name: "Funk".into(), position: 0, e2e: false, restricted: false };
        let (_opus_tx, opus_rx) = mpsc::unbounded_channel();
        let (play_tx, _played) = mpsc::unbounded_channel();
        let io = VoiceIo { opus_rx, play_tx, bitrate: Arc::new(AtomicU32::new(0)) };
        let (driver, _join) = VoiceDriver::start(Identity::generate(), "me".into(), &channel, "ws://127.0.0.1:1/ws", io);
        let driver = driver.with_timing(timing);
        let mut driver = if no_udp { driver.without_udp() } else { driver };
        let sid = driver.sid().unwrap();
        let session = VoiceSession { sid: hex::encode(sid), key_c2s: B64.encode(C2S), key_s2c: B64.encode(S2C), udp_port: port, index: 1 };
        driver.on_server(&ServerMsg::VoiceJoined { req: 1, channel_id: "ch".into(), session, peers: vec![], secret: None }, &|_| None);
        let task = tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            let mut ctr = 0u64;
            let strict = fake.strict.load(Ordering::SeqCst);
            let mut client: Option<SocketAddr> = None;
            let mut tick = tokio::time::interval(Duration::from_millis(100));
            loop {
                tokio::select! {
                    r = sock.recv_from(&mut buf) => {
                        let Ok((n, from)) = r else { continue };
                        let Some((_, _, body)) = open_datagram(&C2S, &buf[..n]) else { continue };
                        fake.seen.lock().unwrap().push(from);
                        client = Some(from);
                        let parsed = parse_body(&body);
                        let lost = matches!(parsed, Some(Body::Ping)) && {
                            fake.pings.lock().unwrap().push(Instant::now());
                            // Only this task writes it.
                            let n = fake.lose_pings.load(Ordering::SeqCst);
                            fake.lose_pings.store(n.saturating_sub(1), Ordering::SeqCst);
                            n > 0
                        };
                        let confirmed = !strict || *fake.confirmed.lock().unwrap() == Some(from);
                        let reply = match parsed {
                            Some(Body::Probe) if strict && fake.answer_probes.load(Ordering::SeqCst) => {
                                *fake.pending.lock().unwrap() = Some(from);
                                ctr += 1;
                                let (s, c, delay) = (sock.clone(), ctr, fake.cookie_delay_ms.load(Ordering::SeqCst));
                                tokio::spawn(async move {
                                    tokio::time::sleep(Duration::from_millis(delay)).await;
                                    let _ = s.send_to(&seal_datagram(&S2C, &sid, c, &body_of(&Body::Cookie([9; 16]))), from).await;
                                });
                                None
                            }
                            Some(Body::Probe) if fake.answer_probes.load(Ordering::SeqCst) => Some(Body::Cookie([9; 16])),
                            Some(Body::CookieEcho(_)) if strict => {
                                let mut pending = fake.pending.lock().unwrap();
                                (*pending == Some(from)).then(|| {
                                    *pending = None;
                                    *fake.confirmed.lock().unwrap() = Some(from);
                                    Body::Ready
                                })
                            }
                            Some(Body::CookieEcho(_)) => Some(Body::Ready),
                            Some(Body::Ping) if !lost && confirmed && fake.answer_pings.load(Ordering::SeqCst) => Some(Body::Pong),
                            _ => None,
                        };
                        if let Some(b) = reply {
                            ctr += 1;
                            let _ = sock.send_to(&seal_datagram(&S2C, &sid, ctr, &body_of(&b)), from).await;
                        }
                    }
                    _ = tick.tick() => {
                        let to = if strict { *fake.confirmed.lock().unwrap() } else { client };
                        if let (Some(c), true) = (to, fake.bundles.load(Ordering::SeqCst)) {
                            ctr += 1;
                            let _ = sock.send_to(&seal_datagram(&S2C, &sid, ctr, &body_of(&Body::Bundle(&[]))), c).await;
                        }
                    }
                }
            }
        })
        .abort_handle();
        (driver, task)
    }

    /// Every output up to and including the first matching `pred`.
    async fn outputs_until(d: &mut VoiceDriver, secs: u64, pred: impl Fn(&DriverOut) -> bool) -> Vec<DriverOut> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        let mut all = Vec::new();
        loop {
            let o = tokio::time::timeout_at(deadline, d.next()).await.unwrap_or_else(|_| panic!("not within {secs} s; saw {all:?}"));
            let hit = pred(&o);
            all.push(o);
            if hit {
                return all;
            }
        }
    }

    fn is_transport(udp: bool) -> impl Fn(&DriverOut) -> bool {
        move |o| *o == DriverOut::Event(VoiceEvent::Transport { udp })
    }

    fn fast() -> Timing {
        Timing {
            probe_every: Duration::from_millis(100),
            decide_after: Duration::from_millis(500),
            reprobe_every: Duration::from_millis(300),
            ping_every: Duration::from_millis(500),
            pong_timeout: Duration::from_secs(1),
            ..Timing::PRODUCTION
        }
    }

    fn fake(probes: bool, pings: bool, bundles: bool) -> Arc<Fake> {
        let f = Fake::default();
        f.answer_probes.store(probes, Ordering::SeqCst);
        f.answer_pings.store(pings, Ordering::SeqCst);
        f.bundles.store(bundles, Ordering::SeqCst);
        Arc::new(f)
    }

    #[tokio::test]
    async fn the_fallback_signal_goes_out_with_the_transport_event() {
        // Nobody answers: the path is decided as fallback.
        let (mut d, _task) = standalone(fast(), fake(false, false, false)).await;
        let outs = outputs_until(&mut d, 5, is_transport(false)).await;
        let before = &outs[outs.len() - 2];
        assert_eq!(*before, DriverOut::SendBody(vec![0x05]), "the WS Ping body must come in the same step: {outs:?}");
    }

    #[tokio::test]
    async fn a_one_way_path_without_pongs_falls_back() {
        // Bundles keep arriving, but the server never hears our pings.
        let (mut d, _task) = standalone(fast(), fake(true, false, true)).await;
        outputs_until(&mut d, 5, is_transport(true)).await;
        let t0 = Instant::now();
        let outs = outputs_until(&mut d, 8, is_transport(false)).await;
        assert!(t0.elapsed() < Duration::from_secs(4), "took {:?}", t0.elapsed());
        assert!(outs.contains(&DriverOut::SendBody(vec![0x05])));
        // Control: with pongs the same path stays up.
        let (mut d, _task) = standalone(fast(), fake(true, true, true)).await;
        outputs_until(&mut d, 5, is_transport(true)).await;
        assert!(tokio::time::timeout(Duration::from_secs(3), outputs_until(&mut d, 60, is_transport(false))).await.is_err(), "fell back although pongs came");
    }

    #[tokio::test]
    async fn a_single_lost_pong_does_not_leave_udp() {
        // Production ratios, scaled down: keepalive 5x and deadline 3x the
        // liveness interval. Bundles every 100 ms keep receive silence short.
        let liveness = Duration::from_millis(300);
        let deadline = 3 * liveness;
        let timing = Timing { liveness_ping: liveness, ping_every: 5 * liveness, pong_timeout: deadline, ..fast() };
        let f = fake(true, true, true);
        f.lose_pings.store(1, Ordering::SeqCst);
        let (mut d, _task) = standalone(timing, f.clone()).await;
        outputs_until(&mut d, 5, is_transport(true)).await;
        // Well past the first keepalive ping plus its deadline.
        let window = 5 * liveness + 4 * deadline;
        let left = tokio::time::timeout(window, outputs_until(&mut d, 60, is_transport(false))).await;
        assert!(left.is_err(), "fell back after a single lost pong");
        let pings = f.pings.lock().unwrap().clone();
        assert!(!pings.is_empty(), "no ping at all");
        let retried = pings.iter().filter(|p| p.saturating_duration_since(pings[0]) < deadline).count();
        assert!(retried >= 2, "only {retried} ping(s) within the deadline after the lost one: {pings:?}");
    }

    /// Like [`outputs_until`], and every WebSocket `Ping` body reaches the
    /// fake server at once.
    async fn outputs_until_unbinding(d: &mut VoiceDriver, f: &Fake, secs: u64, pred: impl Fn(&DriverOut) -> bool) -> Vec<DriverOut> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        let mut all = Vec::new();
        loop {
            let o = tokio::time::timeout_at(deadline, d.next()).await.unwrap_or_else(|_| panic!("not within {secs} s; saw {all:?}"));
            if o == DriverOut::SendBody(vec![0x05]) {
                f.unbind();
            }
            let hit = pred(&o);
            all.push(o);
            if hit {
                return all;
            }
        }
    }

    #[tokio::test]
    async fn the_websocket_ping_does_not_undo_a_reprobe() {
        // The re-probe falls on every third WebSocket ping, as in production;
        // the cookie takes a moment, so a `[0x05]` sent with the probe lands
        // between probe and echo. Against both server behaviours of the
        // unbind, the client gets back onto UDP and stays there.
        let ws = Duration::from_millis(500);
        let timing = Timing {
            probe_every: Duration::from_millis(100),
            decide_after: Duration::from_millis(300),
            reprobe_every: 3 * ws,
            ws_ping_every: ws,
            probe_round: Duration::from_millis(400),
            ..Timing::PRODUCTION
        };
        for clears_pending in [true, false] {
            let f = fake(false, true, true);
            f.strict.store(true, Ordering::SeqCst);
            f.cookie_delay_ms.store(150, Ordering::SeqCst);
            f.unbind_clears_pending.store(clears_pending, Ordering::SeqCst);
            let (mut d, _task) = standalone(timing, f.clone()).await;
            outputs_until_unbinding(&mut d, &f, 5, is_transport(false)).await;
            f.answer_probes.store(true, Ordering::SeqCst);
            // Two re-probe rounds at most.
            let outs = outputs_until_unbinding(&mut d, &f, 4, is_transport(true)).await;
            let pings = outs.iter().filter(|o| **o == DriverOut::SendBody(vec![0x05])).count();
            assert!(pings > 0, "the fallback pinged the server: {outs:?}");
            // Back on UDP: no `[0x05]` any more, and the path holds.
            let held = tokio::time::timeout(Duration::from_secs(3), outputs_until_unbinding(&mut d, &f, 60, |o| {
                *o == DriverOut::SendBody(vec![0x05]) || *o == DriverOut::Event(VoiceEvent::Transport { udp: false })
            }))
            .await;
            assert!(held.is_err(), "left UDP again (unbind clears pending: {clears_pending}): {held:?}");
            assert!(f.confirmed.lock().unwrap().is_some());
        }
    }

    #[tokio::test]
    async fn a_failed_socket_is_bound_anew_at_the_next_probe() {
        let f = fake(true, true, true);
        let (mut d, _task) = standalone(fast(), f.clone()).await;
        outputs_until(&mut d, 5, is_transport(true)).await;
        let first = *f.seen.lock().unwrap().last().unwrap();
        for _ in 0..3 {
            d.on_recv(Err(io::Error::other("broken socket")));
        }
        outputs_until(&mut d, 5, is_transport(false)).await;
        outputs_until(&mut d, 5, is_transport(true)).await;
        let last = *f.seen.lock().unwrap().last().unwrap();
        assert_ne!(first.port(), last.port(), "a fresh socket");
    }

    #[tokio::test]
    async fn only_repeated_receive_errors_drop_the_socket() {
        let f = fake(true, true, true);
        let (mut d, _task) = standalone(fast(), f.clone()).await;
        outputs_until(&mut d, 5, is_transport(true)).await;
        let intact = |d: &VoiceDriver| d.on_udp() && d.link.as_ref().is_some_and(|l| l.socket.is_some());
        // An oversized datagram (Windows reports WSAEMSGSIZE) is no socket error.
        for _ in 0..5 {
            d.on_recv(Err(io::Error::from_raw_os_error(10040)));
        }
        assert!(intact(&d));
        // Two errors, then a datagram: the count starts over.
        for _ in 0..2 {
            d.on_recv(Err(io::Error::other("transient")));
        }
        assert!(intact(&d));
        d.on_recv(Ok((0, "127.0.0.1:9".parse().unwrap())));
        for _ in 0..2 {
            d.on_recv(Err(io::Error::other("transient")));
        }
        assert!(intact(&d));
        d.on_recv(Err(io::Error::other("the third in a row")));
        assert!(!d.on_udp());
        assert!(d.link.as_ref().is_some_and(|l| l.socket.is_none()), "dropped, bound anew at the next probe");
    }

    #[tokio::test]
    async fn without_udp_runs_on_the_websocket_only() {
        // Against a fake UDP server: nothing is ever sent there.
        let f = fake(true, true, true);
        let (driver, _task) = standalone_with(fast(), f.clone(), true).await;
        let mut d = driver;
        let outs = outputs_until(&mut d, 5, |o| matches!(o, DriverOut::Event(VoiceEvent::Transport { .. }))).await;
        assert_eq!(outs.last(), Some(&DriverOut::Event(VoiceEvent::Transport { udp: false })), "the first path is the fallback: {outs:?}");
        assert!(outs.contains(&DriverOut::SendBody(vec![0x05])), "{outs:?}");
        let joined_at = outs.iter().position(|o| matches!(o, DriverOut::Event(VoiceEvent::Joined { .. }))).expect("Joined");
        assert!(joined_at < outs.len() - 1, "Transport comes after Joined: {outs:?}");
        // A second of probe rounds and pings: still no UDP, never back to UDP.
        let quiet = tokio::time::timeout(Duration::from_secs(1), outputs_until(&mut d, 60, is_transport(true))).await;
        assert!(quiet.is_err(), "went to UDP");
        assert!(f.seen.lock().unwrap().is_empty(), "a datagram reached the UDP address");

        // Against the real server: frames flow both ways over the WebSocket.
        let (run, _d) = server(false).await;
        let ch = setup(&run, &[false]).await.remove(0);
        let mut a = bare_with(&run, "A", &ch, true).await;
        let mut b = bare(&run, "B", &ch).await;
        wait_event(&mut a, 5, |e| matches!(e, VoiceEvent::Transport { .. })).await;
        until_heard(&a, &mut b).await;
        until_heard(&b, &mut a).await;
        assert!(tokio::time::timeout(Duration::from_millis(500), wait_event(&mut a, 60, |e| matches!(e, VoiceEvent::Transport { udp: true }))).await.is_err());
        run.shutdown().await;
    }
}
