//! Voice key ring for one channel session: seals our Opus frames, opens
//! everybody else's, and in the end-to-end mode creates, ratchets,
//! distributes and verifies the per-sender keys.
//!
//! Pure state machine: no IO, no clock (time is passed in), nothing spawned.
//!
//! Invariants:
//! - A sending key is used at most once with each counter: every sending
//!   key belongs to exactly one epoch of this session, epochs only move
//!   forward, the counter restarts at 0 with each new key, and `seal`
//!   refuses rather than wrap the 32-bit counter.
//! - A peer session is never given a key of ours older than the moment it
//!   joined (`entry_epoch`): a key that already sealed frames is ratcheted
//!   one step when a new session is added.
//! - Per sender session, an epoch once erased never comes back (`floor`),
//!   and an older key never outlives a newer one by more than `GRACE`: a
//!   generation superseded by a newer key message retires as a whole
//!   `GRACE` later, including keys the ratchet derives in the meantime.
//!
//! Whisper targets (slots 1..=9) are always end-to-end and never touch the
//! channel's keys:
//! - One send chain per own slot and one receive chain per (sender session,
//!   slot); a key of one slot opens nothing of another, and the channel key
//!   opens no whisper (separate keys, separate AAD, separate wrap keys).
//! - The key exchange happens once per pair of sessions. Its ciphertext is
//!   cached and rides in the first key message of every slot for that
//!   recipient, so no slot depends on a message of another one.
//! - A whisper key message is signed over the slot and the kind (direct,
//!   announcement, command circle) the server announced; the receiver
//!   verifies with the kind it was told and takes keys only from an
//!   announced source.

#![allow(clippy::result_unit_err)] // `Result<(), ()>` is the interface the callers were specified against.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hkdf::Hkdf;
use rand_core::{OsRng, RngCore};
use sha2::Sha256;
use singularity_protocol::voice::{
    encode_inner, epoch, epoch_parts, frame_aad, is_whisper_slot, key_sig_payload, whisper_frame_aad, whisper_key_sig_payload, Inner,
    MAX_OPUS_BYTES, TARGET_CHANNEL, TARGET_COMMAND, WRAPPED_KEY_LEN,
};
use singularity_protocol::{Id, VoiceKeyOut, WhisperKind};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

use crate::identity::{self, Identity};
use crate::kem::{self, SessionKem};

const STD_INFO: &[u8] = b"subraum-singularity-voice-std-v1";
const RATCHET_INFO: &[u8] = b"subraum-singularity-voice-ratchet-v1";
/// How long an older epoch keeps opening frames once a newer one is in use.
const GRACE: Duration = Duration::from_secs(5);
/// After a member leaves, how long until every peer's current generation is
/// retired: 2 s debounce + 0.5 s send delay + 5 s grace + margin.
pub const LEAVE_RETIRE: Duration = Duration::from_secs(10);
/// Least time between two rotations started by key requests (per ring), so
/// fake requests can force at most one rotation per interval.
pub const REQUEST_ROTATE_EVERY: Duration = Duration::from_secs(10);
/// How long a fresh key is distributed before we send with it.
const ROTATE_SEND_DELAY: Duration = Duration::from_millis(500);
/// Most ratchet steps a receiver computes to catch up with a sender.
const MAX_RATCHET: u16 = 64;
/// Width of the per-(sender, flag, epoch) replay window, in counters.
const WINDOW: u32 = 256;
/// Bound on the end-to-end keys held per sender (current, previous, ratcheted).
const MAX_KEYS_PER_PEER: usize = 8;

type Secret = Zeroizing<[u8; 32]>;

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// Another member of the channel's voice session, as the server announced it.
/// Only public data: `kem_pub` is the session KEM key whose signature the
/// caller has already checked.
#[derive(Clone)]
pub struct Peer {
    pub user_id: Id,
    pub index: u16,
    pub sid: [u8; 8],
    pub sign_pub: [u8; 32],
    pub kem_pub: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// No key for this sender and epoch (yet, or any more).
    NoKey,
    /// Counter already seen or older than the replay window.
    Replay,
    /// Unknown speaker or the frame does not authenticate.
    Bad,
}

// ---------------------------------------------------------------------------
// Primitives
// ---------------------------------------------------------------------------

/// `00×8 ‖ n` — frame counters and key-message epochs.
fn nonce(n: u32) -> [u8; 12] {
    let mut v = [0u8; 12];
    v[8..].copy_from_slice(&n.to_be_bytes());
    v
}

fn hkdf32(salt: Option<&[u8]>, ikm: &[u8], info: &[u8]) -> Secret {
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(salt, ikm)
        .expand(info, out.as_mut_slice())
        .expect("32 bytes is a valid HKDF-SHA256 output length");
    out
}

/// Standard mode: `HKDF(salt = secret, ikm = user_id ‖ 0 ‖ sid,
/// info = label ‖ epoch)`. The epoch in `info` keeps the same secret bytes
/// under a later epoch from repeating a (key, nonce) pair.
fn std_key(secret: &[u8; 32], epoch: u32, user_id: &str, sid: &[u8; 8]) -> Secret {
    let mut ikm = Vec::with_capacity(user_id.len() + 1 + sid.len());
    ikm.extend_from_slice(user_id.as_bytes());
    ikm.push(0);
    ikm.extend_from_slice(sid);
    let mut info = STD_INFO.to_vec();
    info.extend_from_slice(&epoch.to_be_bytes());
    hkdf32(Some(secret), &ikm, &info)
}

/// One end-to-end ratchet step.
fn ratchet(key: &[u8; 32]) -> Secret {
    hkdf32(None, key, RATCHET_INFO)
}

fn random_key() -> Secret {
    let mut k = Zeroizing::new([0u8; 32]);
    OsRng.fill_bytes(k.as_mut_slice());
    k
}

fn gen_of(e: u32) -> u16 {
    epoch_parts(e).0
}

fn seal_with(key: &[u8; 32], n: u32, aad: &[u8], msg: &[u8]) -> Option<Vec<u8>> {
    ChaCha20Poly1305::new(Key::from_slice(key)).encrypt(Nonce::from_slice(&nonce(n)), Payload { msg, aad }).ok()
}

fn open_with(key: &[u8; 32], n: u32, aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    ChaCha20Poly1305::new(Key::from_slice(key)).decrypt(Nonce::from_slice(&nonce(n)), Payload { msg: sealed, aad }).ok()
}

/// The same for a whisper slot: the payload names slot and kind too.
fn whisper_wrap_aad(slot: u8, kind: WhisperKind, from_sid: &[u8; 8], to_sid: &[u8; 8], epoch: u32, kem: Option<&[u8]>) -> Option<Vec<u8>> {
    let mut v = whisper_key_sig_payload(slot, kind, from_sid, to_sid, epoch, kem, &[0u8; WRAPPED_KEY_LEN])?;
    v.truncate(v.len() - WRAPPED_KEY_LEN);
    Some(v)
}

/// Index of a whisper slot (1..=9) in the per-slot tables.
fn slot_ix(slot: u8) -> Option<usize> {
    is_whisper_slot(slot).then(|| usize::from(slot) - 1)
}

const WHISPER_SLOTS: usize = TARGET_COMMAND as usize;

#[cfg(test)]
thread_local! {
    /// Counts KEM encapsulations of this thread's rings.
    static ENCAPSULATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// AAD of a wrapped sender key: everything the key message's signature
/// covers except the ciphertext itself. The one place both sealing and
/// opening take it from. `None` for a `kem` of the wrong length.
fn wrap_aad(channel_id: &str, from_sid: &[u8; 8], to_sid: &[u8; 8], epoch: u32, kem: Option<&[u8]>) -> Option<Vec<u8>> {
    let mut v = key_sig_payload(channel_id, from_sid, to_sid, epoch, kem, &[0u8; WRAPPED_KEY_LEN])?;
    v.truncate(v.len() - WRAPPED_KEY_LEN);
    Some(v)
}

/// Sets an expiry to `at` unless it is already earlier, and keeps the
/// ring's wake-up time (the earliest expiry anywhere) in step.
fn set_expiry(expires: &mut Option<Instant>, at: Instant, wake: &mut Option<Instant>) {
    let e = expires.map_or(at, |e| e.min(at));
    *expires = Some(e);
    earliest(wake, Some(e));
}

fn earliest(acc: &mut Option<Instant>, e: Option<Instant>) {
    if let Some(e) = e {
        *acc = Some(acc.map_or(e, |a| a.min(e)));
    }
}

/// Replay window over the last `WINDOW` counters; bit `d` = counter `highest - d`.
#[derive(Default)]
struct Window {
    highest: Option<u32>,
    bits: [u64; 4],
}

impl Window {
    fn fresh(&self, c: u32) -> bool {
        match self.highest {
            None => true,
            Some(h) if c > h => true,
            Some(h) => {
                let d = h - c;
                d < WINDOW && self.bits[(d / 64) as usize] & (1 << (d % 64)) == 0
            }
        }
    }

    /// Records `c`; call only after `fresh(c)` was true.
    fn set(&mut self, c: u32) {
        let h = match self.highest {
            Some(h) if c <= h => h,
            Some(h) => {
                self.shift(c - h);
                self.highest = Some(c);
                c
            }
            None => {
                self.highest = Some(c);
                c
            }
        };
        let d = h - c;
        self.bits[(d / 64) as usize] |= 1 << (d % 64);
    }

    fn shift(&mut self, n: u32) {
        if n >= WINDOW {
            self.bits = [0; 4];
            return;
        }
        let (w, b) = ((n / 64) as usize, n % 64);
        let mut out = [0u64; 4];
        for (i, word) in out.iter_mut().enumerate().skip(w) {
            *word = self.bits[i - w] << b;
            if b > 0 && i > w {
                *word |= self.bits[i - w - 1] >> (64 - b);
            }
        }
        self.bits = out;
    }
}

// ---------------------------------------------------------------------------
// Send state
// ---------------------------------------------------------------------------

/// A sending key. `next` is the next counter; past `u32::MAX` nothing is
/// sealed with it any more.
struct SendKey {
    e2e: bool,
    epoch: u32,
    key: Secret,
    next: u64,
}

impl SendKey {
    fn exhausted(&self) -> bool {
        self.next > u64::from(u32::MAX)
    }
}

/// A fresh key already distributed but not yet used for sending.
struct Pending {
    key: SendKey,
    since: Instant,
}

/// A server secret (standard mode).
struct StdSecret {
    epoch: u32,
    secret: Secret,
    expires: Option<Instant>,
}

// ---------------------------------------------------------------------------
// Receive state
// ---------------------------------------------------------------------------

/// One end-to-end key of a sender.
struct RecvKey {
    epoch: u32,
    key: Secret,
    window: Window,
    expires: Option<Instant>,
}

/// The end-to-end receive side of one sender's key chain: one per sender
/// session for the channel, and one per (sender session, whisper slot).
/// Replay windows, the previous-epoch grace, the ratchet cap and the bound
/// on held keys are all per chain.
#[derive(Default)]
struct RecvChain {
    /// Highest epoch learned by key message (not by ratchet).
    max_msg_epoch: Option<u32>,
    /// Highest epoch a frame of this sender has opened under.
    max_used: Option<u32>,
    /// Highest epoch ever erased; nothing at or below it is used again.
    floor: Option<u32>,
    /// Generations superseded by a newer key message, each with the moment
    /// it is retired as a whole (every key, held or derivable, at once).
    retire: Vec<(u16, Instant)>,
    keys: Vec<RecvKey>,
}

impl RecvChain {
    /// Ends the chain: every key is erased and nothing at or below the
    /// highest epoch it ever knew is taken again, so neither an old key
    /// message nor an old frame can come back through it. A later key
    /// message of a higher epoch starts it anew.
    fn close(&mut self) {
        let top = self.keys.iter().map(|k| k.epoch).chain(self.max_msg_epoch).chain(self.max_used).max();
        if let Some(top) = top {
            self.erase_through(top);
        }
        self.retire.clear();
    }

    /// Erases what ran out by `now` and reports the next expiry.
    fn prune(&mut self, now: Instant, wake: &mut Option<Instant>) {
        // A retired generation goes entirely below the floor, so its
        // chain cannot be extended from any key that is left.
        let retired = self.retire.iter().filter(|(_, at)| now >= *at).map(|(g, _)| epoch(*g, u16::MAX)).max();
        if let Some(top) = retired {
            self.erase_through(top);
        }
        self.retire.retain(|(_, at)| now < *at);
        let expired = self.keys.iter().filter(|k| k.expires.is_some_and(|e| now >= e)).map(|k| k.epoch).max();
        if let Some(top) = expired {
            self.erase_through(top);
        }
        for k in &self.keys {
            earliest(wake, k.expires);
        }
        for (_, at) in &self.retire {
            earliest(wake, Some(*at));
        }
    }

    fn below_floor(&self, e: u32) -> bool {
        self.floor.is_some_and(|f| e <= f)
    }

    /// Erases every key at or below `e` and raises the floor to it.
    fn erase_through(&mut self, e: u32) {
        let f = self.floor.map_or(e, |f| f.max(e));
        self.floor = Some(f);
        self.keys.retain(|k| k.epoch > f);
    }

    fn retire_at(&self, gen: u16) -> Option<Instant> {
        self.retire.iter().find(|(g, _)| *g == gen).map(|(_, at)| *at)
    }

    fn retired(&self, gen: u16, now: Instant) -> bool {
        self.retire_at(gen).is_some_and(|at| now >= at)
    }

    /// A key message of generation `g` was accepted: every older generation
    /// held retires as a whole `GRACE` from now (or earlier, if it already
    /// was due), and each of its keys expires with it.
    fn retire_below(&mut self, g: u16, now: Instant, wake: &mut Option<Instant>) {
        let mut gens: Vec<u16> = self.keys.iter().map(|k| gen_of(k.epoch)).filter(|&h| h < g).collect();
        gens.sort_unstable();
        gens.dedup();
        for h in gens {
            self.retire_gen(h, now + GRACE, wake);
        }
    }

    /// Retires generation `h` as a whole at `at`, or earlier if it already
    /// was due; every key of it held now expires with it.
    fn retire_gen(&mut self, h: u16, at: Instant, wake: &mut Option<Instant>) {
        let due = match self.retire.iter_mut().find(|(x, _)| *x == h) {
            Some((_, d)) => {
                *d = (*d).min(at);
                *d
            }
            None => {
                self.retire.push((h, at));
                at
            }
        };
        earliest(wake, Some(due));
        for k in self.keys.iter_mut().filter(|k| gen_of(k.epoch) == h) {
            set_expiry(&mut k.expires, due, wake);
        }
    }

    /// Stores a key learned by message or ratchet. A key below an epoch
    /// already in use goes on the clock at once; a key of a retiring
    /// generation expires with it (and is not stored once it is retired);
    /// the oldest keys beyond the cap are erased.
    fn store(&mut self, mut k: RecvKey, now: Instant, wake: &mut Option<Instant>) {
        if let Some(at) = self.retire_at(gen_of(k.epoch)) {
            if now >= at {
                // Unreachable while `prune` runs first (it drops past deadlines); kept as a belt.
                return;
            }
            set_expiry(&mut k.expires, at, wake);
        }
        if self.max_used.is_some_and(|u| u > k.epoch) {
            set_expiry(&mut k.expires, now + GRACE, wake);
        }
        self.keys.push(k);
        while self.keys.len() > MAX_KEYS_PER_PEER {
            let Some(lowest) = self.keys.iter().map(|k| k.epoch).min() else {
                break;
            };
            self.erase_through(lowest);
        }
    }

    /// A frame opened at `epoch`: if it is the newest in use, older keys
    /// start their grace.
    fn mark_used(&mut self, epoch: u32, now: Instant, wake: &mut Option<Instant>) {
        if self.max_used.is_some_and(|u| u >= epoch) {
            return;
        }
        self.max_used = Some(epoch);
        for k in self.keys.iter_mut().filter(|k| k.epoch < epoch) {
            set_expiry(&mut k.expires, now + GRACE, wake);
        }
    }
}

/// A sender that has me in one of its whisper targets.
struct Source {
    /// The kind the server announced; key messages are verified with it.
    kind: WhisperKind,
    /// False once the server said the source is gone; the chain stays
    /// closed so nothing old is accepted if it comes back.
    active: bool,
    chain: RecvChain,
}

/// Everything held for one peer session. Replaced wholesale when the user
/// shows up with a new session.
struct PeerState {
    peer: Peer,
    /// In my channel: its slot-0 frames are opened and it gets my channel
    /// keys. False for a session known only through a whisper target or
    /// source.
    in_channel: bool,
    /// Us → peer, from our encapsulation to the peer's session KEM key.
    send_pair: Option<Secret>,
    /// The ciphertext `send_pair` came from, kept so every slot's first
    /// message can carry it without another encapsulation.
    send_ct: Option<Vec<u8>>,
    /// Counts the pair keys made for this peer: names the pair a slot has
    /// sent the ciphertext of.
    pair_serial: u64,
    /// The pair whose ciphertext went out in a slot-0 message.
    chan_ct_serial: Option<u64>,
    /// Peer → us, from the peer's encapsulation to our session KEM key.
    recv_pair: Option<Secret>,
    /// The ciphertext `recv_pair` came from: the same one again needs no
    /// decapsulation.
    recv_ct: Option<Vec<u8>>,
    /// The lowest epoch of ours this peer may be given (`None`: any).
    entry_epoch: Option<u32>,
    /// The peer's channel keys (slot 0).
    chain: RecvChain,
    /// Standard-mode replay windows per server epoch.
    std_windows: Vec<(u32, Window)>,
    /// The whisper targets of this session I am in, by slot.
    sources: HashMap<u8, Source>,
}

impl PeerState {
    fn new(peer: Peer, in_channel: bool, entry_epoch: Option<u32>) -> PeerState {
        PeerState {
            peer,
            in_channel,
            send_pair: None,
            send_ct: None,
            pair_serial: 0,
            chan_ct_serial: None,
            recv_pair: None,
            recv_ct: None,
            entry_epoch,
            chain: RecvChain::default(),
            std_windows: Vec::new(),
            sources: HashMap::new(),
        }
    }

    fn same_session(&self, p: &Peer) -> bool {
        self.peer.sid == p.sid && self.peer.sign_pub == p.sign_pub && self.peer.kem_pub == p.kem_pub
    }

    /// The pair key for messages to this peer, made by one encapsulation
    /// per session pair (or again after it was dropped on purpose).
    fn ensure_pair(&mut self, my_sid: &[u8; 8]) -> Option<()> {
        if self.send_pair.is_some() && self.send_ct.is_some() {
            return Some(());
        }
        let (ct, shared) = kem::encapsulate(&self.peer.kem_pub)?;
        #[cfg(test)]
        ENCAPSULATIONS.with(|c| c.set(c.get() + 1));
        self.send_pair = Some(kem::pair_key(&shared, my_sid, &self.peer.sid));
        self.send_ct = Some(ct);
        self.pair_serial += 1;
        Some(())
    }
}

/// One recipient of one of my whisper targets.
struct Recipient {
    kind: WhisperKind,
    sid: [u8; 8],
    /// The lowest epoch of this slot the recipient may be given.
    entry_epoch: u32,
    /// The pair whose ciphertext went out in a message of this slot.
    ct_serial: Option<u64>,
}

/// The send side of one whisper target.
#[derive(Default)]
struct SendChain {
    send: Option<SendKey>,
    pending: Option<Pending>,
    recipients: HashMap<Id, Recipient>,
}

impl SendChain {
    /// Makes a pending key the sending key once it is due, or at once if
    /// the current one is gone or used up.
    fn advance(&mut self, now: Instant) {
        let Some(p) = &self.pending else {
            return;
        };
        let usable = self.send.as_ref().is_some_and(|s| !s.exhausted());
        if !usable || now >= p.since + ROTATE_SEND_DELAY {
            self.send = self.pending.take().map(|p| p.key);
        }
    }
}

// ---------------------------------------------------------------------------
// The ring
// ---------------------------------------------------------------------------

/// Deliberately no `Debug` or `Clone`: it holds every voice key of the session.
pub struct KeyRing {
    channel_id: Id,
    me: Id,
    my_sid: [u8; 8],
    kem: SessionKem,
    e2e: bool,
    send: Option<SendKey>,
    pending: Option<Pending>,
    /// Last end-to-end generation used; never restarts within the session.
    gen: u16,
    std: Vec<StdSecret>,
    /// Highest server epoch ever accepted, kept after the secret is gone.
    std_high: Option<u32>,
    peers: HashMap<Id, PeerState>,
    by_index: HashMap<u16, Id>,
    /// When a key request last started a rotation (the request throttle).
    last_request_rotation: Option<Instant>,
    /// Earliest expiry anywhere; `prune` does nothing before it.
    wake: Option<Instant>,
    /// The generation or step space ran out: no send key can be made again.
    exhausted: bool,
    /// My whisper targets, slot 1..=9 at index slot - 1.
    targets: [Option<SendChain>; WHISPER_SLOTS],
    /// Last generation used per whisper slot. Never restarts within the
    /// session, also when a target is cleared and set again: an epoch of a
    /// slot is used with one key only.
    target_gens: [u16; WHISPER_SLOTS],
    /// Members whose direct whisper I do not want.
    blocked: HashSet<Id>,
}

impl KeyRing {
    pub fn new(channel_id: Id, me: Id, my_sid: [u8; 8], kem: SessionKem, e2e: bool, _now: Instant) -> KeyRing {
        KeyRing {
            channel_id,
            me,
            my_sid,
            kem,
            e2e,
            send: None,
            pending: None,
            gen: 0,
            std: Vec::new(),
            std_high: None,
            peers: HashMap::new(),
            by_index: HashMap::new(),
            last_request_rotation: None,
            wake: None,
            exhausted: false,
            targets: Default::default(),
            target_gens: [0; WHISPER_SLOTS],
            blocked: HashSet::new(),
        }
    }

    /// True in the end-to-end mode.
    pub fn mode(&self) -> bool {
        self.e2e
    }

    /// True once the ring stopped sending for good because its key space
    /// ran out (the 16-bit generation, or the ratchet steps of the current
    /// generation): the session must end rather than stay silent.
    pub fn exhausted(&self) -> bool {
        self.exhausted
    }

    /// Installs the server's secret for `epoch` and sends with it from now
    /// on; the previous secret keeps opening frames for `GRACE`. Err in the
    /// end-to-end mode: a server secret is never accepted there. An epoch
    /// not above the highest one ever accepted is a stale delivery and
    /// changes nothing.
    pub fn set_secret(&mut self, epoch: u32, mut secret: [u8; 32], now: Instant) -> Result<(), ()> {
        let kept = Zeroizing::new(secret);
        secret.zeroize();
        if self.e2e {
            return Err(());
        }
        if self.std_high.is_some_and(|h| epoch <= h) {
            return Ok(());
        }
        self.prune(now);
        for s in &mut self.std {
            set_expiry(&mut s.expires, now + GRACE, &mut self.wake);
        }
        self.send = Some(SendKey { e2e: false, epoch, key: std_key(&kept, epoch, &self.me, &self.my_sid), next: 0 });
        self.std.push(StdSecret { epoch, secret: kept, expires: None });
        self.std_high = Some(epoch);
        Ok(())
    }

    // --- membership ---

    /// Registers a peer under its speaker index. The same session again only
    /// updates the index. A new session (new user, or a new sid) drops
    /// everything held for an old one, and — if our current end-to-end key
    /// has already sealed frames — ratchets it one step first, so the
    /// newcomer can never be given a key that opens earlier frames.
    pub fn add_peer(&mut self, p: Peer) {
        if p.user_id == self.me {
            return;
        }
        if let Some(old) = self.peers.get(&p.user_id) {
            if self.by_index.get(&old.peer.index) == Some(&p.user_id) {
                self.by_index.remove(&old.peer.index);
            }
        }
        self.by_index.insert(p.index, p.user_id.clone());
        match self.peers.get(&p.user_id).map(|ps| (ps.same_session(&p), ps.in_channel)) {
            Some((true, true)) => {
                if let Some(ps) = self.peers.get_mut(&p.user_id) {
                    ps.peer.index = p.index;
                }
            }
            // Known as a whisper remote, now also a channel peer: its
            // session and pair keys stay, the channel key gets its entry.
            Some((true, false)) => {
                let entry = self.admit_newcomer();
                if let Some(ps) = self.peers.get_mut(&p.user_id) {
                    ps.peer.index = p.index;
                    ps.in_channel = true;
                    ps.entry_epoch = entry;
                }
            }
            _ => {
                let entry = self.admit_newcomer();
                self.forget_recipient(&p.user_id);
                self.peers.insert(p.user_id.clone(), PeerState::new(p, true, entry));
            }
        }
    }

    /// Registers a session outside my channel that the server named as a
    /// recipient of one of my targets or as a source: it can be given
    /// whisper keys and its whisper frames can be opened, nothing else.
    /// The same session again only updates the index; a new session of the
    /// user drops everything held for the old one.
    pub fn add_remote(&mut self, p: Peer) {
        if p.user_id == self.me {
            return;
        }
        if let Some(old) = self.peers.get(&p.user_id) {
            if self.by_index.get(&old.peer.index) == Some(&p.user_id) {
                self.by_index.remove(&old.peer.index);
            }
        }
        self.by_index.insert(p.index, p.user_id.clone());
        if self.peers.get(&p.user_id).is_some_and(|ps| ps.same_session(&p)) {
            if let Some(ps) = self.peers.get_mut(&p.user_id) {
                ps.peer.index = p.index;
            }
            return;
        }
        self.forget_recipient(&p.user_id);
        self.peers.insert(p.user_id.clone(), PeerState::new(p, false, None));
    }

    /// Drops a remote session nothing refers to any more. A channel peer
    /// stays (it leaves through `remove_peer`).
    pub fn remove_remote(&mut self, sid: &[u8; 8]) {
        let Some(user) = self.peers.iter().find(|(_, ps)| !ps.in_channel && &ps.peer.sid == sid).map(|(u, _)| u.clone()) else {
            return;
        };
        self.remove_peer(&user);
    }

    /// Whether a session of this user is known (channel peer or remote).
    #[cfg(test)]
    pub fn knows(&self, user_id: &str) -> bool {
        self.peers.contains_key(user_id)
    }

    /// The user is gone or has a new session: it is no recipient of any
    /// target until the server names it again.
    fn forget_recipient(&mut self, user_id: &str) {
        for chain in self.targets.iter_mut().flatten() {
            chain.recipients.remove(user_id);
        }
    }

    /// The entry epoch for a new peer session, stepping our key if it was used.
    fn admit_newcomer(&mut self) -> Option<u32> {
        if !self.e2e {
            return None;
        }
        let cur = self.send.as_ref()?;
        if cur.next == 0 {
            return Some(cur.epoch);
        }
        let (g, s) = epoch_parts(cur.epoch);
        if s == u16::MAX {
            // No step left: stop sending; the session is over.
            self.send = None;
            self.exhausted = true;
            return Some(epoch(g.saturating_add(1), 0));
        }
        let next = SendKey { e2e: true, epoch: epoch(g, s + 1), key: ratchet(&cur.key), next: 0 };
        let entry = next.epoch;
        self.send = Some(next);
        Some(entry)
    }

    pub fn remove_peer(&mut self, user_id: &str) {
        self.forget_recipient(user_id);
        if let Some(ps) = self.peers.remove(user_id) {
            if self.by_index.get(&ps.peer.index).is_some_and(|u| u == user_id) {
                self.by_index.remove(&ps.peer.index);
            }
        }
    }

    // --- E2E send side ---

    /// A peer joined (after `add_peer`): our current key — already stepped
    /// for it — and a pending one, if a rotation is under way. Uses the
    /// established pair key when there is one.
    pub fn on_peer_joined(&mut self, identity: &Identity, newcomer: &str, now: Instant) -> Vec<VoiceKeyOut> {
        if !self.e2e {
            return Vec::new();
        }
        self.advance(now);
        self.keys_for(identity, newcomer, false)
    }

    /// Somebody left or the mode switched to E2E: a fresh random key in the
    /// next generation, for everyone. It becomes the sending key at once if
    /// there is no usable one, else `ROTATE_SEND_DELAY` later (receivers
    /// first need the message). A rotation still pending is superseded
    /// but keeps its start time.
    /// Once the 16-bit generation is used up the ring stops sending rather
    /// than keep a key a departed member holds.
    pub fn rotate_fresh(&mut self, identity: &Identity, now: Instant) -> Vec<VoiceKeyOut> {
        if !self.e2e {
            return Vec::new();
        }
        self.advance(now);
        let Some(g) = self.gen.checked_add(1) else {
            self.send = None;
            self.pending = None;
            self.exhausted = true;
            return Vec::new();
        };
        self.gen = g;
        let key = SendKey { e2e: true, epoch: epoch(g, 0), key: random_key(), next: 0 };
        let mut ids: Vec<Id> = self.peers.iter().filter(|(_, ps)| ps.in_channel).map(|(id, _)| id.clone()).collect();
        ids.sort();
        let out = ids
            .iter()
            .filter_map(|id| {
                let ps = self.peers.get_mut(id)?;
                wrap_key(&self.channel_id, &self.my_sid, identity, &key, ps)
            })
            .collect();
        if self.send.as_ref().is_none_or(SendKey::exhausted) {
            self.send = Some(key);
            self.pending = None;
        } else {
            // A superseded pending key keeps its start: a burst of rotations
            // must not postpone the switch indefinitely.
            let since = self.pending.as_ref().map_or(now, |p| p.since);
            self.pending = Some(Pending { key, since });
        }
        out
    }

    /// Answer to a key request: our current key (and a pending one) for one
    /// peer, each message under its own fresh encapsulation, so a first
    /// message the peer never got (or one it rejects) cannot leave it deaf.
    pub fn key_for(&mut self, identity: &Identity, peer: &str, now: Instant) -> Vec<VoiceKeyOut> {
        if !self.e2e {
            return Vec::new();
        }
        self.advance(now);
        let Some(ps) = self.peers.get_mut(peer) else {
            return Vec::new();
        };
        debug_assert!(
            self.send.as_ref().is_none_or(|s| ps.entry_epoch.is_none_or(|e| s.epoch >= e)),
            "the current key is never older than a peer's entry"
        );
        self.keys_for(identity, peer, true)
    }

    /// Answer to a key request from `peer`. Like `key_for` (always a fresh
    /// encapsulation for that peer), but it also starts a fresh rotation
    /// (new generation for everyone) unless one was started for a request
    /// less than `REQUEST_ROTATE_EVERY` ago or one is already pending —
    /// because the requester may have retired my current generation and can
    /// then only be healed by a higher one. The requester gets current and
    /// pending key (ascending), everybody else the pending key.
    pub fn answer_request(&mut self, identity: &Identity, peer: &str, now: Instant) -> Vec<VoiceKeyOut> {
        if !self.e2e || !self.peers.get(peer).is_some_and(|ps| ps.in_channel) {
            return Vec::new();
        }
        self.advance(now);
        if self.send.is_none() {
            return Vec::new();
        }
        let throttled = self.last_request_rotation.is_some_and(|at| now < at + REQUEST_ROTATE_EVERY);
        if self.pending.is_some() || throttled {
            return self.key_for(identity, peer, now);
        }
        self.last_request_rotation = Some(now);
        let mut out: Vec<VoiceKeyOut> = self.rotate_fresh(identity, now).into_iter().filter(|m| m.to != peer).collect();
        out.extend(self.key_for(identity, peer, now));
        out
    }

    /// Current and pending key for one peer. With `fresh`, every message
    /// gets its own encapsulation: the requester may reject one of them (an
    /// epoch below its floor), and whichever it accepts must bring its own
    /// pair key — the last one, which later messages use, is the newest.
    fn keys_for(&mut self, identity: &Identity, peer: &str, fresh: bool) -> Vec<VoiceKeyOut> {
        let Some(ps) = self.peers.get_mut(peer).filter(|ps| ps.in_channel) else {
            return Vec::new();
        };
        [self.send.as_ref(), self.pending.as_ref().map(|p| &p.key)]
            .into_iter()
            .flatten()
            .filter_map(|k| {
                if fresh {
                    ps.send_pair = None;
                }
                wrap_key(&self.channel_id, &self.my_sid, identity, k, ps)
            })
            .collect()
    }

    /// Switches the mode. Either way our sending keys are dropped; the other
    /// mode's receive keys keep opening frames for `GRACE`. Turning E2E on
    /// thus stops using the server secret at once.
    pub fn set_mode(&mut self, e2e: bool, now: Instant) {
        if e2e == self.e2e {
            return;
        }
        self.prune(now);
        self.e2e = e2e;
        self.send = None;
        self.pending = None;
        let until = now + GRACE;
        if e2e {
            for s in &mut self.std {
                set_expiry(&mut s.expires, until, &mut self.wake);
            }
        } else {
            for k in self.peers.values_mut().flat_map(|ps| ps.chain.keys.iter_mut()) {
                set_expiry(&mut k.expires, until, &mut self.wake);
            }
        }
    }

    /// Makes a pending key the sending key once it is due, or at once if
    /// the current one is gone or used up.
    fn advance(&mut self, now: Instant) {
        let Some(p) = &self.pending else {
            return;
        };
        let usable = self.send.as_ref().is_some_and(|s| !s.exhausted());
        if !usable || now >= p.since + ROTATE_SEND_DELAY {
            self.send = self.pending.take().map(|p| p.key);
        }
    }

    // --- frames ---

    /// Seals one Opus frame and appends the encoded inner frame to `out`.
    /// `None` (and nothing appended) without a send key, for an oversized
    /// payload, or once the epoch's counter is used up.
    pub fn seal(&mut self, opus: &[u8], out: &mut Vec<u8>, now: Instant) -> Option<()> {
        if opus.len() > MAX_OPUS_BYTES {
            return None;
        }
        self.advance(now);
        let s = self.send.as_mut()?;
        let counter = u32::try_from(s.next).ok()?;
        // Consumed before sealing: no path can hand out this counter again.
        s.next += 1;
        let aad = frame_aad(&self.channel_id, &self.me, &self.my_sid, s.e2e, s.epoch);
        let sealed = seal_with(&s.key, counter, &aad, opus)?;
        encode_inner(&Inner { e2e: s.e2e, epoch: s.epoch, counter, sealed: &sealed }, out);
        Some(())
    }

    /// Opens a frame the server attributes to `speaker_index`. The AAD names
    /// the peer registered under that index, so a relabelled frame fails.
    pub fn open(&mut self, speaker_index: u16, inner: &Inner, now: Instant) -> Result<(Id, Vec<u8>), OpenError> {
        self.prune(now);
        let user = self.by_index.get(&speaker_index).ok_or(OpenError::Bad)?;
        // A session outside the channel has no say in it.
        let ps = self.peers.get_mut(user).filter(|ps| ps.in_channel).ok_or(OpenError::Bad)?;
        let aad = frame_aad(&self.channel_id, &ps.peer.user_id, &ps.peer.sid, inner.e2e, inner.epoch);
        let opus = if inner.e2e {
            open_e2e(&mut ps.chain, inner, &aad, now, &mut self.wake)?
        } else {
            open_std(&self.std, ps, inner, &aad)?
        };
        Ok((ps.peer.user_id.clone(), opus))
    }

    // --- key messages ---

    /// A relayed key message from `from`. Checked in this order: lengths and
    /// signature (over our session and the sender's), not at or below an
    /// erased epoch, epoch strictly above every epoch this sender session
    /// sent us by message, then the wrapped key. Nothing is stored unless
    /// every check passes.
    ///
    /// One exception to the epoch rule: a message for the newest epoch this
    /// sender session sent us, with a fresh `kem` and exactly the key we hold, is a key-request
    /// answer that crossed the original. Only its pair key is taken over, so
    /// the sender's later messages (which use it) still decrypt.
    pub fn on_key(&mut self, from: &str, epoch: u32, kem: Option<&[u8]>, wrapped: &[u8], sig: &[u8], now: Instant) -> Result<(), ()> {
        self.prune(now);
        let ps = self.peers.get_mut(from).filter(|ps| ps.in_channel).ok_or(())?;
        let from_sid = ps.peer.sid;
        // `None` also for a kem or wrapped of the wrong length.
        let payload = key_sig_payload(&self.channel_id, &from_sid, &self.my_sid, epoch, kem, wrapped).ok_or(())?;
        if !identity::verify(&ps.peer.sign_pub, &payload, sig) {
            return Err(());
        }
        let aad = wrap_aad(&self.channel_id, &from_sid, &self.my_sid, epoch, kem).ok_or(())?;
        accept_key(&self.kem, &self.my_sid, ps, TARGET_CHANNEL, epoch, kem, wrapped, &aad, now, &mut self.wake)
    }

    /// A relayed key message of any slot. Slot 0 is [`KeyRing::on_key`].
    /// A whisper key is taken only from an announced, active source of
    /// that slot, verified with the kind the server announced for it (a
    /// key signed for another kind or another slot fails the signature),
    /// and never as a direct whisper from a blocked member. Epoch rules,
    /// replay window and grace are those of the channel, per (sender,
    /// slot). Nothing is stored unless every check passes.
    #[allow(clippy::too_many_arguments)]
    pub fn on_key_from(&mut self, from: &str, slot: u8, epoch: u32, kem: Option<&[u8]>, wrapped: &[u8], sig: &[u8], now: Instant) -> Result<(), ()> {
        if slot == TARGET_CHANNEL {
            return self.on_key(from, epoch, kem, wrapped, sig, now);
        }
        if !is_whisper_slot(slot) {
            return Err(());
        }
        self.prune(now);
        let ps = self.peers.get_mut(from).ok_or(())?;
        let kind = ps.sources.get(&slot).filter(|s| s.active).map(|s| s.kind).ok_or(())?;
        if kind == WhisperKind::Direct && self.blocked.contains(from) {
            return Err(());
        }
        let from_sid = ps.peer.sid;
        let payload = whisper_key_sig_payload(slot, kind, &from_sid, &self.my_sid, epoch, kem, wrapped).ok_or(())?;
        if !identity::verify(&ps.peer.sign_pub, &payload, sig) {
            return Err(());
        }
        let aad = whisper_wrap_aad(slot, kind, &from_sid, &self.my_sid, epoch, kem).ok_or(())?;
        accept_key(&self.kem, &self.my_sid, ps, slot, epoch, kem, wrapped, &aad, now, &mut self.wake)
    }

    // --- whisper targets: send side ---

    /// Sets or replaces the recipients of my target `slot` and starts a
    /// fresh random key in a new generation for all of them; whatever the
    /// slot held before is gone. Members without a known session are left
    /// out (register them with `add_remote` first). Returns the key
    /// messages, sorted by recipient.
    pub fn target_set(&mut self, identity: &Identity, slot: u8, members: &[(Id, WhisperKind)], _now: Instant) -> Vec<VoiceKeyOut> {
        let Some(ix) = slot_ix(slot) else {
            return Vec::new();
        };
        let mut chain = SendChain::default();
        let Some(g) = self.target_gens[ix].checked_add(1) else {
            // The slot's generations are used up: it stays silent.
            self.targets[ix] = Some(chain);
            return Vec::new();
        };
        self.target_gens[ix] = g;
        let key = SendKey { e2e: true, epoch: epoch(g, 0), key: random_key(), next: 0 };
        let mut members: Vec<&(Id, WhisperKind)> = members.iter().filter(|(u, _)| *u != self.me).collect();
        members.sort_by(|a, b| a.0.cmp(&b.0));
        members.dedup_by(|a, b| a.0 == b.0);
        let mut out = Vec::new();
        for (user, kind) in members {
            let Some(ps) = self.peers.get_mut(user) else {
                continue;
            };
            let mut r = Recipient { kind: *kind, sid: ps.peer.sid, entry_epoch: key.epoch, ct_serial: None };
            out.extend(whisper_message(&self.my_sid, identity, slot, &key, ps, &mut r, false));
            chain.recipients.insert(user.clone(), r);
        }
        chain.send = Some(key);
        self.targets[ix] = Some(chain);
        out
    }

    /// Deletes my target `slot`. Its generation counter stays.
    pub fn target_clear(&mut self, slot: u8) {
        if let Some(ix) = slot_ix(slot) {
            self.targets[ix] = None;
        }
    }

    /// The server named `user` as a recipient of `slot` (new, again, or
    /// with another kind). A new recipient never gets a key that sealed
    /// frames before it came, nor one it may have seen and closed: the
    /// slot's key is ratcheted one step first and that key alone is sent
    /// (the others follow by ratchet). A recipient whose kind changed needs
    /// keys signed for the new kind: a fresh generation for everyone.
    pub fn target_peer(&mut self, identity: &Identity, slot: u8, user: &str, kind: WhisperKind, now: Instant) -> Vec<VoiceKeyOut> {
        let Some(ix) = slot_ix(slot) else {
            return Vec::new();
        };
        if user == self.me {
            return Vec::new();
        }
        let (Some(chain), Some(ps)) = (self.targets[ix].as_mut(), self.peers.get(user)) else {
            return Vec::new();
        };
        chain.advance(now);
        let sid = ps.peer.sid;
        match chain.recipients.get_mut(user) {
            Some(r) if r.sid == sid && r.kind == kind => return self.target_keys(identity, slot, user, false),
            Some(r) if r.sid == sid => {
                r.kind = kind;
                return self.target_rotate(identity, slot, now);
            }
            _ => {}
        }
        // Step the key for the newcomer.
        let entry = match chain.send.as_ref() {
            None => None,
            Some(cur) => {
                let (g, s) = epoch_parts(cur.epoch);
                match s.checked_add(1) {
                    Some(next) => {
                        let stepped = SendKey { e2e: true, epoch: epoch(g, next), key: ratchet(&cur.key), next: 0 };
                        let e = stepped.epoch;
                        chain.send = Some(stepped);
                        Some(e)
                    }
                    None => None,
                }
            }
        };
        match entry {
            Some(entry_epoch) => {
                chain.recipients.insert(user.to_string(), Recipient { kind, sid, entry_epoch, ct_serial: None });
                self.target_keys(identity, slot, user, false)
            }
            // No key to step (none yet, or its steps are used up): a fresh
            // generation, which the newcomer may have like everyone else.
            None => {
                chain.recipients.insert(user.to_string(), Recipient { kind, sid, entry_epoch: 0, ct_serial: None });
                self.target_rotate(identity, slot, now)
            }
        }
    }

    /// `user` is no recipient of `slot` any more. The caller rotates the
    /// slot's key (`target_rotate`) after its debounce.
    pub fn target_peer_gone(&mut self, slot: u8, user: &str) {
        if let Some(chain) = slot_ix(slot).and_then(|ix| self.targets[ix].as_mut()) {
            chain.recipients.remove(user);
        }
    }

    /// A fresh random key in the slot's next generation for every current
    /// recipient: what a recipient that left cannot open. It becomes the
    /// sending key at once if there is no usable one, else
    /// `ROTATE_SEND_DELAY` later. Without a generation left the slot stops
    /// sending.
    pub fn target_rotate(&mut self, identity: &Identity, slot: u8, now: Instant) -> Vec<VoiceKeyOut> {
        let Some(ix) = slot_ix(slot) else {
            return Vec::new();
        };
        let Some(chain) = self.targets[ix].as_mut() else {
            return Vec::new();
        };
        chain.advance(now);
        let Some(g) = self.target_gens[ix].checked_add(1) else {
            chain.send = None;
            chain.pending = None;
            return Vec::new();
        };
        self.target_gens[ix] = g;
        let key = SendKey { e2e: true, epoch: epoch(g, 0), key: random_key(), next: 0 };
        let mut ids: Vec<Id> = chain.recipients.keys().cloned().collect();
        ids.sort();
        let mut out = Vec::new();
        for id in ids {
            let (Some(ps), Some(r)) = (self.peers.get_mut(&id), chain.recipients.get_mut(&id)) else {
                continue;
            };
            out.extend(whisper_message(&self.my_sid, identity, slot, &key, ps, r, false));
        }
        if chain.send.as_ref().is_none_or(SendKey::exhausted) {
            chain.send = Some(key);
            chain.pending = None;
        } else {
            let since = chain.pending.as_ref().map_or(now, |p| p.since);
            chain.pending = Some(Pending { key, since });
        }
        out
    }

    /// Answer to a key request of a recipient of `slot`: the current key
    /// (and a pending one), each carrying the pair's ciphertext again, so a
    /// first message the recipient never got cannot leave it deaf. No new
    /// encapsulation. Nothing for anyone who is not a recipient.
    pub fn target_key_for(&mut self, identity: &Identity, slot: u8, user: &str, now: Instant) -> Vec<VoiceKeyOut> {
        if let Some(chain) = slot_ix(slot).and_then(|ix| self.targets[ix].as_mut()) {
            chain.advance(now);
        }
        self.target_keys(identity, slot, user, true)
    }

    /// Current and pending key of `slot` for one recipient.
    fn target_keys(&mut self, identity: &Identity, slot: u8, user: &str, with_ct: bool) -> Vec<VoiceKeyOut> {
        let Some(chain) = slot_ix(slot).and_then(|ix| self.targets[ix].as_mut()) else {
            return Vec::new();
        };
        let (Some(ps), Some(r)) = (self.peers.get_mut(user), chain.recipients.get_mut(user)) else {
            return Vec::new();
        };
        if ps.peer.sid != r.sid {
            return Vec::new();
        }
        [chain.send.as_ref(), chain.pending.as_ref().map(|p| &p.key)]
            .into_iter()
            .flatten()
            .filter_map(|k| whisper_message(&self.my_sid, identity, slot, k, ps, r, with_ct))
            .collect()
    }

    /// Who my target `slot` reaches as far as this ring knows, sorted.
    /// Empty without such a target.
    pub fn target_recipients(&self, slot: u8) -> Vec<(Id, WhisperKind)> {
        let Some(chain) = slot_ix(slot).and_then(|ix| self.targets[ix].as_ref()) else {
            return Vec::new();
        };
        let mut v: Vec<(Id, WhisperKind)> = chain.recipients.iter().map(|(u, r)| (u.clone(), r.kind)).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    /// Seals one Opus frame for `slot` and appends the inner frame. Slot 0
    /// is [`KeyRing::seal`]. A whisper frame is always end-to-end, under
    /// the slot's own key and AAD. `None` (nothing appended) without such
    /// a target, without a recipient, or without a usable key: the caller
    /// then sends nothing, and never the channel instead.
    pub fn seal_to(&mut self, slot: u8, opus: &[u8], out: &mut Vec<u8>, now: Instant) -> Option<()> {
        if slot == TARGET_CHANNEL {
            return self.seal(opus, out, now);
        }
        if opus.len() > MAX_OPUS_BYTES {
            return None;
        }
        let chain = self.targets[slot_ix(slot)?].as_mut()?;
        if chain.recipients.is_empty() {
            return None;
        }
        chain.advance(now);
        let s = chain.send.as_mut()?;
        let counter = u32::try_from(s.next).ok()?;
        // Consumed before sealing: no path can hand out this counter again.
        s.next += 1;
        let aad = whisper_frame_aad(&self.me, &self.my_sid, slot, s.epoch);
        let sealed = seal_with(&s.key, counter, &aad, opus)?;
        encode_inner(&Inner { e2e: true, epoch: s.epoch, counter, sealed: &sealed }, out);
        Some(())
    }

    // --- whisper targets: receive side ---

    /// The server announced `user` as a source: I am in its target `slot`
    /// with `kind`. Needs a known session of the user (`add_peer` or
    /// `add_remote`); ignored otherwise. A source that changes its kind
    /// starts over: nothing signed for the old kind opens anything.
    pub fn source_set(&mut self, user: &str, slot: u8, kind: WhisperKind) {
        if !is_whisper_slot(slot) {
            return;
        }
        let Some(ps) = self.peers.get_mut(user) else {
            return;
        };
        match ps.sources.get_mut(&slot) {
            Some(s) => {
                if s.kind != kind {
                    s.chain.close();
                    s.kind = kind;
                }
                s.active = true;
            }
            None => {
                ps.sources.insert(slot, Source { kind, active: true, chain: RecvChain::default() });
            }
        }
    }

    /// The source is gone: its keys are erased at once and its frames no
    /// longer open.
    pub fn source_gone(&mut self, user: &str, slot: u8, _now: Instant) {
        if let Some(s) = self.peers.get_mut(user).and_then(|ps| ps.sources.get_mut(&slot)) {
            s.active = false;
            s.chain.close();
        }
    }

    /// Blocks or allows the direct whisper of `user`. Blocking erases the
    /// keys of its direct sources at once; announcements and the command
    /// circle are not affected.
    pub fn set_blocked(&mut self, user: &str, on: bool) {
        if !on {
            self.blocked.remove(user);
            return;
        }
        self.blocked.insert(user.to_string());
        if let Some(ps) = self.peers.get_mut(user) {
            for s in ps.sources.values_mut().filter(|s| s.kind == WhisperKind::Direct) {
                s.chain.close();
            }
        }
    }

    /// Opens a frame of any slot. Slot 0 is [`KeyRing::open`]. A whisper
    /// frame must carry the end-to-end flag and come from an announced,
    /// active source of that slot (not a blocked direct one); it is opened
    /// with that source's keys only, never with a channel key or a server
    /// secret.
    pub fn open_from(&mut self, speaker_index: u16, slot: u8, inner: &Inner, now: Instant) -> Result<(Id, Vec<u8>), OpenError> {
        if slot == TARGET_CHANNEL {
            return self.open(speaker_index, inner, now);
        }
        if !is_whisper_slot(slot) || !inner.e2e {
            return Err(OpenError::Bad);
        }
        self.prune(now);
        let user = self.by_index.get(&speaker_index).ok_or(OpenError::Bad)?;
        let ps = self.peers.get_mut(user).ok_or(OpenError::Bad)?;
        let src = ps.sources.get_mut(&slot).filter(|s| s.active).ok_or(OpenError::Bad)?;
        if src.kind == WhisperKind::Direct && self.blocked.contains(user) {
            return Err(OpenError::Bad);
        }
        let aad = whisper_frame_aad(&ps.peer.user_id, &ps.peer.sid, slot, inner.epoch);
        let opus = open_e2e(&mut src.chain, inner, &aad, now, &mut self.wake)?;
        Ok((ps.peer.user_id.clone(), opus))
    }

    /// A member left the channel. Every remaining sender must rotate; every
    /// generation of each peer known now (by message or held key) is
    /// therefore retired at `now + LEAVE_RETIRE` unless it was already due
    /// earlier, whether or not a newer key message ever arrives. A later key
    /// message of a higher generation is accepted normally. Calls only ever
    /// move deadlines earlier. Our own send keys are untouched. E2E mode
    /// only; no-op in standard mode.
    pub fn expect_rotation(&mut self, now: Instant) {
        if !self.e2e {
            return;
        }
        self.prune(now);
        let at = now + LEAVE_RETIRE;
        for ps in self.peers.values_mut() {
            let mut gens: Vec<u16> = ps.chain.keys.iter().map(|k| gen_of(k.epoch)).chain(ps.chain.max_msg_epoch.map(gen_of)).collect();
            gens.sort_unstable();
            gens.dedup();
            for h in gens {
                ps.chain.retire_gen(h, at, &mut self.wake);
            }
        }
    }

    /// Whether frames of this peer can be opened in the current mode: in
    /// E2E, a key of the sender's newest generation we know of is held.
    #[cfg(test)]
    pub fn has_key_for(&self, user_id: &str) -> bool {
        let Some(ps) = self.peers.get(user_id) else {
            return false;
        };
        if self.e2e {
            ps.chain.max_msg_epoch.is_some_and(|m| ps.chain.keys.iter().any(|k| gen_of(k.epoch) == gen_of(m)))
        } else {
            self.std.iter().any(|s| s.expires.is_none())
        }
    }

    /// Erases every key whose grace ran out. Cheap until the earliest
    /// expiry has passed.
    fn prune(&mut self, now: Instant) {
        if self.wake.is_none_or(|w| now < w) {
            return;
        }
        self.std.retain(|s| s.expires.is_none_or(|e| now < e));
        let live: Vec<u32> = self.std.iter().map(|s| s.epoch).collect();
        let mut wake = None;
        for s in &self.std {
            earliest(&mut wake, s.expires);
        }
        for ps in self.peers.values_mut() {
            ps.chain.prune(now, &mut wake);
            for s in ps.sources.values_mut() {
                s.chain.prune(now, &mut wake);
            }
            ps.std_windows.retain(|(e, _)| live.contains(e));
        }
        self.wake = wake;
    }

    #[cfg(test)]
    fn set_send_counter(&mut self, next: u64) {
        if let Some(s) = self.send.as_mut() {
            s.next = next;
        }
    }

    /// Test knob: the last generation used.
    #[cfg(test)]
    pub(crate) fn set_gen(&mut self, g: u16) {
        self.gen = g;
    }

    /// Test knob: moves the current send key to `step` of its generation.
    #[cfg(test)]
    pub(crate) fn set_send_step(&mut self, step: u16) {
        if let Some(s) = self.send.as_mut() {
            s.epoch = epoch(epoch_parts(s.epoch).0, step);
        }
    }
}

// ---------------------------------------------------------------------------
// Key messages
// ---------------------------------------------------------------------------

/// The key message carrying `send` to one peer, or `None` if that key is
/// older than the peer's entry. Without a pair key for the peer, it
/// encapsulates to the peer's session KEM key and fixes a new one; otherwise
/// it reuses it. Under one pair key an epoch only ever wraps the one key of
/// that epoch, so the epoch nonce never covers two plaintexts.
fn wrap_key(channel_id: &str, my_sid: &[u8; 8], identity: &Identity, send: &SendKey, ps: &mut PeerState) -> Option<VoiceKeyOut> {
    if ps.entry_epoch.is_some_and(|e| send.epoch < e) {
        return None;
    }
    ps.ensure_pair(my_sid)?;
    // The ciphertext goes along until a message of this slot has carried
    // the pair in use (also when a whisper slot made the pair first).
    let kem_ct = if ps.chan_ct_serial == Some(ps.pair_serial) { None } else { ps.send_ct.clone() };
    let pair = ps.send_pair.as_ref()?;
    let aad = wrap_aad(channel_id, my_sid, &ps.peer.sid, send.epoch, kem_ct.as_deref())?;
    let wrapped = seal_with(&kem::wrap_key(pair, TARGET_CHANNEL), send.epoch, &aad, send.key.as_slice())?;
    let payload = key_sig_payload(channel_id, my_sid, &ps.peer.sid, send.epoch, kem_ct.as_deref(), &wrapped)?;
    let sig = identity.sign(&payload);
    ps.chan_ct_serial = Some(ps.pair_serial);
    Some(VoiceKeyOut {
        to: ps.peer.user_id.clone(),
        slot: TARGET_CHANNEL,
        epoch: send.epoch,
        kem: kem_ct.map(|c| B64.encode(c)),
        wrapped: B64.encode(&wrapped),
        sig: B64.encode(sig),
    })
}

/// The key message carrying a whisper slot's `send` to one recipient, or
/// `None` if that key is older than the recipient's entry. The wrap key is
/// the slot's own (`kem::wrap_key`), so the epoch nonce of one slot never
/// meets that of another under one key. `with_ct` forces the pair's
/// ciphertext into the message; otherwise it rides in the slot's first
/// message for the pair in use.
fn whisper_message(
    my_sid: &[u8; 8],
    identity: &Identity,
    slot: u8,
    send: &SendKey,
    ps: &mut PeerState,
    r: &mut Recipient,
    with_ct: bool,
) -> Option<VoiceKeyOut> {
    if send.epoch < r.entry_epoch || ps.peer.sid != r.sid {
        return None;
    }
    ps.ensure_pair(my_sid)?;
    let kem_ct = if with_ct || r.ct_serial != Some(ps.pair_serial) { ps.send_ct.clone() } else { None };
    let pair = ps.send_pair.as_ref()?;
    let aad = whisper_wrap_aad(slot, r.kind, my_sid, &ps.peer.sid, send.epoch, kem_ct.as_deref())?;
    let wrapped = seal_with(&kem::wrap_key(pair, slot), send.epoch, &aad, send.key.as_slice())?;
    let payload = whisper_key_sig_payload(slot, r.kind, my_sid, &ps.peer.sid, send.epoch, kem_ct.as_deref(), &wrapped)?;
    let sig = identity.sign(&payload);
    r.ct_serial = Some(ps.pair_serial);
    Some(VoiceKeyOut {
        to: ps.peer.user_id.clone(),
        slot,
        epoch: send.epoch,
        kem: kem_ct.map(|c| B64.encode(c)),
        wrapped: B64.encode(&wrapped),
        sig: B64.encode(sig),
    })
}

/// The part of taking a key message that is the same for every slot, after
/// its signature has been verified: not at or below an erased epoch, epoch
/// strictly above every epoch this sender session sent by message for this
/// slot, then the wrapped key. Nothing is stored unless every check passes.
///
/// One exception to the epoch rule: a message for the newest epoch of the
/// chain, with a `kem` and exactly the key held, is a key-request answer
/// that crossed the original. Only its pair key is taken over.
///
/// A ciphertext equal to the one the held pair key came from is not
/// decapsulated again.
#[allow(clippy::too_many_arguments)]
fn accept_key(
    session_kem: &SessionKem,
    my_sid: &[u8; 8],
    ps: &mut PeerState,
    slot: u8,
    epoch: u32,
    kem: Option<&[u8]>,
    wrapped: &[u8],
    aad: &[u8],
    now: Instant,
    wake: &mut Option<Instant>,
) -> Result<(), ()> {
    let from_sid = ps.peer.sid;
    let chain = if slot == TARGET_CHANNEL { &mut ps.chain } else { &mut ps.sources.get_mut(&slot).ok_or(())?.chain };
    if chain.below_floor(epoch) {
        return Err(());
    }
    let stale = chain.max_msg_epoch.is_some_and(|m| epoch <= m);
    // A stale message only ever carries a pair key over, and only for
    // the newest epoch: an older one's late answer would set back the
    // pair key the sender's later messages use.
    if stale && (kem.is_none() || chain.max_msg_epoch != Some(epoch)) {
        return Err(());
    }
    let fresh_pair = match kem {
        Some(ct) if ps.recv_ct.as_deref() == Some(ct) && ps.recv_pair.is_some() => None,
        Some(ct) => {
            let shared = session_kem.decapsulate(ct).ok_or(())?;
            Some((kem::pair_key(&shared, &from_sid, my_sid), ct.to_vec()))
        }
        None => None,
    };
    let pair = fresh_pair.as_ref().map(|(p, _)| p).or(ps.recv_pair.as_ref()).ok_or(())?;
    let key = open_wrapped(&kem::wrap_key(pair, slot), epoch, aad, wrapped).ok_or(())?;
    if stale {
        let held = chain.keys.iter().find(|k| k.epoch == epoch).ok_or(())?;
        if !bool::from(held.key.as_slice().ct_eq(key.as_slice())) {
            return Err(());
        }
    } else {
        chain.max_msg_epoch = Some(epoch);
        // A newer generation retires the older ones as a whole, whether or
        // not the sender has spoken with it yet.
        chain.retire_below(gen_of(epoch), now, wake);
        match chain.keys.iter_mut().find(|k| k.epoch == epoch) {
            Some(k) => k.key = key,
            None => chain.store(RecvKey { epoch, key, window: Window::default(), expires: None }, now, wake),
        }
    }
    if let Some((pair, ct)) = fresh_pair {
        ps.recv_pair = Some(pair);
        ps.recv_ct = Some(ct);
    }
    Ok(())
}

fn open_wrapped(pair: &[u8; 32], epoch: u32, aad: &[u8], wrapped: &[u8]) -> Option<Secret> {
    let plain = Zeroizing::new(open_with(pair, epoch, aad, wrapped)?);
    if plain.len() != 32 {
        return None;
    }
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&plain);
    Some(key)
}

// ---------------------------------------------------------------------------
// Frames
// ---------------------------------------------------------------------------

fn open_e2e(chain: &mut RecvChain, inner: &Inner, aad: &[u8], now: Instant, wake: &mut Option<Instant>) -> Result<Vec<u8>, OpenError> {
    let c = inner.counter;
    // The retired check is unreachable while `prune` runs first (the floor
    // already covers a retired generation); kept as a belt.
    if chain.below_floor(inner.epoch) || chain.retired(gen_of(inner.epoch), now) {
        return Err(OpenError::NoKey);
    }
    if let Some(k) = chain.keys.iter_mut().find(|k| k.epoch == inner.epoch) {
        if !k.window.fresh(c) {
            return Err(OpenError::Replay);
        }
        let opus = open_with(&k.key, c, aad, inner.sealed).ok_or(OpenError::Bad)?;
        k.window.set(c);
        chain.mark_used(inner.epoch, now, wake);
        return Ok(opus);
    }
    // Same generation, a later step: ratchet forward from the closest
    // earlier step (never across generations; everything held is above the
    // floor). The result is kept only if the frame authenticates.
    let (g, s) = epoch_parts(inner.epoch);
    let base = chain
        .keys
        .iter()
        .filter(|k| {
            let (kg, ks) = epoch_parts(k.epoch);
            kg == g && ks < s && s - ks <= MAX_RATCHET
        })
        .max_by_key(|k| k.epoch)
        .ok_or(OpenError::NoKey)?;
    let mut key = ratchet(&base.key);
    for _ in 1..s - epoch_parts(base.epoch).1 {
        key = ratchet(&key);
    }
    let opus = open_with(&key, c, aad, inner.sealed).ok_or(OpenError::Bad)?;
    let mut window = Window::default();
    window.set(c);
    chain.store(RecvKey { epoch: inner.epoch, key, window, expires: None }, now, wake);
    chain.mark_used(inner.epoch, now, wake);
    Ok(opus)
}

fn open_std(secrets: &[StdSecret], ps: &mut PeerState, inner: &Inner, aad: &[u8]) -> Result<Vec<u8>, OpenError> {
    let secret = secrets.iter().find(|s| s.epoch == inner.epoch).ok_or(OpenError::NoKey)?;
    let c = inner.counter;
    let wi = ps.std_windows.iter().position(|(e, _)| *e == inner.epoch);
    if wi.is_some_and(|i| !ps.std_windows[i].1.fresh(c)) {
        return Err(OpenError::Replay);
    }
    let key = std_key(&secret.secret, inner.epoch, &ps.peer.user_id, &ps.peer.sid);
    let opus = open_with(&key, c, aad, inner.sealed).ok_or(OpenError::Bad)?;
    match wi {
        Some(i) => ps.std_windows[i].1.set(c),
        None => {
            let mut w = Window::default();
            w.set(c);
            ps.std_windows.push((inner.epoch, w));
        }
    }
    Ok(opus)
}

/// Test helper for other modules: whether the holder of a channel secret
/// (the server) could open this whisper frame of `user`/`sid`, trying
/// everything it could derive from it: the standard-mode sender key of that
/// epoch and of the frame's epoch, and the bare secret, each under the
/// whisper AAD and under both channel AADs.
#[cfg(test)]
pub(crate) fn secret_opens_whisper(secret: &[u8; 32], secret_epoch: u32, channel_id: &str, user: &str, sid: &[u8; 8], slot: u8, inner: &Inner) -> bool {
    let keys = [std_key(secret, secret_epoch, user, sid), std_key(secret, inner.epoch, user, sid), Zeroizing::new(*secret)];
    let aads = [
        whisper_frame_aad(user, sid, slot, inner.epoch),
        frame_aad(channel_id, user, sid, true, inner.epoch),
        frame_aad(channel_id, user, sid, false, inner.epoch),
    ];
    keys.iter().any(|k| aads.iter().any(|aad| open_with(k, inner.counter, aad, inner.sealed).is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use singularity_protocol::voice::{parse_inner, KEM_CT_LEN};

    const CH: &str = "ch";

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// One participant: identity, ring, and the public data others register.
    struct M {
        name: &'static str,
        id: Identity,
        ring: KeyRing,
        sid: [u8; 8],
        kem_pub: Vec<u8>,
        index: u16,
    }

    fn random_sid() -> [u8; 8] {
        let mut s = [0u8; 8];
        OsRng.fill_bytes(&mut s);
        s
    }

    fn member(name: &'static str, e2e: bool, sid: [u8; 8], kem: SessionKem) -> M {
        let kem_pub = kem.public();
        let ring = KeyRing::new(CH.into(), name.into(), sid, kem, e2e, Instant::now());
        M { name, id: Identity::generate(), ring, sid, kem_pub, index: u16::from(name.as_bytes()[0]) }
    }

    fn ring(name: &'static str, e2e: bool) -> M {
        member(name, e2e, random_sid(), SessionKem::generate())
    }

    fn peer(m: &M) -> Peer {
        Peer { user_id: m.name.into(), index: m.index, sid: m.sid, sign_pub: m.id.sign_pub(), kem_pub: m.kem_pub.clone() }
    }

    /// A newcomer nobody in the test needs to hear from.
    fn stranger(i: usize, like: &M) -> Peer {
        Peer {
            user_id: format!("n{i}"),
            index: 1000 + i as u16,
            sid: random_sid(),
            sign_pub: like.id.sign_pub(),
            kem_pub: like.kem_pub.clone(),
        }
    }

    fn link(a: &mut M, b: &mut M) {
        a.ring.add_peer(peer(b));
        b.ring.add_peer(peer(a));
    }

    /// A key message with its fields decoded.
    #[derive(Clone)]
    struct Msg {
        epoch: u32,
        kem: Option<Vec<u8>>,
        wrapped: Vec<u8>,
        sig: Vec<u8>,
    }

    fn decode(m: &VoiceKeyOut) -> Msg {
        Msg {
            epoch: m.epoch,
            kem: m.kem.as_ref().map(|k| B64.decode(k).unwrap()),
            wrapped: B64.decode(&m.wrapped).unwrap(),
            sig: B64.decode(&m.sig).unwrap(),
        }
    }

    fn on(to: &mut M, from: &M, m: &Msg, now: Instant) -> Result<(), ()> {
        to.ring.on_key(from.name, m.epoch, m.kem.as_deref(), &m.wrapped, &m.sig, now)
    }

    /// Feeds the messages addressed to `to` into its ring; each must be accepted.
    fn deliver(msgs: &[VoiceKeyOut], from: &M, to: &mut M, now: Instant) {
        let mine: Vec<Msg> = msgs.iter().filter(|m| m.to == to.name).map(decode).collect();
        assert!(!mine.is_empty(), "no message for {}", to.name);
        for m in &mine {
            assert_eq!(on(to, from, m, now), Ok(()), "message {} -> {} rejected", from.name, to.name);
        }
    }

    fn seal(m: &mut M, opus: &[u8], now: Instant) -> Vec<u8> {
        let mut out = Vec::new();
        m.ring.seal(opus, &mut out, now).expect("a send key");
        out
    }

    fn inner(frame: &[u8]) -> Inner<'_> {
        parse_inner(frame).expect("a well-formed inner frame")
    }

    fn open(to: &mut M, from: &M, frame: &[u8], now: Instant) -> Result<(Id, Vec<u8>), OpenError> {
        to.ring.open(from.index, &inner(frame), now)
    }

    fn heard(from: &M, opus: &[u8]) -> Result<(Id, Vec<u8>), OpenError> {
        Ok((from.name.into(), opus.to_vec()))
    }

    fn cannot_seal(m: &mut M, now: Instant) -> bool {
        let mut out = Vec::new();
        m.ring.seal(b"x", &mut out, now).is_none() && out.is_empty()
    }

    /// A frame sealed in `sender`'s name by whoever holds `key`.
    fn forge(key: &[u8; 32], sender: &M, ep: u32, counter: u32, opus: &[u8]) -> Vec<u8> {
        let aad = frame_aad(CH, sender.name, &sender.sid, true, ep);
        let sealed = seal_with(key, counter, &aad, opus).unwrap();
        let mut out = Vec::new();
        encode_inner(&Inner { e2e: true, epoch: ep, counter, sealed: &sealed }, &mut out);
        out
    }

    fn current_epoch(m: &M) -> u32 {
        m.ring.send.as_ref().unwrap().epoch
    }

    // --- standard mode ---

    #[test]
    fn standard_mode_round_trip_and_sender_binding() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", false), ring("b", false), ring("c", false));
        link(&mut a, &mut b);
        link(&mut a, &mut c);
        link(&mut b, &mut c);
        for m in [&mut a, &mut b, &mut c] {
            m.ring.set_secret(epoch(1, 0), [7; 32], t).unwrap();
        }
        let f = seal(&mut a, b"hello", t);
        assert!(!inner(&f).e2e);
        assert_eq!(inner(&f).epoch, epoch(1, 0));
        // The server relabels a's frame as c's.
        assert_eq!(open(&mut b, &c, &f, t), Err(OpenError::Bad));
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"hello"));
        let g = seal(&mut c, b"c here", t);
        assert_eq!(open(&mut b, &c, &g, t), heard(&c, b"c here"));
        assert!(b.ring.has_key_for("a"));
    }

    #[test]
    fn rejoining_in_standard_mode_gives_a_different_key() {
        let t = Instant::now();
        let (mut old, mut new, mut b) = (ring("a", false), ring("a", false), ring("b", false));
        assert_ne!(old.sid, new.sid);
        b.ring.add_peer(peer(&new));
        for m in [&mut old, &mut new, &mut b] {
            m.ring.set_secret(epoch(3, 0), [7; 32], t).unwrap();
        }
        let (f_old, f_new) = (seal(&mut old, b"same", t), seal(&mut new, b"same", t));
        let (i_old, i_new) = (inner(&f_old), inner(&f_new));
        assert_eq!((i_old.counter, i_new.counter), (0, 0));
        // Same secret, epoch, counter and plaintext: only a different key
        // changes the ciphertext body (the tag would differ by the AAD alone).
        let body = |s: &[u8]| s[..s.len() - 16].to_vec();
        assert_ne!(body(i_old.sealed), body(i_new.sealed));
        assert_eq!(open(&mut b, &new, &f_old, t), Err(OpenError::Bad));
        assert_eq!(open(&mut b, &new, &f_new, t), heard(&new, b"same"));
    }

    #[test]
    fn standard_keys_differ_per_epoch() {
        let (s, sid) = ([7u8; 32], [1u8; 8]);
        assert_ne!(*std_key(&s, epoch(1, 0), "a", &sid), *std_key(&s, epoch(2, 0), "a", &sid));
        assert_eq!(*std_key(&s, epoch(1, 0), "a", &sid), *std_key(&s, epoch(1, 0), "a", &sid));
    }

    #[test]
    fn stale_server_secret_is_ignored_and_the_previous_one_has_grace() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        link(&mut a, &mut b);
        for m in [&mut a, &mut b] {
            m.ring.set_secret(epoch(5, 0), [1; 32], t).unwrap();
        }
        assert_eq!(a.ring.set_secret(epoch(4, 0), [2; 32], t), Ok(()));
        assert_eq!(a.ring.set_secret(epoch(5, 0), [2; 32], t), Ok(()));
        let old: Vec<Vec<u8>> = (0..3).map(|_| seal(&mut a, b"5", t)).collect();
        assert!(old.iter().all(|f| inner(f).epoch == epoch(5, 0)));
        assert_eq!(open(&mut b, &a, &old[0], t), heard(&a, b"5"), "the stale secret changed nothing");
        for m in [&mut a, &mut b] {
            m.ring.set_secret(epoch(6, 0), [3; 32], t).unwrap();
        }
        let g = seal(&mut a, b"6", t);
        assert_eq!((inner(&g).epoch, inner(&g).counter), (epoch(6, 0), 0));
        assert_eq!(open(&mut b, &a, &g, t), heard(&a, b"6"));
        assert_eq!(open(&mut b, &a, &old[1], t + secs(4.9)), heard(&a, b"5"));
        assert_eq!(open(&mut b, &a, &old[2], t + secs(5.0)), Err(OpenError::NoKey));
        // A dropped epoch never comes back.
        assert_eq!(b.ring.set_secret(epoch(5, 0), [1; 32], t + secs(6.0)), Ok(()));
        assert_eq!(open(&mut b, &a, &old[2], t + secs(6.0)), Err(OpenError::NoKey));
    }

    #[test]
    fn unknown_speaker_is_bad() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        for m in [&mut a, &mut b] {
            m.ring.set_secret(epoch(1, 0), [7; 32], t).unwrap();
        }
        let f = seal(&mut a, b"x", t);
        assert_eq!(open(&mut b, &a, &f, t), Err(OpenError::Bad));
        b.ring.add_peer(peer(&a));
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"x"));
        b.ring.remove_peer("a");
        assert!(!b.ring.has_key_for("a"));
    }

    // --- modes ---

    #[test]
    fn e2e_round_trip() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        assert!(cannot_seal(&mut a, t), "no frame before the first key");
        let msgs = a.ring.rotate_fresh(&a.id, t);
        // The first key is used at once: there is nothing to keep sending with.
        let f = seal(&mut a, b"hi", t);
        assert!(inner(&f).e2e);
        assert_eq!(inner(&f).epoch, epoch(1, 0));
        assert!(!b.ring.has_key_for("a"));
        assert_eq!(open(&mut b, &a, &f, t), Err(OpenError::NoKey));
        deliver(&msgs, &a, &mut b, t);
        assert!(b.ring.has_key_for("a"));
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"hi"));
    }

    #[test]
    fn e2e_ring_refuses_a_server_secret() {
        let t = Instant::now();
        let mut a = ring("a", true);
        assert!(a.ring.set_secret(epoch(1, 0), [1; 32], t).is_err());
        assert!(cannot_seal(&mut a, t));
        assert!(ring("a", false).ring.set_secret(epoch(1, 0), [1; 32], t).is_ok());
    }

    #[test]
    fn switching_to_e2e_forgets_the_secret() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        link(&mut a, &mut b);
        for m in [&mut a, &mut b] {
            m.ring.set_secret(epoch(1, 0), [7; 32], t).unwrap();
        }
        let (f1, f2) = (seal(&mut a, b"1", t), seal(&mut a, b"2", t));
        b.ring.set_mode(true, t);
        assert!(b.ring.mode());
        assert!(cannot_seal(&mut b, t), "the server key is no longer used to send");
        assert!(b.ring.set_secret(epoch(2, 0), [8; 32], t).is_err());
        assert!(!b.ring.has_key_for("a"));
        assert_eq!(open(&mut b, &a, &f1, t + secs(4.9)), heard(&a, b"1"));
        assert_eq!(open(&mut b, &a, &f2, t + secs(5.0)), Err(OpenError::NoKey));
        b.ring.rotate_fresh(&b.id, t);
        assert!(inner(&seal(&mut b, b"x", t)).e2e);
    }

    #[test]
    fn switching_off_e2e_drops_the_pending_key() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        a.ring.rotate_fresh(&a.id, t);
        a.ring.rotate_fresh(&a.id, t);
        assert!(a.ring.pending.is_some());
        a.ring.set_mode(false, t);
        assert!(a.ring.pending.is_none());
        assert!(cannot_seal(&mut a, t + secs(1.0)));
        a.ring.set_secret(epoch(1, 0), [1; 32], t).unwrap();
        assert!(!inner(&seal(&mut a, b"x", t + secs(1.0))).e2e);
    }

    // --- membership and forward secrecy ---

    #[test]
    fn a_newcomer_cannot_open_earlier_frames() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        let old = seal(&mut a, b"before", t);
        link(&mut a, &mut c);
        link(&mut b, &mut c);
        assert_eq!(current_epoch(&a), epoch(1, 1), "a used key is stepped for the newcomer");
        let msgs = a.ring.on_peer_joined(&a.id, "c", t);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].to, "c");
        assert_eq!(msgs[0].epoch, epoch(1, 1));
        assert!(a.ring.on_peer_joined(&a.id, "nobody", t).is_empty());
        assert_eq!(current_epoch(&a), epoch(1, 1), "joining does not step a second time");
        deliver(&msgs, &a, &mut c, t);
        assert_eq!(open(&mut c, &a, &old, t), Err(OpenError::NoKey));
        let new = seal(&mut a, b"after", t);
        assert_eq!(inner(&new).epoch, epoch(1, 1));
        assert_eq!(inner(&new).counter, 0);
        assert_eq!(open(&mut c, &a, &new, t), heard(&a, b"after"));
        assert_eq!(open(&mut b, &a, &new, t), heard(&a, b"after"), "b ratchets without a message");
        assert_eq!(open(&mut b, &a, &old, t), heard(&a, b"before"));
    }

    #[test]
    fn add_then_key_for_does_not_reveal_earlier_frames() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        let before = seal(&mut a, b"before", t);
        // A key request racing the join: no on_peer_joined at all.
        link(&mut a, &mut c);
        let r = a.ring.key_for(&a.id, "c", t);
        assert!(r.iter().all(|m| m.epoch > inner(&before).epoch));
        deliver(&r, &a, &mut c, t);
        assert_eq!(open(&mut c, &a, &before, t), Err(OpenError::NoKey));
        let after = seal(&mut a, b"after", t);
        assert_eq!(open(&mut c, &a, &after, t), heard(&a, b"after"));
    }

    #[test]
    fn joins_while_silent_do_not_advance_the_ratchet() {
        let t = Instant::now();
        let (mut a, b) = (ring("a", true), ring("b", true));
        a.ring.rotate_fresh(&a.id, t);
        for i in 0..70 {
            a.ring.add_peer(stranger(i, &b));
        }
        assert_eq!(current_epoch(&a), epoch(1, 0));
        seal(&mut a, b"x", t);
        a.ring.add_peer(stranger(70, &b));
        assert_eq!(current_epoch(&a), epoch(1, 1));
        a.ring.add_peer(stranger(71, &b));
        assert_eq!(current_epoch(&a), epoch(1, 1));
    }

    #[test]
    fn someone_who_left_cannot_open_the_next_epoch() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        link(&mut a, &mut c);
        link(&mut b, &mut c);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        deliver(&msgs, &a, &mut c, t);
        let f0 = seal(&mut a, b"all", t);
        assert_eq!(open(&mut c, &a, &f0, t), heard(&a, b"all"));
        a.ring.remove_peer("c");
        b.ring.remove_peer("c");
        let msgs = a.ring.rotate_fresh(&a.id, t);
        assert_eq!(msgs.iter().map(|m| m.to.as_str()).collect::<Vec<_>>(), ["b"]);
        deliver(&msgs, &a, &mut b, t);
        let at = t + ROTATE_SEND_DELAY;
        let f1 = seal(&mut a, b"without c", at);
        assert_eq!(inner(&f1).epoch, epoch(2, 0));
        assert_eq!(open(&mut b, &a, &f1, at), heard(&a, b"without c"));
        assert_eq!(open(&mut c, &a, &f1, at), Err(OpenError::NoKey));
        // Ratcheting its last key of a forward gets c nowhere either.
        let i = inner(&f1);
        let aad = frame_aad(CH, "a", &a.sid, true, i.epoch);
        let fresh = *a.ring.send.as_ref().unwrap().key;
        let last = c.ring.peers["a"].chain.keys.iter().max_by_key(|k| k.epoch).unwrap();
        let mut k = Zeroizing::new(*last.key);
        for _ in 0..MAX_RATCHET {
            k = ratchet(&k);
            assert_ne!(*k, fresh);
            assert!(open_with(&k, i.counter, &aad, i.sealed).is_none());
        }
    }

    #[test]
    fn a_new_session_of_a_peer_drops_the_old_sessions_state() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        let (f1, f2) = (seal(&mut a, b"1", t), seal(&mut a, b"2", t));
        assert_eq!(open(&mut b, &a, &f1, t), heard(&a, b"1"));
        // Registering the same session again keeps everything.
        b.ring.add_peer(peer(&a));
        assert!(b.ring.has_key_for("a"));
        // Same user and identity, new session.
        let (sk, kk) = a.id.secret_parts();
        let mut a2 = ring("a", true);
        a2.id = Identity::from_parts(sk, kk).unwrap();
        b.ring.add_peer(peer(&a2));
        assert!(!b.ring.has_key_for("a"));
        assert_eq!(open(&mut b, &a, &f2, t), Err(OpenError::NoKey));
        let m = decode(&a.ring.rotate_fresh(&a.id, t)[0]);
        assert!(m.kem.is_none());
        assert_eq!(on(&mut b, &a, &m, t), Err(()), "bound to the old session");
        a2.ring.add_peer(peer(&b));
        let msgs = a2.ring.rotate_fresh(&a2.id, t);
        deliver(&msgs, &a2, &mut b, t);
        let g = seal(&mut a2, b"new session", t);
        assert_eq!(open(&mut b, &a2, &g, t), heard(&a2, b"new session"));
    }

    // --- key messages ---

    #[test]
    fn forged_key_message_is_rejected() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let server = Identity::generate();
        let m = decode(&a.ring.rotate_fresh(&a.id, t)[0]);
        // a's genuine message, re-signed by the server.
        let payload = key_sig_payload(CH, &a.sid, &b.sid, m.epoch, m.kem.as_deref(), &m.wrapped).unwrap();
        let resigned = Msg { sig: server.sign(&payload).to_vec(), ..m.clone() };
        assert_eq!(on(&mut b, &a, &resigned, t), Err(()));
        // The server's own key, correctly wrapped for b's session, claiming to be a's.
        let (ct, shared) = kem::encapsulate(&b.kem_pub).unwrap();
        let pair = kem::pair_key(&shared, &a.sid, &b.sid);
        let ep = epoch(9, 0);
        let aad = wrap_aad(CH, &a.sid, &b.sid, ep, Some(&ct)).unwrap();
        let wrapped = seal_with(&pair, ep, &aad, &[5u8; 32]).unwrap();
        let sig = server.sign(&key_sig_payload(CH, &a.sid, &b.sid, ep, Some(&ct), &wrapped).unwrap());
        assert_eq!(b.ring.on_key("a", ep, Some(&ct), &wrapped, &sig, t), Err(()));
        // Neither left a trace: the genuine message is still accepted.
        assert_eq!(on(&mut b, &a, &m, t), Ok(()));
        let f = seal(&mut a, b"real", t);
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"real"));
    }

    #[test]
    fn tampered_or_malformed_key_messages_are_rejected() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let m = decode(&a.ring.rotate_fresh(&a.id, t)[0]);
        let kem = m.kem.clone().unwrap();
        assert_eq!(kem.len(), KEM_CT_LEN);
        let bad = |f: &dyn Fn(&mut Msg)| {
            let mut x = m.clone();
            f(&mut x);
            x
        };
        for x in [
            bad(&|x| x.kem = Some(kem[1..].to_vec())),
            bad(&|x| x.wrapped.truncate(WRAPPED_KEY_LEN - 1)),
            bad(&|x| x.sig.truncate(63)),
            bad(&|x| x.sig.push(0)),
            bad(&|x| x.wrapped[0] ^= 1),
            bad(&|x| x.epoch += 1),
        ] {
            assert_eq!(on(&mut b, &a, &x, t), Err(()));
        }
        // Signed by a, but the wrapped key does not decrypt.
        let mut w = m.wrapped.clone();
        w[0] ^= 1;
        let sig = a.id.sign(&key_sig_payload(CH, &a.sid, &b.sid, m.epoch, Some(&kem), &w).unwrap());
        assert_eq!(b.ring.on_key("a", m.epoch, Some(&kem), &w, &sig, t), Err(()));
        assert_eq!(b.ring.on_key("nobody", m.epoch, Some(&kem), &m.wrapped, &m.sig, t), Err(()));
        assert_eq!(on(&mut b, &a, &m, t), Ok(()));
    }

    #[test]
    fn key_message_for_another_session_is_rejected() {
        let t = Instant::now();
        let kem_b = SessionKem::generate();
        let kem_b2 = kem_b.duplicate();
        let mut a = ring("a", true);
        let mut b = member("b", true, random_sid(), kem_b);
        let mut b2 = member("b", true, random_sid(), kem_b2);
        assert_eq!(b.kem_pub, b2.kem_pub);
        assert_ne!(b.sid, b2.sid);
        link(&mut a, &mut b);
        b2.ring.add_peer(peer(&a));
        let m = decode(&a.ring.rotate_fresh(&a.id, t)[0]);
        assert_eq!(on(&mut b2, &a, &m, t), Err(()));
        assert_eq!(on(&mut b, &a, &m, t), Ok(()));
        let f = seal(&mut a, b"x", t);
        assert_eq!(open(&mut b2, &a, &f, t), Err(OpenError::NoKey));
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"x"));
    }

    /// a rotates three times (the second and third while pending, the third
    /// superseding the second). b takes the first (it carries the KEM), then
    /// the second — after the third if `late`. Returns b's verdict on the
    /// second.
    fn deliver_second(late: bool, t: Instant) -> (Result<(), ()>, M, M, Vec<Msg>) {
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let m: Vec<Msg> = (0..3).map(|_| decode(&a.ring.rotate_fresh(&a.id, t)[0])).collect();
        assert_eq!(m.iter().map(|m| m.epoch).collect::<Vec<_>>(), [epoch(1, 0), epoch(2, 0), epoch(3, 0)]);
        assert_eq!(on(&mut b, &a, &m[0], t), Ok(()));
        if late {
            assert_eq!(on(&mut b, &a, &m[2], t), Ok(()));
        }
        (on(&mut b, &a, &m[1], t), a, b, m)
    }

    #[test]
    fn stale_epoch_is_rejected() {
        let t = Instant::now();
        assert_eq!(deliver_second(false, t).0, Ok(()));
        let (late, mut a, mut b, m) = deliver_second(true, t);
        assert_eq!(late, Err(()));
        assert_eq!(on(&mut b, &a, &m[2], t), Err(()), "an equal epoch is stale too");
        let at = t + ROTATE_SEND_DELAY;
        let f = seal(&mut a, b"x", at);
        assert_eq!(inner(&f).epoch, epoch(3, 0), "the superseded pending key is never used");
        assert_eq!(open(&mut b, &a, &f, at), heard(&a, b"x"));
    }

    #[test]
    fn first_message_carries_kem_later_ones_do_not() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        link(&mut a, &mut c);
        let m1 = a.ring.rotate_fresh(&a.id, t);
        assert_eq!(m1.len(), 2);
        assert!(m1.iter().all(|m| m.kem.is_some()));
        deliver(&m1, &a, &mut b, t);
        deliver(&m1, &a, &mut c, t);
        let m2 = a.ring.rotate_fresh(&a.id, t);
        assert!(m2.iter().all(|m| m.kem.is_none()));
        deliver(&m2, &a, &mut b, t);
        deliver(&m2, &a, &mut c, t);
        // A newcomer during the pending rotation: both keys, KEM on the first only.
        let mut d = ring("d", true);
        link(&mut a, &mut d);
        let j = a.ring.on_peer_joined(&a.id, "d", t);
        assert_eq!(j.iter().map(|m| m.epoch).collect::<Vec<_>>(), [epoch(1, 0), epoch(2, 0)]);
        assert_eq!(j.iter().map(|m| m.kem.is_some()).collect::<Vec<_>>(), [true, false]);
        deliver(&j, &a, &mut d, t);
        let at = t + ROTATE_SEND_DELAY;
        let m3 = a.ring.rotate_fresh(&a.id, at);
        assert_eq!(m3.len(), 3);
        assert!(m3.iter().all(|m| m.kem.is_none()));
        for x in [&mut b, &mut c, &mut d] {
            deliver(&m3, &a, x, at);
        }
        // b comes back with a new session: KEM again, for b only.
        let mut b2 = ring("b", true);
        link(&mut a, &mut b2);
        let m4 = a.ring.rotate_fresh(&a.id, at);
        assert!(m4.iter().all(|m| m.kem.is_some() == (m.to == "b")));
        deliver(&m4, &a, &mut b2, at);
    }

    #[test]
    fn key_request_answer_matches_the_current_key() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        let _lost = a.ring.rotate_fresh(&a.id, t);
        let at = t + ROTATE_SEND_DELAY;
        let f = seal(&mut a, b"now", at);
        assert_eq!(open(&mut b, &a, &f, at), Err(OpenError::NoKey));
        let r = a.ring.key_for(&a.id, "b", at);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].epoch, inner(&f).epoch);
        assert!(r[0].kem.is_some(), "an answer always re-encapsulates");
        deliver(&r, &a, &mut b, at);
        assert_eq!(open(&mut b, &a, &f, at), heard(&a, b"now"));
        assert!(a.ring.key_for(&a.id, "nobody", at).is_empty());
        let mut s = ring("s", false);
        s.ring.add_peer(peer(&b));
        s.ring.set_secret(epoch(1, 0), [1; 32], t).unwrap();
        assert!(s.ring.key_for(&s.id, "b", t).is_empty(), "standard mode sends no keys");
        assert!(s.ring.rotate_fresh(&s.id, t).is_empty());
        assert!(s.ring.on_peer_joined(&s.id, "b", t).is_empty());
    }

    #[test]
    fn a_lost_first_key_message_is_repaired_by_a_key_request() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        a.ring.add_peer(peer(&b));
        // b does not know a yet: the KEM-carrying first message is lost.
        let m1 = decode(&a.ring.rotate_fresh(&a.id, t)[0]);
        assert!(m1.kem.is_some());
        assert_eq!(on(&mut b, &a, &m1, t), Err(()));
        b.ring.add_peer(peer(&a));
        let m2 = decode(&a.ring.rotate_fresh(&a.id, t)[0]);
        assert!(m2.kem.is_none());
        assert_eq!(on(&mut b, &a, &m2, t), Err(()), "no pair key yet");
        let at = t + ROTATE_SEND_DELAY;
        let f = seal(&mut a, b"hear me", at);
        assert_eq!(open(&mut b, &a, &f, at), Err(OpenError::NoKey));
        let r = a.ring.key_for(&a.id, "b", at);
        deliver(&r, &a, &mut b, at);
        assert_eq!(open(&mut b, &a, &f, at), heard(&a, b"hear me"));
        // Later regular messages use the new pair key.
        let m3 = a.ring.rotate_fresh(&a.id, at);
        assert!(m3[0].kem.is_none());
        deliver(&m3, &a, &mut b, at);
    }

    #[test]
    fn a_key_request_answer_after_the_original_keeps_the_pair_in_step() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let m1 = a.ring.rotate_fresh(&a.id, t);
        deliver(&m1, &a, &mut b, t);
        // b asked just before the original arrived; the answer comes after it.
        let r = a.ring.key_for(&a.id, "b", t);
        assert_eq!((r.len(), r[0].epoch, r[0].kem.is_some()), (1, epoch(1, 0), true));
        deliver(&r, &a, &mut b, t);
        let m2 = a.ring.rotate_fresh(&a.id, t);
        assert!(m2[0].kem.is_none());
        deliver(&m2, &a, &mut b, t);
        let at = t + ROTATE_SEND_DELAY;
        let f = seal(&mut a, b"x", at);
        assert_eq!(open(&mut b, &a, &f, at), heard(&a, b"x"));
    }

    #[test]
    fn a_late_answer_for_an_older_epoch_does_not_set_back_the_pair_key() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        deliver(&a.ring.rotate_fresh(&a.id, t), &a, &mut b, t);
        // A rotation is pending; b already has it.
        deliver(&a.ring.rotate_fresh(&a.id, t), &a, &mut b, t);
        // A key-request answer: current and pending key, each under its own KEM.
        let r = a.ring.key_for(&a.id, "b", t);
        assert_eq!(r.iter().map(|m| (gen_of(m.epoch), m.kem.is_some())).collect::<Vec<_>>(), [(1, true), (2, true)]);
        let (old, new) = (decode(&r[0]), decode(&r[1]));
        // The newer one overtakes the older one.
        assert_eq!(on(&mut b, &a, &new, t), Ok(()));
        assert_eq!(on(&mut b, &a, &old, t), Err(()), "an older epoch's answer takes over nothing");
        // a's next message uses the newest answer's pair key.
        let m3 = a.ring.rotate_fresh(&a.id, t);
        assert!(m3[0].kem.is_none());
        deliver(&m3, &a, &mut b, t);
    }

    #[test]
    fn a_used_up_generation_space_is_reported() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        deliver(&a.ring.rotate_fresh(&a.id, t), &a, &mut b, t);
        assert!(!a.ring.exhausted());
        a.ring.set_gen(u16::MAX);
        assert!(a.ring.rotate_fresh(&a.id, t).is_empty());
        assert!(a.ring.exhausted());
        assert!(cannot_seal(&mut a, t));
    }

    #[test]
    fn a_used_up_step_space_is_reported() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        deliver(&a.ring.rotate_fresh(&a.id, t), &a, &mut b, t);
        seal(&mut a, b"used", t);
        a.ring.set_send_step(u16::MAX - 1);
        a.ring.add_peer(stranger(0, &b));
        assert!(!a.ring.exhausted(), "one step was left");
        seal(&mut a, b"used", t);
        a.ring.add_peer(stranger(1, &b));
        assert!(a.ring.exhausted());
        assert!(cannot_seal(&mut a, t));
    }

    // --- rotation timing ---

    #[test]
    fn fresh_rotation_sends_with_the_new_key_only_after_the_delay() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        // b has not processed the new key yet and still hears a.
        let f = seal(&mut a, b"old key", t + ms(499));
        assert_eq!(inner(&f).epoch, epoch(1, 0));
        assert_eq!(open(&mut b, &a, &f, t + ms(499)), heard(&a, b"old key"));
        deliver(&msgs, &a, &mut b, t + ms(499));
        let g = seal(&mut a, b"new key", t + ms(500));
        assert_eq!((inner(&g).epoch, inner(&g).counter), (epoch(2, 0), 0));
        assert_eq!(open(&mut b, &a, &g, t + ms(500)), heard(&a, b"new key"));
    }

    #[test]
    fn a_peer_joining_during_a_pending_rotation_hears_both_sides_of_the_switch() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        let f0 = seal(&mut a, b"before c", t);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        link(&mut a, &mut c);
        let j = a.ring.on_peer_joined(&a.id, "c", t);
        assert_eq!(j.iter().map(|m| m.epoch).collect::<Vec<_>>(), [epoch(1, 1), epoch(2, 0)]);
        deliver(&j, &a, &mut c, t);
        let f1 = seal(&mut a, b"pending", t + ms(100));
        let f2 = seal(&mut a, b"switched", t + ms(600));
        assert_eq!((inner(&f1).epoch, inner(&f2).epoch), (epoch(1, 1), epoch(2, 0)));
        let at = t + ms(600);
        assert_eq!(open(&mut c, &a, &f0, at), Err(OpenError::NoKey));
        assert_eq!(open(&mut c, &a, &f1, at), heard(&a, b"pending"));
        assert_eq!(open(&mut c, &a, &f2, at), heard(&a, b"switched"));
        assert_eq!(open(&mut b, &a, &f0, at), heard(&a, b"before c"));
        assert_eq!(open(&mut b, &a, &f1, at), heard(&a, b"pending"));
        assert_eq!(open(&mut b, &a, &f2, at), heard(&a, b"switched"));
    }

    // --- frames ---

    #[test]
    fn repeated_frame_is_dropped() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        let frames: Vec<Vec<u8>> = (0..300).map(|_| seal(&mut a, b"x", t)).collect();
        assert_eq!(open(&mut b, &a, &frames[0], t), heard(&a, b"x"));
        assert_eq!(open(&mut b, &a, &frames[0], t), Err(OpenError::Replay));
        assert_eq!(open(&mut b, &a, &frames[299], t), heard(&a, b"x"));
        // 256 wide: 299 - 255 = 44 is the oldest counter still accepted.
        assert_eq!(open(&mut b, &a, &frames[43], t), Err(OpenError::Replay));
        assert_eq!(open(&mut b, &a, &frames[44], t), heard(&a, b"x"));
        assert_eq!(open(&mut b, &a, &frames[44], t), Err(OpenError::Replay));
        // A tampered frame does not use up its counter.
        let mut bad = frames[100].clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert_eq!(open(&mut b, &a, &bad, t), Err(OpenError::Bad));
        assert_eq!(open(&mut b, &a, &frames[100], t), heard(&a, b"x"));
        // Standard mode has its window too.
        let (mut s, mut r) = (ring("s", false), ring("r", false));
        link(&mut s, &mut r);
        for m in [&mut s, &mut r] {
            m.ring.set_secret(epoch(1, 0), [3; 32], t).unwrap();
        }
        let f = seal(&mut s, b"y", t);
        assert_eq!(open(&mut r, &s, &f, t), heard(&s, b"y"));
        assert_eq!(open(&mut r, &s, &f, t), Err(OpenError::Replay));
    }

    #[test]
    fn counter_restarts_per_epoch_without_nonce_reuse() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let mut frames = Vec::new();
        for i in 0..2u32 {
            let at = t + ROTATE_SEND_DELAY * (2 * i);
            let msgs = a.ring.rotate_fresh(&a.id, at);
            deliver(&msgs, &a, &mut b, at);
            frames.push((0..3).map(|_| seal(&mut a, b"z", at + ROTATE_SEND_DELAY)).collect::<Vec<_>>());
        }
        for group in &frames {
            assert_eq!(group.iter().map(|f| inner(f).counter).collect::<Vec<_>>(), [0, 1, 2]);
            assert!(group.iter().all(|f| inner(f).epoch == inner(&group[0]).epoch));
        }
        assert_ne!(inner(&frames[0][0]).epoch, inner(&frames[1][0]).epoch);
        assert_ne!(inner(&frames[0][0]).sealed, inner(&frames[1][0]).sealed);
        for f in frames.iter().flatten() {
            assert_eq!(open(&mut b, &a, f, t + secs(2.0)), heard(&a, b"z"));
        }
    }

    #[test]
    fn counter_overflow_stops_sealing_until_the_next_key() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        a.ring.set_send_counter(u64::from(u32::MAX));
        let f = seal(&mut a, b"last", t);
        assert_eq!(inner(&f).counter, u32::MAX);
        assert!(cannot_seal(&mut a, t));
        assert!(cannot_seal(&mut a, t));
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"last"));
        // A used-up key is replaced at once, not after the delay.
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        assert_eq!(inner(&seal(&mut a, b"x", t)).counter, 0);
    }

    #[test]
    fn oversized_opus_is_refused() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        let mut out = Vec::new();
        assert!(a.ring.seal(&[1u8; MAX_OPUS_BYTES + 1], &mut out, t).is_none());
        assert!(out.is_empty());
        let f = seal(&mut a, &[1u8; MAX_OPUS_BYTES], t);
        assert_eq!(inner(&f).counter, 0, "the refused frame used no counter");
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, &[1u8; MAX_OPUS_BYTES]));
    }

    #[test]
    fn ratchet_is_capped() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        for i in 0..usize::from(MAX_RATCHET) {
            seal(&mut a, b"-", t);
            a.ring.add_peer(stranger(i, &b));
        }
        let f64 = seal(&mut a, b"64", t);
        a.ring.add_peer(stranger(99, &b));
        let f65 = seal(&mut a, b"65", t);
        assert_eq!((inner(&f64).epoch, inner(&f65).epoch), (epoch(1, 64), epoch(1, 65)));
        assert_eq!(open(&mut b, &a, &f65, t), Err(OpenError::NoKey));
        assert_eq!(open(&mut b, &a, &f64, t), heard(&a, b"64"));
        assert_eq!(open(&mut b, &a, &f65, t), heard(&a, b"65"));
    }

    // --- grace and erasure ---

    #[test]
    fn previous_epoch_works_for_five_seconds_only() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        // Same generation: the clock starts when the newer step is first used.
        let old: Vec<Vec<u8>> = (0..3).map(|_| seal(&mut a, b"old", t)).collect();
        a.ring.add_peer(stranger(0, &b));
        let new = seal(&mut a, b"new", t);
        assert_eq!(open(&mut b, &a, &old[0], t + secs(100.0)), heard(&a, b"old"));
        assert_eq!(open(&mut b, &a, &new, t + secs(100.0)), heard(&a, b"new"));
        assert_eq!(open(&mut b, &a, &old[1], t + secs(104.9)), heard(&a, b"old"));
        assert_eq!(open(&mut b, &a, &old[2], t + secs(105.0)), Err(OpenError::NoKey));
        // A newer generation: the clock starts when its key message is accepted.
        let t2 = t + secs(200.0);
        let olds: Vec<Vec<u8>> = (0..2).map(|_| seal(&mut a, b"gen 1", t2)).collect();
        let msgs = a.ring.rotate_fresh(&a.id, t2);
        deliver(&msgs, &a, &mut b, t2);
        assert_eq!(open(&mut b, &a, &olds[0], t2 + secs(4.9)), heard(&a, b"gen 1"));
        assert_eq!(open(&mut b, &a, &olds[1], t2 + secs(5.0)), Err(OpenError::NoKey));
    }

    #[test]
    fn a_delayed_key_message_cannot_reopen_an_erased_epoch() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        seal(&mut a, b"-", t);
        a.ring.add_peer(stranger(0, &b));
        let recorded: Vec<Vec<u8>> = (0..3).map(|_| seal(&mut a, b"(1,1)", t)).collect();
        assert_eq!(inner(&recorded[0]).epoch, epoch(1, 1));
        assert_eq!(open(&mut b, &a, &recorded[0], t), heard(&a, b"(1,1)"));
        // The server fakes a key request from b and holds the answer back.
        let held = decode(&a.ring.key_for(&a.id, "b", t)[0]);
        assert_eq!(held.epoch, epoch(1, 1));
        a.ring.add_peer(stranger(1, &b));
        let f2 = seal(&mut a, b"(1,2)", t);
        assert_eq!(open(&mut b, &a, &f2, t), heard(&a, b"(1,2)"));
        // (1,1) is erased 5 s later; the held message must not bring it back.
        let later = t + secs(6.0);
        assert_eq!(open(&mut b, &a, &recorded[1], later), Err(OpenError::NoKey));
        assert_eq!(on(&mut b, &a, &held, later), Err(()));
        for f in &recorded {
            assert!(open(&mut b, &a, f, later).is_err());
        }
    }

    #[test]
    fn a_late_lower_step_frame_does_not_outlive_the_higher_step() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        seal(&mut a, b"-", t);
        a.ring.add_peer(stranger(0, &b));
        let f1: Vec<Vec<u8>> = (0..2).map(|_| seal(&mut a, b"1", t)).collect();
        a.ring.add_peer(stranger(1, &b));
        let f2: Vec<Vec<u8>> = (0..2).map(|_| seal(&mut a, b"2", t)).collect();
        a.ring.add_peer(stranger(2, &b));
        let f3 = seal(&mut a, b"3", t);
        assert_eq!(inner(&f3).epoch, epoch(1, 3));
        // (1,3) arrives first; the lower steps are derived afterwards.
        assert_eq!(open(&mut b, &a, &f3, t), heard(&a, b"3"));
        assert_eq!(open(&mut b, &a, &f1[0], t), heard(&a, b"1"));
        assert_eq!(open(&mut b, &a, &f2[0], t), heard(&a, b"2"));
        let later = t + GRACE;
        assert!(open(&mut b, &a, &f1[1], later).is_err());
        assert!(open(&mut b, &a, &f2[1], later).is_err());
        assert!(open(&mut b, &a, &f2[0], later).is_err());
        let g = seal(&mut a, b"still 3", t);
        assert_eq!(open(&mut b, &a, &g, later), heard(&a, b"still 3"));
    }

    #[test]
    fn a_silent_senders_old_generation_expires_after_the_new_key_message() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        link(&mut a, &mut c);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        deliver(&msgs, &a, &mut c, t);
        a.ring.remove_peer("c");
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        assert!(b.ring.has_key_for("a"));
        // c still holds a's generation-1 key; a never speaks with generation 2.
        let old = Zeroizing::new(*c.ring.peers["a"].chain.keys[0].key);
        let e = epoch(1, 0);
        assert_eq!(open(&mut b, &a, &forge(&old, &a, e, 1000, b"fake"), t + secs(4.9)), heard(&a, b"fake"));
        let later = t + GRACE;
        assert!(open(&mut b, &a, &forge(&old, &a, e, 1001, b"fake"), later).is_err());
        let stepped = ratchet(&old);
        assert!(open(&mut b, &a, &forge(&stepped, &a, epoch(1, 1), 0, b"fake"), later).is_err());
    }

    #[test]
    fn key_material_stays_bounded_over_many_rotations() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        for i in 0..100u32 {
            let at = t + Duration::from_secs(u64::from(i));
            let msgs = a.ring.rotate_fresh(&a.id, at);
            deliver(&msgs, &a, &mut b, at);
            let held = b.ring.peers["a"].chain.keys.len();
            assert!(held <= 6, "round {i}: {held} keys held");
        }
    }

    #[test]
    fn a_stepped_forgery_inside_the_grace_window_does_not_extend_the_old_generation() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        link(&mut a, &mut c);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        deliver(&msgs, &a, &mut c, t);
        a.ring.remove_peer("c");
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        // c, an ex-member, steps a's old key and the server relays it as a's.
        let old = Zeroizing::new(*c.ring.peers["a"].chain.keys[0].key);
        let k1 = ratchet(&old);
        let k2 = ratchet(&k1);
        let inside = t + secs(4.9);
        assert_eq!(open(&mut b, &a, &forge(&k1, &a, epoch(1, 1), 0, b"fake"), inside), heard(&a, b"fake"));
        let after = t + secs(5.1);
        assert!(open(&mut b, &a, &forge(&k1, &a, epoch(1, 1), 1, b"fake"), after).is_err());
        assert!(open(&mut b, &a, &forge(&k2, &a, epoch(1, 2), 0, b"fake"), after).is_err());
        assert!(b.ring.peers["a"].chain.keys.iter().all(|k| gen_of(k.epoch) != 1));
    }

    #[test]
    fn a_key_derived_during_a_pending_rotation_expires_with_its_generation() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        seal(&mut a, b"-", t);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        link(&mut a, &mut c);
        let j = a.ring.on_peer_joined(&a.id, "c", t);
        deliver(&j, &a, &mut c, t);
        let f1 = seal(&mut a, b"(1,1)", t + ms(100));
        let f1b = seal(&mut a, b"(1,1)", t + ms(200));
        assert_eq!(inner(&f1).epoch, epoch(1, 1));
        // Inside the 500 ms window both hear the stepped key.
        assert_eq!(open(&mut b, &a, &f1, t + ms(100)), heard(&a, b"(1,1)"));
        assert_eq!(open(&mut c, &a, &f1, t + ms(100)), heard(&a, b"(1,1)"));
        // a switches to generation 2 and stays silent.
        assert_eq!(inner(&seal(&mut a, b"-", t + ms(500))).epoch, epoch(2, 0));
        let later = t + secs(5.1);
        for m in [&mut b, &mut c] {
            assert!(open(m, &a, &f1b, later).is_err());
            assert!(m.ring.peers["a"].chain.keys.iter().all(|k| gen_of(k.epoch) != 1), "{} still holds generation 1", m.name);
        }
    }

    #[test]
    fn superseding_rotations_keep_the_first_switch_time() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        for i in 0..3u32 {
            let at = t + ms(300) * i;
            let msgs = a.ring.rotate_fresh(&a.id, at);
            deliver(&msgs, &a, &mut b, at);
        }
        // Pending since t + 300 ms (the first superseded rotation), not t + 600 ms.
        let at = t + ms(800);
        let f = seal(&mut a, b"x", at);
        assert_eq!(inner(&f).epoch, epoch(3, 0));
        assert_eq!(open(&mut b, &a, &f, at), heard(&a, b"x"));
    }

    #[test]
    fn a_withheld_rotation_cannot_keep_an_old_generation_alive() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        link(&mut a, &mut c);
        link(&mut b, &mut c);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        deliver(&msgs, &a, &mut c, t);
        let old: Vec<Vec<u8>> = (0..2).map(|_| seal(&mut a, b"gen 1", t)).collect();
        // c leaves; b learns it; the server withholds a's rotation from b.
        a.ring.remove_peer("c");
        b.ring.remove_peer("c");
        b.ring.expect_rotation(t);
        let withheld = a.ring.rotate_fresh(&a.id, t);
        let c_key = Zeroizing::new(*c.ring.peers["a"].chain.keys[0].key);
        assert_eq!(open(&mut b, &a, &old[0], t + secs(9.9)), heard(&a, b"gen 1"));
        let after = t + secs(10.1);
        assert_eq!(open(&mut b, &a, &old[1], after), Err(OpenError::NoKey));
        assert!(!b.ring.has_key_for("a"));
        assert!(open(&mut b, &a, &forge(&c_key, &a, epoch(1, 0), 1000, b"fake"), after).is_err());
        assert!(open(&mut b, &a, &forge(&ratchet(&c_key), &a, epoch(1, 1), 0, b"fake"), after).is_err());
        // The rotation arrives late: accepted normally, a is heard again.
        deliver(&withheld, &a, &mut b, after);
        assert!(b.ring.has_key_for("a"));
        let f = seal(&mut a, b"gen 2", after);
        assert_eq!(inner(&f).epoch, epoch(2, 0));
        assert_eq!(open(&mut b, &a, &f, after), heard(&a, b"gen 2"));
    }

    #[test]
    fn expect_rotation_does_not_disturb_a_rotation_that_arrives_after_it() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        let old: Vec<Vec<u8>> = (0..2).map(|_| seal(&mut a, b"gen 1", t)).collect();
        b.ring.expect_rotation(t);
        // a's rotation arrives 2 s later: gen 1 now dies on the earlier 5 s clock.
        let at = t + secs(2.0);
        let msgs = a.ring.rotate_fresh(&a.id, at);
        deliver(&msgs, &a, &mut b, at);
        assert_eq!(open(&mut b, &a, &old[0], at + secs(4.9)), heard(&a, b"gen 1"));
        assert_eq!(open(&mut b, &a, &old[1], at + secs(5.0)), Err(OpenError::NoKey));
        // The new generation outlives the leave deadline.
        let late = t + secs(30.0);
        let f = seal(&mut a, b"gen 2", late);
        assert_eq!(inner(&f).epoch, epoch(2, 0));
        assert_eq!(open(&mut b, &a, &f, late), heard(&a, b"gen 2"));
        assert!(b.ring.has_key_for("a"));
        // A second call only ever moves a deadline earlier.
        b.ring.expect_rotation(late);
        b.ring.expect_rotation(late + secs(3.0));
        assert_eq!(b.ring.peers["a"].chain.retire_at(2), Some(late + LEAVE_RETIRE));
    }

    #[test]
    fn expect_rotation_retires_a_generation_accepted_before_the_leave() {
        // b cannot tell a rotation that answers this leave from one the
        // leaving member also received, so it retires that one too.
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        for _ in 0..2 {
            let msgs = a.ring.rotate_fresh(&a.id, t);
            deliver(&msgs, &a, &mut b, t);
        }
        let f = seal(&mut a, b"gen 2", t + ROTATE_SEND_DELAY);
        b.ring.expect_rotation(t);
        assert_eq!(open(&mut b, &a, &f, t + secs(10.1)), Err(OpenError::NoKey));
        assert!(!b.ring.has_key_for("a"));
    }

    #[test]
    fn expect_rotation_is_a_no_op_in_standard_mode() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        // b still holds a's E2E keys (in their grace) after switching off.
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        for m in [&mut a, &mut b] {
            m.ring.set_mode(false, t);
            m.ring.set_secret(epoch(1, 0), [7; 32], t).unwrap();
        }
        assert!(!b.ring.peers["a"].chain.keys.is_empty());
        b.ring.expect_rotation(t);
        assert!(b.ring.peers["a"].chain.retire.is_empty());
        let f = seal(&mut a, b"x", t + secs(60.0));
        assert_eq!(open(&mut b, &a, &f, t + secs(60.0)), heard(&a, b"x"));
        assert!(b.ring.has_key_for("a"));
    }

    #[test]
    fn expect_rotation_leaves_our_own_send_keys_alone() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        a.ring.rotate_fresh(&a.id, t);
        a.ring.expect_rotation(t);
        assert_eq!(inner(&seal(&mut a, b"x", t + secs(60.0))).epoch, epoch(1, 0));
    }

    fn lone_peer() -> PeerState {
        PeerState::new(Peer { user_id: "p".into(), index: 1, sid: [1; 8], sign_pub: [0; 32], kem_pub: Vec::new() }, true, None)
    }

    fn recv_key(ep: u32) -> RecvKey {
        RecvKey { epoch: ep, key: Zeroizing::new([3; 32]), window: Window::default(), expires: None }
    }

    #[test]
    fn storing_into_a_retiring_generation_expires_with_it() {
        let t = Instant::now();
        let mut wake = None;
        let mut ps = lone_peer();
        ps.chain.retire_gen(1, t + secs(7.0), &mut wake);
        ps.chain.store(recv_key(epoch(1, 3)), t, &mut wake);
        ps.chain.store(recv_key(epoch(2, 0)), t, &mut wake);
        assert_eq!(ps.chain.keys[0].expires, Some(t + secs(7.0)));
        assert_eq!(ps.chain.keys[1].expires, None);
        assert_eq!(wake, Some(t + secs(7.0)));
    }

    #[test]
    fn pruning_past_a_deadline_moves_the_floor_over_the_whole_generation() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let ps = b.ring.peers.get_mut("a").unwrap();
        // Keys of the generation carry no expiry of their own.
        ps.chain.keys.push(recv_key(epoch(1, 0)));
        ps.chain.keys.push(recv_key(epoch(1, 9)));
        ps.chain.keys.push(recv_key(epoch(2, 0)));
        ps.chain.retire.push((1, t + secs(1.0)));
        b.ring.wake = Some(t + secs(1.0));
        b.ring.prune(t + secs(1.0));
        let ps = &b.ring.peers["a"];
        assert_eq!(ps.chain.floor, Some(epoch(1, u16::MAX)));
        assert_eq!(ps.chain.keys.iter().map(|k| k.epoch).collect::<Vec<_>>(), [epoch(2, 0)]);
        assert!(ps.chain.retire.is_empty());
    }

    /// Feeds the messages addressed to `to` into its ring; returns each verdict.
    fn deliver_each(msgs: &[VoiceKeyOut], from: &M, to: &mut M, now: Instant) -> Vec<(u32, Result<(), ()>)> {
        let mine: Vec<Msg> = msgs.iter().filter(|m| m.to == to.name).map(decode).collect();
        mine.iter().map(|m| (m.epoch, on(to, from, m, now))).collect()
    }

    #[test]
    fn a_request_after_a_fake_leave_heals_the_listener() {
        let t = Instant::now();
        let (mut a, mut b, mut d) = (ring("a", true), ring("b", true), ring("d", true));
        link(&mut a, &mut b);
        link(&mut a, &mut d);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        deliver(&msgs, &a, &mut d, t);
        // The server tells only b that somebody left.
        b.ring.expect_rotation(t);
        let at = t + secs(10.1);
        let f = seal(&mut a, b"gen 1", at);
        assert_eq!(open(&mut b, &a, &f, at), Err(OpenError::NoKey));
        assert_eq!(open(&mut d, &a, &f, at), heard(&a, b"gen 1"));
        let answer = a.ring.answer_request(&a.id, "b", at);
        // b's floor rejects the current generation; the new one gets through.
        assert_eq!(deliver_each(&answer, &a, &mut b, at), [(epoch(1, 0), Err(())), (epoch(2, 0), Ok(()))]);
        deliver(&answer, &a, &mut d, at);
        let later = at + ROTATE_SEND_DELAY;
        let g = seal(&mut a, b"gen 2", later);
        assert_eq!(inner(&g).epoch, epoch(2, 0));
        assert_eq!(open(&mut b, &a, &g, later), heard(&a, b"gen 2"));
        assert_eq!(open(&mut d, &a, &g, later), heard(&a, b"gen 2"));
    }

    #[test]
    fn a_rotation_that_overtook_the_leave_notice_heals_the_same_way() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        link(&mut a, &mut c);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        deliver(&msgs, &a, &mut c, t);
        a.ring.remove_peer("c");
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        // b processes the leave only after a's answering rotation arrived.
        b.ring.expect_rotation(t + ms(100));
        let at = t + secs(10.2);
        let f = seal(&mut a, b"gen 2", at);
        assert_eq!(inner(&f).epoch, epoch(2, 0));
        assert_eq!(open(&mut b, &a, &f, at), Err(OpenError::NoKey));
        let answer = a.ring.answer_request(&a.id, "b", at);
        assert_eq!(deliver_each(&answer, &a, &mut b, at), [(epoch(2, 0), Err(())), (epoch(3, 0), Ok(()))]);
        let later = at + ROTATE_SEND_DELAY;
        let g = seal(&mut a, b"gen 3", later);
        assert_eq!(open(&mut b, &a, &g, later), heard(&a, b"gen 3"));
    }

    #[test]
    fn request_rotations_are_throttled() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        link(&mut a, &mut c);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        deliver(&msgs, &a, &mut c, t);
        let first = a.ring.answer_request(&a.id, "b", t);
        assert_eq!(a.ring.gen, 2);
        assert!(first.iter().any(|m| m.to == "c"));
        assert_eq!(first.iter().filter(|m| m.to == "b").map(|m| m.epoch).collect::<Vec<_>>(), [epoch(1, 0), epoch(2, 0)]);
        // After the switch (nothing pending any more), within 10 s: no new rotation.
        for at in [t + secs(1.0), t + secs(9.9)] {
            let r = a.ring.answer_request(&a.id, "b", at);
            assert_eq!(a.ring.gen, 2);
            assert!(a.ring.pending.is_none());
            assert!(!r.is_empty() && r.iter().all(|m| m.to == "b"));
            assert!(r.iter().all(|m| m.kem.is_some()));
        }
        a.ring.answer_request(&a.id, "b", t + secs(10.0));
        assert_eq!(a.ring.gen, 3, "the throttle opens again after 10 s");
    }

    #[test]
    fn a_request_while_a_rotation_is_pending_starts_no_second_one() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id, t);
        deliver(&msgs, &a, &mut b, t);
        a.ring.rotate_fresh(&a.id, t);
        let r = a.ring.answer_request(&a.id, "b", t + ms(100));
        assert_eq!(a.ring.gen, 2);
        assert_eq!(r.iter().map(|m| (m.to.as_str(), m.epoch)).collect::<Vec<_>>(), [("b", epoch(1, 0)), ("b", epoch(2, 0))]);
        assert!(r[0].kem.is_some());
    }

    #[test]
    fn answer_request_is_empty_in_standard_mode() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        link(&mut a, &mut b);
        a.ring.set_secret(epoch(1, 0), [7; 32], t).unwrap();
        assert!(a.ring.answer_request(&a.id, "b", t).is_empty());
        let mut e = ring("e", true);
        assert!(e.ring.answer_request(&e.id, "b", t).is_empty(), "no send key, unknown peer");
    }

    // ------------------------------------------------------------ whispers

    use WhisperKind::{Announce, Command, Direct};

    fn link_remote(a: &mut M, b: &mut M) {
        a.ring.add_remote(peer(b));
        b.ring.add_remote(peer(a));
    }

    fn to_slot(to: &mut M, from: &M, slot: u8, m: &Msg, now: Instant) -> Result<(), ()> {
        to.ring.on_key_from(from.name, slot, m.epoch, m.kem.as_deref(), &m.wrapped, &m.sig, now)
    }

    /// Feeds the whisper key messages addressed to `to`, each into the slot
    /// it names; every one must be accepted. Returns how many there were.
    fn wdeliver(msgs: &[VoiceKeyOut], from: &M, to: &mut M, now: Instant) -> usize {
        let mine: Vec<&VoiceKeyOut> = msgs.iter().filter(|m| m.to == to.name).collect();
        assert!(!mine.is_empty(), "no message for {}", to.name);
        for m in &mine {
            assert_eq!(to_slot(to, from, m.slot, &decode(m), now), Ok(()), "slot {} {} -> {} rejected", m.slot, from.name, to.name);
        }
        mine.len()
    }

    fn wseal(m: &mut M, slot: u8, opus: &[u8], now: Instant) -> Vec<u8> {
        let mut out = Vec::new();
        m.ring.seal_to(slot, opus, &mut out, now).expect("a key for the slot");
        out
    }

    fn wopen(to: &mut M, from: &M, slot: u8, frame: &[u8], now: Instant) -> Result<(Id, Vec<u8>), OpenError> {
        to.ring.open_from(from.index, slot, &inner(frame), now)
    }

    fn silent(m: &mut M, slot: u8, now: Instant) -> bool {
        let mut out = Vec::new();
        m.ring.seal_to(slot, b"x", &mut out, now).is_none() && out.is_empty()
    }

    fn to(user: &str, kind: WhisperKind) -> (Id, WhisperKind) {
        (user.to_string(), kind)
    }

    /// `a` whispers to `b` on `slot`: both know each other as remotes, the
    /// source is announced and the keys delivered.
    fn whisper_pair(a: &mut M, b: &mut M, slot: u8, kind: WhisperKind, now: Instant) {
        link_remote(a, b);
        b.ring.source_set(a.name, slot, kind);
        let msgs = a.ring.target_set(&a.id, slot, &[to(b.name, kind)], now);
        wdeliver(&msgs, a, b, now);
    }

    #[test]
    fn whisper_round_trip_between_two_rings() {
        let t = Instant::now();
        // Both sit in standard channels: a whisper does not care.
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        link_remote(&mut a, &mut b);
        b.ring.source_set("a", 1, Direct);
        let msgs = a.ring.target_set(&a.id, 1, &[to("b", Direct), to("a", Direct), to("ghost", Direct)], t);
        assert_eq!(msgs.len(), 1, "not to myself, not to an unknown session");
        assert_eq!((msgs[0].to.as_str(), msgs[0].slot), ("b", 1));
        assert!(msgs[0].kem.is_some(), "the first message brings the key exchange");
        assert_eq!(a.ring.target_recipients(1), vec![to("b", Direct)]);
        wdeliver(&msgs, &a, &mut b, t);
        let frame = wseal(&mut a, 1, b"hallo", t);
        assert!(inner(&frame).e2e, "a whisper frame is always end-to-end");
        assert_eq!(wopen(&mut b, &a, 1, &frame, t), heard(&a, b"hallo"));
        assert_eq!(wopen(&mut b, &a, 1, &frame, t), Err(OpenError::Replay));
        // One direction only: the listener has no target of its own.
        assert!(silent(&mut b, 1, t));
        // Nothing of this is a channel key.
        assert!(cannot_seal(&mut a, t));
        assert_eq!(open(&mut b, &a, &frame, t), Err(OpenError::Bad), "a remote has no say in my channel");
        // No target, no recipient, a slot that does not exist: silent, never the channel.
        assert!(silent(&mut a, 2, t) && silent(&mut a, 10, t));
        a.ring.target_peer_gone(1, "b");
        assert!(silent(&mut a, 1, t), "a target without recipients sends nothing");
        a.ring.target_clear(1);
        assert!(silent(&mut a, 1, t) && a.ring.target_recipients(1).is_empty());
    }

    #[test]
    fn a_key_for_slot_a_does_not_open_slot_b() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        whisper_pair(&mut a, &mut b, 1, Direct, t);
        b.ring.source_set("a", 2, Direct);
        let two = a.ring.target_set(&a.id, 2, &[to("b", Direct)], t);
        // Slot 2's key message presented as slot 1, and slot 1's frame as slot 2.
        let one = wseal(&mut a, 1, b"eins", t);
        assert_eq!(wopen(&mut b, &a, 2, &one, t), Err(OpenError::NoKey), "slot 2 has no key yet");
        assert_eq!(to_slot(&mut b, &a, 1, &decode(&two[0]), t), Err(()), "signed for slot 2");
        wdeliver(&two, &a, &mut b, t);
        // Both slots are at the same epoch now, each with its own key.
        let two_frame = wseal(&mut a, 2, b"zwei", t);
        assert_eq!(inner(&one).epoch, inner(&two_frame).epoch);
        assert_eq!(wopen(&mut b, &a, 2, &one, t), Err(OpenError::Bad));
        assert_eq!(wopen(&mut b, &a, 1, &two_frame, t), Err(OpenError::Bad));
        assert_eq!(wopen(&mut b, &a, 1, &one, t), heard(&a, b"eins"));
        assert_eq!(wopen(&mut b, &a, 2, &two_frame, t), heard(&a, b"zwei"));
    }

    #[test]
    fn the_channel_key_never_opens_a_whisper_and_back() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let chan = a.ring.rotate_fresh(&a.id, t);
        deliver(&chan, &a, &mut b, t);
        b.ring.source_set("a", 1, Announce);
        let whisper = a.ring.target_set(&a.id, 1, &[to("b", Announce)], t);
        // Key messages do not cross between the channel and a slot.
        assert_eq!(on(&mut b, &a, &decode(&whisper[0]), t), Err(()), "a whisper key is no channel key");
        assert_eq!(to_slot(&mut b, &a, 1, &decode(&chan[0]), t), Err(()), "a channel key is no whisper key");
        wdeliver(&whisper, &a, &mut b, t);
        // Frames neither.
        let chan_frame = seal(&mut a, b"kanal", t);
        let whisper_frame = wseal(&mut a, 1, b"leise", t);
        assert_eq!(wopen(&mut b, &a, 1, &chan_frame, t), Err(OpenError::Bad));
        assert_eq!(open(&mut b, &a, &whisper_frame, t), Err(OpenError::Bad));
        // A whisper-shaped frame sealed with the channel key does not open.
        let chan_key = Zeroizing::new(*a.ring.send.as_ref().unwrap().key);
        let ep = inner(&whisper_frame).epoch;
        let aad = whisper_frame_aad("a", &a.sid, 1, ep);
        let sealed = seal_with(&chan_key, 7, &aad, b"faelschung").unwrap();
        let mut forged = Vec::new();
        encode_inner(&Inner { e2e: true, epoch: ep, counter: 7, sealed: &sealed }, &mut forged);
        assert_eq!(wopen(&mut b, &a, 1, &forged, t), Err(OpenError::Bad));
        // And a channel-shaped frame sealed with the whisper key does not either.
        let whisper_key = Zeroizing::new(*a.ring.targets[0].as_ref().unwrap().send.as_ref().unwrap().key);
        let forged = forge(&whisper_key, &a, inner(&chan_frame).epoch, 9, b"faelschung");
        assert_eq!(open(&mut b, &a, &forged, t), Err(OpenError::Bad));
        // The genuine ones still open.
        assert_eq!(open(&mut b, &a, &chan_frame, t), heard(&a, b"kanal"));
        assert_eq!(wopen(&mut b, &a, 1, &whisper_frame, t), heard(&a, b"leise"));
    }

    #[test]
    fn whisper_frame_without_the_e2e_flag_is_refused() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        whisper_pair(&mut a, &mut b, 3, Direct, t);
        let frame = wseal(&mut a, 3, b"hallo", t);
        let i = inner(&frame);
        let mut cleared = Vec::new();
        encode_inner(&Inner { e2e: false, epoch: i.epoch, counter: i.counter, sealed: i.sealed }, &mut cleared);
        assert_eq!(wopen(&mut b, &a, 3, &cleared, t), Err(OpenError::Bad));
        // Refused before any key was tried: the genuine frame is not a replay.
        assert_eq!(wopen(&mut b, &a, 3, &frame, t), heard(&a, b"hallo"));
    }

    #[test]
    fn a_forged_key_message_is_rejected() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        let mallory = Identity::generate();
        link_remote(&mut a, &mut b);
        b.ring.source_set("a", 1, Direct);
        b.ring.source_set("a", 2, Direct);
        let good = decode(&a.ring.target_set(&a.id, 1, &[to("b", Direct)], t)[0]);
        // The same fields, signed by somebody else.
        let payload = whisper_key_sig_payload(1, Direct, &a.sid, &b.sid, good.epoch, good.kem.as_deref(), &good.wrapped).unwrap();
        let resigned = Msg { sig: mallory.sign(&payload).to_vec(), ..good.clone() };
        assert_eq!(to_slot(&mut b, &a, 1, &resigned, t), Err(()));
        // The genuine message replayed onto another slot of the same sender.
        assert_eq!(to_slot(&mut b, &a, 2, &good, t), Err(()));
        // A changed wrapped key, epoch or ciphertext breaks the signature.
        let mut bent = good.clone();
        bent.wrapped[0] ^= 1;
        assert_eq!(to_slot(&mut b, &a, 1, &bent, t), Err(()));
        assert_eq!(to_slot(&mut b, &a, 1, &Msg { epoch: good.epoch + 1, ..good.clone() }, t), Err(()));
        assert_eq!(to_slot(&mut b, &a, 1, &Msg { kem: None, ..good.clone() }, t), Err(()));
        // Somebody else's name on it.
        let mut c = ring("c", false);
        link_remote(&mut c, &mut b);
        b.ring.source_set("c", 1, Direct);
        assert_eq!(to_slot(&mut b, &c, 1, &good, t), Err(()));
        // Nothing of all that left a key behind; the genuine one is taken.
        let frame = wseal(&mut a, 1, b"echt", t);
        assert_eq!(wopen(&mut b, &a, 1, &frame, t), Err(OpenError::NoKey));
        assert_eq!(to_slot(&mut b, &a, 1, &good, t), Ok(()));
        assert_eq!(wopen(&mut b, &a, 1, &frame, t), heard(&a, b"echt"));
    }

    #[test]
    fn left_recipient_cannot_open_the_next_epoch() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", false), ring("b", false), ring("c", false));
        link_remote(&mut a, &mut b);
        link_remote(&mut a, &mut c);
        b.ring.source_set("a", 1, Announce);
        c.ring.source_set("a", 1, Announce);
        let msgs = a.ring.target_set(&a.id, 1, &[to("b", Announce), to("c", Announce)], t);
        wdeliver(&msgs, &a, &mut b, t);
        wdeliver(&msgs, &a, &mut c, t);
        let before = wseal(&mut a, 1, b"alle", t);
        assert_eq!(wopen(&mut b, &a, 1, &before, t), heard(&a, b"alle"));
        assert_eq!(wopen(&mut c, &a, 1, &before, t), heard(&a, b"alle"));
        // C leaves the target; A rotates.
        a.ring.target_peer_gone(1, "c");
        let rotated = a.ring.target_rotate(&a.id, 1, t);
        assert!(rotated.iter().all(|m| m.to == "b"), "nothing for the one who left");
        assert!(rotated[0].kem.is_none(), "the pair is known in this slot");
        wdeliver(&rotated, &a, &mut b, t);
        // Until the receivers have the message, A keeps the old key.
        let during = wseal(&mut a, 1, b"noch alt", t);
        assert_eq!(inner(&during).epoch, inner(&before).epoch);
        let later = t + ROTATE_SEND_DELAY + ms(1);
        let after = wseal(&mut a, 1, b"ohne c", later);
        assert!(gen_of(inner(&after).epoch) > gen_of(inner(&before).epoch));
        assert_eq!(wopen(&mut b, &a, 1, &after, later), heard(&a, b"ohne c"));
        assert_eq!(wopen(&mut c, &a, 1, &after, later), Err(OpenError::NoKey), "a new generation cannot be ratcheted to");
        // Not even with the key message B got: it is wrapped for B's pair.
        assert_eq!(to_slot(&mut c, &a, 1, &decode(&rotated[0]), later), Err(()));
        // Several leaves, one rotation each time it is asked for: epochs only go up.
        let again = a.ring.target_rotate(&a.id, 1, later);
        assert!(again[0].epoch > rotated[0].epoch);
    }

    #[test]
    fn a_whisper_newcomer_cannot_open_earlier_frames() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", false), ring("b", false), ring("c", false));
        whisper_pair(&mut a, &mut b, 1, Announce, t);
        let early = wseal(&mut a, 1, b"vorher", t);
        assert_eq!(wopen(&mut b, &a, 1, &early, t), heard(&a, b"vorher"));
        // C becomes a recipient of the used chain.
        link_remote(&mut a, &mut c);
        c.ring.source_set("a", 1, Announce);
        let msgs = a.ring.target_peer(&a.id, 1, "c", Announce, t);
        assert!(msgs.iter().all(|m| m.to == "c"), "the new key goes to the newcomer alone");
        assert!(msgs[0].epoch > inner(&early).epoch, "one step on");
        wdeliver(&msgs, &a, &mut c, t);
        assert_eq!(wopen(&mut c, &a, 1, &early, t), Err(OpenError::NoKey), "its key is one step past that frame");
        let late = wseal(&mut a, 1, b"nachher", t);
        assert_eq!(inner(&late).epoch, msgs[0].epoch);
        assert_eq!(wopen(&mut c, &a, 1, &late, t), heard(&a, b"nachher"));
        assert_eq!(wopen(&mut b, &a, 1, &late, t), heard(&a, b"nachher"), "the others follow by ratchet");
        assert_eq!(a.ring.target_recipients(1), vec![to("b", Announce), to("c", Announce)]);
        // A recipient that comes back with the same session gets a step too:
        // it closed its chain when it was told the source was gone.
        c.ring.source_gone("a", 1, t);
        a.ring.target_peer_gone(1, "c");
        assert_eq!({ let f = wseal(&mut a, 1, b"weg", t); wopen(&mut c, &a, 1, &f, t) }, Err(OpenError::Bad));
        c.ring.source_set("a", 1, Announce);
        let back = a.ring.target_peer(&a.id, 1, "c", Announce, t);
        wdeliver(&back, &a, &mut c, t);
        let frame = wseal(&mut a, 1, b"wieder da", t);
        assert_eq!(wopen(&mut c, &a, 1, &frame, t), heard(&a, b"wieder da"));
        assert_eq!(wopen(&mut c, &a, 1, &late, t), Err(OpenError::NoKey), "what it held before stays closed");
        // A new session of the user replaces the old recipient entry.
        let mut c2 = ring("c", false);
        a.ring.add_remote(peer(&c2));
        assert_eq!(a.ring.target_recipients(1), vec![to("b", Announce)], "the old session is no recipient");
        c2.ring.add_remote(peer(&a));
        c2.ring.source_set("a", 1, Announce);
        let msgs = a.ring.target_peer(&a.id, 1, "c", Announce, t);
        assert!(msgs[0].kem.is_some(), "a new session pair, a new key exchange");
        wdeliver(&msgs, &a, &mut c2, t);
        assert_eq!(wopen(&mut c2, &a, 1, &frame, t), Err(OpenError::NoKey));
    }

    #[test]
    fn blocked_direct_key_is_dropped_but_an_announcement_is_not() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        link_remote(&mut a, &mut b);
        b.ring.set_blocked("a", true);
        b.ring.source_set("a", 1, Direct);
        b.ring.source_set("a", 2, Announce);
        b.ring.source_set("a", 9, Command);
        let direct = a.ring.target_set(&a.id, 1, &[to("b", Direct)], t);
        let announce = a.ring.target_set(&a.id, 2, &[to("b", Announce)], t);
        let command = a.ring.target_set(&a.id, 9, &[to("b", Command)], t);
        assert_eq!(to_slot(&mut b, &a, 1, &decode(&direct[0]), t), Err(()), "a blocked member's direct key");
        wdeliver(&announce, &a, &mut b, t);
        wdeliver(&command, &a, &mut b, t);
        assert_eq!({ let f = wseal(&mut a, 1, b"direkt", t); wopen(&mut b, &a, 1, &f, t) }, Err(OpenError::Bad));
        assert_eq!({ let f = wseal(&mut a, 2, b"durchsage", t); wopen(&mut b, &a, 2, &f, t) }, heard(&a, b"durchsage"));
        assert_eq!({ let f = wseal(&mut a, 9, b"kreis", t); wopen(&mut b, &a, 9, &f, t) }, heard(&a, b"kreis"));
        // Allowed again: the key was never stored, an answer to a request brings it.
        b.ring.set_blocked("a", false);
        let frame = wseal(&mut a, 1, b"wieder", t);
        assert_eq!(wopen(&mut b, &a, 1, &frame, t), Err(OpenError::NoKey));
        wdeliver(&a.ring.target_key_for(&a.id, 1, "b", t), &a, &mut b, t);
        assert_eq!(wopen(&mut b, &a, 1, &frame, t), heard(&a, b"wieder"));
        // Blocking while a key is held erases it at once.
        b.ring.set_blocked("a", true);
        assert_eq!({ let f = wseal(&mut a, 1, b"nein", t); wopen(&mut b, &a, 1, &f, t) }, Err(OpenError::Bad));
        b.ring.set_blocked("a", false);
        assert_eq!({ let f = wseal(&mut a, 1, b"nein", t); wopen(&mut b, &a, 1, &f, t) }, Err(OpenError::NoKey), "the key is gone, not parked");
        assert_eq!({ let f = wseal(&mut a, 2, b"weiter", t); wopen(&mut b, &a, 2, &f, t) }, heard(&a, b"weiter"));
    }

    #[test]
    fn kind_mismatch_fails_the_signature() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        link_remote(&mut a, &mut b);
        // The server told B "announcement", A signs "direct".
        b.ring.source_set("a", 1, Announce);
        let msg = decode(&a.ring.target_set(&a.id, 1, &[to("b", Direct)], t)[0]);
        assert_eq!(to_slot(&mut b, &a, 1, &msg, t), Err(()));
        // Once both agree, the message is good.
        b.ring.source_set("a", 1, Direct);
        assert_eq!(to_slot(&mut b, &a, 1, &msg, t), Ok(()));
        let direct = wseal(&mut a, 1, b"direkt", t);
        assert_eq!(wopen(&mut b, &a, 1, &direct, t), heard(&a, b"direkt"));
        // The kind flips while keys are held: nothing signed for the old
        // kind opens anything, and its key message is not taken again.
        b.ring.source_set("a", 1, Announce);
        assert_eq!({ let f = wseal(&mut a, 1, b"alt", t); wopen(&mut b, &a, 1, &f, t) }, Err(OpenError::NoKey));
        assert_eq!(to_slot(&mut b, &a, 1, &msg, t), Err(()));
        // The sender hears of the new kind and re-keys the slot for it.
        let rekeyed = a.ring.target_peer(&a.id, 1, "b", Announce, t);
        assert!(gen_of(rekeyed[0].epoch) > gen_of(msg.epoch), "a fresh generation, signed for the new kind");
        wdeliver(&rekeyed, &a, &mut b, t);
        let later = t + ROTATE_SEND_DELAY + ms(1);
        assert_eq!({ let f = wseal(&mut a, 1, b"neu", later); wopen(&mut b, &a, 1, &f, later) }, heard(&a, b"neu"));
        assert_eq!(a.ring.target_recipients(1), vec![to("b", Announce)]);
        // Flipping back does not revive the first key message.
        b.ring.source_set("a", 1, Direct);
        assert_eq!(to_slot(&mut b, &a, 1, &msg, later), Err(()), "below the floor of the closed chain");
    }

    #[test]
    fn key_from_an_unannounced_source_is_dropped() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        link_remote(&mut a, &mut b);
        let msg = decode(&a.ring.target_set(&a.id, 1, &[to("b", Direct)], t)[0]);
        let frame = wseal(&mut a, 1, b"hallo", t);
        // The server never announced A as a source of slot 1.
        assert_eq!(to_slot(&mut b, &a, 1, &msg, t), Err(()));
        assert_eq!(wopen(&mut b, &a, 1, &frame, t), Err(OpenError::Bad));
        // Announced for another slot only.
        b.ring.source_set("a", 2, Direct);
        assert_eq!(to_slot(&mut b, &a, 1, &msg, t), Err(()));
        // A source nobody has a session of is ignored.
        b.ring.source_set("ghost", 1, Direct);
        assert_eq!(b.ring.on_key_from("ghost", 1, msg.epoch, msg.kem.as_deref(), &msg.wrapped, &msg.sig, t), Err(()));
        assert_eq!(b.ring.open_from(4242, 1, &inner(&frame), t), Err(OpenError::Bad));
        // Announced, taken, then gone: closed at once.
        b.ring.source_set("a", 1, Direct);
        assert_eq!(to_slot(&mut b, &a, 1, &msg, t), Ok(()));
        assert_eq!(wopen(&mut b, &a, 1, &frame, t), heard(&a, b"hallo"));
        b.ring.source_gone("a", 1, t);
        assert_eq!({ let f = wseal(&mut a, 1, b"zu", t); wopen(&mut b, &a, 1, &f, t) }, Err(OpenError::Bad));
        assert_eq!(to_slot(&mut b, &a, 1, &msg, t), Err(()));
        // Slots outside 1..=9 do not exist.
        assert_eq!(to_slot(&mut b, &a, 10, &msg, t), Err(()));
        b.ring.source_set("a", 10, Direct);
        assert_eq!(b.ring.open_from(a.index, 10, &inner(&frame), t), Err(OpenError::Bad));
        // The remote session ends: everything of it goes.
        b.ring.remove_remote(&a.sid);
        assert!(!b.ring.knows("a"));
        assert_eq!(wopen(&mut b, &a, 2, &frame, t), Err(OpenError::Bad));
    }

    #[test]
    fn wrap_keys_differ_per_slot_under_one_pair() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        link_remote(&mut a, &mut b);
        b.ring.source_set("a", 1, Direct);
        b.ring.source_set("a", 2, Direct);
        let one = decode(&a.ring.target_set(&a.id, 1, &[to("b", Direct)], t)[0]);
        let two = decode(&a.ring.target_set(&a.id, 2, &[to("b", Direct)], t)[0]);
        // One pair key, the same epoch (= the same nonce) in both slots.
        assert_eq!(one.epoch, two.epoch);
        assert_eq!(one.kem, two.kem);
        // Each wrapped key opens under its own slot's wrap key only.
        let pair = Zeroizing::new(**a.ring.peers["b"].send_pair.as_ref().unwrap());
        let aad = |slot: u8, m: &Msg| whisper_wrap_aad(slot, Direct, &a.sid, &b.sid, m.epoch, m.kem.as_deref()).unwrap();
        assert!(open_wrapped(&kem::wrap_key(&pair, 1), one.epoch, &aad(1, &one), &one.wrapped).is_some());
        assert!(open_wrapped(&kem::wrap_key(&pair, 2), two.epoch, &aad(2, &two), &two.wrapped).is_some());
        assert!(open_wrapped(&kem::wrap_key(&pair, 2), one.epoch, &aad(1, &one), &one.wrapped).is_none());
        assert!(open_wrapped(&kem::wrap_key(&pair, 0), one.epoch, &aad(1, &one), &one.wrapped).is_none());
        assert!(open_wrapped(&pair, one.epoch, &aad(1, &one), &one.wrapped).is_none(), "never the pair key itself");
        assert_eq!(to_slot(&mut b, &a, 1, &one, t), Ok(()));
        assert_eq!(to_slot(&mut b, &a, 2, &two, t), Ok(()));
    }

    #[test]
    fn kem_ciphertext_rides_in_each_slots_first_message() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        for slot in [1, 2, 9] {
            b.ring.source_set("a", slot, Direct);
        }
        let first = a.ring.target_set(&a.id, 1, &[to("b", Direct)], t);
        let ct = first[0].kem.clone().expect("the slot's first message");
        assert!(a.ring.target_rotate(&a.id, 1, t)[0].kem.is_none(), "later messages of the slot do not repeat it");
        // Another slot, and the channel: each brings the same ciphertext once.
        let second = a.ring.target_set(&a.id, 2, &[to("b", Direct)], t);
        assert_eq!(second[0].kem.as_ref(), Some(&ct));
        let chan = a.ring.rotate_fresh(&a.id, t);
        assert_eq!(chan[0].kem.as_ref(), Some(&ct));
        assert!(a.ring.rotate_fresh(&a.id, t)[0].kem.is_none());
        // So no slot depends on a message of another one: B never got slot
        // 1's or the channel's first message and still takes slot 2's.
        wdeliver(&second, &a, &mut b, t);
        assert_eq!({ let f = wseal(&mut a, 2, b"zwei", t); wopen(&mut b, &a, 2, &f, t) }, heard(&a, b"zwei"));
        // A slot whose first message was lost heals through a request.
        let lost = a.ring.target_set(&a.id, 9, &[to("b", Direct)], t);
        assert_eq!(lost[0].kem.as_ref(), Some(&ct));
        let rotated = a.ring.target_rotate(&a.id, 9, t);
        assert!(rotated[0].kem.is_none());
        let answer = a.ring.target_key_for(&a.id, 9, "b", t);
        assert!(answer.iter().all(|m| m.kem.as_ref() == Some(&ct)), "an answer always carries it");
        assert_eq!(answer.len(), 2, "current and pending key");
        wdeliver(&answer, &a, &mut b, t);
        assert_eq!({ let f = wseal(&mut a, 9, b"neun", t); wopen(&mut b, &a, 9, &f, t) }, heard(&a, b"neun"));
        // Nobody else gets an answer.
        assert!(a.ring.target_key_for(&a.id, 9, "c", t).is_empty());
        assert!(a.ring.target_key_for(&a.id, 3, "b", t).is_empty());
    }

    #[test]
    fn one_kem_step_per_session_pair() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", false));
        link(&mut a, &mut b);
        link_remote(&mut a, &mut c);
        ENCAPSULATIONS.with(|n| n.set(0));
        for slot in [1, 2, 9] {
            a.ring.target_set(&a.id, slot, &[to("b", Direct)], t);
            a.ring.target_rotate(&a.id, slot, t);
            a.ring.target_key_for(&a.id, slot, "b", t);
        }
        a.ring.rotate_fresh(&a.id, t);
        assert_eq!(ENCAPSULATIONS.with(|n| n.get()), 1, "one pair of sessions, one encapsulation");
        a.ring.target_set(&a.id, 3, &[to("b", Direct), to("c", Direct)], t);
        a.ring.target_peer(&a.id, 3, "c", Direct, t);
        assert_eq!(ENCAPSULATIONS.with(|n| n.get()), 2);
        // The receiver decapsulates once per ciphertext, too: a second
        // slot's first message with the same ciphertext is taken from the
        // pair it holds (shown by handing it a broken KEM half... the pair
        // is simply the same).
        b.ring.source_set("a", 4, Direct);
        b.ring.source_set("a", 5, Direct);
        let four = a.ring.target_set(&a.id, 4, &[to("b", Direct)], t);
        let five = a.ring.target_set(&a.id, 5, &[to("b", Direct)], t);
        wdeliver(&four, &a, &mut b, t);
        let held = Zeroizing::new(**b.ring.peers["a"].recv_pair.as_ref().unwrap());
        wdeliver(&five, &a, &mut b, t);
        assert_eq!(**b.ring.peers["a"].recv_pair.as_ref().unwrap(), *held);
        // A channel key answer still makes its own pair (part 2's rule),
        // and the whisper slots then carry that new ciphertext.
        let before = ENCAPSULATIONS.with(|n| n.get());
        let answer = a.ring.key_for(&a.id, "b", t);
        assert!(ENCAPSULATIONS.with(|n| n.get()) > before);
        let next = a.ring.target_rotate(&a.id, 4, t);
        assert_eq!(next[0].kem, answer.last().unwrap().kem, "the pair in use, once in this slot");
        wdeliver(&next, &a, &mut b, t);
    }

    #[test]
    fn re_setting_a_slot_starts_a_fresh_key() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        whisper_pair(&mut a, &mut b, 1, Direct, t);
        let old = wseal(&mut a, 1, b"alt", t);
        let old_key = Zeroizing::new(*a.ring.targets[0].as_ref().unwrap().send.as_ref().unwrap().key);
        let again = a.ring.target_set(&a.id, 1, &[to("b", Direct)], t);
        assert_eq!(epoch_parts(again[0].epoch), (2, 0), "the next generation");
        let new_key = Zeroizing::new(*a.ring.targets[0].as_ref().unwrap().send.as_ref().unwrap().key);
        assert_ne!(*old_key, *new_key);
        // The new key is used at once; the old one is gone on the sender.
        let new = wseal(&mut a, 1, b"neu", t);
        assert_eq!(inner(&new).epoch, again[0].epoch);
        assert_eq!(inner(&new).counter, 0);
        wdeliver(&again, &a, &mut b, t);
        assert_eq!(wopen(&mut b, &a, 1, &new, t), heard(&a, b"neu"));
        // The receiver lets the old generation go after its grace.
        assert_eq!(wopen(&mut b, &a, 1, &old, t), heard(&a, b"alt"));
        let late = t + GRACE + ms(1);
        let old_late = {
            let aad = whisper_frame_aad("a", &a.sid, 1, inner(&old).epoch);
            let sealed = seal_with(&old_key, 5, &aad, b"zu spaet").unwrap();
            let mut f = Vec::new();
            encode_inner(&Inner { e2e: true, epoch: inner(&old).epoch, counter: 5, sealed: &sealed }, &mut f);
            f
        };
        assert_eq!(wopen(&mut b, &a, 1, &old_late, late), Err(OpenError::NoKey));
        // Clearing and setting again never goes back to a used epoch.
        a.ring.target_clear(1);
        let third = a.ring.target_set(&a.id, 1, &[to("b", Direct)], late);
        assert_eq!(epoch_parts(third[0].epoch), (3, 0));
        // Without a generation left the slot stays silent.
        a.ring.target_gens[0] = u16::MAX;
        assert!(a.ring.target_set(&a.id, 1, &[to("b", Direct)], late).is_empty());
        assert!(silent(&mut a, 1, late));
        assert!(a.ring.target_rotate(&a.id, 1, late).is_empty());
        // Other slots are not affected.
        b.ring.source_set("a", 2, Direct);
        wdeliver(&a.ring.target_set(&a.id, 2, &[to("b", Direct)], late), &a, &mut b, late);
        assert_eq!({ let f = wseal(&mut a, 2, b"zwei", late); wopen(&mut b, &a, 2, &f, late) }, heard(&a, b"zwei"));
    }

    #[test]
    fn counters_never_repeat_per_slot() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", false), ring("b", false), ring("c", false));
        whisper_pair(&mut a, &mut b, 1, Direct, t);
        b.ring.source_set("a", 2, Direct);
        wdeliver(&a.ring.target_set(&a.id, 2, &[to("b", Direct)], t), &a, &mut b, t);
        let mut seen = std::collections::HashSet::new();
        let mut frame = |a: &mut M, slot: u8, now: Instant| {
            let f = wseal(a, slot, b"x", now);
            let i = inner(&f);
            assert!(seen.insert((slot, i.epoch, i.counter)), "slot {slot}: epoch {} counter {} twice", i.epoch, i.counter);
            (i.epoch, i.counter)
        };
        assert_eq!(frame(&mut a, 1, t).1, 0);
        assert_eq!(frame(&mut a, 1, t).1, 1);
        // Each slot counts for itself, under its own key.
        assert_eq!(frame(&mut a, 2, t).1, 0);
        assert_eq!(frame(&mut a, 1, t).1, 2);
        // A step for a newcomer and a rotation each start a new epoch at 0.
        link_remote(&mut a, &mut c);
        let first = frame(&mut a, 1, t).0;
        a.ring.target_peer(&a.id, 1, "c", Direct, t);
        let (stepped, n) = frame(&mut a, 1, t);
        assert!(stepped > first && n == 0);
        a.ring.target_rotate(&a.id, 1, t);
        let later = t + ROTATE_SEND_DELAY + ms(1);
        let (rotated, n) = frame(&mut a, 1, later);
        assert!(rotated > stepped && n == 0);
        // The counter space of an epoch is never wrapped.
        a.ring.targets[0].as_mut().unwrap().send.as_mut().unwrap().next = u64::from(u32::MAX);
        assert_eq!(frame(&mut a, 1, later).1, u32::MAX);
        assert!(silent(&mut a, 1, later), "used up: silent rather than a repeated counter");
        assert_eq!(frame(&mut a, 2, later).1, 1, "the other slot goes on");
        // The step space of a generation is not wrapped either: a newcomer
        // then gets a fresh generation with everyone.
        let mut d = ring("d", false);
        link_remote(&mut a, &mut d);
        {
            let s = a.ring.targets[1].as_mut().unwrap().send.as_mut().unwrap();
            s.epoch = epoch(epoch_parts(s.epoch).0, u16::MAX);
        }
        let msgs = a.ring.target_peer(&a.id, 2, "d", Direct, later);
        assert_eq!(epoch_parts(msgs[0].epoch).1, 0);
        assert!(msgs.iter().any(|m| m.to == "b") && msgs.iter().any(|m| m.to == "d"));
    }

    #[test]
    fn standard_secret_is_never_used_for_a_whisper() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        link(&mut a, &mut b);
        let secret = [5u8; 32];
        a.ring.set_secret(epoch(1, 0), secret, t).unwrap();
        b.ring.set_secret(epoch(1, 0), secret, t).unwrap();
        // The channel works with the server's secret.
        let chan = seal(&mut a, b"kanal", t);
        assert!(!inner(&chan).e2e);
        assert_eq!(open(&mut b, &a, &chan, t), heard(&a, b"kanal"));
        // With only the secret there is no whisper at all.
        assert!(silent(&mut a, 1, t));
        b.ring.source_set("a", 1, Direct);
        // A frame the server could make from its secret does not open as a
        // whisper, flagged either way, at the secret's epoch or the slot's.
        let server_key = std_key(&secret, epoch(1, 0), "a", &a.sid);
        for flag in [true, false] {
            for aad in [whisper_frame_aad("a", &a.sid, 1, epoch(1, 0)), frame_aad(CH, "a", &a.sid, flag, epoch(1, 0))] {
                let sealed = seal_with(&server_key, 3, &aad, b"vom server").unwrap();
                let mut f = Vec::new();
                encode_inner(&Inner { e2e: flag, epoch: epoch(1, 0), counter: 3, sealed: &sealed }, &mut f);
                assert!(wopen(&mut b, &a, 1, &f, t).is_err());
            }
        }
        // The real whisper uses a key the server never had.
        wdeliver(&a.ring.target_set(&a.id, 1, &[to("b", Direct)], t), &a, &mut b, t);
        let whisper = wseal(&mut a, 1, b"leise", t);
        assert!(inner(&whisper).e2e);
        assert!(open_with(&server_key, inner(&whisper).counter, &whisper_frame_aad("a", &a.sid, 1, inner(&whisper).epoch), inner(&whisper).sealed).is_none());
        assert_eq!(open(&mut b, &a, &whisper, t), Err(OpenError::NoKey), "not through the standard path");
        assert_eq!(wopen(&mut b, &a, 1, &whisper, t), heard(&a, b"leise"));
        // And the channel still sends with the secret, untouched.
        let chan = seal(&mut a, b"weiter", t);
        assert!(!inner(&chan).e2e);
        assert_eq!(open(&mut b, &a, &chan, t), heard(&a, b"weiter"));
    }

    #[test]
    fn a_remote_gets_no_channel_key_and_becomes_a_peer_with_its_pair() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        link_remote(&mut a, &mut c);
        // The channel key goes to the channel peer only.
        let chan = a.ring.rotate_fresh(&a.id, t);
        assert!(chan.iter().all(|m| m.to == "b"));
        assert!(a.ring.key_for(&a.id, "c", t).is_empty() && a.ring.answer_request(&a.id, "c", t).is_empty());
        assert!(a.ring.on_peer_joined(&a.id, "c", t).is_empty());
        // And a remote's channel key or frame is not taken.
        let theirs = c.ring.rotate_fresh(&c.id, t);
        assert!(theirs.is_empty(), "A is a remote for C as well");
        c.ring.add_peer(peer(&a));
        let theirs = c.ring.rotate_fresh(&c.id, t);
        assert_eq!(on(&mut a, &c, &decode(&theirs[0]), t), Err(()));
        // A whisper works between them.
        c.ring.source_set("a", 1, Direct);
        wdeliver(&a.ring.target_set(&a.id, 1, &[to("c", Direct)], t), &a, &mut c, t);
        let frame = wseal(&mut a, 1, b"x", t);
        let entry = inner(&frame).epoch;
        // The same session becomes a channel peer (seen from A): it keeps
        // the pair and gets the channel key from its entry on.
        seal(&mut a, b"vor c", t);
        ENCAPSULATIONS.with(|n| n.set(0));
        a.ring.add_peer(peer(&c));
        let joined = a.ring.on_peer_joined(&a.id, "c", t);
        assert_eq!(joined.len(), 1);
        assert_eq!(ENCAPSULATIONS.with(|n| n.get()), 0, "the pair of the whisper is reused");
        assert!(joined[0].kem.is_some(), "its ciphertext rides in the channel's first message");
        assert!(epoch_parts(joined[0].epoch).1 > 0, "stepped past the frames sealed before it came");
        assert_eq!(on(&mut c, &a, &decode(&joined[0]), t), Ok(()));
        assert_eq!(wopen(&mut c, &a, 1, &frame, t), heard(&a, b"x"));
        assert_eq!(a.ring.target_recipients(1), vec![to("c", Direct)], "still a recipient");
        let _ = entry;
    }
}
