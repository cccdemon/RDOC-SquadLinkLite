//! One simulated participant: a fresh identity registered over a bare
//! socket (no vault, no `Manager`), a `VoiceDriver`, and the loop that
//! drives both plus the 20 ms frame clock.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use bytes::Bytes;
use singularity_client::conn::{self, Incoming, Socket};
use singularity_client::identity::Identity;
use singularity_client::voice::driver::{DriverOut, VoiceDriver};
use singularity_client::voice::{VoiceEvent, VoiceIo};
use singularity_protocol::{register_payload, Channel, ChannelKind, ClientFrame, ClientMsg, ServerMsg, Snapshot};
use tokio::sync::{mpsc, watch};

use crate::stats::{frame, Part, Window};

/// Opus frame period.
pub const FRAME_EVERY: Duration = Duration::from_millis(20);
/// The authenticated socket's keepalive (the server drops idle ones after 90 s).
const KEEPALIVE: Duration = conn::PING_EVERY;
/// Request id of the `VoiceJoin`.
const JOIN_REQ: u32 = 1;
/// How long the server may take to confirm a `Leave`.
const LEAVE_WAIT: Duration = Duration::from_secs(5);

/// Counters every participant bumps, for the progress line.
#[derive(Default)]
pub struct Live {
    pub sent: AtomicU64,
    pub received: AtomicU64,
}

/// The run's clock and counters. `live` is only updated when `progress`
/// is on, and then in batches, so the hot path stays off a shared cache line.
pub struct Shared {
    pub epoch: Instant,
    pub live: Live,
    pub progress: bool,
}

/// Frames counted locally before they are added to [`Live`].
const LIVE_BATCH: u64 = 100;

/// Adds to a shared counter every [`LIVE_BATCH`] local counts.
fn bump(on: bool, local: &mut u64, shared: &AtomicU64) {
    if on {
        *local += 1;
        if *local == LIVE_BATCH {
            shared.fetch_add(LIVE_BATCH, Ordering::Relaxed);
            *local = 0;
        }
    }
}

impl Shared {
    pub fn us(&self, t: Instant) -> u64 {
        t.saturating_duration_since(self.epoch).as_micros() as u64
    }
}

/// When to send: from `start` until `stop`; frames stamped inside
/// `window` are the measured ones. `ids[n]` is participant `n`'s user id
/// (index 0 unused), to check who the driver says spoke a frame.
#[derive(Debug, Clone)]
pub struct Schedule {
    pub start: Instant,
    pub stop: Instant,
    pub window: Window,
    pub ids: Arc<Vec<String>>,
    /// Whisper run: what the sender sets up and where it sends.
    pub job: Option<Arc<Job>>,
}

/// The sender's part of a whisper run.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    /// The slot the frames go to (a list slot, or 9 for the command circle).
    pub slot: u8,
    /// The whisper list (both empty for the command circle).
    pub channels: Vec<String>,
    pub users: Vec<String>,
    /// Members to make commanders first, in this order.
    pub appoint: Vec<String>,
}

/// A registered member, past `Welcome`.
pub struct Member {
    sock: Socket,
    identity: Identity,
    user_id: String,
    snapshot: Snapshot,
}

/// Connects, registers `name` with a fresh identity and returns the member.
pub async fn register(url: &str, fp: Option<&str>, invite: &str, name: &str) -> Result<Member, String> {
    let identity = Identity::generate();
    let (mut sock, ch) = conn::open(url, fp).await.map_err(|e| match e {
        conn::ConnectError::UntrustedCert { sha256 } => format!("untrusted certificate (observed fingerprint: {sha256}); pass it as --fp"),
        e => e.to_string(),
    })?;
    let (sign_pub, kem_pub) = (identity.sign_pub(), identity.kem_pub());
    let sig = identity.sign(&register_payload(&ch.nonce, &ch.server_id, &sign_pub, &kem_pub));
    let msg = ClientMsg::Register {
        invite: invite.to_string(),
        password: None,
        name: name.to_string(),
        sign_pub: B64.encode(sign_pub),
        kem_pub: B64.encode(&kem_pub),
        sig: B64.encode(sig),
    };
    sock.send(&ClientFrame { req: 0, msg }).await.map_err(|e| e.to_string())?;
    match sock.recv_timeout().await.map_err(|e| e.to_string())? {
        ServerMsg::Welcome { user_id, snapshot } => Ok(Member { sock, identity, user_id, snapshot }),
        ServerMsg::Error { code, text, .. } => Err(format!("register refused: {code} ({text})")),
        _ => Err("unexpected reply to register".into()),
    }
}

impl Member {
    pub fn user_id(&self) -> &str {
        &self.user_id
    }

    /// The voice channel called `name` in this member's snapshot.
    pub fn channel(&self, name: &str) -> Option<Channel> {
        self.snapshot.channels.iter().find(|c| c.kind == ChannelKind::Voice && c.name == name).cloned()
    }
}

/// What a participant reports while it runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Note {
    /// The server accepted the voice session; `e2e` is its mode.
    Joined { number: u32, e2e: bool },
}

pub struct Plan {
    pub number: u32,
    /// All participants (sizes the per-sender statistics).
    pub count: usize,
    pub sends: bool,
    pub no_udp: bool,
    pub url: String,
    pub channel: Channel,
    /// Leave the server (remove the member) at the end.
    pub leave: bool,
    /// Whisper run: the voice core gets the member-visible state after
    /// every message (without it no whisper recipient gets a key).
    pub whisper: bool,
    /// Claim ownership with this code right after joining (the sender of
    /// an announcement or a circle run needs the rights).
    pub owner_code: Option<String>,
}

fn sign_pub_of(snap: &Snapshot, user: &str) -> Option<[u8; 32]> {
    let m = snap.members.iter().find(|m| m.user_id == user)?;
    B64.decode(&m.sign_pub).ok()?.try_into().ok()
}

async fn tick_or_pending(t: &mut Option<tokio::time::Interval>) {
    match t {
        Some(t) => {
            t.tick().await;
        }
        None => std::future::pending().await,
    }
}

async fn sleep_or_pending(until: Option<Instant>) {
    match until {
        Some(u) => tokio::time::sleep_until(u.into()).await,
        None => std::future::pending().await,
    }
}

/// Joins the channel and runs until the schedule's `stop` (plus a short
/// drain). `start_rx` carries the schedule once everybody has joined.
/// Always returns what the participant saw; `Part::finished` is set only
/// if the run reached its end with the voice session live, and the error
/// says why not.
pub async fn run(
    member: Member,
    plan: Plan,
    shared: Arc<Shared>,
    notes: mpsc::UnboundedSender<Note>,
    mut start_rx: watch::Receiver<Option<Schedule>>,
) -> (Part, Option<String>) {
    let Member { mut sock, identity, user_id, mut snapshot } = member;
    let (opus_tx, opus_rx) = mpsc::unbounded_channel();
    let (play_tx, mut play_rx) = mpsc::unbounded_channel::<(String, Bytes)>();
    let io = VoiceIo { opus_rx, play_tx, bitrate: Arc::new(AtomicU32::new(0)) };
    let (mut driver, join) = VoiceDriver::start(identity, user_id, &plan.channel, &plan.url, io);
    if plan.no_udp {
        // As if UDP were blocked: the WebSocket fallback from the start.
        driver = driver.without_udp();
    }
    let mut part = Part::new(plan.number, plan.count);
    let (mut live_sent, mut live_received) = (0u64, 0u64);
    if let Err(e) = sock.send(&ClientFrame { req: JOIN_REQ, msg: join }).await {
        return (part, Some(e.to_string()));
    }

    let mut req = JOIN_REQ;
    // Requests of the whisper setup: a refusal of one ends the run.
    let mut setup_reqs: Vec<u32> = Vec::new();
    if let Some(code) = plan.owner_code.clone() {
        req += 1;
        setup_reqs.push(req);
        if let Err(e) = sock.send(&ClientFrame { req, msg: ClientMsg::ClaimOwner { code } }).await {
            return (part, Some(e.to_string()));
        }
    }
    if plan.whisper {
        driver.set_view(&snapshot.voice, &snapshot.channels);
        // The load tool confirms nobody: an empty set, handed in so that
        // whisper keys are released at all.
        driver.set_distrusted(&[]);
    }
    let mut schedule: Option<Schedule> = None;
    let mut frames: Option<tokio::time::Interval> = None;
    let mut keepalive = tokio::time::interval_at((Instant::now() + KEEPALIVE).into(), KEEPALIVE);
    let mut rng: u64 = 0x9e37_79b9_7f4a_7c15 ^ u64::from(plan.number);
    let mut seq: u32 = 0;
    let result = loop {
        tokio::select! {
            m = sock.recv_any() => match m {
                Err(e) => break Err(format!("connection lost: {e}")),
                Ok(Incoming::Voice(b)) => driver.on_ws_body(&b),
                Ok(Incoming::Msg(m)) => {
                    let m = *m;
                    if let ServerMsg::Error { req: Some(JOIN_REQ), code, text } = &m {
                        break Err(format!("voice join refused: {code} ({text})"));
                    }
                    if let ServerMsg::Error { req: Some(r), code, text } = &m {
                        if setup_reqs.contains(r) {
                            break Err(format!("whisper setup refused: {code} ({text})"));
                        }
                    }
                    snapshot.apply(&m);
                    let snap = &snapshot;
                    driver.on_server(&m, &|u: &str| sign_pub_of(snap, u));
                    if plan.whisper {
                        driver.set_view(&snapshot.voice, &snapshot.channels);
                    }
                }
            },
            out = driver.next() => match out {
                DriverOut::Send(msg) => {
                    req += 1;
                    if let Err(e) = sock.send(&ClientFrame { req, msg }).await { break Err(e.to_string()) }
                }
                DriverOut::SendBody(b) => {
                    if let Err(e) = sock.send_voice(&b).await { break Err(e.to_string()) }
                }
                DriverOut::Event(VoiceEvent::Joined { e2e, .. }) => {
                    part.e2e = Some(e2e);
                    let _ = notes.send(Note::Joined { number: plan.number, e2e });
                }
                DriverOut::Event(VoiceEvent::ModeChanged { e2e, .. }) => part.e2e = Some(e2e),
                DriverOut::Event(VoiceEvent::Transport { udp }) => {
                    let measuring = schedule.as_ref().is_some_and(|s| shared.us(Instant::now()) >= s.window.from_us);
                    part.on_transport(udp, measuring);
                }
                DriverOut::Event(VoiceEvent::Left { reason }) => break Err(format!("voice session ended: {reason}")),
                DriverOut::Event(VoiceEvent::Target { slot, recipients, .. }) if plan.sends && schedule.as_ref().and_then(|s| s.job.as_ref()).is_some_and(|j| j.slot == slot) => {
                    let mut released: Vec<String> = recipients.into_iter().filter(|r| r.held.is_none()).map(|r| r.user_id).collect();
                    released.sort();
                    part.target = Some(released);
                }
                DriverOut::Event(_) => {}
            },
            p = play_rx.recv() => {
                let Some((speaker, opus)) = p else { break Err("player closed".into()) };
                if !opus.is_empty() {
                    part.heard += 1;
                }
                if let Some(s) = &schedule {
                    // Latency is stamped here, when this loop takes the frame
                    // from the driver's play channel: it includes the server's
                    // bundling tick and the client's jitter buffer.
                    if part.on_played(&s.window, &s.ids, &speaker, &opus, shared.us(Instant::now())) {
                        bump(shared.progress, &mut live_received, &shared.live.received);
                    }
                } else if opus.is_empty() {
                    part.lost_markers += 1;
                }
            },
            r = start_rx.changed(), if schedule.is_none() => {
                if r.is_err() {
                    break Err("aborted".into());
                }
                let s = start_rx.borrow_and_update().clone();
                if let Some(s) = s {
                    if let (true, Some(job)) = (plan.sends, s.job.clone()) {
                        let mut failed = None;
                        for user_id in &job.appoint {
                            req += 1;
                            setup_reqs.push(req);
                            if let Err(e) = sock.send(&ClientFrame { req, msg: ClientMsg::VoiceCommander { user_id: user_id.clone(), on: true } }).await {
                                failed = Some(e.to_string());
                                break;
                            }
                        }
                        if let Some(e) = failed {
                            break Err(e);
                        }
                        if !job.channels.is_empty() || !job.users.is_empty() {
                            // The driver announces the list itself.
                            driver.set_list(job.slot, job.channels.clone(), job.users.clone());
                        }
                    }
                    if plan.sends {
                        let mut t = tokio::time::interval_at(s.start.into(), FRAME_EVERY);
                        // A late wake-up must not move the whole grid: an audio
                        // clock keeps its 20 ms raster, and with `Delay` every
                        // stall of the host shifted all later frames (2.5 % of
                        // them went missing on a laptop's Docker VM while the
                        // server delivered everything). A stall longer than a
                        // period still loses its frames, and --min-send-rate
                        // still fails a host that is too slow.
                        t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                        frames = Some(t);
                    }
                    schedule = Some(s);
                }
            },
            _ = tick_or_pending(&mut frames) => {
                let (Some(s), now) = (&schedule, Instant::now()) else { continue };
                if now >= s.stop {
                    frames = None;
                    continue;
                }
                let t = shared.us(now);
                seq = seq.wrapping_add(1);
                part.on_sent(&s.window, t);
                bump(shared.progress, &mut live_sent, &shared.live.sent);
                // `slot ‖ opus`: the load goes into the own channel, or to
                // the whisper run's slot.
                let mut item = vec![s.job.as_ref().map_or(singularity_protocol::voice::TARGET_CHANNEL, |j| j.slot)];
                item.extend_from_slice(&frame(plan.number, seq, t, &mut rng));
                let _ = opus_tx.send(Bytes::from(item));
            },
            _ = keepalive.tick() => {
                req += 1;
                if let Err(e) = sock.send(&ClientFrame { req, msg: ClientMsg::Ping }).await { break Err(e.to_string()) }
            },
            _ = sleep_or_pending(schedule.as_ref().map(|s| s.stop + Duration::from_millis(200))) => break Ok(()),
        }
    };
    part.udp = driver.on_udp();
    part.finished = result.is_ok() && driver.joined() && driver.left().is_none();
    let err = match result {
        Err(e) => Some(e),
        Ok(()) if !part.finished => Some("the voice session was not live at the end".into()),
        Ok(()) => None,
    };
    drop(driver);
    if plan.leave {
        if let Err(e) = leave_server(&mut sock, req.wrapping_add(1)).await {
            eprintln!("sg-load: load-{:03}: leaving the server failed: {e}", plan.number);
        }
    }
    sock.close().await;
    (part, err)
}

/// Leaves the server (it removes the member) and waits for the confirmation.
async fn leave_server(sock: &mut Socket, req: u32) -> Result<(), String> {
    sock.send(&ClientFrame { req, msg: ClientMsg::Leave }).await.map_err(|e| e.to_string())?;
    let deadline = tokio::time::Instant::now() + LEAVE_WAIT;
    loop {
        match tokio::time::timeout_at(deadline, sock.recv_any()).await {
            Err(_) => return Err("no answer".into()),
            Ok(Err(e)) => return Err(e.to_string()),
            Ok(Ok(Incoming::Msg(m))) => match *m {
                ServerMsg::Ok { req: r } if r == req => return Ok(()),
                ServerMsg::Error { req: Some(r), code, text } if r == req => return Err(format!("{code} ({text})")),
                _ => {}
            },
            Ok(Ok(Incoming::Voice(_))) => {}
        }
    }
}
