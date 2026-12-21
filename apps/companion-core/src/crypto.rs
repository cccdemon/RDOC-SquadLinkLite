//! Application-layer post-quantum crypto.
//!
//! A hybrid **ML-KEM-768 + X25519** handshake runs over the (already
//! DTLS-authenticated) P2P DataChannel; the derived symmetric keys AEAD-encrypt
//! chat and the group-audio room key **inside** DTLS. This defeats passive
//! "harvest now, decrypt later": an attacker must break *both* ML-KEM and the
//! DTLS transport. It does NOT replace DTLS (which still authenticates the
//! peer); it layers quantum-safe confidentiality on top.
//!
//! Glare: the lexicographically smaller `user_id` is the initiator (side A);
//! the pairwise `Session` keys are per-direction so A→B and B→A never share a
//! key or nonce.
//!
//! Two symmetric layers sit on top of the handshake:
//! - [`Session`] — the per-peer pairwise AEAD used for chat and to ship the
//!   room key confidentially.
//! - [`RoomAudio`] / [`RoomKey`] — a single room-wide key so an audio frame is
//!   sealed ONCE and fanned out to every peer (preserving encode-once). The
//!   authority (smallest `user_id`) mints it and distributes it over the
//!   pairwise sessions, rotating it when membership changes.

use anyhow::{anyhow, Result};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, KeyInit, Nonce};
use hkdf::Hkdf;
use ml_kem::kem::{Decapsulate, Encapsulate};
use ml_kem::{EncodedSizeUser, KemCore, MlKem768};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};
use x25519_dalek::{EphemeralSecret, PublicKey};
use std::collections::VecDeque;

type Ek = <MlKem768 as KemCore>::EncapsulationKey;
type Dk = <MlKem768 as KemCore>::DecapsulationKey;

const KDF_LABEL: &[u8] = b"rdoc-squadlink-pqc-v1";

/// Frame kind, folded into the AEAD AAD so a sealed audio frame can't be
/// replayed as chat (and vice-versa).
#[derive(Clone, Copy)]
pub enum Kind {
    Audio,
    Chat,
}
impl Kind {
    fn tag(self) -> u8 {
        match self {
            Kind::Audio => 1,
            Kind::Chat => 2,
        }
    }
}

/// Initiator (A) → responder (B): A's ML-KEM encapsulation key + X25519 pub key.
#[derive(Clone)]
pub struct Hello {
    pub kem_pk: Vec<u8>,
    pub x_pk: [u8; 32],
}
/// Responder (B) → initiator (A): B's X25519 pub key + the ML-KEM ciphertext.
#[derive(Clone)]
pub struct Reply {
    pub x_pk: [u8; 32],
    pub kem_ct: Vec<u8>,
}

fn x_pub_bytes(pk: &PublicKey) -> [u8; 32] {
    *pk.as_bytes()
}

/// HKDF-SHA256 → (key, 4-byte nonce prefix) for one direction, salted by the
/// transcript hash and separated by a per-direction `info` label.
fn kdf_dir(salt: &[u8], ikm: &[u8], info: &[u8]) -> (Key, [u8; 4]) {
    let hk = Hkdf::<Sha256>::new(Some(salt), ikm);
    let mut okm = [0u8; 36]; // 32-byte key + 4-byte nonce prefix
    hk.expand(info, &mut okm).expect("hkdf expand");
    let mut key = Key::default();
    key.copy_from_slice(&okm[..32]);
    let mut prefix = [0u8; 4];
    prefix.copy_from_slice(&okm[32..36]);
    (key, prefix)
}

/// Build the shared transcript both sides mix into the KDF salt.
fn transcript(a_id: &str, b_id: &str, h: &Hello, r: &Reply) -> [u8; 32] {
    let mut d = Sha256::new();
    d.update(KDF_LABEL);
    d.update((a_id.len() as u32).to_be_bytes());
    d.update(a_id.as_bytes());
    d.update((b_id.len() as u32).to_be_bytes());
    d.update(b_id.as_bytes());
    d.update(&h.kem_pk);
    d.update(h.x_pk);
    d.update(r.x_pk);
    d.update(&r.kem_ct);
    d.finalize().into()
}

/// Derive both sessions from the two shared secrets + transcript. Returns the
/// session for whichever side we are (`initiator`).
fn derive(
    initiator: bool,
    ss_x: [u8; 32],
    ss_kem: &[u8],
    a_id: &str,
    b_id: &str,
    h: &Hello,
    r: &Reply,
) -> Session {
    let salt = transcript(a_id, b_id, h, r);
    let mut ikm = Vec::with_capacity(32 + ss_kem.len());
    ikm.extend_from_slice(&ss_x);
    ikm.extend_from_slice(ss_kem);
    let (k_ab, p_ab) = kdf_dir(&salt, &ikm, b"A->B");
    let (k_ba, p_ba) = kdf_dir(&salt, &ikm, b"B->A");
    if initiator {
        Session::new(k_ab, p_ab, k_ba, p_ba, salt)
    } else {
        Session::new(k_ba, p_ba, k_ab, p_ab, salt)
    }
}

/// Initiator state held between `start()` and `finish()`.
pub struct Initiator {
    dk: Dk,
    x_secret: EphemeralSecret,
    a_id: String,
    b_id: String,
    hello: Hello,
}

impl Initiator {
    /// Begin a handshake; returns the `Hello` to send to the peer.
    pub fn start(a_id: &str, b_id: &str) -> (Initiator, Hello) {
        let (dk, ek) = MlKem768::generate(&mut OsRng);
        let x_secret = EphemeralSecret::random_from_rng(OsRng);
        let x_pk = x_pub_bytes(&PublicKey::from(&x_secret));
        let hello = Hello { kem_pk: ek.as_bytes().to_vec(), x_pk };
        (
            Initiator { dk, x_secret, a_id: a_id.into(), b_id: b_id.into(), hello: hello.clone() },
            hello,
        )
    }

    /// Finish with the peer's `Reply` → the encryption session.
    pub fn finish(self, reply: &Reply) -> Result<Session> {
        let ct = kem_ct_from_bytes(&reply.kem_ct)?;
        let ss_kem = self.dk.decapsulate(&ct).map_err(|_| anyhow!("ML-KEM decapsulate failed"))?;
        let their_x = x_pub_from_bytes(reply.x_pk);
        let ss_x = self.x_secret.diffie_hellman(&their_x).to_bytes();
        Ok(derive(true, ss_x, ss_kem.as_slice(), &self.a_id, &self.b_id, &self.hello, reply))
    }
}

/// Responder: consume the initiator's `Hello`, return the `Reply` + session.
pub fn respond(a_id: &str, b_id: &str, hello: &Hello) -> Result<(Reply, Session)> {
    let ek = ek_from_bytes(&hello.kem_pk)?;
    let (kem_ct, ss_kem) = ek.encapsulate(&mut OsRng).map_err(|_| anyhow!("ML-KEM encapsulate failed"))?;
    let x_secret = EphemeralSecret::random_from_rng(OsRng);
    let x_pk = x_pub_bytes(&PublicKey::from(&x_secret));
    let their_x = x_pub_from_bytes(hello.x_pk);
    let ss_x = x_secret.diffie_hellman(&their_x).to_bytes();
    let reply = Reply { x_pk, kem_ct: kem_ct.to_vec() };
    let sess = derive(false, ss_x, ss_kem.as_slice(), a_id, b_id, hello, &reply);
    Ok((reply, sess))
}

fn ek_from_bytes(b: &[u8]) -> Result<Ek> {
    let enc = ml_kem::Encoded::<Ek>::try_from(b).map_err(|_| anyhow!("bad ML-KEM enc key length"))?;
    Ok(Ek::from_bytes(&enc))
}
fn kem_ct_from_bytes(b: &[u8]) -> Result<ml_kem::Ciphertext<MlKem768>> {
    ml_kem::Ciphertext::<MlKem768>::try_from(b).map_err(|_| anyhow!("bad ML-KEM ciphertext length"))
}
fn x_pub_from_bytes(b: [u8; 32]) -> PublicKey {
    PublicKey::from(b)
}

/// A live AEAD session: per-direction ChaCha20-Poly1305 keys + nonce prefixes,
/// a send counter, and a receive anti-replay window.
pub struct Session {
    send: ChaCha20Poly1305,
    recv: ChaCha20Poly1305,
    send_prefix: [u8; 4],
    recv_prefix: [u8; 4],
    send_ctr: u64,
    recv_max: u64,
    recv_window: u64, // bitmap of the 64 counters below recv_max
    /// Transcript hash of the handshake; both sides hold the same value.
    fp: [u8; 32],
}

impl Session {
    fn new(send_key: Key, send_prefix: [u8; 4], recv_key: Key, recv_prefix: [u8; 4], fp: [u8; 32]) -> Self {
        Session {
            send: ChaCha20Poly1305::new(&send_key),
            recv: ChaCha20Poly1305::new(&recv_key),
            send_prefix,
            recv_prefix,
            send_ctr: 0,
            recv_max: 0,
            recv_window: 0,
            fp,
        }
    }

    /// Human-readable rendering of the handshake transcript hash (first 10
    /// bytes, five groups of four hex chars). Both peers compute the same
    /// value, so comparing it out of band detects a man in the middle.
    pub fn fingerprint(&self) -> String {
        let hex: String = self.fp[..10].iter().map(|b| format!("{b:02X}")).collect();
        hex.as_bytes()
            .chunks(4)
            .map(|c| std::str::from_utf8(c).unwrap())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn nonce(prefix: [u8; 4], ctr: u64) -> Nonce {
        let mut n = [0u8; 12];
        n[..4].copy_from_slice(&prefix);
        n[4..].copy_from_slice(&ctr.to_be_bytes());
        *Nonce::from_slice(&n)
    }

    /// Encrypt one frame. Output = 8-byte counter ‖ ciphertext+tag.
    pub fn seal(&mut self, kind: Kind, plaintext: &[u8]) -> Vec<u8> {
        let ctr = self.send_ctr;
        self.send_ctr = self.send_ctr.wrapping_add(1);
        let nonce = Self::nonce(self.send_prefix, ctr);
        let aad = [kind.tag()];
        let ct = self
            .send
            .encrypt(&nonce, Payload { msg: plaintext, aad: &aad })
            .expect("aead encrypt");
        let mut out = Vec::with_capacity(8 + ct.len());
        out.extend_from_slice(&ctr.to_be_bytes());
        out.extend_from_slice(&ct);
        out
    }

    /// Decrypt one frame. Returns None on auth failure or replay.
    pub fn open(&mut self, kind: Kind, wire: &[u8]) -> Option<Vec<u8>> {
        if wire.len() < 8 {
            return None;
        }
        let mut ctr_bytes = [0u8; 8];
        ctr_bytes.copy_from_slice(&wire[..8]);
        let ctr = u64::from_be_bytes(ctr_bytes);
        if !self.replay_ok(ctr) {
            return None;
        }
        let nonce = Self::nonce(self.recv_prefix, ctr);
        let aad = [kind.tag()];
        let pt = self.recv.decrypt(&nonce, Payload { msg: &wire[8..], aad: &aad }).ok()?;
        self.replay_mark(ctr);
        Some(pt)
    }

    /// True if `ctr` is fresh (not before the window, not already seen).
    fn replay_ok(&self, ctr: u64) -> bool {
        if ctr > self.recv_max {
            return true;
        }
        let diff = self.recv_max - ctr;
        if diff >= 64 {
            return false; // too old
        }
        (self.recv_window >> diff) & 1 == 0
    }
    fn replay_mark(&mut self, ctr: u64) {
        if ctr > self.recv_max {
            let shift = ctr - self.recv_max;
            self.recv_window = if shift >= 64 { 0 } else { self.recv_window << shift };
            self.recv_window |= 1;
            self.recv_max = ctr;
        } else {
            let diff = self.recv_max - ctr;
            if diff < 64 {
                self.recv_window |= 1 << diff;
            }
        }
    }
}

/// Per-peer handshake + session store, shared (behind an `Arc`) between the
/// mesh RX path (open) and the engine/broadcast path (seal). Glare: the
/// lexicographically smaller `user_id` is the initiator.
pub struct PeerCrypto {
    my_id: String,
    sessions: std::sync::Mutex<std::collections::HashMap<String, Session>>,
    pending: std::sync::Mutex<std::collections::HashMap<String, Initiator>>,
}

impl PeerCrypto {
    pub fn new(my_id: String) -> Self {
        PeerCrypto {
            my_id,
            sessions: std::sync::Mutex::new(std::collections::HashMap::new()),
            pending: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// True if we open the handshake toward `peer` (we hold the smaller id).
    pub fn is_initiator(&self, peer: &str) -> bool {
        self.my_id.as_str() < peer
    }

    /// Begin (or restart) a handshake as initiator → the `Hello` to send. `None`
    /// when we're the responder (we wait for the peer's `Hello`).
    pub fn begin(&self, peer: &str) -> Option<Hello> {
        if !self.is_initiator(peer) {
            return None;
        }
        let (init, hello) = Initiator::start(&self.my_id, peer);
        self.pending.lock().unwrap().insert(peer.to_string(), init);
        self.sessions.lock().unwrap().remove(peer); // a new handshake supersedes
        Some(hello)
    }

    /// Responder: consume the peer's `Hello` → the `Reply` to send. Establishes
    /// our session. Ignored if we're actually the initiator (id ordering).
    pub fn on_hello(&self, peer: &str, hello: &Hello) -> Option<Reply> {
        if self.is_initiator(peer) {
            return None; // we don't respond to a peer that should be responding to us
        }
        // Transcript uses a_id = initiator (smaller id) = peer, b_id = us.
        match respond(peer, &self.my_id, hello) {
            Ok((reply, sess)) => {
                self.sessions.lock().unwrap().insert(peer.to_string(), sess);
                Some(reply)
            }
            Err(_) => None,
        }
    }

    /// Initiator: consume the peer's `Reply` → establish the session. Returns
    /// true on success.
    pub fn on_reply(&self, peer: &str, reply: &Reply) -> bool {
        let init = self.pending.lock().unwrap().remove(peer);
        if let Some(init) = init {
            if let Ok(sess) = init.finish(reply) {
                self.sessions.lock().unwrap().insert(peer.to_string(), sess);
                return true;
            }
        }
        false
    }

    /// Fingerprint of the live session with `peer`, if any.
    pub fn fingerprint(&self, peer: &str) -> Option<String> {
        self.sessions.lock().unwrap().get(peer).map(|s| s.fingerprint())
    }

    pub fn is_secure(&self, peer: &str) -> bool {
        self.sessions.lock().unwrap().contains_key(peer)
    }

    pub fn seal(&self, peer: &str, kind: Kind, pt: &[u8]) -> Option<Vec<u8>> {
        self.sessions.lock().unwrap().get_mut(peer).map(|s| s.seal(kind, pt))
    }

    pub fn open(&self, peer: &str, kind: Kind, wire: &[u8]) -> Option<Vec<u8>> {
        self.sessions.lock().unwrap().get_mut(peer).and_then(|s| s.open(kind, wire))
    }

    /// Drop a peer's session + any pending handshake (left / rekey).
    pub fn remove(&self, peer: &str) {
        self.sessions.lock().unwrap().remove(peer);
        self.pending.lock().unwrap().remove(peer);
    }
}

/// Room-wide symmetric key for **group audio**. One key shared by all members,
/// so an audio frame is sealed ONCE by the sender and fanned out to every peer —
/// the encode-once model is preserved (unlike the per-direction pairwise
/// `Session`, which would force a per-peer seal). The key itself is distributed
/// confidentially over the pairwise PQC `Session`s (see `CtrlMsg::RoomKey`), so
/// it inherits the hybrid post-quantum protection.
///
/// Because many senders share the key, each frame carries a fresh **random
/// 96-bit nonce** instead of a per-sender counter — no cross-sender coordination
/// is needed and nonce reuse is negligible (birthday bound ≈ 2^48 frames). The
/// sender's `user_id` is bound into the AAD so a frame can't be re-attributed to
/// another member. There is no anti-replay window: DTLS-SRTP already gives
/// transport-level replay protection and a replayed stale audio frame is
/// harmless (it just plays late), unlike a replayed chat line.
#[derive(Clone)]
pub struct RoomKey {
    gen: u32,
    /// The minting authority's `user_id`. Used only to break ties when two nodes
    /// mint the same generation during a split roster view — the smaller id wins,
    /// so every node deterministically converges on one key.
    auth: String,
    key: [u8; 32],
}

impl RoomKey {
    /// A fresh random room key at generation `gen`, minted by `auth`.
    pub fn generate(gen: u32, auth: String) -> Self {
        let mut key = [0u8; 32];
        OsRng.fill_bytes(&mut key);
        RoomKey { gen, auth, key }
    }
    /// Reconstruct a room key received from the authority.
    pub fn from_bytes(gen: u32, auth: String, key: [u8; 32]) -> Self {
        RoomKey { gen, auth, key }
    }
    pub fn generation(&self) -> u32 {
        self.gen
    }
    pub fn authority(&self) -> &str {
        &self.auth
    }
    pub fn key_bytes(&self) -> [u8; 32] {
        self.key
    }

    fn cipher(&self) -> ChaCha20Poly1305 {
        ChaCha20Poly1305::new(Key::from_slice(&self.key))
    }

    /// Seal one audio frame from `sender`. Output = 12-byte nonce ‖ ct+tag.
    pub fn seal_audio(&self, sender: &str, pt: &[u8]) -> Vec<u8> {
        let mut nonce = [0u8; 12];
        OsRng.fill_bytes(&mut nonce);
        let aad = room_aad(sender);
        let ct = self
            .cipher()
            .encrypt(Nonce::from_slice(&nonce), Payload { msg: pt, aad: &aad })
            .expect("aead encrypt");
        let mut out = Vec::with_capacity(12 + ct.len());
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        out
    }

    /// Open one audio frame claimed to be from `sender`. None on auth failure.
    pub fn open_audio(&self, sender: &str, wire: &[u8]) -> Option<Vec<u8>> {
        if wire.len() < 12 {
            return None;
        }
        let aad = room_aad(sender);
        self.cipher()
            .decrypt(Nonce::from_slice(&wire[..12]), Payload { msg: &wire[12..], aad: &aad })
            .ok()
    }
}

/// AAD for a room-audio frame: the audio kind tag ‖ the sender's id, so a sealed
/// frame is bound to both its kind and its author.
fn room_aad(sender: &str) -> Vec<u8> {
    let mut a = Vec::with_capacity(1 + sender.len());
    a.push(Kind::Audio.tag());
    a.extend_from_slice(sender.as_bytes());
    a
}

/// Audio payload framing tags (first byte of the RTP payload we write).
const AUDIO_RAW: u8 = 0; // target header ‖ Opus, unsealed (pre-key fallback so audio isn't lost)
const AUDIO_SEALED: u8 = 1; // AUDIO_SEALED ‖ gen(4) ‖ nonce(12) ‖ ct+tag

/// How many superseded room-key generations stay open-capable besides the
/// newest one. Two, so a rekey burst (join + leave back to back) does not drop
/// frames still in flight under the generation before last.
pub const ROOM_KEY_PREV_SLOTS: usize = 2;

/// Live group-audio keying, shared (behind an `Arc`) between the outbound writer
/// (`seal_outbound`), the inbound read-track tasks (`open_inbound`), and the
/// engine loop, which `install`s keys received from the authority. Keeps the
/// current key plus a ring of the `ROOM_KEY_PREV_SLOTS` previous ones so frames
/// still sealed under an older key during a rekey burst keep decoding.
pub struct RoomAudio {
    /// The key we currently SEAL outbound audio with. On a rekey this lags the
    /// newest staged key by a short grace so every peer has staged the new key
    /// (and can therefore open it) before anyone starts sealing with it — no
    /// audio gap. `None` → raw fallback.
    send: std::sync::Mutex<Option<RoomKey>>,
    /// Newest open-capable key (staged the moment it arrives).
    cur: std::sync::Mutex<Option<RoomKey>>,
    /// Previous open-capable keys, newest first, at most `ROOM_KEY_PREV_SLOTS`
    /// — bridges rekeys so frames still in flight under an old key keep decoding.
    prev: std::sync::Mutex<VecDeque<RoomKey>>,
}

impl Default for RoomAudio {
    fn default() -> Self {
        Self::new()
    }
}

impl RoomAudio {
    pub fn new() -> Self {
        RoomAudio {
            send: std::sync::Mutex::new(None),
            cur: std::sync::Mutex::new(None),
            prev: std::sync::Mutex::new(VecDeque::new()),
        }
    }

    /// The newest staged key generation (what the authority distributes), if any.
    pub fn generation(&self) -> Option<u32> {
        self.cur.lock().unwrap().as_ref().map(|k| k.generation())
    }

    /// The generation we're actively sealing outbound audio with, if any.
    pub fn sending_generation(&self) -> Option<u32> {
        self.send.lock().unwrap().as_ref().map(|k| k.generation())
    }

    /// True once we hold a send key (i.e. this isn't the very first key).
    pub fn has_send(&self) -> bool {
        self.send.lock().unwrap().is_some()
    }

    /// A clone of the newest staged key (for the authority to distribute).
    pub fn current(&self) -> Option<RoomKey> {
        self.cur.lock().unwrap().clone()
    }

    /// Stage `k` as open-capable (able to DECRYPT), demoting the old current to
    /// `prev`. Does NOT change the send key. Returns true if accepted. Ignored
    /// unless `k` is strictly better — newer generation, or same generation from
    /// a smaller authority id — so duplicate/older/losing-tie frames are no-ops.
    pub fn stage(&self, k: RoomKey) -> bool {
        let mut cur = self.cur.lock().unwrap();
        if let Some(existing) = cur.as_ref() {
            let better = k.generation() > existing.generation()
                || (k.generation() == existing.generation() && k.authority() < existing.authority());
            if !better {
                return false;
            }
            let mut prev = self.prev.lock().unwrap();
            if let Some(old) = cur.take() {
                prev.push_front(old);
            }
            prev.truncate(ROOM_KEY_PREV_SLOTS);
        }
        *cur = Some(k);
        true
    }

    /// Activate the staged key of generation `gen` for SEALING outbound audio.
    /// No-op if that generation isn't currently staged (superseded meanwhile).
    pub fn promote(&self, gen: u32) {
        let found = {
            let cur = self.cur.lock().unwrap();
            let prev = self.prev.lock().unwrap();
            cur.iter().chain(prev.iter()).find(|k| k.generation() == gen).cloned()
        };
        if let Some(k) = found {
            *self.send.lock().unwrap() = Some(k);
        }
    }

    /// Stage `k` and immediately activate it for sending — the no-grace path,
    /// used for the very first key and by tests.
    pub fn install(&self, k: RoomKey) {
        let gen = k.generation();
        if self.stage(k) {
            if let Some(g) = self.generation() {
                self.promote(g);
            } else {
                self.promote(gen);
            }
        }
    }

    /// Frame an outbound audio payload: sealed with the active send key; raw
    /// only while no key has ever been staged (before the first key). `None`
    /// means "drop this frame": a key is staged but not yet promoted to send,
    /// which cannot persist past the first promote — kept as a guard so a
    /// keyed node never emits plaintext.
    pub fn seal_outbound(&self, sender: &str, opus: &[u8]) -> Option<Vec<u8>> {
        if let Some(k) = self.send.lock().unwrap().as_ref() {
            let sealed = k.seal_audio(sender, opus);
            let mut out = Vec::with_capacity(5 + sealed.len());
            out.push(AUDIO_SEALED);
            out.extend_from_slice(&k.generation().to_be_bytes());
            out.extend_from_slice(&sealed);
            Some(out)
        } else if self.cur.lock().unwrap().is_some() {
            None
        } else {
            let mut out = Vec::with_capacity(1 + opus.len());
            out.push(AUDIO_RAW);
            out.extend_from_slice(opus);
            Some(out)
        }
    }

    /// Parse an inbound audio payload from `sender` → the Opus bytes, or None to
    /// drop (unknown tag, or a sealed frame we can't authenticate). A raw frame
    /// is accepted only before we hold any key: once keyed, plaintext audio is
    /// a downgrade (or a peer that never got the key) and is dropped, so a
    /// keyed node can never be made to play unauthenticated audio.
    pub fn open_inbound(&self, sender: &str, wire: &[u8]) -> Option<Vec<u8>> {
        match wire.split_first() {
            Some((&AUDIO_RAW, opus)) => {
                if self.cur.lock().unwrap().is_some() {
                    None
                } else {
                    Some(opus.to_vec())
                }
            }
            Some((&AUDIO_SEALED, rest)) if rest.len() >= 4 => {
                let gen = u32::from_be_bytes(rest[..4].try_into().ok()?);
                let body = &rest[4..];
                let cur = self.cur.lock().unwrap();
                let prev = self.prev.lock().unwrap();
                cur.iter()
                    .chain(prev.iter())
                    .filter(|k| k.generation() == gen)
                    .find_map(|k| k.open_audio(sender, body))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_derive_the_same_fingerprint() {
        let (init, hello) = Initiator::start("a", "b");
        let (reply, s_b) = respond("a", "b", &hello).unwrap();
        let s_a = init.finish(&reply).unwrap();
        assert_eq!(s_a.fingerprint(), s_b.fingerprint());
        assert_eq!(s_a.fingerprint().len(), 24); // 20 hex + 4 spaces
        assert!(s_a.fingerprint().chars().all(|c| c.is_ascii_hexdigit() || c == ' '));
    }

    #[test]
    fn room_key_round_trip() {
        let rk = RoomKey::generate(1, "auth".into());
        let w = rk.seal_audio("alice", b"opus-frame");
        // Same key + same sender → opens.
        let rk2 = RoomKey::from_bytes(rk.generation(), rk.authority().into(), rk.key_bytes());
        assert_eq!(rk2.open_audio("alice", &w).unwrap(), b"opus-frame");
    }

    #[test]
    fn room_key_wrong_sender_rejected() {
        let rk = RoomKey::generate(7, "auth".into());
        let w = rk.seal_audio("alice", b"x");
        assert!(rk.open_audio("bob", &w).is_none()); // AAD sender mismatch
    }

    #[test]
    fn room_key_wrong_key_rejected() {
        let a = RoomKey::generate(1, "auth".into());
        let b = RoomKey::generate(1, "auth".into());
        let w = a.seal_audio("alice", b"x");
        assert!(b.open_audio("alice", &w).is_none());
    }

    #[test]
    fn room_key_nonces_differ_per_frame() {
        let rk = RoomKey::generate(1, "auth".into());
        let w1 = rk.seal_audio("a", b"same");
        let w2 = rk.seal_audio("a", b"same");
        assert_ne!(&w1[..12], &w2[..12]); // random nonce per frame
    }

    #[test]
    fn room_audio_raw_passthrough_without_key() {
        let ra = RoomAudio::new();
        let wire = ra.seal_outbound("a", b"opus").unwrap(); // no key → raw
        assert_eq!(wire[0], AUDIO_RAW);
        // A receiver (with or without a key) recovers the plaintext Opus.
        assert_eq!(ra.open_inbound("a", &wire).unwrap(), b"opus");
    }

    #[test]
    fn room_audio_sealed_round_trip() {
        let key = RoomKey::generate(1, "auth".into());
        let sender = RoomAudio::new();
        let recv = RoomAudio::new();
        sender.install(key.clone());
        recv.install(key);
        let wire = sender.seal_outbound("alice", b"voice").unwrap();
        assert_eq!(wire[0], AUDIO_SEALED);
        assert_eq!(recv.open_inbound("alice", &wire).unwrap(), b"voice");
        // A receiver without the key can't open it.
        assert!(RoomAudio::new().open_inbound("alice", &wire).is_none());
    }

    #[test]
    fn room_audio_prev_key_bridges_rekey() {
        let sender = RoomAudio::new();
        let recv = RoomAudio::new();
        sender.install(RoomKey::generate(1, "auth".into()));
        recv.install(sender.current().unwrap()); // both at gen 1
        let old_frame = sender.seal_outbound("a", b"old").unwrap();
        // Receiver rekeys to gen 2 before the old frame arrives.
        recv.install(RoomKey::generate(2, "auth".into()));
        // gen-1 frame still opens via the retained previous key.
        assert_eq!(recv.open_inbound("a", &old_frame).unwrap(), b"old");
    }

    #[test]
    fn room_audio_unknown_generation_dropped() {
        let recv = RoomAudio::new();
        recv.install(RoomKey::generate(5, "auth".into()));
        let other = RoomAudio::new();
        other.install(RoomKey::generate(9, "auth".into())); // gen the receiver never saw
        let wire = other.seal_outbound("a", b"x").unwrap();
        assert!(recv.open_inbound("a", &wire).is_none());
    }

    #[test]
    fn room_audio_stage_defers_send_until_promote() {
        let ra = RoomAudio::new();
        ra.install(RoomKey::generate(1, "a".into())); // first key → active immediately
        assert_eq!(ra.sending_generation(), Some(1));
        // A rekey stages gen 2 for decrypt but keeps sealing with gen 1…
        assert!(ra.stage(RoomKey::generate(2, "a".into())));
        assert_eq!(ra.sending_generation(), Some(1));
        assert_eq!(ra.generation(), Some(2));
        // …until the grace period elapses and we promote.
        ra.promote(2);
        assert_eq!(ra.sending_generation(), Some(2));
    }

    #[test]
    fn room_audio_same_gen_smaller_authority_wins() {
        let ra = RoomAudio::new();
        // Two authorities mint gen 1 during a split roster view.
        let from_c = RoomKey::generate(1, "c".into());
        let from_a = RoomKey::generate(1, "a".into());
        // Install the larger-id one first, then the smaller — smaller id wins.
        ra.install(from_c.clone());
        ra.install(from_a.clone());
        assert_eq!(ra.current().unwrap().key_bytes(), from_a.key_bytes());
        // And the reverse order converges to the same key (idempotent tie-break).
        let rb = RoomAudio::new();
        rb.install(from_a.clone());
        rb.install(from_c);
        assert_eq!(rb.current().unwrap().key_bytes(), from_a.key_bytes());
    }

    #[test]
    fn room_audio_install_ignores_stale_generation() {
        let ra = RoomAudio::new();
        ra.install(RoomKey::generate(3, "auth".into()));
        ra.install(RoomKey::generate(2, "auth".into())); // older → ignored
        assert_eq!(ra.generation(), Some(3));
    }

    #[test]
    fn peer_crypto_handshake_and_seal() {
        let a = PeerCrypto::new("a".into()); // initiator (smaller id)
        let b = PeerCrypto::new("b".into()); // responder
        let hello = a.begin("b").expect("a initiates");
        assert!(b.begin("a").is_none()); // b is responder
        let reply = b.on_hello("a", &hello).expect("b responds");
        assert!(a.on_reply("b", &reply));
        assert!(a.is_secure("b") && b.is_secure("a"));
        let w = a.seal("b", Kind::Chat, b"hi").unwrap();
        assert_eq!(b.open("a", Kind::Chat, &w).unwrap(), b"hi");
    }

    fn pair() -> (Session, Session) {
        // "a" < "b" → a is initiator.
        let (init, hello) = Initiator::start("a", "b");
        let (reply, sess_b) = respond("a", "b", &hello).unwrap();
        let sess_a = init.finish(&reply).unwrap();
        (sess_a, sess_b)
    }

    #[test]
    fn round_trip_both_directions() {
        let (mut a, mut b) = pair();
        let w = a.seal(Kind::Chat, b"hello from A");
        assert_eq!(b.open(Kind::Chat, &w).unwrap(), b"hello from A");
        let w2 = b.seal(Kind::Audio, b"opus-from-B");
        assert_eq!(a.open(Kind::Audio, &w2).unwrap(), b"opus-from-B");
    }

    #[test]
    fn tamper_is_rejected() {
        let (mut a, mut b) = pair();
        let mut w = a.seal(Kind::Chat, b"secret");
        let n = w.len() - 1;
        w[n] ^= 0x01;
        assert!(b.open(Kind::Chat, &w).is_none());
    }

    #[test]
    fn wrong_kind_is_rejected() {
        let (mut a, mut b) = pair();
        let w = a.seal(Kind::Audio, b"x");
        assert!(b.open(Kind::Chat, &w).is_none()); // AAD mismatch
    }

    #[test]
    fn replay_is_rejected() {
        let (mut a, mut b) = pair();
        let w = a.seal(Kind::Chat, b"once");
        assert!(b.open(Kind::Chat, &w).is_some());
        assert!(b.open(Kind::Chat, &w).is_none()); // same counter → replay
    }

    #[test]
    fn out_of_order_within_window_ok() {
        let (mut a, mut b) = pair();
        let w0 = a.seal(Kind::Audio, b"0");
        let w1 = a.seal(Kind::Audio, b"1");
        let w2 = a.seal(Kind::Audio, b"2");
        assert!(b.open(Kind::Audio, &w2).is_some());
        assert!(b.open(Kind::Audio, &w0).is_some()); // reordered, still fresh
        assert!(b.open(Kind::Audio, &w1).is_some());
        assert!(b.open(Kind::Audio, &w1).is_none()); // now a replay
    }

    #[test]
    fn ring_keeps_two_previous_generations_decodable() {
        let a = RoomAudio::new();
        let k1 = RoomKey::generate(1, "x".into());
        let k2 = RoomKey::generate(2, "x".into());
        let k3 = RoomKey::generate(3, "x".into());
        let w1 = {
            let s = RoomAudio::new();
            s.install(k1.clone());
            s.seal_outbound("p", b"one").unwrap()
        };
        a.install(k1);
        a.stage(k2);
        a.stage(k3);
        assert_eq!(a.open_inbound("p", &w1), Some(b"one".to_vec()));
    }

    #[test]
    fn ring_drops_the_third_oldest_generation() {
        let a = RoomAudio::new();
        let k1 = RoomKey::generate(1, "x".into());
        let w1 = {
            let s = RoomAudio::new();
            s.install(k1.clone());
            s.seal_outbound("p", b"one").unwrap()
        };
        a.install(k1);
        for g in 2..=4 {
            a.stage(RoomKey::generate(g, "x".into()));
        }
        assert!(a.open_inbound("p", &w1).is_none());
    }

    #[test]
    fn raw_inbound_accepted_before_first_key() {
        let a = RoomAudio::new();
        let raw = RoomAudio::new().seal_outbound("p", b"hi").unwrap();
        assert_eq!(raw[0], AUDIO_RAW);
        assert_eq!(a.open_inbound("p", &raw), Some(b"hi".to_vec()));
    }

    #[test]
    fn raw_inbound_rejected_once_keyed() {
        let a = RoomAudio::new();
        a.install(RoomKey::generate(1, "x".into()));
        let raw = RoomAudio::new().seal_outbound("p", b"hi").unwrap();
        assert!(a.open_inbound("p", &raw).is_none());
    }

    #[test]
    fn no_raw_outbound_once_a_key_is_staged() {
        let a = RoomAudio::new();
        assert!(a.stage(RoomKey::generate(1, "x".into()))); // staged, not promoted
        assert!(a.seal_outbound("p", b"hi").is_none());
    }

    // ── Session framing, counters and the anti-replay window ────────────────

    #[test]
    fn kind_tags_are_distinct_so_aad_separates_audio_from_chat() {
        assert_ne!(Kind::Audio.tag(), Kind::Chat.tag());
    }

    #[test]
    fn seal_prefixes_a_big_endian_counter_that_increments_per_frame() {
        let (mut a, _) = pair();
        for expect in 0u64..3 {
            let w = a.seal(Kind::Chat, b"x");
            assert_eq!(u64::from_be_bytes(w[..8].try_into().unwrap()), expect);
            // 8-byte counter + 16-byte Poly1305 tag + plaintext.
            assert_eq!(w.len(), 8 + 16 + 1);
        }
    }

    #[test]
    fn open_rejects_a_frame_shorter_than_the_counter() {
        let (_, mut b) = pair();
        assert!(b.open(Kind::Chat, &[]).is_none());
        assert!(b.open(Kind::Chat, &[0u8; 7]).is_none());
    }

    #[test]
    fn frames_older_than_the_64_wide_window_are_rejected() {
        let (mut a, mut b) = pair();
        let frames: Vec<Vec<u8>> = (0..70).map(|_| a.seal(Kind::Audio, b"f")).collect();
        // Deliver the newest first: recv_max jumps to 69.
        assert!(b.open(Kind::Audio, &frames[69]).is_some());
        // 69 - 6 = 63 is still inside the window …
        assert!(b.open(Kind::Audio, &frames[6]).is_some());
        // … 69 - 5 = 64 is not.
        assert!(b.open(Kind::Audio, &frames[5]).is_none());
        assert!(b.open(Kind::Audio, &frames[0]).is_none());
    }

    #[test]
    fn a_jump_past_the_window_resets_it_without_losing_fresh_frames() {
        let (mut a, mut b) = pair();
        let frames: Vec<Vec<u8>> = (0..200).map(|_| a.seal(Kind::Audio, b"f")).collect();
        assert!(b.open(Kind::Audio, &frames[0]).is_some());
        // Jump by more than 64: the bitmap is cleared, not shifted into garbage.
        assert!(b.open(Kind::Audio, &frames[150]).is_some());
        // Counters inside the new window that were never seen still open …
        assert!(b.open(Kind::Audio, &frames[120]).is_some());
        // … and a replay of one of them is caught.
        assert!(b.open(Kind::Audio, &frames[120]).is_none());
        // The old frame 0 is now far outside the window.
        assert!(b.open(Kind::Audio, &frames[1]).is_none());
    }

    #[test]
    fn a_failed_decrypt_does_not_mark_the_counter_as_seen() {
        let (mut a, mut b) = pair();
        let good = a.seal(Kind::Chat, b"keep");
        let mut bad = good.clone();
        let n = bad.len() - 1;
        bad[n] ^= 0xFF;
        assert!(b.open(Kind::Chat, &bad).is_none());
        // The genuine frame with the same counter must still be accepted.
        assert_eq!(b.open(Kind::Chat, &good).unwrap(), b"keep");
    }

    // ── Handshake binding and malformed inputs ──────────────────────────────

    #[test]
    fn transcript_binds_the_peer_ids() {
        // Initiator believes it talks to "b", responder believes it is "c":
        // the transcripts differ, so the derived keys differ and nothing opens.
        let (init, hello) = Initiator::start("a", "b");
        let (reply, mut sess_c) = respond("a", "c", &hello).unwrap();
        let mut sess_a = init.finish(&reply).unwrap();
        assert_ne!(sess_a.fingerprint(), sess_c.fingerprint());
        let w = sess_a.seal(Kind::Chat, b"x");
        assert!(sess_c.open(Kind::Chat, &w).is_none());
    }

    #[test]
    fn two_handshakes_never_share_keys_or_fingerprints() {
        let (mut a1, _b1) = pair();
        let (_a2, mut b2) = pair();
        assert_ne!(a1.fingerprint(), b2.fingerprint());
        let w = a1.seal(Kind::Chat, b"x");
        assert!(b2.open(Kind::Chat, &w).is_none());
    }

    #[test]
    fn responder_rejects_a_malformed_kem_key() {
        let (_, hello) = Initiator::start("a", "b");
        let short = Hello { kem_pk: hello.kem_pk[..hello.kem_pk.len() - 1].to_vec(), x_pk: hello.x_pk };
        assert!(respond("a", "b", &short).is_err());
        let empty = Hello { kem_pk: Vec::new(), x_pk: hello.x_pk };
        assert!(respond("a", "b", &empty).is_err());
    }

    #[test]
    fn initiator_rejects_a_malformed_ciphertext() {
        let (init, hello) = Initiator::start("a", "b");
        let (reply, _) = respond("a", "b", &hello).unwrap();
        let short = Reply { x_pk: reply.x_pk, kem_ct: reply.kem_ct[..reply.kem_ct.len() - 1].to_vec() };
        assert!(init.finish(&short).is_err());
    }

    #[test]
    fn a_tampered_ciphertext_yields_mismatched_sessions() {
        // Implicit rejection: ML-KEM decapsulates a garbage secret instead of
        // failing, so the two sides simply cannot talk — nothing opens.
        let (init, hello) = Initiator::start("a", "b");
        let (mut reply, mut sess_b) = respond("a", "b", &hello).unwrap();
        reply.kem_ct[0] ^= 0x01;
        let mut sess_a = init.finish(&reply).unwrap();
        let w = sess_a.seal(Kind::Chat, b"x");
        assert!(sess_b.open(Kind::Chat, &w).is_none());
    }

    // ── PeerCrypto role rules and lifecycle ─────────────────────────────────

    #[test]
    fn initiator_rule_is_lexicographic_on_user_id() {
        let m = PeerCrypto::new("m".into());
        assert!(m.is_initiator("z"));
        assert!(!m.is_initiator("a"));
        assert!(!m.is_initiator("m")); // equal ids: nobody initiates
    }

    #[test]
    fn roles_are_enforced_on_both_hello_and_reply() {
        let a = PeerCrypto::new("a".into());
        let b = PeerCrypto::new("b".into());
        let hello = a.begin("b").unwrap();
        // The initiator must not answer a hello (there should never be one).
        assert!(a.on_hello("b", &hello).is_none());
        let reply = b.on_hello("a", &hello).unwrap();
        // The responder has no pending handshake, so a reply means nothing.
        assert!(!b.on_reply("a", &reply));
        assert!(b.is_secure("a")); // b's session came from on_hello, not the stray reply
        assert!(a.on_reply("b", &reply));
        // A second reply finds no pending state.
        assert!(!a.on_reply("b", &reply));
    }

    #[test]
    fn no_session_means_no_seal_open_or_fingerprint() {
        let a = PeerCrypto::new("a".into());
        assert!(!a.is_secure("b"));
        assert!(a.seal("b", Kind::Chat, b"x").is_none());
        assert!(a.open("b", Kind::Chat, &[0u8; 40]).is_none());
        assert!(a.fingerprint("b").is_none());
    }

    #[test]
    fn remove_drops_the_session_and_any_pending_handshake() {
        let a = PeerCrypto::new("a".into());
        let b = PeerCrypto::new("b".into());
        let hello = a.begin("b").unwrap();
        let reply = b.on_hello("a", &hello).unwrap();
        // Pending handshake removed → the reply has nothing to finish.
        a.remove("b");
        assert!(!a.on_reply("b", &reply));
        // Live session removed → no longer secure, nothing to seal with.
        assert!(b.is_secure("a"));
        b.remove("a");
        assert!(!b.is_secure("a"));
        assert!(b.seal("a", Kind::Chat, b"x").is_none());
    }

    #[test]
    fn a_new_handshake_supersedes_the_live_session() {
        let a = PeerCrypto::new("a".into());
        let b = PeerCrypto::new("b".into());
        let hello = a.begin("b").unwrap();
        let reply = b.on_hello("a", &hello).unwrap();
        assert!(a.on_reply("b", &reply));
        assert!(a.is_secure("b"));
        // Re-keying: begin() forgets the old session until the peer replies.
        let hello2 = a.begin("b").unwrap();
        assert!(!a.is_secure("b"));
        let reply2 = b.on_hello("a", &hello2).unwrap();
        assert!(a.on_reply("b", &reply2));
        let w = a.seal("b", Kind::Chat, b"fresh").unwrap();
        assert_eq!(b.open("a", Kind::Chat, &w).unwrap(), b"fresh");
        // The fingerprint moved with the new transcript.
        assert_eq!(a.fingerprint("b"), b.fingerprint("a"));
    }

    #[test]
    fn peer_crypto_fingerprints_match_on_both_sides() {
        let a = PeerCrypto::new("a".into());
        let b = PeerCrypto::new("b".into());
        let hello = a.begin("b").unwrap();
        let reply = b.on_hello("a", &hello).unwrap();
        assert!(a.on_reply("b", &reply));
        assert_eq!(a.fingerprint("b"), b.fingerprint("a"));
        assert_eq!(a.fingerprint("b").unwrap().len(), 24);
    }

    // ── RoomKey / RoomAudio edge cases ──────────────────────────────────────

    #[test]
    fn room_key_accessors_round_trip_through_from_bytes() {
        let rk = RoomKey::generate(42, "zed".into());
        let copy = RoomKey::from_bytes(rk.generation(), rk.authority().into(), rk.key_bytes());
        assert_eq!(copy.generation(), 42);
        assert_eq!(copy.authority(), "zed");
        assert_eq!(copy.key_bytes(), rk.key_bytes());
        // Two generated keys never collide.
        assert_ne!(RoomKey::generate(1, "a".into()).key_bytes(), RoomKey::generate(1, "a".into()).key_bytes());
    }

    #[test]
    fn room_key_open_rejects_a_frame_shorter_than_the_nonce() {
        let rk = RoomKey::generate(1, "a".into());
        assert!(rk.open_audio("p", &[]).is_none());
        assert!(rk.open_audio("p", &[0u8; 11]).is_none());
        // Nonce present but no tag: still an auth failure, no panic.
        assert!(rk.open_audio("p", &[0u8; 12]).is_none());
    }

    #[test]
    fn room_aad_is_the_audio_tag_followed_by_the_sender() {
        assert_eq!(room_aad("al"), vec![Kind::Audio.tag(), b'a', b'l']);
        assert_eq!(room_aad(""), vec![Kind::Audio.tag()]);
    }

    #[test]
    fn sealed_room_frame_is_tag_generation_nonce_and_body() {
        let ra = RoomAudio::new();
        ra.install(RoomKey::generate(0x0102_0304, "a".into()));
        let wire = ra.seal_outbound("p", b"opus").unwrap();
        assert_eq!(wire[0], AUDIO_SEALED);
        assert_eq!(&wire[1..5], &[1, 2, 3, 4]);
        // 12-byte nonce + 4-byte plaintext + 16-byte tag.
        assert_eq!(wire.len(), 1 + 4 + 12 + 4 + 16);
    }

    #[test]
    fn open_inbound_drops_unknown_tags_and_truncated_sealed_frames() {
        let ra = RoomAudio::new();
        ra.install(RoomKey::generate(1, "a".into()));
        assert!(ra.open_inbound("p", &[]).is_none());
        assert!(ra.open_inbound("p", &[7, 1, 2, 3]).is_none()); // unknown tag
        assert!(ra.open_inbound("p", &[AUDIO_SEALED]).is_none()); // no generation
        assert!(ra.open_inbound("p", &[AUDIO_SEALED, 0, 0, 0]).is_none()); // 3-byte gen
        assert!(ra.open_inbound("p", &[AUDIO_SEALED, 0, 0, 0, 1]).is_none()); // gen only
    }

    #[test]
    fn room_audio_starts_empty() {
        let ra = RoomAudio::default();
        assert_eq!(ra.generation(), None);
        assert_eq!(ra.sending_generation(), None);
        assert!(!ra.has_send());
        assert!(ra.current().is_none());
    }

    #[test]
    fn stage_rejects_a_duplicate_of_the_current_generation() {
        let ra = RoomAudio::new();
        let k = RoomKey::generate(3, "a".into());
        assert!(ra.stage(k.clone()));
        assert!(!ra.stage(k.clone())); // same gen, same authority
        assert!(!ra.stage(RoomKey::generate(3, "b".into()))); // same gen, larger authority
        assert!(ra.stage(RoomKey::generate(3, "0".into()))); // same gen, smaller authority wins
        assert_eq!(ra.current().unwrap().authority(), "0");
        // The losing key moved to the previous ring, so its frames still open.
        let w = {
            let s = RoomAudio::new();
            s.install(k);
            s.seal_outbound("p", b"old").unwrap()
        };
        assert_eq!(ra.open_inbound("p", &w).unwrap(), b"old");
    }

    #[test]
    fn promote_of_an_unstaged_generation_is_a_noop() {
        let ra = RoomAudio::new();
        ra.install(RoomKey::generate(1, "a".into()));
        ra.promote(9);
        assert_eq!(ra.sending_generation(), Some(1));
        // A generation that only lives in the previous ring is still promotable.
        ra.stage(RoomKey::generate(2, "a".into()));
        ra.stage(RoomKey::generate(3, "a".into()));
        ra.promote(2);
        assert_eq!(ra.sending_generation(), Some(2));
    }

    #[test]
    fn install_of_a_stale_key_leaves_the_send_key_alone() {
        let ra = RoomAudio::new();
        ra.install(RoomKey::generate(5, "a".into()));
        ra.install(RoomKey::generate(4, "a".into()));
        assert_eq!(ra.sending_generation(), Some(5));
        assert_eq!(ra.generation(), Some(5));
    }

    #[test]
    fn sealed_frame_from_another_sender_id_does_not_open() {
        let ra = RoomAudio::new();
        ra.install(RoomKey::generate(1, "a".into()));
        let wire = ra.seal_outbound("alice", b"x").unwrap();
        assert!(ra.open_inbound("bob", &wire).is_none());
        assert_eq!(ra.open_inbound("alice", &wire).unwrap(), b"x");
    }
}
