//! Sans-IO state machine of one server voice session on the client: between
//! the key ring and jitter buffers below and the IO driver above. It takes
//! server control messages, captured Opus frames, received voice bodies and
//! time ticks, and returns what to send, what to play, what to show and the
//! Opus bitrate to use. No sockets, no clocks, no tasks.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use rand_core::{OsRng, RngCore};
use singularity_protocol::voice::{
    bundle_entries, encode_body, kem_sig_payload, parse_body, parse_inner, parse_sid, Body, KEM_CT_LEN, TARGET_CHANNEL,
    WRAPPED_KEY_LEN,
};
use singularity_protocol::{
    Channel, ClientMsg, Id, ServerMsg, VoiceKeyOut, VoicePeerInfo, VoiceSecretInfo, VoiceSession, KEM_PUB_LEN,
};
use zeroize::Zeroizing;

use super::jitter::{Jitter, Popped};
use super::keys::{KeyRing, OpenError, Peer};
use super::VoiceEvent;
use crate::identity::{self, Identity};
use crate::kem::SessionKem;

/// A fresh E2E key this long after the first leave of a burst.
const REKEY_AFTER_LEAVE: Duration = Duration::from_secs(2);
/// A sender whose frames do not open this long is asked for its key.
const KEY_REQUEST_AFTER: Duration = Duration::from_secs(3);
/// The request repeats this often while frames still do not open; a sender
/// that sent nothing for this long is no longer chased.
const KEY_REQUEST_REPEAT: Duration = Duration::from_secs(5);
/// At most one key-request answer per requester in this time: each answer
/// costs a KEM encapsulation.
const KEY_ANSWER_INTERVAL: Duration = Duration::from_secs(2);
/// A speaker is active while a frame of it opened within this time.
const SPEAKING_HOLD: Duration = Duration::from_millis(500);
const LOSS_WINDOW: Duration = Duration::from_secs(5);
/// Loss warning on above 5 %, off below 2 % (per mille).
const LOSS_ON_PERMILLE: u64 = 50;
const LOSS_OFF_PERMILLE: u64 = 20;
/// The server takes at most this many entries per `VoiceKeys`.
pub const MAX_KEYS_PER_MSG: usize = 24;
/// The Opus bitrate the driver starts with; never emitted.
pub const INITIAL_BITRATE: u32 = 32_000;
const SIG_LEN: usize = 64;
/// Bound on malformed peer announcements remembered (for deduplication).
const MAX_UNUSABLE: usize = 1024;
/// `Left` reason: the server answered the join for the other mode.
pub const LEFT_MODE_CHANGED: &str = "mode-changed";
/// `Left` reason: no send key can be made any more (key space used up).
pub const LEFT_RESET: &str = "reset";

/// What the driver must do. Frames are sealed; nothing here is key material.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// Send over the WebSocket.
    Control(ClientMsg),
    /// A body of kind `Frame` to send to the server (UDP or WS fallback).
    Frame(Vec<u8>),
    /// Decode and mix; `None` = a lost frame (Opus loss concealment).
    Play { user_id: Id, opus: Option<Vec<u8>> },
    Event(VoiceEvent),
    /// The Opus bitrate to encode with from now on.
    Bitrate(u32),
}

/// Bitrate ladder over the number of speakers heard at once.
fn bitrate_for(speakers: usize) -> u32 {
    match speakers {
        0..=4 => 32_000,
        5..=16 => 24_000,
        _ => 16_000,
    }
}

/// Packs keys into `VoiceKeys` messages of at most `MAX_KEYS_PER_MSG`
/// entries, never two for the same recipient in one message (the server
/// refuses that). Two keys for one recipient keep their order: the second
/// lands in a later message. Keys to recipients not `allowed` are dropped.
fn chunk(keys: Vec<VoiceKeyOut>, allowed: impl Fn(&str) -> bool) -> Vec<Out> {
    let mut msgs: Vec<Vec<VoiceKeyOut>> = Vec::new();
    for k in keys.into_iter().filter(|k| allowed(&k.to)) {
        match msgs.iter_mut().find(|m| m.len() < MAX_KEYS_PER_MSG && m.iter().all(|x| x.to != k.to)) {
            Some(m) => m.push(k),
            None => msgs.push(vec![k]),
        }
    }
    msgs.into_iter().map(|keys| Out::Control(ClientMsg::VoiceKeys { keys })).collect()
}

/// Plays all a stream's held frames in order. Gaps between held frames are
/// reported lost; nothing after the last one is.
fn drain(j: &mut Jitter, now: Instant) -> Vec<Popped> {
    let mut all = Vec::new();
    // Each pop far enough in the future releases one gap; at most three
    // frames are ever held, so four rounds empty it.
    for k in 1..=4u32 {
        all.extend(j.pop(now + Duration::from_millis(100) * k));
    }
    all
}

/// One sender's frames under one key: the counter restarts per epoch, so
/// the jitter sequence is only meaningful within it.
struct Stream {
    e2e: bool,
    epoch: u32,
    jitter: Jitter,
}

impl Stream {
    /// True if `(e2e, epoch)` belongs to an older key than this stream: an
    /// earlier epoch of the same kind, or the other kind while this one is
    /// the current mode's.
    fn is_newer_than(&self, e2e: bool, epoch: u32, mode: bool) -> bool {
        if self.e2e == e2e {
            self.epoch > epoch
        } else {
            self.e2e == mode
        }
    }
}

/// Everything held for one peer session.
struct PeerState {
    index: u16,
    sid: [u8; 8],
    /// Its session KEM key is signed by its identity: keys go to it and are
    /// taken from it. Otherwise it can only be heard in standard mode.
    e2e_ok: bool,
    /// `KeyMissing { missing: true }` was reported and not yet cleared.
    missing_reported: bool,
    /// First and latest frame that found no key, since the last one that opened.
    nokey_since: Option<Instant>,
    last_nokey: Option<Instant>,
    next_request: Option<Instant>,
    last_answer: Option<Instant>,
    last_frame: Option<Instant>,
    speaking: bool,
    stream: Option<Stream>,
}

impl PeerState {
    fn new(index: u16, sid: [u8; 8], e2e_ok: bool) -> PeerState {
        PeerState {
            index,
            sid,
            e2e_ok,
            missing_reported: false,
            nokey_since: None,
            last_nokey: None,
            next_request: None,
            last_answer: None,
            last_frame: None,
            speaking: false,
            stream: None,
        }
    }

    fn reset_missing_timer(&mut self) {
        self.nokey_since = None;
        self.last_nokey = None;
        self.next_request = None;
    }
}

#[derive(PartialEq, Eq)]
enum Phase {
    /// `VoiceJoin` sent, waiting for `VoiceJoined`.
    Joining,
    Joined,
    /// Left or ended by the server: every method returns nothing.
    Finished,
}

/// One voice session. Deliberately no `Debug`: it owns the key ring.
pub struct VoiceCore {
    channel_id: Id,
    me: Id,
    sid: [u8; 8],
    ring: KeyRing,
    phase: Phase,
    /// Users announced with a malformed session (not in `peers`), and
    /// whether `KeyMissing{true}` was reported for them. At most
    /// `MAX_UNUSABLE` are tracked.
    unusable: HashMap<Id, bool>,
    peers: HashMap<Id, PeerState>,
    by_index: HashMap<u16, Id>,
    rotate_at: Option<Instant>,
    bitrate: u32,
    loss_since: Instant,
    lost: u64,
    played: u64,
    loss_bad: bool,
}

impl VoiceCore {
    /// A new session for `channel`: a fresh sid and session KEM key, and the
    /// `VoiceJoin` that announces them (the KEM key signed with `identity`).
    pub fn start(identity: &Identity, me: Id, channel: &Channel, now: Instant) -> (VoiceCore, ClientMsg) {
        let mut sid = [0u8; 8];
        OsRng.fill_bytes(&mut sid);
        let kem = SessionKem::generate();
        let kem_pub = kem.public();
        let kem_sig = identity.sign(&kem_sig_payload(&channel.id, &sid, &kem_pub));
        let join = ClientMsg::VoiceJoin {
            channel_id: channel.id.clone(),
            sid: hex::encode(sid),
            kem_pub: B64.encode(&kem_pub),
            kem_sig: B64.encode(kem_sig),
        };
        let core = VoiceCore {
            channel_id: channel.id.clone(),
            ring: KeyRing::new(channel.id.clone(), me.clone(), sid, kem, channel.e2e, now),
            me,
            sid,
            phase: Phase::Joining,
            unusable: HashMap::new(),
            peers: HashMap::new(),
            by_index: HashMap::new(),
            rotate_at: None,
            bitrate: INITIAL_BITRATE,
            loss_since: now,
            lost: 0,
            played: 0,
            loss_bad: false,
        };
        (core, join)
    }

    pub fn sid(&self) -> [u8; 8] {
        self.sid
    }

    /// The server's answer to our `VoiceJoin`. Ignored unless it names our
    /// session. Standard mode installs the server secret; E2E mode creates
    /// our first key and sends it to everyone.
    pub fn on_joined(
        &mut self,
        identity: &Identity,
        session: &VoiceSession,
        peers: &[VoicePeerInfo],
        secret: Option<&VoiceSecretInfo>,
        sign_pub_of: &dyn Fn(&str) -> Option<[u8; 32]>,
        now: Instant,
    ) -> Vec<Out> {
        if self.phase != Phase::Joining || parse_sid(&session.sid) != Some(self.sid) {
            return Vec::new();
        }
        // The server treats the channel as standard while we hold it for
        // end-to-end: never take its secret, never stay in E2E there.
        if self.ring.mode() && secret.is_some() {
            self.finish();
            return vec![Out::Event(VoiceEvent::Left { reason: LEFT_MODE_CHANGED.into() })];
        }
        self.phase = Phase::Joined;
        self.loss_since = now;
        let mut admitted = Vec::new();
        for p in peers {
            self.admit(p, sign_pub_of, now, &mut admitted);
        }
        // `Joined`, then every initial peer once, then the rest.
        let mut out = vec![Out::Event(VoiceEvent::Joined { channel_id: self.channel_id.clone(), e2e: self.ring.mode() })];
        let mut ids: Vec<&Id> = self.peers.keys().collect();
        ids.sort();
        out.extend(ids.into_iter().map(|u| Out::Event(VoiceEvent::Peer { user_id: u.clone(), on: true })));
        out.extend(admitted.into_iter().filter(|o| !matches!(o, Out::Event(VoiceEvent::Peer { .. }))));
        if self.ring.mode() {
            let keys = self.ring.rotate_fresh(identity, now);
            out.extend(self.chunk(keys));
        } else if let Some(s) = secret {
            self.install_secret(s, now);
        }
        self.check_exhausted(&mut out);
        out
    }

    /// Any voice-related server message after `VoiceJoin`: peer joined or
    /// left, secret, key, key requested, mode changed, ended, and
    /// `ChannelUpserted` of our channel, `VoiceState` and `MemberLeft`. Anything else is
    /// ignored.
    pub fn on_server(
        &mut self,
        identity: &Identity,
        msg: &ServerMsg,
        sign_pub_of: &dyn Fn(&str) -> Option<[u8; 32]>,
        now: Instant,
    ) -> Vec<Out> {
        if self.phase == Phase::Finished {
            return Vec::new();
        }
        let mut out = Vec::new();
        match msg {
            ServerMsg::VoiceEnded { reason } => {
                self.finish();
                out.push(Out::Event(VoiceEvent::Left { reason: reason.clone() }));
            }
            // A bare channel update of a joined session can only upgrade: a
            // downgrade needs the announcing `VoiceModeChanged`, so none
            // happens unannounced. While joining nothing is sent yet and
            // `Joined` reports the mode, so it is taken either way.
            ServerMsg::ChannelUpserted { channel } if channel.id == self.channel_id && (channel.e2e || self.phase == Phase::Joining) => {
                self.change_mode(identity, channel.e2e, "", now, &mut out);
            }
            ServerMsg::VoiceModeChanged { channel_id, e2e, by } if *channel_id == self.channel_id => {
                self.change_mode(identity, *e2e, by, now, &mut out);
            }
            _ if self.phase == Phase::Joining => {}
            ServerMsg::VoicePeerJoined { peer } => {
                let fresh_e2e_peer = self.admit(peer, sign_pub_of, now, &mut out);
                if fresh_e2e_peer && self.ring.mode() {
                    let keys = self.ring.on_peer_joined(identity, &peer.user_id, now);
                    out.extend(self.chunk(keys));
                }
            }
            ServerMsg::VoicePeerLeft { user_id } => self.peer_left(user_id, now, &mut out),
            // The broadcast everyone (and the UI) sees: whoever it shows
            // outside our channel is no longer a peer, whether or not the
            // server also said `VoicePeerLeft` (so it cannot keep a key
            // recipient nobody sees). No state yet is no contradiction.
            ServerMsg::VoiceState { user_id, state } if state.as_ref().is_none_or(|s| s.channel_id != self.channel_id) => {
                self.peer_left(user_id, now, &mut out);
            }
            // A peer who is no member any more is no peer either: her keys
            // may be replaced by a later `MemberUpserted`, her session not.
            ServerMsg::MemberLeft { user_id } => self.peer_left(user_id, now, &mut out),
            ServerMsg::VoiceSecret { secret } => self.install_secret(secret, now),
            // Whisper slots (1..=9) are not handled yet: their keys and
            // requests fall through to the catch-all and are ignored.
            ServerMsg::VoiceKey { from, slot: TARGET_CHANNEL, epoch, kem, wrapped, sig } => self.take_key(from, *epoch, kem.as_deref(), wrapped, sig, now),
            ServerMsg::VoiceKeyRequested { by, slot: TARGET_CHANNEL } => {
                let due = self.ring.mode()
                    && self.peers.get(by).is_some_and(|p| {
                        p.e2e_ok && p.last_answer.is_none_or(|t| now.saturating_duration_since(t) >= KEY_ANSWER_INTERVAL)
                    });
                if due {
                    if let Some(p) = self.peers.get_mut(by) {
                        p.last_answer = Some(now);
                    }
                    // May start a fresh rotation for everyone: the requester
                    // may have retired our current generation.
                    let keys = self.ring.answer_request(identity, by, now);
                    out.extend(self.chunk(keys));
                }
            }
            _ => {}
        }
        self.check_exhausted(&mut out);
        out
    }

    /// One captured Opus frame (only while PTT is held). Nothing is sent
    /// without a key.
    pub fn on_opus(&mut self, opus: &[u8], now: Instant) -> Vec<Out> {
        if self.phase != Phase::Joined {
            return Vec::new();
        }
        let mut inner = Vec::new();
        if self.ring.seal(opus, &mut inner, now).is_none() {
            return Vec::new();
        }
        let Some(inner) = parse_inner(&inner) else {
            return Vec::new();
        };
        let mut body = Vec::new();
        encode_body(&Body::Frame { target: TARGET_CHANNEL, inner }, &mut body);
        vec![Out::Frame(body)]
    }

    /// A body received from the server. Only bundles carry voice; frames
    /// that do not open are dropped, and only a missing key is followed up.
    pub fn on_body(&mut self, body: &[u8], now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        if self.phase != Phase::Joined {
            return out;
        }
        let Some(Body::Bundle(entries)) = parse_body(body) else {
            return out;
        };
        for (speaker, slot, inner) in bundle_entries(entries) {
            // A whisper frame is never opened with a channel key.
            if slot != TARGET_CHANNEL {
                continue;
            }
            match self.ring.open(speaker, &inner, now) {
                Ok((user, opus)) => self.opened(&user, inner.e2e, inner.epoch, inner.counter, opus, now, &mut out),
                Err(OpenError::NoKey) => {
                    let Some(p) = self.by_index.get(&speaker).and_then(|u| self.peers.get_mut(u)) else {
                        continue;
                    };
                    p.nokey_since.get_or_insert(now);
                    p.last_nokey = Some(now);
                }
                // Unknown speaker (the roster may lag), forged, or repeated.
                Err(OpenError::Bad | OpenError::Replay) => {}
            }
        }
        out
    }

    /// Advances every timer; call every 20 ms.
    pub fn tick(&mut self, identity: &Identity, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        if self.phase != Phase::Joined {
            return out;
        }
        if self.rotate_at.is_some_and(|t| now >= t) {
            self.rotate_at = None;
            let keys = self.ring.rotate_fresh(identity, now);
            out.extend(self.chunk(keys));
            self.check_exhausted(&mut out);
            if self.phase == Phase::Finished {
                return out;
            }
        }
        let e2e = self.ring.mode();
        for (user, p) in &mut self.peers {
            // Missing key.
            if let Some(since) = p.nokey_since {
                if p.last_nokey.is_some_and(|l| now.saturating_duration_since(l) >= KEY_REQUEST_REPEAT) {
                    p.reset_missing_timer();
                } else if now.saturating_duration_since(since) >= KEY_REQUEST_AFTER && p.next_request.is_none_or(|n| now >= n) {
                    p.next_request = Some(now + KEY_REQUEST_REPEAT);
                    if !p.missing_reported {
                        p.missing_reported = true;
                        out.push(Out::Event(VoiceEvent::KeyMissing { user_id: user.clone(), missing: true }));
                    }
                    if e2e && p.e2e_ok {
                        out.push(Out::Control(ClientMsg::VoiceKeyRequest { from: user.clone(), slot: TARGET_CHANNEL }));
                    }
                }
            }
            // Speaking.
            if p.speaking && p.last_frame.is_none_or(|l| now.saturating_duration_since(l) >= SPEAKING_HOLD) {
                p.speaking = false;
                out.push(Out::Event(VoiceEvent::Speaking { user_id: user.clone(), on: false }));
            }
            // Reorder window.
            if let Some(s) = &mut p.stream {
                let pops = s.jitter.pop(now);
                play(user, pops, &mut self.lost, &mut self.played, &mut out);
            }
        }
        // Loss warning.
        if now.saturating_duration_since(self.loss_since) >= LOSS_WINDOW {
            let total = self.lost + self.played;
            if total > 0 {
                let lost = self.lost * 1000;
                let bad = if self.loss_bad { lost >= LOSS_OFF_PERMILLE * total } else { lost > LOSS_ON_PERMILLE * total };
                if bad != self.loss_bad {
                    self.loss_bad = bad;
                    out.push(Out::Event(VoiceEvent::Loss { bad }));
                }
            }
            self.loss_since = now;
            self.lost = 0;
            self.played = 0;
        }
        // Bitrate.
        let rate = bitrate_for(self.peers.values().filter(|p| p.speaking).count());
        if rate != self.bitrate {
            self.bitrate = rate;
            out.push(Out::Bitrate(rate));
        }
        out
    }

    // --- internals ---

    /// Registers a peer from the server's announcement. Returns true for a
    /// new session whose KEM key is properly signed (keys may go to it).
    fn admit(
        &mut self,
        info: &VoicePeerInfo,
        sign_pub_of: &dyn Fn(&str) -> Option<[u8; 32]>,
        now: Instant,
        out: &mut Vec<Out>,
    ) -> bool {
        if info.user_id == self.me {
            return false;
        }
        let Some(sid) = parse_sid(&info.sid) else {
            // Unusable session: whatever we held for the user is stale.
            if let Some(old) = self.peers.remove(&info.user_id) {
                self.forget(&info.user_id, old, out);
            }
            let e2e = self.ring.mode();
            let tracked = self.unusable.len() < MAX_UNUSABLE || self.unusable.contains_key(&info.user_id);
            let reported = self.unusable.get(&info.user_id).copied().unwrap_or(false);
            if tracked {
                self.unusable.insert(info.user_id.clone(), reported || e2e);
            }
            if e2e && !reported {
                out.push(Out::Event(VoiceEvent::KeyMissing { user_id: info.user_id.clone(), missing: true }));
            }
            return false;
        };
        if self.unusable.remove(&info.user_id) == Some(true) {
            out.push(Out::Event(VoiceEvent::KeyMissing { user_id: info.user_id.clone(), missing: false }));
        }
        let kem_pub = B64.decode(&info.kem_pub).ok().filter(|k| k.len() == KEM_PUB_LEN);
        let sig = B64.decode(&info.kem_sig).ok();
        let sign_pub = sign_pub_of(&info.user_id);
        let e2e_ok = match (&kem_pub, &sig, &sign_pub) {
            (Some(k), Some(s), Some(sp)) => identity::verify(sp, &kem_sig_payload(&self.channel_id, &sid, k), s),
            _ => false,
        };
        // A KEM key we cannot trust is never handed to the ring: no key of
        // ours can be wrapped to it, so the server cannot plant one.
        let peer = Peer {
            user_id: info.user_id.clone(),
            index: info.index,
            sid,
            sign_pub: sign_pub.unwrap_or([0; 32]),
            kem_pub: if e2e_ok { kem_pub.unwrap_or_default() } else { Vec::new() },
        };
        if let Some(p) = self.peers.get_mut(&info.user_id) {
            if p.sid == sid && p.e2e_ok == e2e_ok {
                if p.index != info.index {
                    if self.by_index.get(&p.index) == Some(&info.user_id) {
                        self.by_index.remove(&p.index);
                    }
                    p.index = info.index;
                    self.by_index.insert(info.index, info.user_id.clone());
                }
                self.ring.add_peer(peer);
                return false;
            }
            if let Some(old) = self.peers.remove(&info.user_id) {
                self.forget(&info.user_id, old, out);
            }
        }
        // An index taken over from a session we did not see leave: that
        // user left, with everything a leave means.
        if let Some(prev) = self.by_index.get(&info.index).cloned() {
            if let Some(old) = self.peers.remove(&prev) {
                self.forget(&prev, old, out);
                self.departed(now);
            }
        }
        self.ring.add_peer(peer);
        let mut state = PeerState::new(info.index, sid, e2e_ok);
        if !e2e_ok && self.ring.mode() {
            state.missing_reported = true;
            out.push(Out::Event(VoiceEvent::KeyMissing { user_id: info.user_id.clone(), missing: true }));
        }
        self.by_index.insert(info.index, info.user_id.clone());
        self.peers.insert(info.user_id.clone(), state);
        out.push(Out::Event(VoiceEvent::Peer { user_id: info.user_id.clone(), on: true }));
        e2e_ok
    }

    /// A user left the channel (or is shown outside it): exactly what
    /// `VoicePeerLeft` means. A no-op for someone who is no peer (any more).
    fn peer_left(&mut self, user_id: &Id, now: Instant, out: &mut Vec<Out>) {
        if let Some(reported) = self.unusable.remove(user_id) {
            if reported {
                out.push(Out::Event(VoiceEvent::KeyMissing { user_id: user_id.clone(), missing: false }));
            }
        }
        if let Some(p) = self.peers.remove(user_id) {
            self.forget(user_id, p, out);
            self.departed(now);
        }
    }

    /// Once the ring can produce no send key any more, the session ends
    /// visibly instead of going silent.
    fn check_exhausted(&mut self, out: &mut Vec<Out>) {
        if self.phase != Phase::Finished && self.ring.exhausted() {
            self.finish();
            out.push(Out::Event(VoiceEvent::Left { reason: LEFT_RESET.into() }));
        }
    }

    /// Drops a peer session (already taken out of `peers`) everywhere and
    /// clears what the UI shows for it.
    fn forget(&mut self, user_id: &str, p: PeerState, out: &mut Vec<Out>) {
        if self.by_index.get(&p.index).is_some_and(|u| u == user_id) {
            self.by_index.remove(&p.index);
        }
        self.ring.remove_peer(user_id);
        out.push(Out::Event(VoiceEvent::Peer { user_id: user_id.into(), on: false }));
        if p.speaking {
            out.push(Out::Event(VoiceEvent::Speaking { user_id: user_id.into(), on: false }));
        }
        if p.missing_reported {
            out.push(Out::Event(VoiceEvent::KeyMissing { user_id: user_id.into(), missing: false }));
        }
    }

    /// A peer session left (or lost its index to another user). In E2E
    /// mode: everyone's current generations start retiring, and our own
    /// fresh key follows after the debounce.
    fn departed(&mut self, now: Instant) {
        if !self.ring.mode() {
            return;
        }
        self.ring.expect_rotation(now);
        if self.rotate_at.is_none() {
            self.rotate_at = Some(now + REKEY_AFTER_LEAVE);
        }
    }

    fn finish(&mut self) {
        self.phase = Phase::Finished;
        self.peers.clear();
        self.by_index.clear();
        self.unusable.clear();
        self.rotate_at = None;
    }

    /// Switches the ring to `e2e` if it differs. While joining that is all
    /// (`Joined` reports the mode); once joined every change is announced
    /// exactly once (`by` empty if unknown). To E2E: our fresh key goes out
    /// at once; to standard the server sends a secret.
    fn change_mode(&mut self, identity: &Identity, e2e: bool, by: &str, now: Instant, out: &mut Vec<Out>) {
        if self.ring.mode() == e2e {
            return;
        }
        self.ring.set_mode(e2e, now);
        if self.phase != Phase::Joined {
            return;
        }
        out.push(Out::Event(VoiceEvent::ModeChanged { channel_id: self.channel_id.clone(), e2e, by: by.into() }));
        self.rotate_at = None;
        for p in self.peers.values_mut() {
            p.reset_missing_timer();
        }
        // E2E: whoever cannot get keys is reported; standard: the server
        // secret covers everyone, so every report is cleared.
        let missing = |user: &Id, on: bool| Out::Event(VoiceEvent::KeyMissing { user_id: user.clone(), missing: on });
        for (user, p) in &mut self.peers {
            let reported = e2e && (p.missing_reported || !p.e2e_ok);
            if reported != p.missing_reported {
                p.missing_reported = reported;
                out.push(missing(user, reported));
            }
        }
        for (user, reported) in &mut self.unusable {
            if *reported != e2e {
                *reported = e2e;
                out.push(missing(user, e2e));
            }
        }
        if e2e {
            let keys = self.ring.rotate_fresh(identity, now);
            out.extend(self.chunk(keys));
        }
    }

    /// A standard-mode server secret; refused by the ring in E2E mode.
    fn install_secret(&mut self, s: &VoiceSecretInfo, now: Instant) {
        if self.ring.mode() {
            return;
        }
        let Ok(raw) = B64.decode(&s.secret).map(Zeroizing::new) else {
            return;
        };
        if raw.len() != 32 {
            return;
        }
        let mut secret = Zeroizing::new([0u8; 32]);
        secret.copy_from_slice(&raw);
        // The ring wipes its by-value copy.
        let _ = self.ring.set_secret(s.epoch, *secret, now);
    }

    /// A relayed sender key: only in E2E mode, only from a peer whose KEM key
    /// we trust, only with well-formed fields.
    fn take_key(&mut self, from: &str, epoch: u32, kem: Option<&str>, wrapped: &str, sig: &str, now: Instant) {
        if !self.ring.mode() || !self.peers.get(from).is_some_and(|p| p.e2e_ok) {
            return;
        }
        let kem = match kem {
            None => None,
            Some(k) => match B64.decode(k) {
                Ok(v) if v.len() == KEM_CT_LEN => Some(v),
                _ => return,
            },
        };
        let (Ok(wrapped), Ok(sig)) = (B64.decode(wrapped), B64.decode(sig)) else {
            return;
        };
        if wrapped.len() != WRAPPED_KEY_LEN || sig.len() != SIG_LEN {
            return;
        }
        let _ = self.ring.on_key(from, epoch, kem.as_deref(), &wrapped, &sig, now);
    }

    /// A frame of `user` opened.
    #[allow(clippy::too_many_arguments)]
    fn opened(&mut self, user: &Id, e2e: bool, epoch: u32, counter: u32, opus: Vec<u8>, now: Instant, out: &mut Vec<Out>) {
        let mode = self.ring.mode();
        let Some(p) = self.peers.get_mut(user) else {
            return;
        };
        p.reset_missing_timer();
        if p.missing_reported {
            p.missing_reported = false;
            out.push(Out::Event(VoiceEvent::KeyMissing { user_id: user.clone(), missing: false }));
        }
        p.last_frame = Some(now);
        if !p.speaking {
            p.speaking = true;
            out.push(Out::Event(VoiceEvent::Speaking { user_id: user.clone(), on: true }));
        }
        match &mut p.stream {
            Some(s) if s.e2e == e2e && s.epoch == epoch => {}
            // A late frame of a key the sender has moved on from.
            Some(s) if s.is_newer_than(e2e, epoch, mode) => return,
            other => {
                if let Some(mut old) = other.take() {
                    let pops = drain(&mut old.jitter, now);
                    play(user, pops, &mut self.lost, &mut self.played, out);
                }
                *other = Some(Stream { e2e, epoch, jitter: Jitter::new() });
            }
        }
        let Some(s) = &mut p.stream else {
            return;
        };
        s.jitter.push(u64::from(counter), opus, now);
        let pops = s.jitter.pop(now);
        play(user, pops, &mut self.lost, &mut self.played, out);
    }

    fn chunk(&self, keys: Vec<VoiceKeyOut>) -> Vec<Out> {
        chunk(keys, |to| self.peers.get(to).is_some_and(|p| p.e2e_ok))
    }
}

fn play(user: &Id, pops: Vec<Popped>, lost: &mut u64, played: &mut u64, out: &mut Vec<Out>) {
    for p in pops {
        let opus = match p {
            Popped::Frame(f) => {
                *played += 1;
                Some(f)
            }
            Popped::Lost => {
                *lost += 1;
                None
            }
        };
        out.push(Out::Play { user_id: user.clone(), opus });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use singularity_protocol::voice::{encode_inner, epoch, pack_bundles, MAX_DATAGRAM_BYTES, OUTER_OVERHEAD};
    use singularity_protocol::{ChannelKind, VoiceStateInfo};
    use std::cell::Cell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    const CH: &str = "chan-1";
    const OP: &str = "op";
    const MAX_BODY: usize = MAX_DATAGRAM_BYTES - OUTER_OVERHEAD;
    const TICK: Duration = Duration::from_millis(20);

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn channel(e2e: bool) -> Channel {
        Channel { id: CH.into(), category_id: "cat".into(), kind: ChannelKind::Voice, name: "Funk".into(), position: 0, e2e }
    }

    fn gen_of(e: u32) -> u16 {
        singularity_protocol::voice::epoch_parts(e).0
    }

    /// One client: its identity, its core, what the server announces for it,
    /// and everything the core emitted.
    struct Node {
        user: Id,
        identity: Identity,
        core: VoiceCore,
        info: VoicePeerInfo,
        inbox: VecDeque<ServerMsg>,
        pending: VecDeque<Out>,
        events: Vec<VoiceEvent>,
        plays: Vec<(Id, Option<Vec<u8>>)>,
        controls: Vec<ClientMsg>,
        bitrates: Vec<u32>,
        said: u64,
    }

    type Filter = Box<dyn Fn(&str, &str, u64) -> bool>;

    /// N cores and a fake server that relays by the server's rules: keys to
    /// their `to` only while it is in the channel, at most 24 per message and
    /// one per recipient; key requests to the named sender; join/leave
    /// announcements; the standard secret on join and a new one after a
    /// leave or a switch to standard; and every sent frame as a bundle to
    /// everyone else.
    struct Net {
        t: Instant,
        ch: Channel,
        nodes: Vec<Node>,
        sign_pubs: HashMap<Id, [u8; 32]>,
        next_index: u16,
        std_epoch: u32,
        secret: [u8; 32],
        key_log: Vec<(Id, Vec<VoiceKeyOut>)>,
        swallow: Option<(Id, Id)>,
        tamper: Vec<Id>,
        drop_frame: Option<Filter>,
        frame_n: HashMap<(Id, Id), u64>,
        /// Nodes that are never told about a leave.
        hide_leave_from: Vec<Id>,
    }

    impl Net {
        fn new(e2e: bool) -> Net {
            Net {
                t: Instant::now(),
                ch: channel(e2e),
                nodes: Vec::new(),
                sign_pubs: HashMap::new(),
                next_index: 1,
                std_epoch: epoch(1, 0),
                secret: [7; 32],
                key_log: Vec::new(),
                swallow: None,
                tamper: Vec::new(),
                drop_frame: None,
                frame_n: HashMap::new(),
                hide_leave_from: Vec::new(),
            }
        }

        fn with(e2e: bool, names: &[&str]) -> Net {
            let mut net = Net::new(e2e);
            for n in names {
                net.join(n);
            }
            net
        }

        fn i(&self, name: &str) -> usize {
            self.nodes.iter().position(|n| n.user == name).unwrap_or_else(|| panic!("no node {name}"))
        }

        fn node(&mut self, name: &str) -> &mut Node {
            let i = self.i(name);
            &mut self.nodes[i]
        }

        fn join(&mut self, name: &str) {
            let identity = Identity::generate();
            self.sign_pubs.insert(name.into(), identity.sign_pub());
            let (mut core, msg) = VoiceCore::start(&identity, name.into(), &self.ch, self.t);
            let ClientMsg::VoiceJoin { channel_id, sid, kem_pub, kem_sig } = msg else { panic!("not a join") };
            assert_eq!(channel_id, CH);
            assert_eq!(parse_sid(&sid), Some(core.sid()));
            let kem = B64.decode(&kem_pub).unwrap();
            let sig = B64.decode(&kem_sig).unwrap();
            assert!(identity::verify(&identity.sign_pub(), &kem_sig_payload(CH, &core.sid(), &kem), &sig), "the server checks this");
            let kem_sig = if self.tamper.iter().any(|t| t == name) {
                let mut s = sig.clone();
                s[0] ^= 1;
                B64.encode(s)
            } else {
                kem_sig
            };
            let info = VoicePeerInfo { user_id: name.into(), index: self.next_index, sid: sid.clone(), kem_pub, kem_sig };
            self.next_index += 1;
            let peers: Vec<VoicePeerInfo> = self.nodes.iter().map(|n| n.info.clone()).collect();
            let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: info.index };
            let secret = (!self.ch.e2e).then(|| VoiceSecretInfo { epoch: self.std_epoch, secret: B64.encode(self.secret) });
            let sign_pubs = &self.sign_pubs;
            let out = core.on_joined(&identity, &session, &peers, secret.as_ref(), &|u| sign_pubs.get(u).copied(), self.t);
            for n in &mut self.nodes {
                n.inbox.push_back(ServerMsg::VoicePeerJoined { peer: info.clone() });
            }
            self.nodes.push(Node {
                user: name.into(),
                identity,
                core,
                info,
                inbox: VecDeque::new(),
                pending: out.into(),
                events: Vec::new(),
                plays: Vec::new(),
                controls: Vec::new(),
                bitrates: Vec::new(),
                said: 0,
            });
            self.pump();
        }

        fn leave(&mut self, name: &str) {
            let i = self.i(name);
            self.nodes.remove(i);
            for n in self.nodes.iter_mut().filter(|n| !self.hide_leave_from.contains(&n.user)) {
                n.inbox.push_back(ServerMsg::VoicePeerLeft { user_id: name.into() });
            }
            if !self.ch.e2e {
                self.reissue();
            }
            self.pump();
        }

        fn reissue(&mut self) {
            self.std_epoch = epoch(gen_of(self.std_epoch) + 1, 0);
            self.secret = [gen_of(self.std_epoch) as u8; 32];
            let secret = VoiceSecretInfo { epoch: self.std_epoch, secret: B64.encode(self.secret) };
            for n in &mut self.nodes {
                n.inbox.push_back(ServerMsg::VoiceSecret { secret: secret.clone() });
            }
            self.pump();
        }

        fn set_mode(&mut self, e2e: bool) {
            self.ch.e2e = e2e;
            for n in &mut self.nodes {
                n.inbox.push_back(ServerMsg::ChannelUpserted { channel: self.ch.clone() });
                n.inbox.push_back(ServerMsg::VoiceModeChanged { channel_id: CH.into(), e2e, by: OP.into() });
            }
            if !e2e {
                self.reissue();
            }
            self.pump();
        }

        /// A server message to one node.
        fn deliver(&mut self, name: &str, msg: ServerMsg) {
            self.node(name).inbox.push_back(msg);
            self.pump();
        }

        /// A server message to every node, delivered together.
        fn deliver_all(&mut self, msg: ServerMsg) {
            for n in &mut self.nodes {
                n.inbox.push_back(msg.clone());
            }
            self.pump();
        }

        fn mode_events(&self, name: &str) -> Vec<VoiceEvent> {
            self.nodes[self.i(name)].events.iter().filter(|e| matches!(e, VoiceEvent::ModeChanged { .. })).cloned().collect()
        }

        fn pump(&mut self) {
            loop {
                let mut busy = false;
                for i in 0..self.nodes.len() {
                    while let Some(m) = self.nodes[i].inbox.pop_front() {
                        busy = true;
                        let sign_pubs = &self.sign_pubs;
                        let n = &mut self.nodes[i];
                        let out = n.core.on_server(&n.identity, &m, &|u| sign_pubs.get(u).copied(), self.t);
                        n.pending.extend(out);
                    }
                    while let Some(o) = self.nodes[i].pending.pop_front() {
                        busy = true;
                        self.route(i, o);
                    }
                }
                if !busy {
                    break;
                }
            }
        }

        fn route(&mut self, i: usize, o: Out) {
            match o {
                Out::Control(msg) => {
                    self.nodes[i].controls.push(msg.clone());
                    self.server(i, msg);
                }
                Out::Frame(body) => self.relay(i, &body),
                Out::Play { user_id, opus } => self.nodes[i].plays.push((user_id, opus)),
                Out::Event(e) => self.nodes[i].events.push(e),
                Out::Bitrate(b) => self.nodes[i].bitrates.push(b),
            }
        }

        fn server(&mut self, i: usize, msg: ClientMsg) {
            let from = self.nodes[i].user.clone();
            match msg {
                ClientMsg::VoiceKeys { keys } => {
                    assert!(self.ch.e2e, "the server refuses keys in standard mode");
                    assert!(!keys.is_empty() && keys.len() <= MAX_KEYS_PER_MSG, "{} keys in one message", keys.len());
                    let mut to: Vec<&str> = keys.iter().map(|k| k.to.as_str()).collect();
                    to.sort();
                    to.dedup();
                    assert_eq!(to.len(), keys.len(), "two entries for one recipient");
                    self.key_log.push((from.clone(), keys.clone()));
                    for k in keys {
                        if self.swallow.as_ref().is_some_and(|(f, t)| *f == from && *t == k.to) {
                            continue;
                        }
                        if let Some(n) = self.nodes.iter_mut().find(|n| n.user == k.to) {
                            n.inbox.push_back(ServerMsg::VoiceKey { from: from.clone(), slot: 0, epoch: k.epoch, kem: k.kem, wrapped: k.wrapped, sig: k.sig });
                        }
                    }
                }
                ClientMsg::VoiceKeyRequest { from: target, slot: 0 } => {
                    if let Some(n) = self.nodes.iter_mut().find(|n| n.user == target) {
                        n.inbox.push_back(ServerMsg::VoiceKeyRequested { by: from, slot: 0 });
                    }
                }
                other => panic!("unexpected control message {other:?}"),
            }
        }

        fn relay(&mut self, i: usize, body: &[u8]) {
            let Some(Body::Frame { target, inner }) = parse_body(body) else { panic!("not a frame body") };
            assert_eq!(target, TARGET_CHANNEL);
            let mut ib = Vec::new();
            encode_inner(&inner, &mut ib);
            let (from, idx) = (self.nodes[i].user.clone(), self.nodes[i].info.index);
            for j in 0..self.nodes.len() {
                if j == i {
                    continue;
                }
                let to = self.nodes[j].user.clone();
                let n = self.frame_n.entry((from.clone(), to.clone())).or_insert(0);
                *n += 1;
                if self.drop_frame.as_ref().is_some_and(|d| d(&from, &to, *n)) {
                    continue;
                }
                for b in pack_bundles(std::iter::once((idx, 0u8, ib.as_slice())), MAX_BODY) {
                    let out = self.nodes[j].core.on_body(&b, self.t);
                    self.nodes[j].pending.extend(out);
                }
            }
        }

        /// One captured frame from `name`; returns the bodies it sent.
        fn speak(&mut self, name: &str) -> Vec<Vec<u8>> {
            let (t, i) = (self.t, self.i(name));
            let n = &mut self.nodes[i];
            n.said += 1;
            let opus = payload(name, n.said);
            let out = n.core.on_opus(&opus, t);
            let bodies = out.iter().filter_map(|o| if let Out::Frame(b) = o { Some(b.clone()) } else { None }).collect();
            n.pending.extend(out);
            self.pump();
            bodies
        }

        /// Runs 20 ms ticks for `d`; every name in `speakers` sends a frame each tick.
        fn run(&mut self, d: Duration, speakers: &[&str]) {
            for _ in 0..(d.as_millis() / TICK.as_millis()) {
                self.t += TICK;
                for s in speakers {
                    self.speak(s);
                }
                for i in 0..self.nodes.len() {
                    let n = &mut self.nodes[i];
                    let out = n.core.tick(&n.identity, self.t);
                    n.pending.extend(out);
                }
                self.pump();
            }
        }

        fn heard(&self, listener: &str, speaker: &str, opus: &[u8]) -> bool {
            self.nodes[self.i(listener)].plays.iter().any(|(u, o)| u == speaker && o.as_deref() == Some(opus))
        }

        /// Every node speaks once; every other node must play that frame.
        fn all_hear_all(&mut self) {
            let names: Vec<Id> = self.nodes.iter().map(|n| n.user.clone()).collect();
            for s in &names {
                assert!(!self.speak(s).is_empty(), "{s} sent nothing");
                let said = payload(s, self.node(s).said);
                for r in names.iter().filter(|r| *r != s) {
                    assert!(self.heard(r, s, &said), "{r} did not hear {s}");
                }
            }
        }

        fn key_missing(&self, listener: &str, speaker: &str) -> Vec<bool> {
            self.nodes[self.i(listener)]
                .events
                .iter()
                .filter_map(|e| match e {
                    VoiceEvent::KeyMissing { user_id, missing } if user_id == speaker => Some(*missing),
                    _ => None,
                })
                .collect()
        }

        fn keys_from(&self, from: &str) -> Vec<&Vec<VoiceKeyOut>> {
            self.key_log.iter().filter(|(f, _)| f == from).map(|(_, k)| k).collect()
        }
    }

    fn payload(name: &str, n: u64) -> Vec<u8> {
        format!("{name}#{n}").into_bytes()
    }

    fn frame_epoch(body: &[u8]) -> u32 {
        let Some(Body::Frame { inner, .. }) = parse_body(body) else { panic!("not a frame") };
        inner.epoch
    }

    fn peer_on(u: &str) -> VoiceEvent {
        VoiceEvent::Peer { user_id: u.into(), on: true }
    }

    fn voice_state(user: &str, channel: Option<&str>) -> ServerMsg {
        let state = channel.map(|c| VoiceStateInfo { user_id: user.into(), channel_id: c.into(), muted: false, deafened: false, commander: false });
        ServerMsg::VoiceState { user_id: user.into(), state }
    }

    impl Net {
        /// `name`'s peer events, in order, as (user, on).
        fn peer_events(&self, name: &str) -> Vec<(Id, bool)> {
            self.nodes[self.i(name)]
                .events
                .iter()
                .filter_map(|e| if let VoiceEvent::Peer { user_id, on } = e { Some((user_id.clone(), *on)) } else { None })
                .collect()
        }

        /// The users `name` currently treats as peers, from its events.
        fn shown_peers(&self, name: &str) -> Vec<Id> {
            let mut on: Vec<Id> = Vec::new();
            for (u, o) in self.peer_events(name) {
                on.retain(|x| *x != u);
                if o {
                    on.push(u);
                }
            }
            on.sort();
            on
        }

        /// A server message to some nodes, delivered together.
        fn deliver_to(&mut self, names: &[&str], msg: ServerMsg) {
            for n in names {
                self.node(n).inbox.push_back(msg.clone());
            }
            self.pump();
        }
    }

    fn secret_msg(gen: u16) -> ServerMsg {
        ServerMsg::VoiceSecret { secret: VoiceSecretInfo { epoch: epoch(gen, 0), secret: B64.encode([gen as u8; 32]) } }
    }

    fn frame_is_e2e(body: &[u8]) -> bool {
        let Some(Body::Frame { inner, .. }) = parse_body(body) else { panic!("not a frame") };
        inner.e2e
    }

    // --- talking ---

    #[test]
    fn two_cores_talk_in_standard_mode() {
        let mut net = Net::with(false, &["a", "b"]);
        assert_eq!(net.node("a").events, [VoiceEvent::Joined { channel_id: CH.into(), e2e: false }, peer_on("b")]);
        net.all_hear_all();
        assert!(!frame_is_e2e(&net.speak("a")[0]));
        assert!(net.key_log.is_empty());
    }

    #[test]
    fn two_cores_talk_in_e2e_mode() {
        let mut net = Net::with(true, &["a", "b"]);
        net.all_hear_all();
        assert!(frame_is_e2e(&net.speak("b")[0]));
        assert!(!net.keys_from("a").is_empty() && !net.keys_from("b").is_empty());
    }

    #[test]
    fn hundred_cores_exchange_keys_in_chunks() {
        // 100 cores are ~10k ML-KEM operations, ~145 s in a debug build;
        // 40 keep it near 20 s and still fill whole 24-key messages. The
        // load tool covers 100.
        const CORES: usize = 40;
        let names: Vec<String> = (0..CORES).map(|i| format!("u{i:03}")).collect();
        let mut net = Net::new(true);
        for n in &names {
            net.join(n);
        }
        // The relay asserted ≤ 24 entries per message and one per recipient.
        assert!(net.key_log.iter().any(|(_, k)| k.len() == MAX_KEYS_PER_MSG), "chunking was exercised");
        net.all_hear_all();
    }

    #[test]
    fn join_during_rotation_converges() {
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.leave("c");
        net.run(ms(1000), &[]);
        net.join("d");
        net.run(ms(2000), &[]);
        net.all_hear_all();
        // The rotation after c left reached d too.
        let fresh = net.keys_from("a").into_iter().flatten().filter(|k| gen_of(k.epoch) == 2).map(|k| k.to.clone()).collect::<Vec<_>>();
        assert_eq!(fresh, ["b", "d"]);
    }

    #[test]
    fn missing_key_is_requested_and_reported() {
        let mut net = Net::with(true, &["a"]);
        net.swallow = Some(("a".into(), "b".into()));
        net.join("b");
        net.run(ms(2900), &["a"]);
        assert!(net.key_missing("b", "a").is_empty());
        assert!(!net.node("b").controls.iter().any(|c| matches!(c, ClientMsg::VoiceKeyRequest { .. })));
        net.swallow = None;
        net.run(ms(200), &["a"]);
        assert_eq!(net.key_missing("b", "a"), [true, false]);
        assert!(net.node("b").controls.contains(&ClientMsg::VoiceKeyRequest { from: "a".into(), slot: 0 }));
        net.all_hear_all();
    }

    #[test]
    fn a_missing_key_request_repeats_every_five_seconds() {
        let mut net = Net::with(true, &["a"]);
        net.swallow = Some(("a".into(), "b".into()));
        net.join("b");
        net.run(ms(8100), &["a"]);
        let requests = net.node("b").controls.iter().filter(|c| matches!(c, ClientMsg::VoiceKeyRequest { .. })).count();
        assert_eq!(requests, 2, "at 3 s and at 8 s");
        assert_eq!(net.key_missing("b", "a"), [true], "reported once");
    }

    #[test]
    fn several_leaves_cause_one_rotation() {
        let mut net = Net::with(true, &["a", "b", "c", "d", "e"]);
        net.all_hear_all();
        net.key_log.clear();
        net.leave("c");
        net.run(ms(500), &[]);
        net.leave("d");
        net.run(ms(1400), &[]);
        assert!(net.keys_from("a").is_empty(), "debounced");
        net.run(ms(1600), &[]);
        let msgs = net.keys_from("a");
        assert_eq!(msgs.len(), 1, "one rotation");
        assert_eq!(msgs[0].iter().map(|k| k.to.as_str()).collect::<Vec<_>>(), ["b", "e"]);
        net.all_hear_all();
    }

    #[test]
    fn mode_switch_to_e2e_rotates_and_reports() {
        let mut net = Net::with(false, &["a", "b"]);
        net.all_hear_all();
        net.set_mode(true);
        for n in ["a", "b"] {
            // The server sends `ChannelUpserted` first: it triggers the upgrade.
            assert_eq!(net.mode_events(n), [VoiceEvent::ModeChanged { channel_id: CH.into(), e2e: true, by: String::new() }]);
        }
        assert!(!net.keys_from("a").is_empty(), "keys sent at once");
        assert!(frame_is_e2e(&net.speak("a")[0]), "the server secret no longer seals");
        net.all_hear_all();
        // A server secret in E2E mode is not taken.
        let secret = VoiceSecretInfo { epoch: epoch(9, 0), secret: B64.encode([9u8; 32]) };
        net.node("a").inbox.push_back(ServerMsg::VoiceSecret { secret });
        net.pump();
        assert!(frame_is_e2e(&net.speak("a")[0]));
        // And back: the new server secret takes over.
        net.set_mode(false);
        assert!(!frame_is_e2e(&net.speak("a")[0]));
        net.all_hear_all();
        assert_eq!(net.mode_events("b")[1], VoiceEvent::ModeChanged { channel_id: CH.into(), e2e: false, by: OP.into() });
        assert_eq!(net.mode_events("b").len(), 2);
    }

    #[test]
    fn a_bare_channel_upsert_cannot_downgrade() {
        let mut net = Net::with(true, &["a", "b"]);
        net.all_hear_all();
        let e2e_epoch = frame_epoch(&net.speak("a")[0]);
        net.deliver("a", ServerMsg::ChannelUpserted { channel: channel(false) });
        net.deliver("a", secret_msg(5));
        let f = net.speak("a").remove(0);
        assert!(frame_is_e2e(&f), "still sealed end to end");
        assert_eq!(frame_epoch(&f), e2e_epoch);
        assert!(net.mode_events("a").is_empty());
        net.deliver("a", ServerMsg::VoiceModeChanged { channel_id: CH.into(), e2e: false, by: OP.into() });
        assert_eq!(net.mode_events("a"), [VoiceEvent::ModeChanged { channel_id: CH.into(), e2e: false, by: OP.into() }]);
        net.deliver("a", secret_msg(6));
        let f = net.speak("a").remove(0);
        assert!(!frame_is_e2e(&f));
        assert_eq!(frame_epoch(&f), epoch(6, 0));
        net.deliver("a", ServerMsg::ChannelUpserted { channel: channel(false) });
        assert_eq!(net.mode_events("a").len(), 1);
    }

    #[test]
    fn an_upgrade_by_channel_upsert_is_announced_once() {
        let mut net = Net::with(false, &["a", "b"]);
        net.ch.e2e = true;
        net.deliver_all(ServerMsg::ChannelUpserted { channel: channel(true) });
        let up = VoiceEvent::ModeChanged { channel_id: CH.into(), e2e: true, by: String::new() };
        for n in ["a", "b"] {
            assert_eq!(net.mode_events(n), std::slice::from_ref(&up));
        }
        net.deliver_all(ServerMsg::VoiceModeChanged { channel_id: CH.into(), e2e: true, by: OP.into() });
        for n in ["a", "b"] {
            assert_eq!(net.mode_events(n), std::slice::from_ref(&up), "the second message is idempotent");
        }
        assert!(frame_is_e2e(&net.speak("a")[0]));
        net.all_hear_all();
    }

    #[test]
    fn joined_reports_the_session_mode() {
        for e2e in [false, true] {
            let net = Net::with(e2e, &["a"]);
            assert_eq!(net.nodes[0].events[0], VoiceEvent::Joined { channel_id: CH.into(), e2e });
        }
        // Mode messages while joining: taken from either message (nothing is
        // sent yet; a joined session downgrades only by `VoiceModeChanged`);
        // none is announced separately.
        let t = Instant::now();
        let id = Identity::generate();
        let cases = [
            (false, ServerMsg::ChannelUpserted { channel: channel(true) }, true),
            (false, ServerMsg::VoiceModeChanged { channel_id: CH.into(), e2e: true, by: OP.into() }, true),
            (true, ServerMsg::ChannelUpserted { channel: channel(false) }, false),
            (true, ServerMsg::VoiceModeChanged { channel_id: CH.into(), e2e: false, by: OP.into() }, false),
        ];
        for (start_e2e, msg, want) in cases {
            let (mut core, join) = VoiceCore::start(&id, "a".into(), &channel(start_e2e), t);
            let ClientMsg::VoiceJoin { sid, .. } = join else { panic!() };
            assert!(core.on_server(&id, &msg, &|_| None, t).is_empty());
            let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
            let out = core.on_joined(&id, &session, &[], None, &|_| None, t);
            assert_eq!(out, [Out::Event(VoiceEvent::Joined { channel_id: CH.into(), e2e: want })], "{msg:?}");
        }
    }

    #[test]
    fn peer_with_a_bad_kem_signature_gets_no_keys() {
        let mut net = Net::with(true, &["a", "b"]);
        net.tamper.push("c".into());
        net.key_log.clear();
        net.join("c");
        for n in ["a", "b"] {
            assert_eq!(net.key_missing(n, "c"), [true]);
            assert!(!net.keys_from(n).iter().any(|m| m.iter().any(|k| k.to == "c")), "{n} sent a key to c");
        }
        net.run(ms(4000), &["a", "c"]);
        assert!(net.node("c").controls.contains(&ClientMsg::VoiceKeyRequest { from: "a".into(), slot: 0 }));
        assert!(!net.key_log.iter().any(|(f, m)| f != "c" && m.iter().any(|k| k.to == "c")), "requests from c are not answered");
        assert!(!net.node("a").plays.iter().any(|(u, _)| u == "c"), "c's own keys are not taken");
        assert_eq!(net.key_missing("a", "c"), [true], "reported once");
        // a and b are unaffected.
        let (a, b) = (net.i("a"), net.i("b"));
        assert!(net.nodes[b].plays.iter().any(|(u, _)| u == "a"));
        assert!(net.nodes[a].plays.iter().all(|(u, _)| u != "c"));
        // Each guard on its own. The ring holds no KEM key for c, so it
        // cannot wrap one even when asked directly ...
        let t = net.t;
        let n = net.node("a");
        assert!(n.core.ring.key_for(&n.identity, "c", t).is_empty());
        assert!(!n.core.ring.key_for(&n.identity, "b", t).is_empty());
        // ... and chunking drops anything addressed to c.
        let k = |to: &str| VoiceKeyOut { to: to.into(), slot: 0, epoch: 1, kem: None, wrapped: String::new(), sig: String::new() };
        assert_eq!(n.core.chunk(vec![k("c"), k("b")]), [Out::Control(ClientMsg::VoiceKeys { keys: vec![k("b")] })]);
    }

    #[test]
    fn missing_key_reports_are_deduplicated_and_cleared_in_standard_mode() {
        let mut net = Net::with(true, &["a", "b"]);
        net.tamper.push("c".into());
        net.join("c");
        let malformed = VoicePeerInfo { user_id: "m".into(), index: 77, sid: "not-hex".into(), kem_pub: String::new(), kem_sig: String::new() };
        for _ in 0..3 {
            net.deliver("a", ServerMsg::VoicePeerJoined { peer: malformed.clone() });
        }
        assert_eq!(net.key_missing("a", "m"), [true]);
        assert_eq!(net.key_missing("a", "c"), [true]);
        net.set_mode(false);
        assert_eq!(net.key_missing("a", "m"), [true, false]);
        assert_eq!(net.key_missing("a", "c"), [true, false]);
        net.all_hear_all();
        // Back to E2E: reported again, once each.
        net.set_mode(true);
        assert_eq!(net.key_missing("a", "m"), [true, false, true]);
        assert_eq!(net.key_missing("a", "c"), [true, false, true]);
        net.deliver("a", ServerMsg::VoicePeerLeft { user_id: "m".into() });
        assert_eq!(net.key_missing("a", "m"), [true, false, true, false]);
    }

    /// a leaves, but c is never told: c keeps sending with the generation
    /// it had. b's retirement clock (10 s after the leave) must catch that.
    fn leave_hidden_from_c() -> Net {
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.hide_leave_from.push("c".into());
        net.leave("a");
        net.run(ms(9000), &["c"]);
        assert!(net.key_missing("b", "c").is_empty());
        let heard = net.node("b").plays.iter().filter(|(u, o)| u == "c" && o.is_some()).count();
        assert!(heard > 400, "b still hears c before the clock runs out ({heard})");
        net
    }

    #[test]
    fn a_leave_starts_the_retirement_clock() {
        let mut net = leave_hidden_from_c();
        // The answer is withheld, so the missing state stays visible.
        net.swallow = Some(("c".into(), "b".into()));
        net.run(ms(4500), &["c"]);
        assert_eq!(net.key_missing("b", "c"), [true]);
        assert!(net.node("b").controls.contains(&ClientMsg::VoiceKeyRequest { from: "c".into(), slot: 0 }));
    }

    #[test]
    fn a_key_request_is_answered_with_answer_request() {
        let mut net = leave_hidden_from_c();
        net.key_log.clear();
        net.run(ms(5500), &["c"]);
        assert_eq!(net.key_missing("b", "c"), [true, false]);
        // b retired c's generation 1: only a fresh generation could heal it.
        assert!(net.keys_from("c").iter().flat_map(|m| m.iter()).any(|k| k.to == "b" && gen_of(k.epoch) == 2));
        let said = payload("c", net.node("c").said);
        assert!(net.heard("b", "c", &said));
    }

    #[test]
    fn a_peer_with_a_bad_kem_signature_still_works_in_standard_mode() {
        let mut net = Net::with(false, &["a", "b"]);
        net.tamper.push("c".into());
        net.join("c");
        net.all_hear_all();
        net.run(ms(4000), &["a", "c"]);
        for n in ["a", "b", "c"] {
            assert!(!net.node(n).events.iter().any(|e| matches!(e, VoiceEvent::KeyMissing { .. })), "{n}");
        }
    }

    // --- keys ---

    #[test]
    fn key_request_answers_are_rate_limited() {
        let mut net = Net::with(true, &["a", "b"]);
        let t = net.t;
        let ask = |net: &mut Net, at: Instant| {
            let sign_pubs = net.sign_pubs.clone();
            let n = net.node("a");
            n.core.on_server(&n.identity, &ServerMsg::VoiceKeyRequested { by: "b".into(), slot: 0 }, &|u| sign_pubs.get(u).copied(), at)
        };
        let keys_to_b = |out: &[Out]| out.iter().any(|o| matches!(o, Out::Control(ClientMsg::VoiceKeys { keys }) if keys.iter().any(|k| k.to == "b")));
        assert!(keys_to_b(&ask(&mut net, t)));
        assert!(ask(&mut net, t + ms(1000)).is_empty());
        assert!(ask(&mut net, t + ms(1999)).is_empty());
        assert!(keys_to_b(&ask(&mut net, t + ms(2000))));
        // Requests from someone who is not a peer are ignored.
        let sign_pubs = net.sign_pubs.clone();
        let n = net.node("a");
        assert!(n.core.on_server(&n.identity, &ServerMsg::VoiceKeyRequested { by: "x".into(), slot: 0 }, &|u| sign_pubs.get(u).copied(), t).is_empty());
    }

    #[test]
    fn two_keys_for_one_peer_go_into_separate_messages() {
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.leave("c");
        net.run(ms(2100), &[]); // a's fresh key is now pending
        net.key_log.clear();
        net.join("d");
        let to_d: Vec<Vec<&VoiceKeyOut>> = net.keys_from("a").iter().map(|m| m.iter().filter(|k| k.to == "d").collect::<Vec<_>>()).filter(|v| !v.is_empty()).collect();
        assert_eq!(to_d.len(), 2, "current and pending key, in two messages");
        assert!(to_d.iter().all(|v| v.len() == 1));
        assert!(to_d[0][0].epoch < to_d[1][0].epoch, "current first");
        net.run(ms(1000), &[]);
        net.all_hear_all();
    }

    #[test]
    fn chunking_splits_at_24_and_never_repeats_a_recipient() {
        let key = |to: &str| VoiceKeyOut { to: to.into(), slot: 0, epoch: 1, kem: None, wrapped: String::new(), sig: String::new() };
        let mut keys: Vec<VoiceKeyOut> = (0..30).map(|i| key(&format!("p{i}"))).collect();
        keys.insert(1, key("p0"));
        let out = chunk(keys, |_| true);
        let sizes: Vec<Vec<String>> = out
            .iter()
            .map(|o| match o {
                Out::Control(ClientMsg::VoiceKeys { keys }) => keys.iter().map(|k| k.to.clone()).collect(),
                _ => panic!(),
            })
            .collect();
        assert_eq!(sizes.iter().map(Vec::len).collect::<Vec<_>>(), [24, 7]);
        assert!(sizes[1].contains(&"p0".to_string()));
        assert!(chunk(vec![key("x")], |_| false).is_empty());
    }

    // --- receiving ---

    #[test]
    fn speaking_events_follow_the_frames() {
        let mut net = Net::with(false, &["a", "b"]);
        let speaking = |net: &mut Net| -> Vec<bool> {
            net.node("b").events.iter().filter_map(|e| if let VoiceEvent::Speaking { user_id, on } = e { assert_eq!(user_id, "a"); Some(*on) } else { None }).collect()
        };
        net.run(ms(200), &["a"]);
        assert_eq!(speaking(&mut net), [true]);
        net.run(ms(400), &[]);
        assert_eq!(speaking(&mut net), [true]);
        net.run(ms(200), &[]);
        assert_eq!(speaking(&mut net), [true, false]);
        assert!(!net.node("a").events.iter().any(|e| matches!(e, VoiceEvent::Speaking { .. })), "my own speaking is not reported");
    }

    #[test]
    fn bitrate_follows_the_number_of_speakers() {
        let names: Vec<String> = (0..18).map(|i| format!("n{i:02}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut net = Net::with(false, &refs);
        net.run(ms(100), &refs[1..4]);
        assert!(net.node("n00").bitrates.is_empty());
        net.run(ms(100), &refs[1..6]);
        assert_eq!(net.node("n00").bitrates, [24000]);
        net.run(ms(100), &refs[1..18]);
        assert_eq!(net.node("n00").bitrates, [24000, 16000]);
        net.run(ms(600), &refs[1..3]);
        assert_eq!(net.node("n00").bitrates, [24000, 16000, 32000]);
    }

    #[test]
    fn loss_warning_has_hysteresis() {
        let mut net = Net::with(false, &["a", "b"]);
        let every = Rc::new(Cell::new(10u64));
        let e = every.clone();
        net.drop_frame = Some(Box::new(move |_, to, n| to == "b" && n % e.get() == 0));
        let loss = |net: &mut Net| -> Vec<bool> {
            net.node("b").events.iter().filter_map(|e| if let VoiceEvent::Loss { bad } = e { Some(*bad) } else { None }).collect()
        };
        net.run(ms(5000), &["a"]);
        assert_eq!(loss(&mut net), [true], "10 % lost");
        every.set(33);
        net.run(ms(5000), &["a"]);
        assert_eq!(loss(&mut net), [true], "3 % keeps the warning");
        every.set(100);
        net.run(ms(5000), &["a"]);
        assert_eq!(loss(&mut net), [true, false], "1 % clears it");
        assert!(net.node("a").events.iter().all(|e| !matches!(e, VoiceEvent::Loss { .. })));
    }

    #[test]
    fn a_newer_epoch_flushes_the_old_jitter_buffer() {
        let mut net = Net::with(false, &["a", "b"]);
        net.drop_frame = Some(Box::new(|from, _, n| from == "a" && n == 2));
        let mut bodies = Vec::new();
        for _ in 0..4 {
            bodies.extend(net.speak("a"));
        }
        let p = |n| Some(payload("a", n));
        let a = || "a".to_string();
        assert_eq!(net.node("b").plays, [(a(), p(1))], "2 is missing, 3 and 4 are held");
        net.reissue();
        net.speak("a");
        assert_eq!(net.node("b").plays, [(a(), p(1)), (a(), None), (a(), p(3)), (a(), p(4)), (a(), p(5))]);
        // The dropped frame of the old epoch arrives late: it is not played.
        let Some(Body::Frame { inner, .. }) = parse_body(&bodies[1]) else { panic!() };
        let mut ib = Vec::new();
        encode_inner(&inner, &mut ib);
        let idx = net.node("a").info.index;
        let t = net.t;
        for b in pack_bundles(std::iter::once((idx, 0u8, ib.as_slice())), MAX_BODY) {
            assert!(net.node("b").core.on_body(&b, t).is_empty());
        }
        net.run(ms(200), &[]);
        assert_eq!(net.node("b").plays.len(), 5);
    }

    #[test]
    fn garbage_bodies_and_unknown_indexes_are_ignored() {
        let mut net = Net::with(false, &["a", "b"]);
        let frame = net.speak("a").remove(0);
        let Some(Body::Frame { inner, .. }) = parse_body(&frame) else { panic!() };
        let mut ib = Vec::new();
        encode_inner(&inner, &mut ib);
        let mut garbage: Vec<Vec<u8>> = vec![Vec::new(), vec![0xff], vec![0x11], vec![0x11, 0, 1], frame.clone()];
        let mut probe = Vec::new();
        encode_body(&Body::Probe, &mut probe);
        garbage.push(probe);
        garbage.extend(pack_bundles(std::iter::once((999u16, 0u8, ib.as_slice())), MAX_BODY));
        let mut truncated = pack_bundles(std::iter::once((net.node("a").info.index, 0u8, ib.as_slice())), MAX_BODY).remove(0);
        truncated.pop();
        garbage.push(truncated);
        let mut seed = 0x9e37_79b9u32;
        for len in 0..200 {
            garbage.push(
                (0..len)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 17;
                        seed ^= seed << 5;
                        seed as u8
                    })
                    .collect(),
            );
        }
        let t = net.t;
        for g in &garbage {
            assert!(net.node("b").core.on_body(g, t).is_empty(), "{g:?}");
        }
        net.run(ms(4000), &[]);
        assert!(net.node("b").events.iter().all(|e| matches!(e, VoiceEvent::Joined { .. } | VoiceEvent::Speaking { .. } | VoiceEvent::Peer { .. })));
        // Malformed or foreign messages, in E2E mode. a's key to b is held
        // back so that b's state shows whether anything was taken.
        let mut net = Net::with(true, &["a"]);
        net.swallow = Some(("a".into(), "b".into()));
        net.join("b");
        net.swallow = None;
        // A leave of someone who was never a peer schedules no rotation.
        let sent = net.keys_from("b").len();
        net.deliver("b", ServerMsg::VoicePeerLeft { user_id: "x".into() });
        net.run(ms(3000), &[]);
        assert_eq!(net.keys_from("b").len(), sent, "no rotation");
        // Another channel's mode messages change nothing.
        net.deliver("b", ServerMsg::VoiceModeChanged { channel_id: "other".into(), e2e: false, by: OP.into() });
        net.deliver("b", ServerMsg::ChannelUpserted { channel: Channel { id: "other".into(), ..channel(false) } });
        assert!(frame_is_e2e(&net.speak("b")[0]));
        assert!(net.mode_events("b").is_empty());
        // Malformed keys are not taken: a stays unheard.
        let good = net.keys_from("a")[0][0].clone();
        assert_eq!(good.to, "b");
        let bad = [
            ServerMsg::VoiceKey { from: "a".into(), slot: 0, epoch: good.epoch, kem: Some("!!".into()), wrapped: good.wrapped.clone(), sig: good.sig.clone() },
            ServerMsg::VoiceKey { from: "a".into(), slot: 0, epoch: good.epoch, kem: good.kem.clone(), wrapped: B64.encode([0u8; 47]), sig: good.sig.clone() },
            ServerMsg::VoiceKey { from: "a".into(), slot: 0, epoch: good.epoch, kem: good.kem.clone(), wrapped: good.wrapped.clone(), sig: B64.encode([0u8; 63]) },
            ServerMsg::VoiceKey { from: "x".into(), slot: 0, epoch: good.epoch, kem: good.kem.clone(), wrapped: good.wrapped.clone(), sig: good.sig.clone() },
        ];
        for m in bad {
            net.deliver("b", m);
        }
        net.speak("a");
        assert!(!net.node("b").plays.iter().any(|(u, _)| u == "a"));
        // The genuine message is.
        net.deliver("b", ServerMsg::VoiceKey { from: "a".into(), slot: 0, epoch: good.epoch, kem: good.kem, wrapped: good.wrapped, sig: good.sig });
        net.all_hear_all();
    }

    // --- peers ---

    #[test]
    fn peer_events_follow_join_leave_and_eviction() {
        for e2e in [false, true] {
            let mut net = Net::with(e2e, &["a", "b", "c"]);
            // Initial peers right after `Joined`, once each.
            let c = &net.nodes[net.i("c")].events;
            assert_eq!(c[..3], [VoiceEvent::Joined { channel_id: CH.into(), e2e }, peer_on("a"), peer_on("b")], "{e2e}");
            assert_eq!(net.peer_events("a"), [("b".into(), true), ("c".into(), true)]);
            net.leave("b");
            assert_eq!(net.peer_events("a"), [("b".into(), true), ("c".into(), true), ("b".into(), false)]);
            // A new session of c replaces the old one.
            let mut again = net.node("c").info.clone();
            again.sid = "0102030405060708".into();
            net.deliver("a", ServerMsg::VoicePeerJoined { peer: again.clone() });
            assert_eq!(net.peer_events("a")[3..], [("c".into(), false), ("c".into(), true)]);
            // Another user takes c's index over: c is gone.
            let x = VoicePeerInfo { user_id: "x".into(), index: again.index, ..again };
            net.deliver("a", ServerMsg::VoicePeerJoined { peer: x });
            assert_eq!(net.peer_events("a")[5..], [("c".into(), false), ("x".into(), true)]);
            assert_eq!(net.shown_peers("a"), ["x"]);
        }
    }

    #[test]
    fn peers_without_keys_are_peers_but_malformed_sessions_are_not() {
        let mut net = Net::with(true, &["a"]);
        net.tamper.push("c".into());
        net.join("c");
        assert_eq!(net.shown_peers("a"), ["c"], "a bad KEM signature is still in the ring");
        let malformed = VoicePeerInfo { user_id: "m".into(), index: 77, sid: "not-hex".into(), kem_pub: String::new(), kem_sig: String::new() };
        net.deliver("a", ServerMsg::VoicePeerJoined { peer: malformed });
        assert_eq!(net.shown_peers("a"), ["c"]);
        assert_eq!(net.key_missing("a", "m"), [true]);
    }

    #[test]
    fn a_voice_state_outside_the_channel_removes_the_peer() {
        // The server shows c as out of voice but never says `VoicePeerLeft`.
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.key_log.clear();
        net.deliver_to(&["a", "b"], voice_state("c", None));
        for n in ["a", "b"] {
            assert_eq!(net.peer_events(n).last(), Some(&("c".into(), false)), "{n}");
            assert!(!net.shown_peers(n).contains(&"c".to_string()));
        }
        // The fresh rotation follows the debounce and leaves c out.
        net.run(ms(2600), &[]);
        let to: Vec<Id> = net.keys_from("a").into_iter().flatten().map(|k| k.to.clone()).collect();
        assert_eq!(to, ["b"]);
        // c still gets every frame the server routes, but opens none of a's.
        net.node("c").plays.clear();
        for _ in 0..5 {
            let f = net.speak("a").remove(0);
            assert_eq!(gen_of(frame_epoch(&f)), 2);
        }
        let said = payload("a", net.node("a").said);
        assert!(net.heard("b", "a", &said));
        assert!(!net.node("c").plays.iter().any(|(u, o)| u == "a" && o.is_some()), "the removed session opened a frame");
        // Moving to another channel counts the same.
        let mut net = Net::with(false, &["a", "b"]);
        net.deliver("a", voice_state("b", Some(CH)));
        assert_eq!(net.shown_peers("a"), ["b"], "the own channel changes nothing");
        net.deliver("a", voice_state("b", Some("other")));
        assert!(net.shown_peers("a").is_empty());
    }

    #[test]
    fn a_member_left_of_a_peer_removes_it_and_rotates() {
        // The server drops c from the member list but never says she left voice.
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.key_log.clear();
        net.deliver_to(&["a", "b"], ServerMsg::MemberLeft { user_id: "c".into() });
        for n in ["a", "b"] {
            assert_eq!(net.peer_events(n).last(), Some(&("c".into(), false)), "{n}");
            assert!(!net.shown_peers(n).contains(&"c".to_string()));
        }
        net.run(ms(2600), &[]);
        let to: Vec<Id> = net.keys_from("a").into_iter().flatten().map(|k| k.to.clone()).collect();
        assert_eq!(to, ["b"], "the fresh rotation leaves c out");
        net.node("c").plays.clear();
        for _ in 0..5 {
            let f = net.speak("a").remove(0);
            assert_eq!(gen_of(frame_epoch(&f)), 2);
        }
        let said = payload("a", net.node("a").said);
        assert!(net.heard("b", "a", &said));
        assert!(!net.node("c").plays.iter().any(|(u, o)| u == "a" && o.is_some()), "the removed session opened a frame");
        // A member who is no peer changes nothing.
        net.deliver("a", ServerMsg::MemberLeft { user_id: "zz".into() });
        assert_eq!(net.shown_peers("a"), ["b"]);
    }

    #[test]
    fn a_leave_and_its_voice_state_rotate_once() {
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.key_log.clear();
        // The server's order at a real leave: `VoicePeerLeft`, then the state.
        net.leave("c");
        net.deliver_all(voice_state("c", None));
        net.run(ms(2600), &[]);
        // And a state that comes late changes nothing either.
        net.deliver_all(voice_state("c", None));
        net.run(ms(3000), &[]);
        assert_eq!(net.keys_from("a").len(), 1, "one rotation");
        assert_eq!(net.peer_events("a").iter().filter(|(u, on)| u == "c" && !on).count(), 1);
        net.all_hear_all();
    }

    #[test]
    fn a_joining_peer_without_a_voice_state_yet_stays() {
        // At a join the server sends `VoicePeerJoined` before the state.
        let mut net = Net::with(true, &["a", "b"]);
        net.join("c");
        assert_eq!(net.shown_peers("a"), ["b", "c"]);
        net.deliver_all(voice_state("c", Some(CH)));
        // A state of our own (or of someone who is no peer) is nothing.
        net.deliver("a", voice_state("a", None));
        net.deliver("a", voice_state("zz", None));
        assert_eq!(net.shown_peers("a"), ["b", "c"]);
        assert_eq!(net.shown_peers("b"), ["a", "c"]);
        net.all_hear_all();
    }

    // --- mode and key space ---

    #[test]
    fn a_secret_for_an_e2e_join_ends_the_session() {
        let t = Instant::now();
        let id = Identity::generate();
        let (mut core, join) = VoiceCore::start(&id, "a".into(), &channel(true), t);
        let ClientMsg::VoiceJoin { sid, .. } = join else { panic!() };
        let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let secret = VoiceSecretInfo { epoch: epoch(1, 0), secret: B64.encode([1u8; 32]) };
        let out = core.on_joined(&id, &session, &[], Some(&secret), &|_| None, t);
        assert_eq!(out, [Out::Event(VoiceEvent::Left { reason: "mode-changed".into() })]);
        assert!(core.on_opus(b"x", t).is_empty(), "the secret was not taken");
        assert!(core.on_server(&id, &ServerMsg::VoiceSecret { secret }, &|_| None, t).is_empty());
        // A downgrade the core saw while joining is no conflict.
        let (mut core, join) = VoiceCore::start(&id, "a".into(), &channel(true), t);
        let ClientMsg::VoiceJoin { sid, .. } = join else { panic!() };
        core.on_server(&id, &ServerMsg::ChannelUpserted { channel: channel(false) }, &|_| None, t);
        let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let secret = VoiceSecretInfo { epoch: epoch(1, 0), secret: B64.encode([1u8; 32]) };
        let out = core.on_joined(&id, &session, &[], Some(&secret), &|_| None, t);
        assert_eq!(out, [Out::Event(VoiceEvent::Joined { channel_id: CH.into(), e2e: false })]);
        assert!(matches!(core.on_opus(b"x", t).as_slice(), [Out::Frame(b)] if !frame_is_e2e(b)));
    }

    #[test]
    fn a_used_up_key_space_ends_the_session() {
        let reset = VoiceEvent::Left { reason: "reset".into() };
        // No generation left for the fresh key after a leave.
        let mut net = Net::with(true, &["a", "b", "c"]);
        net.all_hear_all();
        net.node("a").core.ring.set_gen(u16::MAX);
        net.leave("c");
        net.run(ms(2100), &[]);
        assert_eq!(net.node("a").events.last(), Some(&reset));
        assert!(net.speak("a").is_empty());
        // No ratchet step left for a newcomer.
        let mut net = Net::with(true, &["a", "b"]);
        net.all_hear_all();
        net.node("a").core.ring.set_send_step(u16::MAX);
        net.join("c");
        assert_eq!(net.node("a").events.last(), Some(&reset));
        assert!(net.speak("a").is_empty());
    }

    // --- lifecycle ---

    #[test]
    fn frames_before_a_key_exists_are_not_sent() {
        let t = Instant::now();
        let id = Identity::generate();
        let (mut core, msg) = VoiceCore::start(&id, "a".into(), &channel(false), t);
        let ClientMsg::VoiceJoin { sid, .. } = msg else { panic!() };
        assert!(core.on_opus(b"x", t).is_empty(), "not joined yet");
        let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let out = core.on_joined(&id, &session, &[], None, &|_| None, t);
        assert_eq!(out, [Out::Event(VoiceEvent::Joined { channel_id: CH.into(), e2e: false })]);
        assert!(core.on_opus(b"x", t).is_empty(), "no server secret yet");
        let secret = VoiceSecretInfo { epoch: epoch(1, 0), secret: B64.encode([1u8; 32]) };
        assert!(core.on_server(&id, &ServerMsg::VoiceSecret { secret }, &|_| None, t).is_empty());
        let out = core.on_opus(b"x", t);
        assert!(matches!(out.as_slice(), [Out::Frame(b)] if !frame_is_e2e(b) && frame_epoch(b) == epoch(1, 0)));
        // A secret of the wrong length is ignored: still sealing with epoch 1.
        let bad = VoiceSecretInfo { epoch: epoch(2, 0), secret: B64.encode([1u8; 31]) };
        core.on_server(&id, &ServerMsg::VoiceSecret { secret: bad }, &|_| None, t);
        assert!(matches!(core.on_opus(b"x", t).as_slice(), [Out::Frame(b)] if frame_epoch(b) == epoch(1, 0)));
        let good = VoiceSecretInfo { epoch: epoch(2, 0), secret: B64.encode([1u8; 32]) };
        core.on_server(&id, &ServerMsg::VoiceSecret { secret: good }, &|_| None, t);
        assert!(matches!(core.on_opus(b"x", t).as_slice(), [Out::Frame(b)] if frame_epoch(b) == epoch(2, 0)));
    }

    #[test]
    fn a_join_reply_for_another_session_is_ignored() {
        let t = Instant::now();
        let id = Identity::generate();
        let (mut core, _) = VoiceCore::start(&id, "a".into(), &channel(false), t);
        let session = VoiceSession { sid: "0000000000000000".into(), key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        assert!(core.on_joined(&id, &session, &[], None, &|_| None, t).is_empty());
    }

    fn joined_core(t: Instant) -> (Identity, VoiceCore) {
        let id = Identity::generate();
        let (mut core, msg) = VoiceCore::start(&id, "a".into(), &channel(false), t);
        let ClientMsg::VoiceJoin { sid, .. } = msg else { panic!() };
        let session = VoiceSession { sid, key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let secret = VoiceSecretInfo { epoch: epoch(1, 0), secret: B64.encode([1u8; 32]) };
        core.on_joined(&id, &session, &[], Some(&secret), &|_| None, t);
        (id, core)
    }

    #[test]
    fn ended_by_the_server_finishes_the_core() {
        let t = Instant::now();
        let (id, mut core) = joined_core(t);
        assert_eq!(core.on_opus(b"x", t).len(), 1);
        let out = core.on_server(&id, &ServerMsg::VoiceEnded { reason: "channel-deleted".into() }, &|_| None, t);
        assert_eq!(out, [Out::Event(VoiceEvent::Left { reason: "channel-deleted".into() })]);
        assert!(core.on_opus(b"x", t).is_empty());
        // Superseded before the join reply came.
        let (mut early, _) = VoiceCore::start(&id, "a".into(), &channel(false), t);
        let out = early.on_server(&id, &ServerMsg::VoiceEnded { reason: "superseded".into() }, &|_| None, t);
        assert_eq!(out, [Out::Event(VoiceEvent::Left { reason: "superseded".into() })]);
    }

    #[test]
    fn after_the_end_nothing_is_emitted() {
        let t = Instant::now();
        let mut net = Net::with(false, &["a", "b"]);
        net.node("b").inbox.push_back(ServerMsg::VoiceEnded { reason: "reset".into() });
        net.pump();
        let n = net.node("b");
        assert_eq!(n.events.last(), Some(&VoiceEvent::Left { reason: "reset".into() }));
        let (sid, info) = (n.core.sid(), n.info.clone());
        let session = VoiceSession { sid: hex::encode(sid), key_c2s: String::new(), key_s2c: String::new(), udp_port: 0, index: 1 };
        let msgs = [
            ServerMsg::VoiceEnded { reason: "reset".into() },
            ServerMsg::VoicePeerJoined { peer: info.clone() },
            ServerMsg::VoicePeerLeft { user_id: "a".into() },
            ServerMsg::VoiceSecret { secret: VoiceSecretInfo { epoch: epoch(5, 0), secret: B64.encode([1u8; 32]) } },
            ServerMsg::VoiceKeyRequested { by: "a".into(), slot: 0 },
            ServerMsg::VoiceModeChanged { channel_id: CH.into(), e2e: true, by: OP.into() },
            ServerMsg::ChannelUpserted { channel: channel(true) },
        ];
        for m in &msgs {
            assert!(n.core.on_server(&n.identity, m, &|_| None, t).is_empty(), "{m:?}");
        }
        assert!(n.core.on_joined(&n.identity, &session, &[info], None, &|_| None, t).is_empty());
        assert!(n.core.on_opus(b"x", t).is_empty());
        assert!(n.core.tick(&n.identity, t + ms(10_000)).is_empty());
        // a still sends; b's core stays silent.
        let events = n.events.len();
        net.run(ms(400), &["a"]);
        let n = net.node("b");
        assert!(n.plays.is_empty());
        assert_eq!(n.events.len(), events);
        assert!(n.controls.is_empty() && n.bitrates.is_empty());
    }
}
