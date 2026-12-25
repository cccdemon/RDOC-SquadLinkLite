//! Voice media plane: the UDP socket, address validation, the rate limit,
//! the 10 ms bundling tick and the WebSocket fallback queue.
//!
//! The socket faces the internet and is read before anything is known about
//! the sender, so every check drops silently: an unknown session, a failed
//! AEAD, a replayed counter or an unexpected body gets no reply and costs no
//! memory that grows with the input. Nothing but a cookie is ever sent to an
//! address that has not echoed one; the cookie is smaller than the probe
//! that asked for it and goes out at most once per [`COOKIE_INTERVAL`] per
//! session.
//! A confirmed address that stays silent for [`UDP_ADDR_TTL`] is forgotten,
//! and a client can give it up itself (a bare `Ping` body over its
//! WebSocket); either way voice goes over the WebSocket until a new cookie
//! round confirms an address.
//!
//! The server never opens the inner frame: frames are queued and forwarded
//! byte-identical. There is no speaker cap; every frame that passes the
//! checks reaches every other occupant.
//!
//! Locking: the per-session state lives in [`VoiceHub`] (see its lock
//! notes). The receive loop takes the hub lock twice per datagram (key
//! lookup, then the update) and opens the datagram in between; the tick
//! takes it once to collect the frames and the listeners, then packs, seals
//! and sends outside it.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rand::RngCore;
use singularity_protocol::voice::{
    encode_body, open_datagram, pack_bundles, peek_sid, seal_datagram, Body, ReplayWindow, MAX_DATAGRAM_BYTES, OUTER_OVERHEAD,
    TARGET_CHANNEL,
};
use subtle::ConstantTimeEq;
use tokio::net::UdpSocket;
use tokio::sync::{watch, Notify};
use tokio::task::JoinHandle;

use crate::voice::{Key, VoiceHub};

/// The bundling interval.
pub const TICK: Duration = Duration::from_millis(10);
/// Frames a room keeps between two ticks; beyond it the oldest is dropped,
/// so a stalled tick cannot grow memory. Far above what a full channel
/// sends in one tick (100 speakers at 50 frames/s: about 50).
pub const ROOM_FRAMES_MAX: usize = 512;
/// At most one cookie per session in this time.
pub const COOKIE_INTERVAL: Duration = Duration::from_millis(200);
/// After a mode change, frames with the old mode's flag still pass this long.
pub const MODE_GRACE: Duration = Duration::from_secs(5);
/// Frames per second a sender may send, and the burst it may save up.
pub const RATE_PER_SEC: f64 = 60.0;
pub const RATE_BURST: f64 = 60.0;
/// Bodies a WebSocket listener may have waiting; the oldest go first.
pub const WS_QUEUE_BODIES: usize = 256;
/// Voice bodies a connection writes before it looks at its control
/// messages again.
pub const WS_SEND_BATCH: usize = 16;
/// A confirmed UDP address that sent no authenticated datagram for this
/// long gets no more voice; the session falls back to the WebSocket until
/// an address is confirmed again. Clients ping every 5 s of send silence.
pub const UDP_ADDR_TTL: Duration = Duration::from_secs(12);
/// The largest body that still fits a datagram after sealing.
pub const MAX_BODY: usize = MAX_DATAGRAM_BYTES - OUTER_OVERHEAD;
/// Kind and target byte in front of the inner frame of a `Frame` body.
pub(crate) const FRAME_HEAD: usize = 2;

/// Server-to-client sealing for one session: its own key and a counter
/// that only goes up (it is the AEAD nonce). No `Debug`: it holds the key.
pub(crate) struct Outbound {
    sid: [u8; 8],
    key: Key,
    ctr: AtomicU64,
}

impl Outbound {
    /// Seals `body` under the next counter; each call uses a new one.
    pub(crate) fn seal(&self, body: &[u8]) -> Vec<u8> {
        let ctr = self.ctr.fetch_add(1, Ordering::Relaxed);
        seal_datagram(&self.key, &self.sid, ctr, body)
    }
}

#[derive(Default)]
struct QueueState {
    /// The voice session the queued bodies belong to; 0 = none.
    serial: u64,
    bodies: VecDeque<Vec<u8>>,
}

/// A connection's voice bodies for the WebSocket fallback: bounded, the
/// oldest dropped when full, separate from the control channel (which is
/// never dropped). Bound to one voice session at a time, so bundles of an
/// ended session are never delivered into the next one.
#[derive(Default)]
pub struct VoiceQueue {
    state: Mutex<QueueState>,
    ready: Notify,
}

impl VoiceQueue {
    /// Binds the queue to session `serial` (0 = no session) and drops
    /// everything queued for the previous one.
    pub fn reset(&self, serial: u64) {
        let mut q = self.state.lock().unwrap();
        q.serial = serial;
        q.bodies.clear();
    }

    /// Queues a body of session `serial`; ignored if the queue is bound to
    /// another session by now.
    pub fn push(&self, serial: u64, body: Vec<u8>) {
        {
            let mut q = self.state.lock().unwrap();
            if q.serial != serial || serial == 0 {
                return;
            }
            if q.bodies.len() >= WS_QUEUE_BODIES {
                q.bodies.pop_front();
            }
            q.bodies.push_back(body);
        }
        self.ready.notify_one();
    }

    /// Up to `max` bodies, oldest first. If more are left, the next
    /// [`VoiceQueue::ready`] resolves at once.
    pub fn take(&self, max: usize) -> Vec<Vec<u8>> {
        let (out, more) = {
            let mut q = self.state.lock().unwrap();
            let n = q.bodies.len().min(max);
            let out: Vec<Vec<u8>> = q.bodies.drain(..n).collect();
            (out, !q.bodies.is_empty())
        };
        if more {
            self.ready.notify_one();
        }
        out
    }

    /// Resolves after a push (also one that happened before the call and
    /// was not waited for yet).
    pub async fn ready(&self) {
        self.ready.notified().await;
    }
}

/// Where a listener's voice goes this tick.
pub(crate) enum Dest {
    Udp(SocketAddr),
    /// The connection's queue and the session the bodies belong to.
    Ws(Arc<VoiceQueue>, u64),
}

struct Bucket {
    tokens: f64,
    at: Instant,
}

/// A voice session's media state. No `Debug`: it holds the outbound key.
pub(crate) struct Media {
    pub serial: u64,
    replay: ReplayWindow,
    confirmed: Option<SocketAddr>,
    /// Last authenticated datagram from `confirmed`.
    last_seen: Instant,
    pending: Option<(SocketAddr, [u8; 16])>,
    last_cookie: Option<Instant>,
    bucket: Bucket,
    pub out: Arc<Outbound>,
    pub ws: Arc<VoiceQueue>,
}

impl Media {
    pub(crate) fn new(serial: u64, sid: [u8; 8], key_s2c: Key, ws: Arc<VoiceQueue>) -> Self {
        Media {
            serial,
            replay: ReplayWindow::new(),
            confirmed: None,
            last_seen: Instant::now(),
            pending: None,
            last_cookie: None,
            bucket: Bucket { tokens: RATE_BURST, at: Instant::now() },
            out: Arc::new(Outbound { sid, key: key_s2c, ctr: AtomicU64::new(0) }),
            ws,
        }
    }

    /// True (and recorded) for a counter not seen before.
    pub(crate) fn replay_ok(&mut self, ctr: u64) -> bool {
        self.replay.check_and_set(ctr)
    }

    /// Forgets the confirmed address if it stayed silent for
    /// [`UDP_ADDR_TTL`]; true if this call forgot it.
    pub(crate) fn expire(&mut self, now: Instant) -> bool {
        if self.confirmed.is_some() && now.saturating_duration_since(self.last_seen) >= UDP_ADDR_TTL {
            self.confirmed = None;
            return true;
        }
        false
    }

    /// The confirmed address, unless it expired (then it is forgotten).
    pub(crate) fn live_confirmed(&mut self, now: Instant) -> Option<SocketAddr> {
        self.expire(now);
        self.confirmed
    }

    /// An authenticated datagram arrived from `from`: keeps a confirmed
    /// address alive.
    pub(crate) fn seen(&mut self, from: SocketAddr, now: Instant) {
        if self.live_confirmed(now) == Some(from) {
            self.last_seen = self.last_seen.max(now);
        }
    }

    /// The client gave up on UDP: voice goes over the WebSocket until an
    /// address is confirmed again. A cookie round in flight is left alone:
    /// the client repeats this message while it is on the fallback, and one
    /// that crosses its own re-probe must not void that probe's cookie. True
    /// if an address was confirmed until now.
    pub(crate) fn unbind(&mut self) -> bool {
        self.confirmed.take().is_some()
    }

    /// Whether `from` is the live confirmed address.
    pub(crate) fn is_confirmed(&mut self, from: SocketAddr, now: Instant) -> bool {
        self.live_confirmed(now) == Some(from)
    }

    /// Test only: makes the confirmed address look silent for `by` longer.
    #[cfg(test)]
    pub(crate) fn backdate(&mut self, by: Duration) {
        if let Some(t) = self.last_seen.checked_sub(by) {
            self.last_seen = t;
        }
    }

    pub(crate) fn dest(&mut self, now: Instant) -> Dest {
        match self.live_confirmed(now) {
            Some(a) => Dest::Udp(a),
            None => Dest::Ws(self.ws.clone(), self.serial),
        }
    }

    /// One frame's worth of the rate limit; false when it is used up.
    pub(crate) fn take_token(&mut self, now: Instant) -> bool {
        let b = &mut self.bucket;
        let elapsed = now.saturating_duration_since(b.at).as_secs_f64();
        b.tokens = (b.tokens + elapsed * RATE_PER_SEC).min(RATE_BURST);
        b.at = b.at.max(now);
        if b.tokens >= 1.0 {
            b.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    /// Address validation and keepalive for an authenticated control body
    /// from `from`: the reply body and where it goes, if any.
    ///
    /// - `Probe` from the confirmed address: `Ready` (the last one may have
    ///   been lost). From any other address: a fresh random cookie, at most
    ///   once per [`COOKIE_INTERVAL`]; it replaces any earlier pending one.
    /// - `CookieEcho` from the address the pending cookie went to, with that
    ///   cookie: the address becomes the confirmed one, `Ready`.
    /// - `Ping` from the confirmed address: `Pong`.
    /// - Anything else: nothing.
    pub(crate) fn control(&mut self, from: SocketAddr, body: &Body, now: Instant) -> Option<(SocketAddr, Vec<u8>)> {
        let reply = match body {
            Body::Probe if self.confirmed == Some(from) => Body::Ready,
            Body::Probe => {
                if self.last_cookie.is_some_and(|t| now.saturating_duration_since(t) < COOKIE_INTERVAL) {
                    return None;
                }
                let mut cookie = [0u8; 16];
                rand::rngs::OsRng.fill_bytes(&mut cookie);
                self.pending = Some((from, cookie));
                self.last_cookie = Some(now);
                Body::Cookie(cookie)
            }
            Body::CookieEcho(echo) => {
                let (addr, cookie) = self.pending?;
                if addr != from || !bool::from(cookie.ct_eq(echo)) {
                    return None;
                }
                self.pending = None;
                self.confirmed = Some(from);
                self.last_seen = now;
                Body::Ready
            }
            Body::Ping if self.confirmed == Some(from) => Body::Pong,
            _ => return None,
        };
        let mut out = Vec::new();
        encode_body(&reply, &mut out);
        Some((from, out))
    }
}

/// Running totals of what the router handed over since it started. No
/// content, no keys, nothing about who talks to whom: counts only.
#[derive(Default)]
struct Counters {
    ticks: AtomicU64,
    /// Voice frames packed into datagrams, and into WebSocket bodies.
    udp_frames: AtomicU64,
    ws_frames: AtomicU64,
    ws_bodies: AtomicU64,
    /// Voice datagrams: taken by the OS, their bytes, dropped for a full
    /// send buffer, dropped for another error.
    datagrams: AtomicU64,
    bytes: AtomicU64,
    full: AtomicU64,
    failed: AtomicU64,
    /// Send system calls for voice datagrams, and batch calls that took
    /// only a part.
    calls: AtomicU64,
    partial: AtomicU64,
    /// Direct replies (cookie, `Ready`, `Pong`): sent, and dropped.
    replies: AtomicU64,
    replies_dropped: AtomicU64,
}

/// A copy of the router's counters at one moment (totals since start).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct VoiceStats {
    pub ticks: u64,
    pub udp_frames: u64,
    pub ws_frames: u64,
    pub ws_bodies: u64,
    pub datagrams: u64,
    pub bytes: u64,
    pub full: u64,
    pub failed: u64,
    pub calls: u64,
    pub partial: u64,
    pub replies: u64,
    pub replies_dropped: u64,
}

impl VoiceStats {
    /// What happened since `earlier`.
    pub fn since(&self, earlier: &VoiceStats) -> VoiceStats {
        VoiceStats {
            ticks: self.ticks - earlier.ticks,
            udp_frames: self.udp_frames - earlier.udp_frames,
            ws_frames: self.ws_frames - earlier.ws_frames,
            ws_bodies: self.ws_bodies - earlier.ws_bodies,
            datagrams: self.datagrams - earlier.datagrams,
            bytes: self.bytes - earlier.bytes,
            full: self.full - earlier.full,
            failed: self.failed - earlier.failed,
            calls: self.calls - earlier.calls,
            partial: self.partial - earlier.partial,
            replies: self.replies - earlier.replies,
            replies_dropped: self.replies_dropped - earlier.replies_dropped,
        }
    }

    /// One log line for an interval of `secs` seconds.
    pub fn line(&self, secs: u64) -> String {
        format!(
            "voice stats {secs}s: ticks={} udp_frames={} datagrams={} bytes={} send_calls={} partial={} dropped_full={} dropped_error={} ws_frames={} ws_bodies={} replies={} replies_dropped={}",
            self.ticks, self.udp_frames, self.datagrams, self.bytes, self.calls, self.partial, self.full, self.failed, self.ws_frames, self.ws_bodies, self.replies, self.replies_dropped
        )
    }
}

/// The media plane: the hub's state plus the UDP socket.
#[derive(Clone)]
pub struct VoiceRouter {
    hub: VoiceHub,
    socket: Arc<UdpSocket>,
    counters: Arc<Counters>,
    /// Voice datagrams per send call (1: one by one).
    batch: usize,
    stats_secs: u64,
}

impl VoiceRouter {
    pub fn new(hub: VoiceHub, socket: Arc<UdpSocket>) -> Self {
        VoiceRouter { hub, socket, counters: Arc::default(), batch: 1, stats_secs: 0 }
    }

    /// `batch` voice datagrams per send call (more than one needs Linux and
    /// is one by one elsewhere), and a line of counters in the log every
    /// `stats_secs` seconds (0: none).
    pub fn with_send(mut self, batch: usize, stats_secs: u64) -> Self {
        self.batch = if cfg!(target_os = "linux") { batch.clamp(1, crate::voice_send::MAX_BATCH) } else { 1 };
        self.stats_secs = stats_secs;
        self
    }

    /// Voice datagrams per send call as in force on this platform.
    pub fn send_batch(&self) -> usize {
        self.batch
    }

    /// The counters right now (totals since start).
    pub fn stats(&self) -> VoiceStats {
        let c = &self.counters;
        let get = |a: &AtomicU64| a.load(Ordering::Relaxed);
        VoiceStats {
            ticks: get(&c.ticks),
            udp_frames: get(&c.udp_frames),
            ws_frames: get(&c.ws_frames),
            ws_bodies: get(&c.ws_bodies),
            datagrams: get(&c.datagrams),
            bytes: get(&c.bytes),
            full: get(&c.full),
            failed: get(&c.failed),
            calls: get(&c.calls),
            partial: get(&c.partial),
            replies: get(&c.replies),
            replies_dropped: get(&c.replies_dropped),
        }
    }

    /// One received datagram (already bounded to `MAX_DATAGRAM_BYTES`).
    pub async fn on_datagram(&self, from: SocketAddr, dgram: &[u8]) {
        let Some(sid) = peek_sid(dgram) else { return };
        let Some((serial, key)) = self.hub.udp_key(&sid) else { return };
        let Some((_, ctr, body)) = open_datagram(&key, dgram) else { return };
        drop(key);
        if let Some(reply) = self.hub.udp_in(&sid, serial, ctr, from, body, Instant::now()) {
            let d = reply.out.seal(&reply.body);
            self.send_to(&d, reply.to);
        }
    }

    /// Writes one direct reply (cookie, `Ready`, `Pong`), on its own and
    /// at once, whatever the voice tick is doing. Never waits: with the
    /// send buffer full it is dropped and counted; every reply answers a
    /// message the client repeats until it is answered.
    fn send_to(&self, d: &[u8], to: SocketAddr) {
        #[cfg(feature = "test-hooks")]
        if self.hub.hooks().udp_paused() {
            return;
        }
        let counter = match self.socket.try_send_to(d, to) {
            Ok(_) => &self.counters.replies,
            Err(_) => &self.counters.replies_dropped,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    /// One bundling round: every frame queued since the last one goes to
    /// every other occupant of its room, bundled. `out` is a scratch buffer
    /// reused across ticks.
    pub async fn tick(&self, out: &mut Vec<(SocketAddr, Vec<u8>)>) {
        let tick = self.hub.take_tick();
        for room in &tick.rooms {
            for l in &room.listeners {
                // The room's frames (never the listener's own), then the
                // whisper frames addressed to this listener.
                let room_frames =
                    room.frames.iter().filter(|(s, _)| *s != l.index).map(|(s, body)| (*s, TARGET_CHANNEL, &body[FRAME_HEAD..]));
                let whispers = l.whispers.iter().filter_map(|&i| tick.whispers.get(i as usize)).map(|w| (w.index, w.slot, &w.body[FRAME_HEAD..]));
                let mut frames = 0u64;
                let counted = room_frames.chain(whispers).inspect(|_| frames += 1);
                let mut bodies = 0u64;
                for body in pack_bundles(counted, MAX_BODY) {
                    bodies += 1;
                    match &l.dest {
                        Dest::Udp(addr) => out.push((*addr, l.out.seal(&body))),
                        Dest::Ws(q, serial) => q.push(*serial, body),
                    }
                }
                let c = &self.counters;
                match &l.dest {
                    Dest::Udp(_) => c.udp_frames.fetch_add(frames, Ordering::Relaxed),
                    Dest::Ws(..) => {
                        c.ws_bodies.fetch_add(bodies, Ordering::Relaxed);
                        c.ws_frames.fetch_add(frames, Ordering::Relaxed)
                    }
                };
            }
        }
        self.counters.ticks.fetch_add(1, Ordering::Relaxed);
        self.flush(out);
    }

    /// The one place outbound voice datagrams are written: everything a
    /// tick produced, in order, at once. Nothing is kept for the next tick;
    /// what the OS does not take now is dropped and counted (see
    /// `voice_send::send_batched` for the rules). Leaves `out` empty.
    fn flush(&self, out: &mut Vec<(SocketAddr, Vec<u8>)>) {
        #[cfg(feature = "test-hooks")]
        if self.hub.hooks().udp_paused() {
            out.clear();
            return;
        }
        let one = &mut |d: &(SocketAddr, Vec<u8>)| self.socket.try_send_to(&d.1, d.0).map(|_| ());
        #[cfg(target_os = "linux")]
        let sent = crate::voice_send::send_batched(out, self.batch, &mut |b| crate::voice_send::sendmmsg(&self.socket, b), one);
        #[cfg(not(target_os = "linux"))]
        let sent = crate::voice_send::send_batched(out, 1, &mut |_| Err(std::io::ErrorKind::Unsupported.into()), one);
        out.clear();
        let c = &self.counters;
        c.datagrams.fetch_add(sent.accepted, Ordering::Relaxed);
        c.bytes.fetch_add(sent.bytes, Ordering::Relaxed);
        c.calls.fetch_add(sent.calls, Ordering::Relaxed);
        c.partial.fetch_add(sent.partial, Ordering::Relaxed);
        c.failed.fetch_add(sent.failed, Ordering::Relaxed);
        let total = c.full.fetch_add(sent.full, Ordering::Relaxed) + sent.full;
        if sent.full > 0 {
            tracing::debug!("voice udp send buffer full: dropped {} datagrams this tick, {total} in all", sent.full);
        }
    }
}

/// The voice socket's receive and send buffers are raised to this (best
/// effort: the OS may cap it, e.g. Linux at `net.core.rmem_max`/`wmem_max`).
pub const SOCKET_BUFFER_BYTES: usize = 4 * 1024 * 1024;

/// Raises the socket's buffers to [`SOCKET_BUFFER_BYTES`] where the OS
/// allows it and logs what it got. A refusal is not an error.
pub fn tune_socket(socket: &std::net::UdpSocket) {
    let s = socket2::SockRef::from(socket);
    if let Err(e) = s.set_recv_buffer_size(SOCKET_BUFFER_BYTES) {
        tracing::debug!("voice udp: raising the receive buffer: {e}");
    }
    if let Err(e) = s.set_send_buffer_size(SOCKET_BUFFER_BYTES) {
        tracing::debug!("voice udp: raising the send buffer: {e}");
    }
    let got = |r: std::io::Result<usize>| r.map_or_else(|e| format!("unknown ({e})"), |n| n.to_string());
    tracing::debug!(
        "voice udp buffers: receive {} bytes, send {} bytes (asked for {SOCKET_BUFFER_BYTES})",
        got(s.recv_buffer_size()),
        got(s.send_buffer_size())
    );
}

/// `WSAEMSGSIZE`: Windows fails a receive whose datagram was larger than the
/// buffer (and discards the datagram). No other platform uses this number
/// as an error code (errno values are far smaller), so it is matched
/// everywhere, which keeps the rule testable on Linux.
const WSAEMSGSIZE: i32 = 10040;

/// Whether a receive error counts towards the back-off. Errors caused by
/// one datagram rather than by the socket do not: `ConnectionReset`
/// (Windows reports an ICMP port-unreachable for an earlier send that way)
/// and an oversized datagram (`WSAEMSGSIZE` on Windows; Linux truncates it
/// silently and the length check drops it).
fn counts_towards_backoff(e: &std::io::Error) -> bool {
    e.kind() != std::io::ErrorKind::ConnectionReset && e.raw_os_error() != Some(WSAEMSGSIZE)
}

/// Watches the voice tasks. One that ends before shutdown was signalled
/// (returned, panicked or was cancelled) leaves the server without voice:
/// that is logged as an error and reported through `fatal`, which makes
/// the process stop. Returns once every task has ended.
pub(crate) async fn supervise(tasks: Vec<(&'static str, JoinHandle<()>)>, stop: watch::Receiver<bool>, fatal: watch::Sender<Option<String>>) {
    let mut running: futures::stream::FuturesUnordered<_> = tasks.into_iter().map(|(name, h)| async move { (name, h.await) }).collect();
    while let Some((name, ended)) = futures::StreamExt::next(&mut running).await {
        if *stop.borrow() {
            continue;
        }
        let how = match ended {
            Ok(()) => "ended",
            Err(e) if e.is_panic() => "panicked",
            Err(_) => "was cancelled",
        };
        let why = format!("the voice {name} task {how} before shutdown");
        tracing::error!("{why}: stopping the server");
        fatal.send_if_modified(|f| {
            let first = f.is_none();
            if first {
                *f = Some(why.clone());
            }
            first
        });
    }
}

/// Resolves once shutdown has been signalled (or the signal is gone).
async fn stopped(mut stop: watch::Receiver<bool>) {
    let _ = stop.wait_for(|v| *v).await;
}

/// Reads the socket until shutdown. Datagrams longer than
/// `MAX_DATAGRAM_BYTES` are dropped. Receive errors are skipped; after
/// several in a row the loop pauses briefly, so a persistent error cannot
/// spin a core. Errors that concern one datagram, not the socket (see
/// [`counts_towards_backoff`]), are skipped without counting.
pub async fn recv_loop(router: VoiceRouter, stop: watch::Receiver<bool>) {
    let stopped = stopped(stop);
    tokio::pin!(stopped);
    let mut buf = [0u8; MAX_DATAGRAM_BYTES + 1];
    let mut errors = 0u32;
    loop {
        tokio::select! {
            _ = &mut stopped => break,
            got = router.socket.recv_from(&mut buf) => match got {
                Ok((n, from)) => {
                    errors = 0;
                    if n <= MAX_DATAGRAM_BYTES {
                        router.on_datagram(from, &buf[..n]).await;
                    }
                }
                Err(e) if !counts_towards_backoff(&e) => {}
                Err(e) => {
                    tracing::debug!("voice udp receive: {e}");
                    errors = errors.saturating_add(1);
                    if errors >= 3 {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                }
            },
        }
    }
}

/// Runs [`VoiceRouter::tick`] every [`TICK`] until shutdown. An overrun
/// skips the missed ticks instead of queueing them.
pub async fn tick_loop(router: VoiceRouter, stop: watch::Receiver<bool>) {
    let stopped = stopped(stop);
    tokio::pin!(stopped);
    let mut every = tokio::time::interval(TICK);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // The counters' line, if asked for; otherwise this branch never fires.
    let secs = router.stats_secs;
    let mut report = tokio::time::interval(Duration::from_secs(secs.max(1)));
    report.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last = router.stats();
    let mut out = Vec::new();
    loop {
        tokio::select! {
            _ = &mut stopped => break,
            _ = every.tick() => router.tick(&mut out).await,
            _ = report.tick(), if secs > 0 => {
                let now = router.stats();
                tracing::info!("{}", now.since(&last).line(secs));
                last = now;
            }
        }
    }
}

/// Starts the receive loop and the tick under a supervisor (see
/// [`supervise`]); the returned task ends once both ended on shutdown.
pub fn spawn_tasks(router: VoiceRouter, stop: watch::Receiver<bool>, fatal: watch::Sender<Option<String>>) -> JoinHandle<()> {
    let tasks = vec![
        ("udp receive", tokio::spawn(recv_loop(router.clone(), stop.clone()))),
        ("tick", tokio::spawn(tick_loop(router, stop.clone()))),
    ];
    tokio::spawn(supervise(tasks, stop, fatal))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use base64::{engine::general_purpose::STANDARD as B64, Engine};
    use singularity_protocol::voice::*;
    use singularity_protocol::*;
    use tokio::net::UdpSocket;

    use super::*;
    use crate::test_util::*;
    use crate::voice::Perms;
    use crate::ws::tests::{ask, is_ok, joined, next_voice, settle, target_set, voice_join, world};
    use crate::Running;

    const SPEAK: Perms = Perms { speak: true, whisper_channel: false, commander: false };

    fn key(b64: &str) -> [u8; 32] {
        B64.decode(b64).unwrap().try_into().unwrap()
    }

    /// One client's UDP side of a voice session.
    struct VoiceClient {
        sock: Arc<UdpSocket>,
        server: SocketAddr,
        sid: [u8; 8],
        c2s: [u8; 32],
        s2c: [u8; 32],
        ctr: u64,
        index: u16,
    }

    impl VoiceClient {
        async fn new(server: SocketAddr, s: &VoiceSession) -> Self {
            VoiceClient {
                sock: Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap()),
                server,
                sid: parse_sid(&s.sid).unwrap(),
                c2s: key(&s.key_c2s),
                s2c: key(&s.key_s2c),
                ctr: 0,
                index: s.index,
            }
        }

        async fn for_run(run: &Running, s: &VoiceSession) -> Self {
            assert_eq!(s.udp_port, run.voice_addr.port(), "port 0: the session names the bound port");
            Self::new(SocketAddr::from(([127, 0, 0, 1], s.udp_port)), s).await
        }

        /// The next outer datagram of this session (counter advanced).
        fn seal(&mut self, body: &Body) -> Vec<u8> {
            let mut b = Vec::new();
            encode_body(body, &mut b);
            let d = seal_datagram(&self.c2s, &self.sid, self.ctr, &b);
            self.ctr += 1;
            d
        }

        async fn send_on(&mut self, sock: &UdpSocket, body: &Body<'_>) {
            let d = self.seal(body);
            sock.send_to(&d, self.server).await.unwrap();
        }

        async fn send(&mut self, body: &Body<'_>) {
            let sock = self.sock.clone();
            self.send_on(&sock, body).await;
        }

        /// The next datagram on `sock` as raw bytes, or None after `ms`.
        async fn recv_raw(sock: &UdpSocket, ms: u64) -> Option<Vec<u8>> {
            let mut buf = [0u8; 2048];
            let (n, _) = tokio::time::timeout(Duration::from_millis(ms), sock.recv_from(&mut buf)).await.ok()?.unwrap();
            Some(buf[..n].to_vec())
        }

        /// The next datagram on `sock`, opened: (counter, body).
        async fn recv_on(&self, sock: &UdpSocket, ms: u64) -> Option<(u64, Vec<u8>)> {
            let d = Self::recv_raw(sock, ms).await?;
            let (sid, ctr, body) = open_datagram(&self.s2c, &d).expect("the server seals with key_s2c");
            assert_eq!(sid, self.sid);
            Some((ctr, body))
        }

        async fn probe_until_ready_on(&mut self, sock: &UdpSocket) {
            for _ in 0..8 {
                self.send_on(sock, &Body::Probe).await;
                while let Some((_, b)) = self.recv_on(sock, 250).await {
                    match parse_body(&b) {
                        Some(Body::Cookie(c)) => self.send_on(sock, &Body::CookieEcho(c)).await,
                        Some(Body::Ready) => return,
                        _ => {}
                    }
                }
            }
            panic!("no Ready");
        }

        async fn probe_until_ready(&mut self) {
            let sock = self.sock.clone();
            self.probe_until_ready_on(&sock).await;
        }

        /// Sends one frame; returns its inner bytes.
        async fn send_frame(&mut self, counter: u32, payload: &[u8]) -> Vec<u8> {
            let body = frame_body(false, counter, payload);
            let d = {
                let d = seal_datagram(&self.c2s, &self.sid, self.ctr, &body);
                self.ctr += 1;
                d
            };
            self.sock.send_to(&d, self.server).await.unwrap();
            body[FRAME_HEAD..].to_vec()
        }

        /// Every bundled frame that arrives on `sock` until it is quiet for `ms`.
        async fn recv_frames_on(&self, sock: &UdpSocket, ms: u64) -> Vec<(u16, Vec<u8>)> {
            let mut got = Vec::new();
            while let Some((_, b)) = self.recv_on(sock, ms).await {
                if let Some(Body::Bundle(raw)) = parse_body(&b) {
                    got.extend(bundle_entries(raw).map(|(s, _, i)| (s, inner_bytes(&i))));
                }
            }
            got
        }

        async fn recv_frames(&self, ms: u64) -> Vec<(u16, Vec<u8>)> {
            self.recv_frames_on(&self.sock, ms).await
        }

        /// Sends one frame to `slot`; returns its inner bytes.
        async fn send_to_slot(&mut self, slot: u8, e2e: bool, counter: u32, payload: &[u8]) -> Vec<u8> {
            let body = slot_body(slot, e2e, counter, payload);
            let d = seal_datagram(&self.c2s, &self.sid, self.ctr, &body);
            self.ctr += 1;
            self.sock.send_to(&d, self.server).await.unwrap();
            body[FRAME_HEAD..].to_vec()
        }

        /// Every bundled entry with its slot, until quiet for `ms`.
        async fn recv_entries(&self, ms: u64) -> Vec<(u16, u8, Vec<u8>)> {
            let mut got = Vec::new();
            while let Some((_, b)) = self.recv_on(&self.sock, ms).await {
                if let Some(Body::Bundle(raw)) = parse_body(&b) {
                    got.extend(bundle_entries(raw).map(|(s, slot, i)| (s, slot, inner_bytes(&i))));
                }
            }
            got
        }
    }

    fn inner_bytes(i: &Inner) -> Vec<u8> {
        let mut v = Vec::new();
        encode_inner(i, &mut v);
        v
    }

    /// A `Frame` body (target 0) with the given inner fields.
    fn frame_body(e2e: bool, counter: u32, payload: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        encode_body(&Body::Frame { target: TARGET_CHANNEL, inner: Inner { e2e, epoch: epoch(1, 0), counter, sealed: payload } }, &mut b);
        b
    }

    fn payload(n: u32) -> Vec<u8> {
        vec![n as u8; 40]
    }

    /// A `Frame` body for any slot.
    fn slot_body(slot: u8, e2e: bool, counter: u32, payload: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        encode_body(&Body::Frame { target: slot, inner: Inner { e2e, epoch: epoch(1, 0), counter, sealed: payload } }, &mut b);
        b
    }

    /// Like [`ws_frames`], with the slot of every entry.
    async fn ws_entries(c: &mut TestClient, ms: u64) -> Vec<(u16, u8, Vec<u8>)> {
        let mut got = Vec::new();
        while let Some(b) = c.next_binary(ms).await {
            let Some(Body::Bundle(raw)) = parse_body(&b) else { panic!("not a bundle") };
            got.extend(bundle_entries(raw).map(|(s, slot, i)| (s, slot, inner_bytes(&i))));
        }
        got
    }

    #[tokio::test]
    async fn whisper_frames_arrive_over_udp_and_over_the_fallback() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C"]).await;
        let (v1, v2) = (w.v1.id.clone(), w.v2.id.clone());
        let (b_id, c_id) = (w.m[1].1.clone(), w.m[2].1.clone());
        // Sender in one standard channel, both recipients in another one.
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v2).await;
        session(&mut w.m[2].0, &v2).await;
        assert!(matches!(target_set(&mut w.m[0].0, 3, &[], &[&b_id, &c_id]).await, ServerMsg::VoiceTarget { .. }));
        for (c, _) in &mut w.m {
            settle(c).await;
        }
        // B listens on UDP; C never probes and gets its voice over the WebSocket.
        let (mut a, mut b) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await);
        a.probe_until_ready().await;
        b.probe_until_ready().await;

        // Up over UDP.
        let inner = a.send_to_slot(3, true, 1, &payload(1)).await;
        assert_eq!(b.recv_entries(300).await, vec![(sa.index, 3, inner.clone())], "byte-identical, with the sender's index and the slot");
        assert_eq!(ws_entries(&mut w.m[2].0, 300).await, vec![(sa.index, 3, inner)]);

        // Up over the WebSocket (the sender's UDP path is gone).
        ws_unbind(&mut w.m[0].0).await;
        let body = slot_body(3, true, 2, &payload(2));
        w.m[0].0.send_binary(body.clone()).await;
        let inner = body[FRAME_HEAD..].to_vec();
        assert_eq!(b.recv_entries(300).await, vec![(sa.index, 3, inner.clone())]);
        assert_eq!(ws_entries(&mut w.m[2].0, 300).await, vec![(sa.index, 3, inner)]);
    }

    #[tokio::test]
    async fn non_recipient_gets_no_frame() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C"]).await;
        let (v1, v2) = (w.v1.id.clone(), w.v2.id.clone());
        let (b_id, c_id) = (w.m[1].1.clone(), w.m[2].1.clone());
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v2).await;
        let sc = session(&mut w.m[2].0, &v2).await;
        // The owner sits in the sender's own channel.
        let so = session(&mut w.o, &v1).await;
        assert!(matches!(target_set(&mut w.m[0].0, 1, &[], &[&b_id]).await, ServerMsg::VoiceTarget { .. }));
        let mut a = VoiceClient::for_run(&run, &sa).await;
        let mut b = VoiceClient::for_run(&run, &sb).await;
        let mut c = VoiceClient::for_run(&run, &sc).await;
        let mut o = VoiceClient::for_run(&run, &so).await;
        for v in [&mut a, &mut b, &mut c, &mut o] {
            v.probe_until_ready().await;
        }
        // Only the listed one: not its channel neighbour, not the sender's channel.
        let inner = a.send_to_slot(1, true, 1, &payload(1)).await;
        assert_eq!(b.recv_entries(300).await, vec![(sa.index, 1, inner)]);
        assert!(c.recv_entries(150).await.is_empty(), "same channel as the recipient, not listed");
        assert!(o.recv_entries(150).await.is_empty(), "a whisper is not heard in the sender's own channel");
        // Without the E2E flag, to a slot without a list, to the command slot
        // without the status: dropped, and never forwarded to the channel.
        a.send_to_slot(1, false, 2, &payload(2)).await;
        a.send_to_slot(2, true, 3, &payload(3)).await;
        a.send_to_slot(TARGET_COMMAND, true, 4, &payload(4)).await;
        for v in [&b, &c, &o] {
            assert!(v.recv_entries(150).await.is_empty());
        }
        // The list changes: the one who fell out hears nothing more, at once.
        assert!(matches!(target_set(&mut w.m[0].0, 1, &[], &[&c_id]).await, ServerMsg::VoiceTarget { .. }));
        let inner = a.send_to_slot(1, true, 5, &payload(5)).await;
        assert_eq!(c.recv_entries(300).await, vec![(sa.index, 1, inner)]);
        assert!(b.recv_entries(150).await.is_empty());
        // The channel itself still works as before.
        let inner = a.send_frame(6, &payload(6)).await;
        assert_eq!(o.recv_entries(300).await, vec![(sa.index, TARGET_CHANNEL, inner)]);
    }

    /// Every WebSocket voice body's frames until `ms` pass without one.
    async fn ws_frames(c: &mut TestClient, ms: u64) -> Vec<(u16, Vec<u8>)> {
        let mut got = Vec::new();
        while let Some(b) = c.next_binary(ms).await {
            assert_eq!(b[0], 0x11, "the server sends bundles");
            let Some(Body::Bundle(raw)) = parse_body(&b) else { panic!("not a bundle") };
            got.extend(bundle_entries(raw).map(|(s, _, i)| (s, inner_bytes(&i))));
        }
        got
    }

    /// Joins `c` to `ch`; returns the session (events after the reply drained).
    async fn session(c: &mut TestClient, ch: &str) -> VoiceSession {
        let (s, _, _) = joined(voice_join(c, ch).await);
        s
    }

    #[tokio::test]
    async fn tick_packs_room_frames_then_whispers() {
        let hub = VoiceHub::new(10, 9000);
        let router = VoiceRouter::new(hub.clone(), Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap()));
        let chan = |id: &str| Channel { id: id.into(), category_id: "c".into(), kind: ChannelKind::Voice, name: id.into(), position: 0, e2e: false, restricted: false };
        let queues: Vec<Arc<VoiceQueue>> = (0..3).map(|_| Arc::new(VoiceQueue::default())).collect();
        let mut index = Vec::new();
        for (i, (user, ch)) in [("a", "h1"), ("b", "h1"), ("c", "h2")].into_iter().enumerate() {
            let out = hub.join(user, &chan(ch), SPEAK, [i as u8 + 1; 8], "k".into(), "s".into(), queues[i].clone()).unwrap();
            index.push(out.session.index);
        }
        // Nobody has a confirmed UDP address: everything goes to the WebSocket queues.
        let entries = |q: &VoiceQueue| -> Vec<(u16, u8, Vec<u8>)> {
            q.take(WS_QUEUE_BODIES)
                .iter()
                .flat_map(|b| {
                    let Some(Body::Bundle(raw)) = parse_body(b) else { panic!("not a bundle") };
                    bundle_entries(raw).map(|(s, slot, i)| (s, slot, inner_bytes(&i))).collect::<Vec<_>>()
                })
                .collect()
        };
        let room = frame_body(false, 1, &payload(1));
        let whisper = frame_body(true, 7, &payload(7));
        assert!(hub.ws_frame("a", &queues[0], room.clone(), Instant::now()));
        hub.inject_whisper(&["b", "c"], index[0], 4, whisper.clone());
        router.tick(&mut Vec::new()).await;
        let (room, whisper) = (room[FRAME_HEAD..].to_vec(), whisper[FRAME_HEAD..].to_vec());
        assert!(entries(&queues[0]).is_empty(), "a sender never hears itself");
        assert_eq!(entries(&queues[1]), vec![(index[0], TARGET_CHANNEL, room), (index[0], 4, whisper.clone())], "room frames first, one bundle");
        assert_eq!(entries(&queues[2]), vec![(index[0], 4, whisper.clone())], "another room gets only the whisper");

        // A whisper alone wakes only its listener, in a room without frames.
        hub.inject_whisper(&["b"], index[2], 9, frame_body(true, 8, &payload(8)));
        router.tick(&mut Vec::new()).await;
        assert_eq!(entries(&queues[1]).iter().map(|e| (e.0, e.1)).collect::<Vec<_>>(), vec![(index[2], 9)]);
        assert!(entries(&queues[0]).is_empty() && entries(&queues[2]).is_empty());
    }

    /// The example of the batching work order: A and B talk in the channel,
    /// C whispers to D alone on list 2, D is silent. Seven frame deliveries
    /// in four bundles; only D gets the whisper; nobody hears itself.
    #[tokio::test]
    async fn four_in_a_channel_two_talk_one_whispers() {
        let hub = VoiceHub::new(10, 9000);
        let router = VoiceRouter::new(hub.clone(), Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap())).with_send(32, 0);
        let chan = Channel { id: "h".into(), category_id: "c".into(), kind: ChannelKind::Voice, name: "h".into(), position: 0, e2e: false, restricted: false };
        let queues: Vec<Arc<VoiceQueue>> = (0..4).map(|_| Arc::new(VoiceQueue::default())).collect();
        let mut index = Vec::new();
        for (i, user) in ["a", "b", "c", "d"].into_iter().enumerate() {
            index.push(hub.join(user, &chan, SPEAK, [i as u8 + 1; 8], "k".into(), "s".into(), queues[i].clone()).unwrap().session.index);
        }
        let bundles = |q: &VoiceQueue| -> Vec<Vec<(u16, u8, Vec<u8>)>> {
            q.take(WS_QUEUE_BODIES)
                .iter()
                .map(|b| {
                    let Some(Body::Bundle(raw)) = parse_body(b) else { panic!("not a bundle") };
                    bundle_entries(raw).map(|(s, slot, i)| (s, slot, inner_bytes(&i))).collect()
                })
                .collect()
        };
        let (fa, fb, fc) = (frame_body(false, 1, &payload(1)), frame_body(false, 2, &payload(2)), frame_body(true, 3, &payload(3)));
        assert!(hub.ws_frame("a", &queues[0], fa.clone(), Instant::now()));
        assert!(hub.ws_frame("b", &queues[1], fb.clone(), Instant::now()));
        hub.inject_whisper(&["d"], index[2], 2, fc.clone());
        let before = router.stats();
        router.tick(&mut Vec::new()).await;
        let (a, b, c) = (fa[FRAME_HEAD..].to_vec(), fb[FRAME_HEAD..].to_vec(), fc[FRAME_HEAD..].to_vec());
        let (ea, eb) = ((index[0], TARGET_CHANNEL, a), (index[1], TARGET_CHANNEL, b));
        assert_eq!(bundles(&queues[0]), vec![vec![eb.clone()]], "A hears B");
        assert_eq!(bundles(&queues[1]), vec![vec![ea.clone()]], "B hears A");
        assert_eq!(bundles(&queues[2]), vec![vec![ea.clone(), eb.clone()]], "C hears both, and not its own whisper");
        assert_eq!(bundles(&queues[3]), vec![vec![ea, eb, (index[2], 2, c)]], "D hears both and, alone, the whisper on slot 2");
        let s = router.stats().since(&before);
        assert_eq!((s.ticks, s.ws_frames, s.ws_bodies), (1, 7, 4), "seven deliveries in four bundles");
        assert_eq!((s.udp_frames, s.datagrams, s.calls), (0, 0, 0), "nobody is on UDP here");
        // An empty tick delivers nothing and makes no send call.
        let before = router.stats();
        router.tick(&mut Vec::new()).await;
        let s = router.stats().since(&before);
        assert_eq!(s, VoiceStats { ticks: 1, ..VoiceStats::default() });
        assert!(queues.iter().all(|q| q.take(WS_QUEUE_BODIES).is_empty()));
        assert!(s.line(10).starts_with("voice stats 10s: ticks=1 udp_frames=0 "));
    }

    #[tokio::test]
    async fn frames_reach_the_other_occupants_and_only_them() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C"]).await;
        let (v1, v2) = (w.v1.id.clone(), w.v2.id.clone());
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v1).await;
        let sc = session(&mut w.m[2].0, &v2).await;
        let (mut a, mut b, mut c) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await, VoiceClient::for_run(&run, &sc).await);
        a.probe_until_ready().await;
        b.probe_until_ready().await;
        c.probe_until_ready().await;
        let mut sent = Vec::new();
        for n in 0..5 {
            sent.push((a.index, a.send_frame(n, &payload(n)).await));
        }
        assert_eq!(b.recv_frames(300).await, sent, "byte-identical, tagged with A's index, in order");
        assert!(a.recv_frames(100).await.is_empty(), "the sender does not hear itself");
        assert!(c.recv_frames(100).await.is_empty(), "another channel hears nothing");
    }

    #[tokio::test]
    async fn nothing_is_sent_before_the_cookie_is_echoed() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let v1 = w.v1.id.clone();
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v1).await;
        settle(&mut w.m[1].0).await;
        let mut a = VoiceClient::for_run(&run, &sa).await;
        let mut b = VoiceClient::for_run(&run, &sb).await;
        a.probe_until_ready().await;
        b.send(&Body::Probe).await;
        let (_, cookie) = b.recv_on(&b.sock, 500).await.expect("a cookie");
        assert!(matches!(parse_body(&cookie), Some(Body::Cookie(_))));
        let inner = a.send_frame(1, &payload(1)).await;
        assert!(VoiceClient::recv_raw(&b.sock, 300).await.is_none(), "an unconfirmed address gets nothing but the cookie");
        assert_eq!(ws_frames(&mut w.m[1].0, 300).await, vec![(a.index, inner)], "the voice went over the WebSocket instead");
    }

    #[tokio::test]
    async fn cookie_reply_is_not_larger_than_the_probe() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let sa = session(&mut w.m[0].0, &w.v1.id.clone()).await;
        let mut a = VoiceClient::for_run(&run, &sa).await;
        let probe = a.seal(&Body::Probe);
        a.sock.send_to(&probe, a.server).await.unwrap();
        let cookie = VoiceClient::recv_raw(&a.sock, 500).await.expect("a cookie");
        assert!(cookie.len() <= probe.len(), "cookie {} > probe {}", cookie.len(), probe.len());
    }

    #[tokio::test]
    async fn forged_and_replayed_datagrams_get_no_answer() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let sa = session(&mut w.m[0].0, &w.v1.id.clone()).await;
        let mut a = VoiceClient::for_run(&run, &sa).await;
        // Random bytes behind a valid sid.
        let mut junk = a.sid.to_vec();
        junk.extend((0..80u8).map(|i| i.wrapping_mul(37)));
        a.sock.send_to(&junk, a.server).await.unwrap();
        // A well-formed datagram sealed with the wrong key.
        let mut wrong = Vec::new();
        encode_body(&Body::Probe, &mut wrong);
        let forged = seal_datagram(&[9u8; 32], &a.sid, 0, &wrong);
        a.sock.send_to(&forged, a.server).await.unwrap();
        // An unknown session.
        let stranger = seal_datagram(&a.c2s, &[0xee; 8], 0, &wrong);
        a.sock.send_to(&stranger, a.server).await.unwrap();
        // Oversized.
        let mut big = a.sid.to_vec();
        big.resize(MAX_DATAGRAM_BYTES + 100, 0);
        a.sock.send_to(&big, a.server).await.unwrap();
        assert!(VoiceClient::recv_raw(&a.sock, 300).await.is_none(), "forgeries get no answer");

        let probe = a.seal(&Body::Probe);
        a.sock.send_to(&probe, a.server).await.unwrap();
        assert!(a.recv_on(&a.sock, 500).await.is_some(), "the genuine probe gets its cookie");
        tokio::time::sleep(COOKIE_INTERVAL + Duration::from_millis(50)).await;
        a.sock.send_to(&probe, a.server).await.unwrap();
        assert!(VoiceClient::recv_raw(&a.sock, 300).await.is_none(), "the replay gets no second cookie");
    }

    #[tokio::test]
    async fn address_change_needs_a_new_cookie() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let v1 = w.v1.id.clone();
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v1).await;
        let (mut a, mut b) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await);
        a.probe_until_ready().await;
        b.probe_until_ready().await;
        let sock2 = UdpSocket::bind("127.0.0.1:0").await.unwrap();

        b.send_on(&sock2, &Body::Ping).await;
        assert!(VoiceClient::recv_raw(&sock2, 300).await.is_none(), "a ping from a new address is dropped");
        let f1 = a.send_frame(1, &payload(1)).await;
        assert_eq!(b.recv_frames(300).await, vec![(a.index, f1)], "voice stays on the old address");

        b.probe_until_ready_on(&sock2).await;
        let f2 = a.send_frame(2, &payload(2)).await;
        assert_eq!(b.recv_frames_on(&sock2, 300).await, vec![(a.index, f2)], "voice moved to the confirmed address");
        assert!(VoiceClient::recv_raw(&b.sock, 100).await.is_none(), "and left the old one");
    }

    #[tokio::test]
    async fn spoofed_source_cannot_redirect_a_stream() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let v1 = w.v1.id.clone();
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v1).await;
        let (mut a, mut b) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await);
        a.probe_until_ready().await;
        b.probe_until_ready().await;
        tokio::time::sleep(COOKIE_INTERVAL + Duration::from_millis(50)).await;

        // The attacker holds B's keys and names the victim V as the source.
        let victim = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let probe = b.seal(&Body::Probe);
        victim.send_to(&probe, b.server).await.unwrap();
        for _ in 0..3 {
            b.send_on(&victim, &Body::Probe).await;
        }
        let mut sent = Vec::new();
        for n in 0..5 {
            sent.push((a.index, a.send_frame(n, &payload(n)).await));
        }
        let mut at_victim = Vec::new();
        while let Some(d) = VoiceClient::recv_raw(&victim, 400).await {
            at_victim.push(d);
        }
        assert_eq!(at_victim.len(), 1, "exactly one cookie, no voice");
        assert!(at_victim[0].len() <= probe.len());
        assert_eq!(b.recv_frames(300).await, sent, "B still gets its voice");
    }

    #[tokio::test]
    async fn without_speak_nothing_is_forwarded() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let v1 = w.v1.id.clone();
        let a_id = w.m[0].1.clone();
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v1).await;
        let (mut a, mut b) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await);
        a.probe_until_ready().await;
        b.probe_until_ready().await;
        run.voice.set_perms(&a_id, Perms { speak: false, ..SPEAK });
        for n in 0..5 {
            a.send_frame(n, &payload(n)).await;
        }
        assert!(b.recv_frames(300).await.is_empty());
        run.voice.set_perms(&a_id, SPEAK);
        a.send_frame(9, &payload(9)).await;
        assert_eq!(b.recv_frames(300).await.len(), 1, "the same path works with the right");
    }

    #[tokio::test]
    async fn rate_limit_drops_the_excess() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let v1 = w.v1.id.clone();
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v1).await;
        let (mut a, mut b) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await);
        a.probe_until_ready().await;
        b.probe_until_ready().await;
        for n in 0..200 {
            a.send_frame(n, &payload(n)).await;
        }
        let got = b.recv_frames(300).await.len();
        assert!((50..=70).contains(&got), "{got} frames got through");
    }

    #[tokio::test]
    async fn a_muted_member_reaches_nobody_over_udp_or_the_fallback() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B", "C"]).await;
        let (v1, v2) = (w.v1.id.clone(), w.v2.id.clone());
        let (a_id, c_id) = (w.m[0].1.clone(), w.m[2].1.clone());
        let mute = |on: bool| ClientMsg::VoiceServerMute { user_id: a_id.clone(), on };
        // A and B share a channel; C sits elsewhere and is A's whisper target.
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v1).await;
        let sc = session(&mut w.m[2].0, &v2).await;
        assert!(matches!(target_set(&mut w.m[0].0, 3, &[], &[&c_id]).await, ServerMsg::VoiceTarget { .. }));
        let (mut a, mut b, mut c) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await, VoiceClient::for_run(&run, &sc).await);
        a.probe_until_ready().await;
        b.probe_until_ready().await;
        c.probe_until_ready().await;
        // Before the mute both paths carry A's voice.
        a.send_frame(1, &payload(1)).await;
        a.send_to_slot(3, true, 2, &payload(2)).await;
        assert_eq!(b.recv_frames(300).await.len(), 1);
        assert_eq!(c.recv_entries(300).await.len(), 1);

        assert!(is_ok(&ask(&mut w.o, mute(true)).await));
        // Over UDP: channel talk and the whisper are dropped by the server.
        for n in 3..8 {
            a.send_frame(n, &payload(n)).await;
            a.send_to_slot(3, true, 100 + n, &payload(n)).await;
        }
        assert!(b.recv_frames(300).await.is_empty(), "a muted member's channel talk reaches nobody");
        assert!(c.recv_entries(300).await.is_empty(), "nor does its whisper");
        // Over the WebSocket fallback: the same.
        w.m[0].0.send_binary(frame_body(false, 20, &payload(20))).await;
        w.m[0].0.send_binary(slot_body(3, true, 21, &payload(21))).await;
        assert!(b.recv_frames(300).await.is_empty());
        assert!(c.recv_entries(300).await.is_empty());
        // The muted member still hears the others.
        let inner = b.send_frame(1, &payload(9)).await;
        assert_eq!(a.recv_frames(300).await, vec![(sb.index, inner)]);

        // A new voice session does not shed the mute.
        let sa = session(&mut w.m[0].0, &v1).await;
        let mut a = VoiceClient::for_run(&run, &sa).await;
        a.probe_until_ready().await;
        a.send_frame(1, &payload(1)).await;
        w.m[0].0.send_binary(frame_body(false, 2, &payload(2))).await;
        assert!(b.recv_frames(300).await.is_empty(), "still muted after leaving and entering voice");

        // Unmuted, it is heard again at once.
        assert!(is_ok(&ask(&mut w.o, mute(false)).await));
        let inner = a.send_frame(3, &payload(3)).await;
        assert_eq!(b.recv_frames(300).await, vec![(sa.index, inner)]);
    }

    #[tokio::test]
    async fn fallback_carries_frames_both_ways() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let v1 = w.v1.id.clone();
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v1).await;
        settle(&mut w.m[0].0).await;
        let mut b = VoiceClient::for_run(&run, &sb).await;
        b.probe_until_ready().await;

        // A never probes: its frame goes up the WebSocket.
        let body = frame_body(false, 1, &payload(1));
        w.m[0].0.send_binary(body.clone()).await;
        assert_eq!(b.recv_frames(300).await, vec![(sa.index, body[FRAME_HEAD..].to_vec())]);

        let inner = b.send_frame(2, &payload(2)).await;
        assert_eq!(ws_frames(&mut w.m[0].0, 300).await, vec![(b.index, inner)]);
    }

    #[tokio::test]
    async fn stray_binary_frames_close_the_socket() {
        let (run, _d) = spawn(None).await;
        // Before login.
        let (mut c, _) = hello(&run).await;
        c.send_binary(frame_body(false, 1, &payload(1))).await;
        assert_eq!(code(&c.next().await), ERR_INVALID);
        c.expect_closed().await;
        // A voice frame outside voice is dropped; the connection stays.
        let (mut a, _) = member(&run, "A").await;
        a.send_binary(frame_body(false, 1, &payload(1))).await;
        let req = a.send(ClientMsg::Ping).await;
        assert_eq!(a.next().await, ServerMsg::Pong { req });
        // Any other binary body is invalid.
        a.send_binary(vec![0x06]).await;
        assert_eq!(code(&a.next().await), ERR_INVALID);
        a.expect_closed().await;
    }

    #[tokio::test]
    async fn slow_ws_listener_does_not_grow_without_bound() {
        let (run, _d) = spawn(None).await;
        let names: Vec<String> = (0..11).map(|i| format!("M{i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut w = world(&run, &names).await;
        let v1 = w.v1.id.clone();
        // B (m[0]) is on the fallback; ten speakers on UDP.
        session(&mut w.m[0].0, &v1).await;
        let mut speakers = Vec::new();
        for m in w.m.iter_mut().skip(1) {
            let s = session(&mut m.0, &v1).await;
            let mut c = VoiceClient::for_run(&run, &s).await;
            c.probe_until_ready().await;
            speakers.push(c);
        }
        // B's connection stalls before its first voice write, like a reader
        // that stopped reading.
        let (reached, go) = crate::ws::Hooks::arm(&run.hooks.before_voice_send);
        // Full-size frames bundle two per body: 10 x 60 frames make ~300 bodies.
        let big = [0x5a; MAX_OPUS_BYTES + 16];
        for c in &mut speakers {
            for n in 0..60 {
                c.send_frame(n, &big).await;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        reached.await.unwrap();
        tokio::time::sleep(Duration::from_millis(150)).await;
        let newest = speakers[0].send_frame(9999, &[0x77; 40]).await;
        let pinger = &mut speakers[1];
        // The speakers hear each other too; empty the socket first.
        while VoiceClient::recv_raw(&pinger.sock, 50).await.is_some() {}
        pinger.send(&Body::Ping).await;
        let pong = loop {
            let (_, b) = pinger.recv_on(&pinger.sock, 1000).await.expect("the server stays responsive");
            if !matches!(parse_body(&b), Some(Body::Bundle(_))) {
                break b;
            }
        };
        assert_eq!(parse_body(&pong), Some(Body::Pong));
        tokio::time::sleep(Duration::from_millis(100)).await;

        let leaver = w.m[1].1.clone();
        let req = w.m[1].0.send(ClientMsg::VoiceLeave).await;
        loop {
            if next_voice(&mut w.m[1].0).await == (ServerMsg::Ok { req }) {
                break;
            }
        }
        let _ = go.send(());
        let (mut bodies, mut frames, mut left) = (0usize, Vec::new(), false);
        loop {
            match tokio::time::timeout(Duration::from_millis(if left { 300 } else { 5000 }), futures::StreamExt::next(&mut w.m[0].0.ws)).await {
                Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(b)))) => {
                    bodies += 1;
                    let Some(Body::Bundle(raw)) = parse_body(&b) else { panic!("not a bundle") };
                    frames.extend(bundle_entries(raw).map(|(_, _, i)| inner_bytes(&i)));
                }
                Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Text(t)))) => {
                    if serde_json::from_str::<ServerMsg>(&t).unwrap() == (ServerMsg::VoicePeerLeft { user_id: leaver.clone() }) {
                        left = true;
                    }
                }
                Ok(Some(Ok(_))) => {}
                Err(_) if left => break,
                other => panic!("B lost its control messages: {other:?}"),
            }
        }
        assert!(bodies > 100, "the test must actually overflow the queue, got {bodies}");
        assert!(bodies <= WS_QUEUE_BODIES + WS_SEND_BATCH, "{bodies} bodies reached B");
        assert!(frames.contains(&newest), "the newest frame survived");
    }

    #[test]
    fn ws_queue_is_bound_to_one_session() {
        let q = VoiceQueue::default();
        q.push(0, vec![0]);
        assert!(q.take(usize::MAX).is_empty(), "no session, nothing queued");
        q.reset(1);
        q.push(1, vec![1]);
        q.reset(2);
        assert!(q.take(usize::MAX).is_empty(), "a new session drops the old bodies");
        q.push(1, vec![1]);
        q.push(2, vec![2]);
        assert_eq!(q.take(usize::MAX), vec![vec![2]], "late bodies of the old session are ignored");
        for n in 0..40u8 {
            q.push(2, vec![n]);
        }
        let first = q.take(WS_SEND_BATCH);
        assert_eq!(first, (0..16u8).map(|n| vec![n]).collect::<Vec<_>>(), "batches keep the order");
        assert_eq!(q.take(usize::MAX).len(), 24);
    }

    #[tokio::test]
    async fn switching_channels_drops_queued_voice_of_the_old_one() {
        let socket = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let hub = VoiceHub::new(100, 9000);
        let router = VoiceRouter::new(hub.clone(), socket);
        let (h1, h2) = (chan("h1", false), chan("h2", false));
        let (qa, qb) = (Arc::new(VoiceQueue::default()), Arc::new(VoiceQueue::default()));
        hub.join("a", &h1, SPEAK, [1; 8], "k".into(), "s".into(), qa.clone()).unwrap();
        hub.join("b", &h1, SPEAK, [2; 8], "k".into(), "s".into(), qb.clone()).unwrap();
        assert!(hub.ws_frame("a", &qa, frame_body(false, 1, &payload(1)), Instant::now()));
        router.tick(&mut Vec::new()).await;
        hub.join("b", &h2, SPEAK, [3; 8], "k".into(), "s".into(), qb.clone()).unwrap();
        assert!(qb.take(usize::MAX).is_empty(), "the switch dropped h1's bundle");
        assert!(hub.ws_frame("a", &qa, frame_body(false, 2, &payload(2)), Instant::now()));
        router.tick(&mut Vec::new()).await;
        assert!(qb.take(usize::MAX).is_empty(), "h1 no longer reaches b");
        // Leaving drops it too.
        hub.join("b", &h1, SPEAK, [4; 8], "k".into(), "s".into(), qb.clone()).unwrap();
        assert!(hub.ws_frame("a", &qa, frame_body(false, 3, &payload(3)), Instant::now()));
        router.tick(&mut Vec::new()).await;
        hub.leave("b").unwrap();
        assert!(qb.take(usize::MAX).is_empty());
    }

    #[tokio::test]
    async fn confirmed_address_expires_without_traffic() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let v1 = w.v1.id.clone();
        let b_id = w.m[1].1.clone();
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v1).await;
        settle(&mut w.m[1].0).await;
        let (mut a, mut b) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await);
        a.probe_until_ready().await;
        b.probe_until_ready().await;
        let f1 = a.send_frame(1, &payload(1)).await;
        assert_eq!(b.recv_frames(300).await, vec![(a.index, f1)]);

        run.voice.backdate_udp(&b_id, UDP_ADDR_TTL + Duration::from_secs(1));
        let f2 = a.send_frame(2, &payload(2)).await;
        assert_eq!(ws_frames(&mut w.m[1].0, 300).await, vec![(a.index, f2)], "voice fell back to the WebSocket");
        assert!(VoiceClient::recv_raw(&b.sock, 100).await.is_none(), "nothing more on the expired address");
        b.send(&Body::Ping).await;
        assert!(VoiceClient::recv_raw(&b.sock, 300).await.is_none(), "the expired address must be confirmed again");
        b.probe_until_ready().await;
        let f3 = a.send_frame(3, &payload(3)).await;
        assert_eq!(b.recv_frames(300).await, vec![(a.index, f3)], "a new cookie round brings UDP back");
    }

    #[tokio::test]
    async fn ws_ping_switches_the_session_to_the_fallback() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let v1 = w.v1.id.clone();
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v1).await;
        settle(&mut w.m[1].0).await;
        let (mut a, mut b) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await);
        a.probe_until_ready().await;
        b.probe_until_ready().await;

        w.m[1].0.send_binary(vec![0x05]).await;
        // Processed in order: once the Pong is here, the switch is done.
        let req = w.m[1].0.send(ClientMsg::Ping).await;
        assert_eq!(next_voice(&mut w.m[1].0).await, ServerMsg::Pong { req }, "no reply to the binary ping, no close");
        let f1 = a.send_frame(1, &payload(1)).await;
        assert_eq!(ws_frames(&mut w.m[1].0, 300).await, vec![(a.index, f1)]);
        assert!(VoiceClient::recv_raw(&b.sock, 100).await.is_none());

        b.probe_until_ready().await;
        let f2 = a.send_frame(2, &payload(2)).await;
        assert_eq!(b.recv_frames(300).await, vec![(a.index, f2)], "a fresh probe and echo move it back to UDP");
        assert!(w.m[1].0.next_binary(100).await.is_none());
    }

    /// Sends a WebSocket `[0x05]` and waits until the server processed it
    /// (a `Ping` after it is answered in order).
    async fn ws_unbind(c: &mut TestClient) {
        c.send_binary(vec![0x05]).await;
        let req = c.send(ClientMsg::Ping).await;
        assert_eq!(next_voice(c).await, ServerMsg::Pong { req });
    }

    #[tokio::test]
    async fn ws_ping_during_a_cookie_round_does_not_undo_it() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let v1 = w.v1.id.clone();
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v1).await;
        settle(&mut w.m[1].0).await;
        let (mut a, mut b) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await);
        a.probe_until_ready().await;
        b.probe_until_ready().await;

        // B is on the fallback and re-probes; its periodic WebSocket ping
        // lands between the Probe and the CookieEcho.
        tokio::time::sleep(COOKIE_INTERVAL + Duration::from_millis(50)).await;
        ws_unbind(&mut w.m[1].0).await;
        b.send(&Body::Probe).await;
        let (_, cookie) = b.recv_on(&b.sock, 500).await.expect("a cookie");
        let Some(Body::Cookie(cookie)) = parse_body(&cookie) else { panic!("not a cookie") };
        ws_unbind(&mut w.m[1].0).await;
        b.send(&Body::CookieEcho(cookie)).await;
        let (_, ready) = b.recv_on(&b.sock, 500).await.expect("the echo still confirms the address");
        assert_eq!(parse_body(&ready), Some(Body::Ready));
        let f = a.send_frame(1, &payload(1)).await;
        assert_eq!(b.recv_frames(300).await, vec![(a.index, f)], "voice is back on UDP");
        assert!(w.m[1].0.next_binary(100).await.is_none());
    }

    #[tokio::test]
    async fn a_frame_replayed_from_another_address_does_not_burn_its_counter() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A", "B"]).await;
        let v1 = w.v1.id.clone();
        let sa = session(&mut w.m[0].0, &v1).await;
        let sb = session(&mut w.m[1].0, &v1).await;
        let (mut a, mut b) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await);
        a.probe_until_ready().await;
        b.probe_until_ready().await;

        // An on-path attacker captured A's frame and races it from elsewhere.
        let body = frame_body(false, 1, &payload(1));
        let captured = seal_datagram(&a.c2s, &a.sid, a.ctr, &body);
        a.ctr += 1;
        let elsewhere = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        elsewhere.send_to(&captured, a.server).await.unwrap();
        assert!(b.recv_frames(200).await.is_empty(), "the copy from another address is dropped");
        a.sock.send_to(&captured, a.server).await.unwrap();
        assert_eq!(b.recv_frames(300).await, vec![(a.index, body[FRAME_HEAD..].to_vec())], "the original still counts");
        a.sock.send_to(&captured, a.server).await.unwrap();
        assert!(b.recv_frames(200).await.is_empty(), "a replay from the confirmed address is still dropped");
    }

    #[tokio::test]
    async fn room_frames_are_capped_between_ticks() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        let now = Instant::now();
        let mut n = 0u32;
        for u in 0..10u8 {
            let q = Arc::new(VoiceQueue::default());
            hub.join(&format!("u{u}"), &ch, SPEAK, [u + 1; 8], "k".into(), "s".into(), q.clone()).unwrap();
            for _ in 0..RATE_BURST as u32 {
                assert!(hub.ws_frame(&format!("u{u}"), &q, frame_body(false, n, &payload(n)), now));
                n += 1;
            }
        }
        assert!(n as usize > ROOM_FRAMES_MAX, "the test must overflow the room");
        let rooms = hub.take_tick().rooms;
        let counters: Vec<u32> = rooms[0].frames.iter().map(|(_, b)| parse_inner(&b[FRAME_HEAD..]).unwrap().counter).collect();
        assert_eq!(counters.len(), ROOM_FRAMES_MAX);
        assert_eq!(counters, (n - ROOM_FRAMES_MAX as u32..n).collect::<Vec<_>>(), "the oldest went first");
    }

    #[tokio::test]
    async fn ws_ping_without_a_voice_session_is_ignored() {
        let (run, _d) = spawn(None).await;
        let (mut a, _) = member(&run, "A").await;
        a.send_binary(vec![0x05]).await;
        let req = a.send(ClientMsg::Ping).await;
        assert_eq!(a.next().await, ServerMsg::Pong { req });
    }

    #[test]
    fn ws_queue_keeps_the_newest() {
        let q = VoiceQueue::default();
        q.reset(1);
        for n in 0..1000u32 {
            q.push(1, n.to_be_bytes().to_vec());
        }
        let got = q.take(usize::MAX);
        assert_eq!(got.len(), WS_QUEUE_BODIES);
        assert_eq!(got.first().unwrap(), &(1000 - WS_QUEUE_BODIES as u32).to_be_bytes().to_vec());
        assert_eq!(got.last().unwrap(), &999u32.to_be_bytes().to_vec());
        assert!(q.take(usize::MAX).is_empty());
    }

    fn chan(id: &str, e2e: bool) -> Channel {
        Channel { id: id.into(), category_id: "c".into(), kind: ChannelKind::Voice, name: id.into(), position: 0, e2e, restricted: false }
    }

    #[tokio::test]
    async fn ninety_nine_speakers_are_bundled() {
        let socket = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let addr = socket.local_addr().unwrap();
        let hub = VoiceHub::new(100, addr.port());
        let router = VoiceRouter::new(hub.clone(), socket);
        let (stop, stop_rx) = watch::channel(false);
        let receiver = tokio::spawn(recv_loop(router.clone(), stop_rx));
        let ch = chan("h", false);
        let mut people = Vec::new();
        for i in 0..100u8 {
            let q = Arc::new(VoiceQueue::default());
            let out = hub.join(&format!("u{i}"), &ch, SPEAK, [i + 1; 8], "k".into(), "s".into(), q.clone()).unwrap();
            people.push((format!("u{i}"), q, out.session));
        }
        let mut listener = VoiceClient::new(addr, &people[0].2).await;
        listener.probe_until_ready().await;

        let now = Instant::now();
        for (n, (user, q, _)) in people.iter().enumerate().skip(1) {
            assert!(hub.ws_frame(user, q, frame_body(false, n as u32, &[n as u8; 96]), now));
        }
        router.tick(&mut Vec::new()).await;
        let (mut datagrams, mut speakers) = (0, Vec::new());
        while let Some(d) = VoiceClient::recv_raw(&listener.sock, 200).await {
            assert!(d.len() <= MAX_DATAGRAM_BYTES, "{} bytes", d.len());
            datagrams += 1;
            let (_, _, body) = open_datagram(&listener.s2c, &d).unwrap();
            let Some(Body::Bundle(raw)) = parse_body(&body) else { panic!("not a bundle") };
            speakers.extend(bundle_entries(raw).map(|(s, _, _)| s));
        }
        assert!(datagrams <= 11, "{datagrams} datagrams");
        assert_eq!(speakers, (1..100).collect::<Vec<u16>>(), "all 99, none lost, the listener's own excluded");
        stop.send_replace(true);
        receiver.await.unwrap();
    }

    #[tokio::test]
    async fn frames_with_the_wrong_mode_flag_are_dropped_after_the_grace() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        let (qa, qb) = (Arc::new(VoiceQueue::default()), Arc::new(VoiceQueue::default()));
        hub.join("a", &ch, SPEAK, [1; 8], "k".into(), "s".into(), qa.clone()).unwrap();
        hub.join("b", &ch, SPEAK, [2; 8], "k".into(), "s".into(), qb).unwrap();
        let now = Instant::now();
        assert!(!hub.ws_frame("a", &qa, frame_body(true, 1, &payload(1)), now), "e2e flag in a standard channel");
        assert!(hub.ws_frame("a", &qa, frame_body(false, 2, &payload(2)), now));

        hub.mode_changed("h", true);
        let now = Instant::now();
        assert!(hub.ws_frame("a", &qa, frame_body(false, 3, &payload(3)), now), "the old flag within the grace");
        assert!(hub.ws_frame("a", &qa, frame_body(true, 4, &payload(4)), now));
        let later = now + MODE_GRACE + Duration::from_millis(1);
        assert!(!hub.ws_frame("a", &qa, frame_body(false, 5, &payload(5)), later), "the old flag after the grace");
        assert!(hub.ws_frame("a", &qa, frame_body(true, 6, &payload(6)), later));

        let rooms = hub.take_tick().rooms;
        let counters: Vec<u32> = rooms[0].frames.iter().map(|(_, b)| parse_inner(&b[FRAME_HEAD..]).unwrap().counter).collect();
        assert_eq!(counters, vec![2, 3, 4, 6]);
        assert!(hub.take_tick().is_empty(), "taken once");
    }

    #[tokio::test]
    async fn frames_from_another_connection_or_target_are_dropped() {
        let hub = VoiceHub::new(100, 9000);
        let ch = chan("h", false);
        let qa = Arc::new(VoiceQueue::default());
        hub.join("a", &ch, SPEAK, [1; 8], "k".into(), "s".into(), qa.clone()).unwrap();
        let now = Instant::now();
        assert!(!hub.ws_frame("a", &Arc::new(VoiceQueue::default()), frame_body(false, 1, &payload(1)), now), "not the joining connection");
        let mut other_target = frame_body(false, 1, &payload(1));
        other_target[1] = 1;
        assert!(!hub.ws_frame("a", &qa, other_target, now), "target must be the channel");
        assert!(!hub.ws_frame("nobody", &qa, frame_body(false, 1, &payload(1)), now));
    }

    #[tokio::test]
    async fn a_new_session_starts_fresh() {
        let (run, _d) = spawn(None).await;
        let mut w = world(&run, &["A"]).await;
        let v1 = w.v1.id.clone();
        let s1 = session(&mut w.m[0].0, &v1).await;
        let mut old = VoiceClient::for_run(&run, &s1).await;
        old.probe_until_ready().await;
        let s2 = session(&mut w.m[0].0, &v1).await;
        assert_ne!(s1.sid, s2.sid);
        old.send(&Body::Ping).await;
        assert!(VoiceClient::recv_raw(&old.sock, 300).await.is_none(), "the old session is gone");
        let mut new = VoiceClient::for_run(&run, &s2).await;
        new.send(&Body::Probe).await;
        let (ctr, body) = new.recv_on(&new.sock, 500).await.expect("a cookie");
        assert!(matches!(parse_body(&body), Some(Body::Cookie(_))));
        assert_eq!(ctr, 0, "the new session's counter starts at 0");
    }

    #[test]
    fn connection_reset_does_not_trigger_the_back_off() {
        use std::io::{Error, ErrorKind};
        assert!(!counts_towards_backoff(&Error::from(ErrorKind::ConnectionReset)), "an ICMP unreachable for an earlier send");
        for k in [ErrorKind::Other, ErrorKind::PermissionDenied, ErrorKind::WouldBlock, ErrorKind::ConnectionRefused] {
            assert!(counts_towards_backoff(&Error::from(k)), "{k:?}");
        }
    }

    #[tokio::test]
    async fn a_voice_task_that_ends_before_shutdown_is_fatal() {
        let (_stop, stop_rx) = watch::channel(false);
        let (fatal, mut fatal_rx) = watch::channel(None);
        let quiet = tokio::spawn(std::future::pending::<()>());
        let tasks = vec![("udp receive", tokio::spawn(async {})), ("tick", quiet)];
        let sup = tokio::spawn(supervise(tasks, stop_rx, fatal));
        let why = tokio::time::timeout(Duration::from_secs(2), fatal_rx.wait_for(Option::is_some)).await.unwrap().unwrap().clone();
        assert!(why.unwrap().contains("udp receive"));
        sup.abort();

        let (_stop, stop_rx) = watch::channel(false);
        let (fatal, mut fatal_rx) = watch::channel(None);
        let dying = tokio::spawn(std::future::pending::<()>());
        dying.abort();
        tokio::spawn(supervise(vec![("tick", dying)], stop_rx, fatal));
        let why = tokio::time::timeout(Duration::from_secs(2), fatal_rx.wait_for(Option::is_some)).await.unwrap().unwrap().clone();
        assert!(why.unwrap().contains("tick"), "a task that did not finish normally counts too");
    }

    #[tokio::test]
    async fn voice_tasks_ending_on_shutdown_are_not_fatal() {
        let (stop, stop_rx) = watch::channel(false);
        let (fatal, fatal_rx) = watch::channel(None);
        let mut rx = stop_rx.clone();
        let task = tokio::spawn(async move {
            let _ = rx.wait_for(|v| *v).await;
        });
        let sup = tokio::spawn(supervise(vec![("tick", task)], stop_rx, fatal));
        stop.send_replace(true);
        sup.await.unwrap();
        assert!(fatal_rx.borrow().is_none());
    }

    #[test]
    fn an_oversized_datagram_does_not_trigger_the_back_off() {
        let msgsize = std::io::Error::from_raw_os_error(WSAEMSGSIZE);
        assert!(!counts_towards_backoff(&msgsize), "Windows reports a datagram larger than the buffer as an error");
    }

    /// The `test-hooks` feature, driven through a real server.
    #[cfg(feature = "test-hooks")]
    mod hooks {
        use super::*;
        use crate::ws::tests::set_e2e;

        #[tokio::test]
        async fn tap_sees_routed_frames_and_drains() {
            let (run, _d) = spawn(None).await;
            let hooks = run.voice_hooks();
            let mut w = world(&run, &["A", "B"]).await;
            let v1 = w.v1.id.clone();
            let a_id = w.m[0].1.clone();
            let sa = session(&mut w.m[0].0, &v1).await;
            let sb = session(&mut w.m[1].0, &v1).await;
            let (mut a, mut b) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await);
            a.probe_until_ready().await;
            b.probe_until_ready().await;
            assert!(hooks.take_frames().is_empty(), "no frame yet");
            for n in 0..3 {
                a.send_frame(n, &payload(n)).await;
            }
            let heard: Vec<Vec<u8>> = b.recv_frames(300).await.into_iter().map(|(_, i)| i).collect();
            assert_eq!(heard.len(), 3);
            let tapped = hooks.take_frames();
            assert_eq!(tapped.len(), 3);
            for (t, inner) in tapped.iter().zip(&heard) {
                assert_eq!(t.speaker, a_id);
                assert_eq!(t.channel_id, v1);
                assert_eq!(&t.inner, inner, "exactly the bytes B received");
            }
            assert!(hooks.take_frames().is_empty(), "drained");
        }

        #[tokio::test]
        async fn a_whisper_is_tapped_with_its_slot_and_adds_no_secret() {
            let (run, _d) = spawn(None).await;
            let hooks = run.voice_hooks();
            let mut w = world(&run, &["A", "B"]).await;
            let (v1, v2) = (w.v1.id.clone(), w.v2.id.clone());
            let (a_id, b_id) = (w.m[0].1.clone(), w.m[1].1.clone());
            // Both ends in standard channels: the server holds a secret for each.
            let sa = session(&mut w.m[0].0, &v1).await;
            let sb = session(&mut w.m[1].0, &v2).await;
            let secrets = hooks.secrets();
            assert_eq!(secrets.len(), 2);
            assert!(matches!(target_set(&mut w.m[0].0, 2, &[], &[&b_id]).await, ServerMsg::VoiceTarget { .. }));
            let (mut a, mut b) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await);
            a.probe_until_ready().await;
            b.probe_until_ready().await;
            let inner = a.send_to_slot(2, true, 1, &payload(1)).await;
            assert_eq!(b.recv_entries(300).await.len(), 1);
            let tapped = hooks.take_frames();
            assert_eq!(tapped.len(), 1);
            assert_eq!((tapped[0].speaker.as_str(), tapped[0].slot, &tapped[0].inner), (a_id.as_str(), 2, &inner));
            // What the server relays for a whisper is an end-to-end frame, and
            // setting up or using the target gave it no key material.
            assert!(parse_inner(&tapped[0].inner).unwrap().e2e);
            assert_eq!(hooks.secrets(), secrets, "no secret was issued for the whisper");
            // A frame that is refused is not tapped.
            a.send_to_slot(2, false, 2, &payload(2)).await;
            a.send_to_slot(5, true, 3, &payload(3)).await;
            assert!(b.recv_entries(150).await.is_empty());
            assert!(hooks.take_frames().is_empty());
        }

        #[tokio::test]
        async fn frames_of_a_muted_member_are_never_routed() {
            let (run, _d) = spawn(None).await;
            let hooks = run.voice_hooks();
            let mut w = world(&run, &["A", "B"]).await;
            let v1 = w.v1.id.clone();
            let a_id = w.m[0].1.clone();
            let sa = session(&mut w.m[0].0, &v1).await;
            session(&mut w.m[1].0, &v1).await;
            let mut a = VoiceClient::for_run(&run, &sa).await;
            a.probe_until_ready().await;
            assert!(is_ok(&ask(&mut w.o, ClientMsg::VoiceServerMute { user_id: a_id.clone(), on: true }).await));
            for n in 0..3 {
                a.send_frame(n, &payload(n)).await;
            }
            w.m[0].0.send_binary(frame_body(false, 9, &payload(9))).await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert!(hooks.take_frames().is_empty(), "the server routed nothing of the muted member");
            assert!(is_ok(&ask(&mut w.o, ClientMsg::VoiceServerMute { user_id: a_id, on: false }).await));
            a.send_frame(10, &payload(10)).await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(hooks.take_frames().len(), 1);
        }

        #[tokio::test]
        async fn secrets_and_joins_are_recorded() {
            let (run, _d) = spawn(None).await;
            let hooks = run.voice_hooks();
            let mut w = world(&run, &["A", "B"]).await;
            let (v1, v2) = (w.v1.id.clone(), w.v2.id.clone());
            let a_id = w.m[0].1.clone();
            let (sa, _, secret) = joined(voice_join(&mut w.m[0].0, &v1).await);
            let secret = secret.expect("standard mode");
            let bytes: [u8; 32] = B64.decode(&secret.secret).unwrap().try_into().unwrap();
            assert!(hooks.secrets().contains(&(v1.clone(), secret.epoch, bytes)));
            assert_eq!(hooks.joins().last(), Some(&(a_id, parse_sid(&sa.sid).unwrap())));

            set_e2e(&mut w.o, &v2, true).await;
            let before = hooks.secrets().len();
            let (sb, _, none) = joined(voice_join(&mut w.m[1].0, &v2).await);
            assert!(none.is_none());
            assert_eq!(hooks.secrets().len(), before, "an E2E channel adds no secret");
            assert_eq!(hooks.joins().last(), Some(&(w.m[1].1.clone(), parse_sid(&sb.sid).unwrap())));
        }

        #[tokio::test]
        async fn paused_udp_sends_nothing() {
            let (run, _d) = spawn(None).await;
            let hooks = run.voice_hooks();
            let mut w = world(&run, &["A", "B"]).await;
            let v1 = w.v1.id.clone();
            let sa = session(&mut w.m[0].0, &v1).await;
            let sb = session(&mut w.m[1].0, &v1).await;
            settle(&mut w.m[1].0).await;
            let (mut a, mut b) = (VoiceClient::for_run(&run, &sa).await, VoiceClient::for_run(&run, &sb).await);
            a.probe_until_ready().await;
            b.probe_until_ready().await;

            hooks.set_udp_paused(true);
            for n in 0..3 {
                a.send_frame(n, &payload(n)).await;
            }
            b.send(&Body::Ping).await;
            assert!(VoiceClient::recv_raw(&b.sock, 300).await.is_none(), "no voice, no Pong");
            assert!(w.m[1].0.next_binary(100).await.is_none(), "still UDP for the tick: nothing on the WebSocket");

            w.m[1].0.send_binary(vec![0x05]).await;
            let req = w.m[1].0.send(ClientMsg::Ping).await;
            assert_eq!(next_voice(&mut w.m[1].0).await, ServerMsg::Pong { req });
            let f = a.send_frame(10, &payload(10)).await;
            assert_eq!(ws_frames(&mut w.m[1].0, 300).await, vec![(a.index, f)], "the switch moves voice to the WebSocket");

            hooks.set_udp_paused(false);
            b.probe_until_ready().await;
            let f = a.send_frame(11, &payload(11)).await;
            assert_eq!(b.recv_frames(300).await, vec![(a.index, f)], "UDP again after a fresh probe and echo");
        }
    }
}
