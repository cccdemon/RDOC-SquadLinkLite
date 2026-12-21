//! Voice key ring for one channel session: seals our Opus frames, opens
//! everybody else's, and in the end-to-end mode creates, ratchets,
//! distributes and verifies the per-sender keys.
//!
//! Pure state machine: no IO, no clock (time is passed in), nothing spawned.
//!
//! Invariant: a sending key is used at most once with each counter. Every
//! sending key belongs to exactly one epoch of this session, epochs only
//! move forward, the counter restarts at 0 with each new key, and `seal`
//! refuses rather than wrap the 32-bit counter.

#![allow(clippy::result_unit_err)] // `Result<(), ()>` is the interface the callers were specified against.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hkdf::Hkdf;
use rand_core::{OsRng, RngCore};
use sha2::Sha256;
use singularity_protocol::voice::{
    encode_inner, epoch, epoch_parts, frame_aad, key_sig_payload, Inner, MAX_OPUS_BYTES, WRAPPED_KEY_LEN,
};
use singularity_protocol::{Id, VoiceKeyOut};
use zeroize::{Zeroize, Zeroizing};

use crate::identity::{self, Identity};
use crate::kem::{self, SessionKem};

const STD_INFO: &[u8] = b"subraum-singularity-voice-std-v1";
const RATCHET_INFO: &[u8] = b"subraum-singularity-voice-ratchet-v1";
/// How long an older epoch keeps opening frames once a newer one is in use.
const GRACE: Duration = Duration::from_secs(5);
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

/// Standard mode: `HKDF(salt = secret, ikm = user_id ‖ 0 ‖ sid, info)`.
fn std_key(secret: &[u8; 32], user_id: &str, sid: &[u8; 8]) -> Secret {
    let mut ikm = Vec::with_capacity(user_id.len() + 1 + sid.len());
    ikm.extend_from_slice(user_id.as_bytes());
    ikm.push(0);
    ikm.extend_from_slice(sid);
    hkdf32(Some(secret), &ikm, STD_INFO)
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

fn seal_with(key: &[u8; 32], n: u32, aad: &[u8], msg: &[u8]) -> Option<Vec<u8>> {
    ChaCha20Poly1305::new(Key::from_slice(key)).encrypt(Nonce::from_slice(&nonce(n)), Payload { msg, aad }).ok()
}

fn open_with(key: &[u8; 32], n: u32, aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    ChaCha20Poly1305::new(Key::from_slice(key)).decrypt(Nonce::from_slice(&nonce(n)), Payload { msg: sealed, aad }).ok()
}

/// AAD of a wrapped sender key: everything the key message's signature
/// covers except the ciphertext itself. The one place both sealing and
/// opening take it from. `None` for a `kem` of the wrong length.
fn wrap_aad(channel_id: &str, from_sid: &[u8; 8], to_sid: &[u8; 8], epoch: u32, kem: Option<&[u8]>) -> Option<Vec<u8>> {
    let mut v = key_sig_payload(channel_id, from_sid, to_sid, epoch, kem, &[0u8; WRAPPED_KEY_LEN])?;
    v.truncate(v.len() - WRAPPED_KEY_LEN);
    Some(v)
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

/// Our current sending key. `next` is the next counter; past `u32::MAX`
/// nothing is sealed any more.
struct SendKey {
    e2e: bool,
    epoch: u32,
    key: Secret,
    next: u64,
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
    /// A frame has opened under it: older epochs are now on the grace clock.
    used: bool,
    expires: Option<Instant>,
}

/// Everything we hold for one sender session. Replaced wholesale when the
/// user shows up with a new session.
struct PeerState {
    peer: Peer,
    /// Us → peer, from our encapsulation to the peer's session KEM key.
    send_pair: Option<Secret>,
    /// Peer → us, from the peer's encapsulation to our session KEM key.
    recv_pair: Option<Secret>,
    /// Highest epoch learned by key message (not by ratchet).
    max_msg_epoch: Option<u32>,
    keys: Vec<RecvKey>,
    /// Standard-mode replay windows per server epoch.
    std_windows: Vec<(u32, Window)>,
}

impl PeerState {
    fn new(peer: Peer) -> PeerState {
        PeerState { peer, send_pair: None, recv_pair: None, max_msg_epoch: None, keys: Vec::new(), std_windows: Vec::new() }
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
    /// Last end-to-end generation used; never restarts within the session.
    gen: u16,
    std: Vec<StdSecret>,
    /// Highest server epoch ever accepted, kept after the secret is gone.
    std_high: Option<u32>,
    peers: HashMap<Id, PeerState>,
    by_index: HashMap<u16, Id>,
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
            gen: 0,
            std: Vec::new(),
            std_high: None,
            peers: HashMap::new(),
            by_index: HashMap::new(),
        }
    }

    /// True in the end-to-end mode.
    pub fn mode(&self) -> bool {
        self.e2e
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
            s.expires.get_or_insert(now + GRACE);
        }
        self.send = Some(SendKey { e2e: false, epoch, key: std_key(&kept, &self.me, &self.my_sid), next: 0 });
        self.std.push(StdSecret { epoch, secret: kept, expires: None });
        self.std_high = Some(epoch);
        Ok(())
    }

    // --- membership ---

    /// Registers a peer under its speaker index. The same session again only
    /// updates the index; a new session of the same user drops everything
    /// held for the old one (keys, pair keys, replay windows, epochs).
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
        let same_session = self.peers.get(&p.user_id).is_some_and(|ps| {
            ps.peer.sid == p.sid && ps.peer.sign_pub == p.sign_pub && ps.peer.kem_pub == p.kem_pub
        });
        match self.peers.get_mut(&p.user_id) {
            Some(ps) if same_session => ps.peer.index = p.index,
            _ => {
                self.peers.insert(p.user_id.clone(), PeerState::new(p));
            }
        }
    }

    pub fn remove_peer(&mut self, user_id: &str) {
        if let Some(ps) = self.peers.remove(user_id) {
            if self.by_index.get(&ps.peer.index).is_some_and(|u| u == user_id) {
                self.by_index.remove(&ps.peer.index);
            }
        }
    }

    // --- E2E send side ---

    /// A peer joined: ratchet one step and hand the new key to the newcomer
    /// only (the others ratchet themselves). Nothing before our first key.
    pub fn on_peer_joined(&mut self, identity: &Identity, newcomer: &str) -> Vec<VoiceKeyOut> {
        if !self.e2e || !self.peers.contains_key(newcomer) {
            return Vec::new();
        }
        let Some(cur) = &self.send else {
            return Vec::new();
        };
        let (g, s) = epoch_parts(cur.epoch);
        if s == u16::MAX {
            return self.rotate_fresh(identity);
        }
        let next = SendKey { e2e: true, epoch: epoch(g, s + 1), key: ratchet(&cur.key), next: 0 };
        self.send = Some(next);
        self.key_for(identity, newcomer).into_iter().collect()
    }

    /// Somebody left or the mode switched to E2E: a fresh random key in the
    /// next generation, for everyone. Once the 16-bit generation is used up
    /// the ring stops sending rather than keep a key a departed member holds.
    pub fn rotate_fresh(&mut self, identity: &Identity) -> Vec<VoiceKeyOut> {
        if !self.e2e {
            return Vec::new();
        }
        let Some(g) = self.gen.checked_add(1) else {
            self.send = None;
            return Vec::new();
        };
        self.gen = g;
        self.send = Some(SendKey { e2e: true, epoch: epoch(g, 0), key: random_key(), next: 0 });
        let mut ids: Vec<Id> = self.peers.keys().cloned().collect();
        ids.sort();
        ids.iter().filter_map(|id| self.key_for(identity, id)).collect()
    }

    /// Our current key for one peer (also the answer to a key request).
    pub fn key_for(&mut self, identity: &Identity, peer: &str) -> Option<VoiceKeyOut> {
        if !self.e2e {
            return None;
        }
        let send = self.send.as_ref()?;
        let ps = self.peers.get_mut(peer)?;
        wrap_key(&self.channel_id, &self.my_sid, identity, send, ps)
    }

    /// Switches the mode. Either way our sending key is dropped; the other
    /// mode's receive keys keep opening frames for `GRACE`. Turning E2E on
    /// thus stops using the server secret at once.
    pub fn set_mode(&mut self, e2e: bool, now: Instant) {
        if e2e == self.e2e {
            return;
        }
        self.prune(now);
        self.e2e = e2e;
        self.send = None;
        let until = now + GRACE;
        if e2e {
            for s in &mut self.std {
                s.expires.get_or_insert(until);
            }
        } else {
            for k in self.peers.values_mut().flat_map(|ps| ps.keys.iter_mut()) {
                k.expires.get_or_insert(until);
            }
        }
    }

    // --- frames ---

    /// Seals one Opus frame and appends the encoded inner frame to `out`.
    /// `None` (and nothing appended) without a send key, for an oversized
    /// payload, or once the epoch's counter is used up.
    pub fn seal(&mut self, opus: &[u8], out: &mut Vec<u8>) -> Option<()> {
        if opus.len() > MAX_OPUS_BYTES {
            return None;
        }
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
        let ps = self.peers.get_mut(user).ok_or(OpenError::Bad)?;
        let aad = frame_aad(&self.channel_id, &ps.peer.user_id, &ps.peer.sid, inner.e2e, inner.epoch);
        let opus = if inner.e2e { open_e2e(ps, inner, &aad, now)? } else { open_std(&self.std, ps, inner, &aad)? };
        Ok((ps.peer.user_id.clone(), opus))
    }

    // --- key messages ---

    /// A relayed key message from `from`. Checked in this order: lengths and
    /// signature (over our session and the sender's), epoch strictly above
    /// every epoch this sender session sent us by message, then the wrapped
    /// key. Nothing is stored unless every check passes.
    pub fn on_key(&mut self, from: &str, epoch: u32, kem: Option<&[u8]>, wrapped: &[u8], sig: &[u8]) -> Result<(), ()> {
        let ps = self.peers.get_mut(from).ok_or(())?;
        let from_sid = ps.peer.sid;
        // `None` also for a kem or wrapped of the wrong length.
        let payload = key_sig_payload(&self.channel_id, &from_sid, &self.my_sid, epoch, kem, wrapped).ok_or(())?;
        if !identity::verify(&ps.peer.sign_pub, &payload, sig) {
            return Err(());
        }
        if ps.max_msg_epoch.is_some_and(|m| epoch <= m) {
            return Err(());
        }
        let fresh_pair = match kem {
            Some(ct) => {
                let shared = self.kem.decapsulate(ct).ok_or(())?;
                Some(kem::pair_key(&shared, &from_sid, &self.my_sid))
            }
            None => None,
        };
        let pair = fresh_pair.as_ref().or(ps.recv_pair.as_ref()).ok_or(())?;
        let aad = wrap_aad(&self.channel_id, &from_sid, &self.my_sid, epoch, kem).ok_or(())?;
        let plain = Zeroizing::new(open_with(pair, epoch, &aad, wrapped).ok_or(())?);
        if plain.len() != 32 {
            return Err(());
        }
        let mut key = Zeroizing::new([0u8; 32]);
        key.copy_from_slice(&plain);
        if fresh_pair.is_some() {
            ps.recv_pair = fresh_pair;
        }
        ps.max_msg_epoch = Some(epoch);
        match ps.keys.iter_mut().find(|k| k.epoch == epoch) {
            Some(k) => k.key = key,
            None => {
                ps.keys.push(RecvKey { epoch, key, window: Window::default(), used: false, expires: None });
                cap_keys(&mut ps.keys);
            }
        }
        Ok(())
    }

    /// Whether frames of this peer can be opened in the current mode.
    pub fn has_key_for(&self, user_id: &str) -> bool {
        let Some(ps) = self.peers.get(user_id) else {
            return false;
        };
        if self.e2e {
            ps.keys.iter().any(|k| k.expires.is_none())
        } else {
            self.std.iter().any(|s| s.expires.is_none())
        }
    }

    /// Erases every key whose grace ran out.
    fn prune(&mut self, now: Instant) {
        self.std.retain(|s| s.expires.is_none_or(|e| now < e));
        let live: Vec<u32> = self.std.iter().map(|s| s.epoch).collect();
        for ps in self.peers.values_mut() {
            ps.keys.retain(|k| k.expires.is_none_or(|e| now < e));
            ps.std_windows.retain(|(e, _)| live.contains(e));
        }
    }

    #[cfg(test)]
    fn set_send_counter(&mut self, next: u64) {
        if let Some(s) = self.send.as_mut() {
            s.next = next;
        }
    }
}

// ---------------------------------------------------------------------------
// Key messages
// ---------------------------------------------------------------------------

/// The key message carrying `send` to one peer. The first one to a peer
/// session encapsulates to its session KEM key and fixes the pair key; later
/// ones reuse it. Under one pair key an epoch only ever wraps the one key of
/// that epoch, so the epoch nonce never covers two plaintexts.
fn wrap_key(channel_id: &str, my_sid: &[u8; 8], identity: &Identity, send: &SendKey, ps: &mut PeerState) -> Option<VoiceKeyOut> {
    let (kem_ct, fresh_pair) = match ps.send_pair {
        Some(_) => (None, None),
        None => {
            let (ct, shared) = kem::encapsulate(&ps.peer.kem_pub)?;
            (Some(ct), Some(kem::pair_key(&shared, my_sid, &ps.peer.sid)))
        }
    };
    let pair = fresh_pair.as_ref().or(ps.send_pair.as_ref())?;
    let aad = wrap_aad(channel_id, my_sid, &ps.peer.sid, send.epoch, kem_ct.as_deref())?;
    let wrapped = seal_with(pair, send.epoch, &aad, send.key.as_slice())?;
    let payload = key_sig_payload(channel_id, my_sid, &ps.peer.sid, send.epoch, kem_ct.as_deref(), &wrapped)?;
    let sig = identity.sign(&payload);
    if fresh_pair.is_some() {
        ps.send_pair = fresh_pair;
    }
    Some(VoiceKeyOut {
        to: ps.peer.user_id.clone(),
        epoch: send.epoch,
        kem: kem_ct.map(|c| B64.encode(c)),
        wrapped: B64.encode(&wrapped),
        sig: B64.encode(sig),
    })
}

// ---------------------------------------------------------------------------
// Frames
// ---------------------------------------------------------------------------

fn open_e2e(ps: &mut PeerState, inner: &Inner, aad: &[u8], now: Instant) -> Result<Vec<u8>, OpenError> {
    let c = inner.counter;
    if let Some(k) = ps.keys.iter_mut().find(|k| k.epoch == inner.epoch) {
        if !k.window.fresh(c) {
            return Err(OpenError::Replay);
        }
        let opus = open_with(&k.key, c, aad, inner.sealed).ok_or(OpenError::Bad)?;
        k.window.set(c);
        if !std::mem::replace(&mut k.used, true) {
            start_grace(&mut ps.keys, inner.epoch, now);
        }
        return Ok(opus);
    }
    // Same generation, a later step: ratchet forward from the closest
    // earlier step. The result is kept only if the frame authenticates.
    let (g, s) = epoch_parts(inner.epoch);
    let base = ps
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
    ps.keys.push(RecvKey { epoch: inner.epoch, key, window, used: true, expires: None });
    start_grace(&mut ps.keys, inner.epoch, now);
    cap_keys(&mut ps.keys);
    Ok(opus)
}

fn open_std(secrets: &[StdSecret], ps: &mut PeerState, inner: &Inner, aad: &[u8]) -> Result<Vec<u8>, OpenError> {
    let secret = secrets.iter().find(|s| s.epoch == inner.epoch).ok_or(OpenError::NoKey)?;
    let c = inner.counter;
    let wi = ps.std_windows.iter().position(|(e, _)| *e == inner.epoch);
    if wi.is_some_and(|i| !ps.std_windows[i].1.fresh(c)) {
        return Err(OpenError::Replay);
    }
    let key = std_key(&secret.secret, &ps.peer.user_id, &ps.peer.sid);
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

/// A newer epoch is in use: older ones keep working for `GRACE`.
fn start_grace(keys: &mut [RecvKey], epoch: u32, now: Instant) {
    for k in keys.iter_mut().filter(|k| k.epoch < epoch) {
        k.expires.get_or_insert(now + GRACE);
    }
}

fn cap_keys(keys: &mut Vec<RecvKey>) {
    while keys.len() > MAX_KEYS_PER_PEER {
        let Some(i) = keys.iter().enumerate().min_by_key(|(_, k)| k.epoch).map(|(i, _)| i) else {
            return;
        };
        keys.swap_remove(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use singularity_protocol::voice::{parse_inner, KEM_CT_LEN};

    const CH: &str = "ch";

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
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

    fn on(to: &mut M, from: &M, m: &Msg) -> Result<(), ()> {
        to.ring.on_key(from.name, m.epoch, m.kem.as_deref(), &m.wrapped, &m.sig)
    }

    /// Feeds the messages addressed to `to` into its ring; each must be accepted.
    fn deliver(msgs: &[VoiceKeyOut], from: &M, to: &mut M) {
        let mine: Vec<Msg> = msgs.iter().filter(|m| m.to == to.name).map(decode).collect();
        assert!(!mine.is_empty(), "no message for {}", to.name);
        for m in &mine {
            assert_eq!(on(to, from, m), Ok(()), "message {} -> {} rejected", from.name, to.name);
        }
    }

    fn seal(m: &mut M, opus: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        m.ring.seal(opus, &mut out).expect("a send key");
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

    fn cannot_seal(m: &mut M) -> bool {
        let mut out = Vec::new();
        m.ring.seal(b"x", &mut out).is_none() && out.is_empty()
    }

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
        let f = seal(&mut a, b"hello");
        assert!(!inner(&f).e2e);
        assert_eq!(inner(&f).epoch, epoch(1, 0));
        // The server relabels a's frame as c's.
        assert_eq!(open(&mut b, &c, &f, t), Err(OpenError::Bad));
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"hello"));
        let g = seal(&mut c, b"c here");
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
        let (f_old, f_new) = (seal(&mut old, b"same"), seal(&mut new, b"same"));
        assert_eq!((inner(&f_old).counter, inner(&f_new).counter), (0, 0));
        assert_ne!(inner(&f_old).sealed, inner(&f_new).sealed);
        assert_eq!(open(&mut b, &new, &f_old, t), Err(OpenError::Bad));
        assert_eq!(open(&mut b, &new, &f_new, t), heard(&new, b"same"));
    }

    #[test]
    fn e2e_round_trip() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        assert!(cannot_seal(&mut a), "no frame before the first key");
        let msgs = a.ring.rotate_fresh(&a.id);
        let f = seal(&mut a, b"hi");
        assert!(inner(&f).e2e);
        assert_eq!(inner(&f).epoch, epoch(1, 0));
        assert!(!b.ring.has_key_for("a"));
        assert_eq!(open(&mut b, &a, &f, t), Err(OpenError::NoKey));
        deliver(&msgs, &a, &mut b);
        assert!(b.ring.has_key_for("a"));
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"hi"));
    }

    #[test]
    fn e2e_ring_refuses_a_server_secret() {
        let t = Instant::now();
        let mut a = ring("a", true);
        assert!(a.ring.set_secret(epoch(1, 0), [1; 32], t).is_err());
        assert!(cannot_seal(&mut a));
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
        let (f1, f2) = (seal(&mut a, b"1"), seal(&mut a, b"2"));
        b.ring.set_mode(true, t);
        assert!(b.ring.mode());
        assert!(cannot_seal(&mut b), "the server key is no longer used to send");
        assert!(b.ring.set_secret(epoch(2, 0), [8; 32], t).is_err());
        assert!(!b.ring.has_key_for("a"));
        assert_eq!(open(&mut b, &a, &f1, t + secs(4.9)), heard(&a, b"1"));
        assert_eq!(open(&mut b, &a, &f2, t + secs(5.0)), Err(OpenError::NoKey));
        b.ring.rotate_fresh(&b.id);
        assert!(inner(&seal(&mut b, b"x")).e2e);
    }

    #[test]
    fn a_newcomer_cannot_open_earlier_frames() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        let old = seal(&mut a, b"before");
        link(&mut a, &mut c);
        link(&mut b, &mut c);
        let msgs = a.ring.on_peer_joined(&a.id, "c");
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].to, "c");
        deliver(&msgs, &a, &mut c);
        assert_eq!(open(&mut c, &a, &old, t), Err(OpenError::NoKey));
        let new = seal(&mut a, b"after");
        assert_eq!(inner(&new).epoch, epoch(1, 1));
        assert_eq!(inner(&new).counter, 0);
        assert_eq!(open(&mut c, &a, &new, t), heard(&a, b"after"));
        assert_eq!(open(&mut b, &a, &new, t), heard(&a, b"after"), "b ratchets without a message");
        assert_eq!(open(&mut b, &a, &old, t), heard(&a, b"before"));
    }

    #[test]
    fn someone_who_left_cannot_open_the_next_epoch() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        link(&mut a, &mut c);
        link(&mut b, &mut c);
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        deliver(&msgs, &a, &mut c);
        let f0 = seal(&mut a, b"all");
        assert_eq!(open(&mut c, &a, &f0, t), heard(&a, b"all"));
        a.ring.remove_peer("c");
        b.ring.remove_peer("c");
        let msgs = a.ring.rotate_fresh(&a.id);
        assert_eq!(msgs.iter().map(|m| m.to.as_str()).collect::<Vec<_>>(), ["b"]);
        deliver(&msgs, &a, &mut b);
        let f1 = seal(&mut a, b"without c");
        assert_eq!(open(&mut b, &a, &f1, t), heard(&a, b"without c"));
        assert_eq!(open(&mut c, &a, &f1, t), Err(OpenError::NoKey));
        // Ratcheting its last key of a forward gets c nowhere either.
        let i = inner(&f1);
        let aad = frame_aad(CH, "a", &a.sid, true, i.epoch);
        let fresh = *a.ring.send.as_ref().unwrap().key;
        let last = c.ring.peers["a"].keys.iter().max_by_key(|k| k.epoch).unwrap();
        let mut k = Zeroizing::new(*last.key);
        for _ in 0..MAX_RATCHET {
            k = ratchet(&k);
            assert_ne!(*k, fresh);
            assert!(open_with(&k, i.counter, &aad, i.sealed).is_none());
        }
    }

    #[test]
    fn forged_key_message_is_rejected() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let server = Identity::generate();
        let m = decode(&a.ring.rotate_fresh(&a.id)[0]);
        // a's genuine message, re-signed by the server.
        let payload = key_sig_payload(CH, &a.sid, &b.sid, m.epoch, m.kem.as_deref(), &m.wrapped).unwrap();
        let resigned = Msg { sig: server.sign(&payload).to_vec(), ..m.clone() };
        assert_eq!(on(&mut b, &a, &resigned), Err(()));
        // The server's own key, correctly wrapped for b's session, claiming to be a's.
        let (ct, shared) = kem::encapsulate(&b.kem_pub).unwrap();
        let pair = kem::pair_key(&shared, &a.sid, &b.sid);
        let ep = epoch(9, 0);
        let aad = wrap_aad(CH, &a.sid, &b.sid, ep, Some(&ct)).unwrap();
        let wrapped = seal_with(&pair, ep, &aad, &[5u8; 32]).unwrap();
        let sig = server.sign(&key_sig_payload(CH, &a.sid, &b.sid, ep, Some(&ct), &wrapped).unwrap());
        assert_eq!(b.ring.on_key("a", ep, Some(&ct), &wrapped, &sig), Err(()));
        // Neither left a trace: the genuine message is still accepted.
        assert_eq!(on(&mut b, &a, &m), Ok(()));
        let f = seal(&mut a, b"real");
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"real"));
    }

    #[test]
    fn tampered_or_malformed_key_messages_are_rejected() {
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let m = decode(&a.ring.rotate_fresh(&a.id)[0]);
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
            assert_eq!(on(&mut b, &a, &x), Err(()));
        }
        // Signed by a, but the wrapped key does not decrypt.
        let mut w = m.wrapped.clone();
        w[0] ^= 1;
        let sig = a.id.sign(&key_sig_payload(CH, &a.sid, &b.sid, m.epoch, Some(&kem), &w).unwrap());
        assert_eq!(b.ring.on_key("a", m.epoch, Some(&kem), &w, &sig), Err(()));
        assert_eq!(b.ring.on_key("nobody", m.epoch, Some(&kem), &m.wrapped, &m.sig), Err(()));
        assert_eq!(on(&mut b, &a, &m), Ok(()));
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
        let m = decode(&a.ring.rotate_fresh(&a.id)[0]);
        assert_eq!(on(&mut b2, &a, &m), Err(()));
        assert_eq!(on(&mut b, &a, &m), Ok(()));
        let f = seal(&mut a, b"x");
        assert_eq!(open(&mut b2, &a, &f, t), Err(OpenError::NoKey));
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"x"));
    }

    /// a rotates three times. b takes the first (it carries the KEM), then
    /// the second — after the third if `late`. Returns b's verdict on the
    /// second.
    fn deliver_second(late: bool) -> (Result<(), ()>, M, M, Vec<Msg>) {
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let m: Vec<Msg> = (0..3).map(|_| decode(&a.ring.rotate_fresh(&a.id)[0])).collect();
        assert_eq!(m.iter().map(|m| m.epoch).collect::<Vec<_>>(), [epoch(1, 0), epoch(2, 0), epoch(3, 0)]);
        assert_eq!(on(&mut b, &a, &m[0]), Ok(()));
        if late {
            assert_eq!(on(&mut b, &a, &m[2]), Ok(()));
        }
        (on(&mut b, &a, &m[1]), a, b, m)
    }

    #[test]
    fn stale_epoch_is_rejected() {
        let t = Instant::now();
        assert_eq!(deliver_second(false).0, Ok(()));
        let (late, mut a, mut b, m) = deliver_second(true);
        assert_eq!(late, Err(()));
        assert_eq!(on(&mut b, &a, &m[2]), Err(()), "an equal epoch is stale too");
        let f = seal(&mut a, b"x");
        assert_eq!(inner(&f).epoch, epoch(3, 0));
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"x"));
    }

    #[test]
    fn a_fresh_generation_is_accepted_after_ratcheting_ahead() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        link(&mut a, &mut c);
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        for _ in 0..3 {
            a.ring.on_peer_joined(&a.id, "c");
        }
        let f = seal(&mut a, b"ratcheted");
        assert_eq!(inner(&f).epoch, epoch(1, 3));
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"ratcheted"));
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        let g = seal(&mut a, b"fresh");
        assert_eq!(inner(&g).epoch, epoch(2, 0));
        assert_eq!(open(&mut b, &a, &g, t), heard(&a, b"fresh"));
    }

    #[test]
    fn repeated_frame_is_dropped() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        let frames: Vec<Vec<u8>> = (0..300).map(|_| seal(&mut a, b"x")).collect();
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
        let f = seal(&mut s, b"y");
        assert_eq!(open(&mut r, &s, &f, t), heard(&s, b"y"));
        assert_eq!(open(&mut r, &s, &f, t), Err(OpenError::Replay));
    }

    #[test]
    fn counter_restarts_per_epoch_without_nonce_reuse() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let mut frames = Vec::new();
        for _ in 0..2 {
            let msgs = a.ring.rotate_fresh(&a.id);
            deliver(&msgs, &a, &mut b);
            frames.push((0..3).map(|_| seal(&mut a, b"z")).collect::<Vec<_>>());
        }
        for group in &frames {
            assert_eq!(group.iter().map(|f| inner(f).counter).collect::<Vec<_>>(), [0, 1, 2]);
            assert!(group.iter().all(|f| inner(f).epoch == inner(&group[0]).epoch));
        }
        assert_ne!(inner(&frames[0][0]).epoch, inner(&frames[1][0]).epoch);
        assert_ne!(inner(&frames[0][0]).sealed, inner(&frames[1][0]).sealed);
        for f in frames.iter().flatten() {
            assert_eq!(open(&mut b, &a, f, t), heard(&a, b"z"));
        }
    }

    #[test]
    fn counter_overflow_stops_sealing_until_the_next_key() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        a.ring.set_send_counter(u64::from(u32::MAX));
        let f = seal(&mut a, b"last");
        assert_eq!(inner(&f).counter, u32::MAX);
        assert!(cannot_seal(&mut a));
        assert!(cannot_seal(&mut a));
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"last"));
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        assert_eq!(inner(&seal(&mut a, b"x")).counter, 0);
    }

    #[test]
    fn oversized_opus_is_refused() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        let mut out = Vec::new();
        assert!(a.ring.seal(&[1u8; MAX_OPUS_BYTES + 1], &mut out).is_none());
        assert!(out.is_empty());
        let f = seal(&mut a, &[1u8; MAX_OPUS_BYTES]);
        assert_eq!(inner(&f).counter, 0, "the refused frame used no counter");
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, &[1u8; MAX_OPUS_BYTES]));
    }

    #[test]
    fn previous_epoch_works_for_five_seconds_only() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        let old: Vec<Vec<u8>> = (0..3).map(|_| seal(&mut a, b"old")).collect();
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        let new = seal(&mut a, b"new");
        // Until the new epoch is used, the old one is not on the clock.
        assert_eq!(open(&mut b, &a, &old[0], t + secs(100.0)), heard(&a, b"old"));
        assert_eq!(open(&mut b, &a, &new, t + secs(100.0)), heard(&a, b"new"));
        assert_eq!(open(&mut b, &a, &old[1], t + secs(104.9)), heard(&a, b"old"));
        assert_eq!(open(&mut b, &a, &old[2], t + secs(105.0)), Err(OpenError::NoKey));
    }

    #[test]
    fn ratchet_is_capped() {
        let t = Instant::now();
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        link(&mut a, &mut c);
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        for _ in 0..MAX_RATCHET {
            a.ring.on_peer_joined(&a.id, "c");
        }
        let f64 = seal(&mut a, b"64");
        a.ring.on_peer_joined(&a.id, "c");
        let f65 = seal(&mut a, b"65");
        assert_eq!(inner(&f65).epoch, epoch(1, 65));
        assert_eq!(open(&mut b, &a, &f65, t), Err(OpenError::NoKey));
        assert_eq!(open(&mut b, &a, &f64, t), heard(&a, b"64"));
        assert_eq!(open(&mut b, &a, &f65, t), heard(&a, b"65"));
    }

    #[test]
    fn first_message_carries_kem_later_ones_do_not() {
        let (mut a, mut b, mut c) = (ring("a", true), ring("b", true), ring("c", true));
        link(&mut a, &mut b);
        link(&mut a, &mut c);
        let m1 = a.ring.rotate_fresh(&a.id);
        assert_eq!(m1.len(), 2);
        assert!(m1.iter().all(|m| m.kem.is_some()));
        deliver(&m1, &a, &mut b);
        deliver(&m1, &a, &mut c);
        let m2 = a.ring.rotate_fresh(&a.id);
        assert!(m2.iter().all(|m| m.kem.is_none()));
        deliver(&m2, &a, &mut b);
        deliver(&m2, &a, &mut c);
        let j = a.ring.on_peer_joined(&a.id, "c");
        assert!(j[0].kem.is_none());
        deliver(&j, &a, &mut c);
        let r = a.ring.key_for(&a.id, "b").unwrap();
        assert!(r.kem.is_none());
        deliver(&[r], &a, &mut b);
        // b comes back with a new session: KEM again.
        let mut b2 = ring("b", true);
        link(&mut a, &mut b2);
        let r = a.ring.key_for(&a.id, "b").unwrap();
        assert!(r.kem.is_some());
        deliver(&[r], &a, &mut b2);
    }

    #[test]
    fn key_request_answer_matches_the_current_key() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        let _lost = a.ring.rotate_fresh(&a.id);
        let f = seal(&mut a, b"now");
        assert_eq!(open(&mut b, &a, &f, t), Err(OpenError::NoKey));
        let r = a.ring.key_for(&a.id, "b").unwrap();
        assert_eq!(r.epoch, inner(&f).epoch);
        deliver(&[r], &a, &mut b);
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"now"));
        assert!(a.ring.key_for(&a.id, "nobody").is_none());
        let mut s = ring("s", false);
        s.ring.add_peer(peer(&b));
        s.ring.set_secret(epoch(1, 0), [1; 32], t).unwrap();
        assert!(s.ring.key_for(&s.id, "b").is_none(), "standard mode sends no keys");
        assert!(s.ring.rotate_fresh(&s.id).is_empty());
        assert!(s.ring.on_peer_joined(&s.id, "b").is_empty());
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
        let old: Vec<Vec<u8>> = (0..3).map(|_| seal(&mut a, b"5")).collect();
        assert!(old.iter().all(|f| inner(f).epoch == epoch(5, 0)));
        assert_eq!(open(&mut b, &a, &old[0], t), heard(&a, b"5"), "the stale secret changed nothing");
        for m in [&mut a, &mut b] {
            m.ring.set_secret(epoch(6, 0), [3; 32], t).unwrap();
        }
        let g = seal(&mut a, b"6");
        assert_eq!((inner(&g).epoch, inner(&g).counter), (epoch(6, 0), 0));
        assert_eq!(open(&mut b, &a, &g, t), heard(&a, b"6"));
        assert_eq!(open(&mut b, &a, &old[1], t + secs(4.9)), heard(&a, b"5"));
        assert_eq!(open(&mut b, &a, &old[2], t + secs(5.0)), Err(OpenError::NoKey));
        // A dropped epoch never comes back.
        assert_eq!(b.ring.set_secret(epoch(5, 0), [1; 32], t + secs(6.0)), Ok(()));
        assert_eq!(open(&mut b, &a, &old[2], t + secs(6.0)), Err(OpenError::NoKey));
    }

    #[test]
    fn a_new_session_of_a_peer_drops_the_old_sessions_state() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", true), ring("b", true));
        link(&mut a, &mut b);
        let msgs = a.ring.rotate_fresh(&a.id);
        deliver(&msgs, &a, &mut b);
        let (f1, f2) = (seal(&mut a, b"1"), seal(&mut a, b"2"));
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
        let m = decode(&a.ring.rotate_fresh(&a.id)[0]);
        assert!(m.kem.is_none());
        assert_eq!(on(&mut b, &a, &m), Err(()), "bound to the old session");
        a2.ring.add_peer(peer(&b));
        let msgs = a2.ring.rotate_fresh(&a2.id);
        deliver(&msgs, &a2, &mut b);
        let g = seal(&mut a2, b"new session");
        assert_eq!(open(&mut b, &a2, &g, t), heard(&a2, b"new session"));
    }

    #[test]
    fn unknown_speaker_is_bad() {
        let t = Instant::now();
        let (mut a, mut b) = (ring("a", false), ring("b", false));
        for m in [&mut a, &mut b] {
            m.ring.set_secret(epoch(1, 0), [7; 32], t).unwrap();
        }
        let f = seal(&mut a, b"x");
        assert_eq!(open(&mut b, &a, &f, t), Err(OpenError::Bad));
        b.ring.add_peer(peer(&a));
        assert_eq!(open(&mut b, &a, &f, t), heard(&a, b"x"));
        b.ring.remove_peer("a");
        assert!(!b.ring.has_key_for("a"));
    }
}
