//! Voice wire format: the pure byte-level rules shared by the server's
//! router, the client and the load tool. No IO, no clocks.
//!
//! All integers are big-endian.
//!
//! - Outer datagram: `sid[8] ‖ ctr[8] ‖ AEAD(body)` with ChaCha20-Poly1305,
//!   nonce `00 00 00 00 ‖ ctr`, AAD `sid ‖ ctr`. Each direction has its own
//!   key (`key_c2s` / `key_s2c`), so equal counters never share a nonce.
//! - Body: one kind byte, then the kind's payload (see [`Body`]).
//! - Inner frame: `flags[1] (bit0 = e2e) ‖ epoch[4] ‖ counter[4] ‖ sealed`.
//! - A frame names its target slot: 0 = the sender's channel, 1..=8 one of
//!   its whisper lists, 9 = the command circle. A bundle entry repeats the
//!   sender's slot so the listener picks the right key.
//! - WebSocket fallback: the binary WS message is the body without the
//!   outer layer.
//!
//! Every parser here faces the network: it returns `None` on malformed
//! input and never panics.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

use crate::WhisperKind;

pub const MAX_OPUS_BYTES: usize = 400;
pub const MAX_DATAGRAM_BYTES: usize = 1200;
pub const SID_LEN: usize = 8;
/// sid + ctr + AEAD tag.
pub const OUTER_OVERHEAD: usize = 8 + 8 + 16;
pub const TARGET_CHANNEL: u8 = 0;
pub const TARGET_LIST_FIRST: u8 = 1;
pub const TARGET_LIST_LAST: u8 = 8;
/// The command circle: the commanders of the sender's category.
pub const TARGET_COMMAND: u8 = 9;

/// A whisper list or the command circle.
pub fn is_whisper_slot(slot: u8) -> bool {
    (TARGET_LIST_FIRST..=TARGET_COMMAND).contains(&slot)
}

/// One of the sender's own whisper lists.
pub fn is_list_slot(slot: u8) -> bool {
    (TARGET_LIST_FIRST..=TARGET_LIST_LAST).contains(&slot)
}
/// X25519 ephemeral public key ‖ ML-KEM-768 ciphertext.
pub const KEM_CT_LEN: usize = 32 + 1088;
/// Wrapped 32-byte sender key plus its AEAD tag.
pub const WRAPPED_KEY_LEN: usize = 32 + 16;

const TAG_LEN: usize = 16;
const INNER_HEADER: usize = 1 + 4 + 4;
const FLAG_E2E: u8 = 0x01;
const PROBE_PAD: usize = 24;
const ENTRY_HEADER: usize = 2 + 1 + 2;

const KIND_PROBE: u8 = 0x01;
const KIND_COOKIE: u8 = 0x02;
const KIND_COOKIE_ECHO: u8 = 0x03;
const KIND_READY: u8 = 0x04;
const KIND_PING: u8 = 0x05;
const KIND_PONG: u8 = 0x06;
const KIND_FRAME: u8 = 0x10;
const KIND_BUNDLE: u8 = 0x11;

const KEM_SIG_LABEL: &[u8] = b"subraum-singularity-voice-kem-v1";
const KEY_SIG_LABEL: &[u8] = b"subraum-singularity-voice-key-v1";
const WHISPER_KEY_SIG_LABEL: &[u8] = b"subraum-singularity-whisper-key-v1";
const WHISPER_FRAME_LABEL: &[u8] = b"subraum-singularity-whisper-frame-v1";
const WRAP_LABEL: &[u8] = b"subraum-singularity-voice-wrap-v1";

/// Packs a key generation and a step within it; ordered by generation first.
pub fn epoch(gen: u16, step: u16) -> u32 {
    (u32::from(gen) << 16) | u32::from(step)
}

pub fn epoch_parts(e: u32) -> (u16, u16) {
    ((e >> 16) as u16, e as u16)
}

/// Parses a session id: exactly 16 lowercase hex characters.
pub fn parse_sid(hex: &str) -> Option<[u8; 8]> {
    fn nibble(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        }
    }
    let b = hex.as_bytes();
    if b.len() != 2 * SID_LEN {
        return None;
    }
    let mut out = [0u8; 8];
    for (i, [hi, lo]) in b.as_chunks::<2>().0.iter().enumerate() {
        out[i] = (nibble(*hi)? << 4) | nibble(*lo)?;
    }
    Some(out)
}

/// One sealed voice frame. `sealed` is the Opus ciphertext plus its tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inner<'a> {
    pub e2e: bool,
    pub epoch: u32,
    pub counter: u32,
    pub sealed: &'a [u8],
}

#[derive(Debug, PartialEq, Eq)]
pub enum Body<'a> {
    /// Padded so the probe is never smaller than the cookie reply (no
    /// amplification).
    Probe,
    Cookie([u8; 16]),
    CookieEcho([u8; 16]),
    Ready,
    Ping,
    Pong,
    Frame { target: u8, inner: Inner<'a> },
    /// Raw entries `speaker[2] ‖ slot[1] ‖ len[2] ‖ inner`; read with [`bundle_entries`].
    Bundle(&'a [u8]),
}

pub fn encode_inner(i: &Inner, out: &mut Vec<u8>) {
    out.push(if i.e2e { FLAG_E2E } else { 0 });
    out.extend_from_slice(&i.epoch.to_be_bytes());
    out.extend_from_slice(&i.counter.to_be_bytes());
    out.extend_from_slice(i.sealed);
}

/// `None` if the header is truncated, unknown flag bits are set, or `sealed`
/// is shorter than a tag or longer than `MAX_OPUS_BYTES + 16`.
pub fn parse_inner(b: &[u8]) -> Option<Inner<'_>> {
    if b.len() < INNER_HEADER {
        return None;
    }
    let flags = b[0];
    if flags & !FLAG_E2E != 0 {
        return None;
    }
    let sealed = &b[INNER_HEADER..];
    if sealed.len() < TAG_LEN || sealed.len() > MAX_OPUS_BYTES + TAG_LEN {
        return None;
    }
    Some(Inner {
        e2e: flags & FLAG_E2E != 0,
        epoch: u32::from_be_bytes(b[1..5].try_into().ok()?),
        counter: u32::from_be_bytes(b[5..9].try_into().ok()?),
        sealed,
    })
}

pub fn encode_body(b: &Body, out: &mut Vec<u8>) {
    match b {
        Body::Probe => {
            out.push(KIND_PROBE);
            out.extend_from_slice(&[0u8; PROBE_PAD]);
        }
        Body::Cookie(c) => {
            out.push(KIND_COOKIE);
            out.extend_from_slice(c);
        }
        Body::CookieEcho(c) => {
            out.push(KIND_COOKIE_ECHO);
            out.extend_from_slice(c);
        }
        Body::Ready => out.push(KIND_READY),
        Body::Ping => out.push(KIND_PING),
        Body::Pong => out.push(KIND_PONG),
        Body::Frame { target, inner } => {
            out.push(KIND_FRAME);
            out.push(*target);
            encode_inner(inner, out);
        }
        Body::Bundle(entries) => {
            out.push(KIND_BUNDLE);
            out.extend_from_slice(entries);
        }
    }
}

/// Parses a body. Fixed-size kinds must have exactly their size; the probe
/// padding must be zero; a frame's slot must be one that exists.
pub fn parse_body(b: &[u8]) -> Option<Body<'_>> {
    let (&kind, rest) = b.split_first()?;
    match kind {
        KIND_PROBE => (rest.len() == PROBE_PAD && rest.iter().all(|&x| x == 0)).then_some(Body::Probe),
        KIND_COOKIE => Some(Body::Cookie(rest.try_into().ok()?)),
        KIND_COOKIE_ECHO => Some(Body::CookieEcho(rest.try_into().ok()?)),
        KIND_READY => rest.is_empty().then_some(Body::Ready),
        KIND_PING => rest.is_empty().then_some(Body::Ping),
        KIND_PONG => rest.is_empty().then_some(Body::Pong),
        KIND_FRAME => {
            let (&target, inner) = rest.split_first()?;
            if target > TARGET_COMMAND {
                return None;
            }
            Some(Body::Frame { target, inner: parse_inner(inner)? })
        }
        KIND_BUNDLE => Some(Body::Bundle(rest)),
        _ => None,
    }
}

/// Iterates `(speaker, slot, inner)` over a bundle's entries; stops at the
/// first malformed entry (a slot that does not exist is malformed).
pub fn bundle_entries(bundle: &[u8]) -> impl Iterator<Item = (u16, u8, Inner<'_>)> {
    let mut rest = bundle;
    std::iter::from_fn(move || {
        let parsed = (|| {
            let head = rest.get(..ENTRY_HEADER)?;
            let speaker = u16::from_be_bytes([head[0], head[1]]);
            let slot = head[2];
            if slot > TARGET_COMMAND {
                return None;
            }
            let len = usize::from(u16::from_be_bytes([head[3], head[4]]));
            let end = ENTRY_HEADER.checked_add(len)?;
            let inner = parse_inner(rest.get(ENTRY_HEADER..end)?)?;
            Some((speaker, slot, inner, end))
        })();
        match parsed {
            Some((speaker, slot, inner, end)) => {
                rest = &rest[end..];
                Some((speaker, slot, inner))
            }
            None => {
                rest = &[];
                None
            }
        }
    })
}

/// Packs `(speaker, slot, inner bytes)` into as few bodies as possible, each ≤
/// `max_body` bytes. Frames are kept in order. An entry that cannot fit even
/// alone in a body (or whose length does not fit 16 bits) is a caller bug:
/// it trips a debug assertion and is dropped in release builds. Valid inner
/// frames are far below that size.
pub fn pack_bundles<'a>(frames: impl Iterator<Item = (u16, u8, &'a [u8])>, max_body: usize) -> Vec<Vec<u8>> {
    let mut bodies = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    for (speaker, slot, inner) in frames {
        let entry = ENTRY_HEADER + inner.len();
        let len = match u16::try_from(inner.len()) {
            // The body also needs its kind byte.
            Ok(len) if entry < max_body => len,
            _ => {
                debug_assert!(false, "bundle entry of {entry} bytes cannot fit in {max_body}");
                continue;
            }
        };
        if !cur.is_empty() && cur.len() + entry > max_body {
            bodies.push(std::mem::take(&mut cur));
        }
        if cur.is_empty() {
            // One allocation per body.
            cur.reserve_exact(max_body);
            cur.push(KIND_BUNDLE);
        }
        cur.extend_from_slice(&speaker.to_be_bytes());
        cur.push(slot);
        cur.extend_from_slice(&len.to_be_bytes());
        cur.extend_from_slice(inner);
    }
    if !cur.is_empty() {
        bodies.push(cur);
    }
    bodies
}

fn outer_nonce(ctr: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&ctr.to_be_bytes());
    n
}

/// Seals a body into an outer datagram. The caller must never reuse `ctr`
/// with the same key.
pub fn seal_datagram(key: &[u8; 32], sid: &[u8; 8], ctr: u64, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(OUTER_OVERHEAD + body.len());
    out.extend_from_slice(sid);
    out.extend_from_slice(&ctr.to_be_bytes());
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let sealed = cipher
        .encrypt(Nonce::from_slice(&outer_nonce(ctr)), Payload { msg: body, aad: &out })
        .expect("ChaCha20-Poly1305 sealing cannot fail for datagram-sized input");
    out.extend_from_slice(&sealed);
    out
}

/// Opens an outer datagram: `(sid, ctr, body)`, or `None` if it is truncated
/// or fails authentication. Replay checking is the caller's job.
pub fn open_datagram(key: &[u8; 32], dgram: &[u8]) -> Option<([u8; 8], u64, Vec<u8>)> {
    if dgram.len() < OUTER_OVERHEAD {
        return None;
    }
    let (aad, sealed) = dgram.split_at(SID_LEN + 8);
    let sid: [u8; 8] = aad[..SID_LEN].try_into().ok()?;
    let ctr = u64::from_be_bytes(aad[SID_LEN..].try_into().ok()?);
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let body = cipher.decrypt(Nonce::from_slice(&outer_nonce(ctr)), Payload { msg: sealed, aad }).ok()?;
    Some((sid, ctr, body))
}

/// Reads the session id of a datagram before its key is known.
pub fn peek_sid(dgram: &[u8]) -> Option<[u8; 8]> {
    if dgram.len() < OUTER_OVERHEAD {
        return None;
    }
    dgram[..SID_LEN].try_into().ok()
}

const WINDOW_BITS: u64 = 1024;
const WINDOW_WORDS: usize = (WINDOW_BITS / 64) as usize;

/// Anti-replay window over the last 1024 counters below the highest seen.
#[derive(Debug, Clone, Default)]
pub struct ReplayWindow {
    highest: Option<u64>,
    /// Bitmap indexed by `ctr % 1024`.
    mask: [u64; WINDOW_WORDS],
}

impl ReplayWindow {
    pub fn new() -> Self {
        Self::default()
    }

    fn bit(ctr: u64) -> (usize, u64) {
        let i = ctr % WINDOW_BITS;
        ((i / 64) as usize, 1u64 << (i % 64))
    }

    /// True (and records it) if `ctr` is new and inside the window; false for
    /// a replay or a counter too old to judge.
    pub fn check_and_set(&mut self, ctr: u64) -> bool {
        match self.highest {
            Some(h) if ctr <= h => {
                if h - ctr >= WINDOW_BITS {
                    return false;
                }
                let (w, m) = Self::bit(ctr);
                if self.mask[w] & m != 0 {
                    return false;
                }
                self.mask[w] |= m;
                true
            }
            prev => {
                match prev {
                    Some(h) if ctr - h < WINDOW_BITS => {
                        for c in h + 1..ctr {
                            let (w, m) = Self::bit(c);
                            self.mask[w] &= !m;
                        }
                    }
                    _ => self.mask = [0; WINDOW_WORDS],
                }
                let (w, m) = Self::bit(ctr);
                self.mask[w] |= m;
                self.highest = Some(ctr);
                true
            }
        }
    }
}

/// `b"subraum-singularity-voice-kem-v1" ‖ channel_id ‖ 0 ‖ sid ‖ kem_pub`
///
/// `channel_id` must not contain a 0 byte (ids are server-generated
/// UUIDs / hex), or the separator becomes ambiguous.
pub fn kem_sig_payload(channel_id: &str, sid: &[u8; 8], kem_pub: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(KEM_SIG_LABEL.len() + channel_id.len() + 1 + SID_LEN + kem_pub.len());
    v.extend_from_slice(KEM_SIG_LABEL);
    v.extend_from_slice(channel_id.as_bytes());
    v.push(0);
    v.extend_from_slice(sid);
    v.extend_from_slice(kem_pub);
    v
}

/// `b"subraum-singularity-voice-key-v1" ‖ channel_id ‖ 0 ‖ from_sid ‖ to_sid ‖ epoch ‖ len16(kem) ‖ kem ‖ wrapped`
///
/// `kem: None` encodes as a zero length and no bytes. Its inputs may come
/// from the network (signature verification), so the builder is total:
/// `None` if a present `kem` is not `KEM_CT_LEN` bytes or `wrapped` is not
/// `WRAPPED_KEY_LEN` bytes. With a fixed non-zero `kem` length, `None` and
/// `Some` never yield the same bytes.
///
/// `channel_id` must not contain a 0 byte (ids are server-generated
/// UUIDs / hex), or the separator becomes ambiguous.
pub fn key_sig_payload(
    channel_id: &str,
    from_sid: &[u8; 8],
    to_sid: &[u8; 8],
    epoch: u32,
    kem: Option<&[u8]>,
    wrapped: &[u8],
) -> Option<Vec<u8>> {
    let kem = match kem {
        Some(k) if k.len() == KEM_CT_LEN => k,
        Some(_) => return None,
        None => &[],
    };
    if wrapped.len() != WRAPPED_KEY_LEN {
        return None;
    }
    let kem_len = u16::try_from(kem.len()).ok()?;
    let mut v = Vec::new();
    v.extend_from_slice(KEY_SIG_LABEL);
    v.extend_from_slice(channel_id.as_bytes());
    v.push(0);
    v.extend_from_slice(from_sid);
    v.extend_from_slice(to_sid);
    v.extend_from_slice(&epoch.to_be_bytes());
    v.extend_from_slice(&kem_len.to_be_bytes());
    v.extend_from_slice(kem);
    v.extend_from_slice(wrapped);
    Some(v)
}

/// `channel_id ‖ 0 ‖ sender_user_id ‖ 0 ‖ sender_sid ‖ flags ‖ epoch`
///
/// Neither id may contain a 0 byte (ids are server-generated UUIDs / hex),
/// or the separators become ambiguous.
pub fn frame_aad(channel_id: &str, sender: &str, sender_sid: &[u8; 8], e2e: bool, epoch: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(channel_id.len() + sender.len() + 2 + SID_LEN + 1 + 4);
    v.extend_from_slice(channel_id.as_bytes());
    v.push(0);
    v.extend_from_slice(sender.as_bytes());
    v.push(0);
    v.extend_from_slice(sender_sid);
    v.push(if e2e { FLAG_E2E } else { 0 });
    v.extend_from_slice(&epoch.to_be_bytes());
    v
}

fn kind_byte(kind: WhisperKind) -> u8 {
    match kind {
        WhisperKind::Direct => 1,
        WhisperKind::Announce => 2,
        WhisperKind::Command => 3,
    }
}

/// `b"subraum-singularity-whisper-key-v1" ‖ slot ‖ kind ‖ from_sid ‖ to_sid ‖ epoch ‖ len16(kem) ‖ kem ‖ wrapped`
///
/// The signed payload of a key message for a whisper target (slot 1..=9).
/// It names no channel: sender and recipient stand in different ones. The
/// sender signs the kind the server told it for this recipient; the
/// recipient verifies with the kind the server announced to it, so a key
/// signed for another kind does not verify. Total like [`key_sig_payload`]:
/// `None` for a slot that is no whisper target or for wrong lengths.
pub fn whisper_key_sig_payload(
    slot: u8,
    kind: WhisperKind,
    from_sid: &[u8; 8],
    to_sid: &[u8; 8],
    epoch: u32,
    kem: Option<&[u8]>,
    wrapped: &[u8],
) -> Option<Vec<u8>> {
    if !is_whisper_slot(slot) {
        return None;
    }
    let kem = match kem {
        Some(k) if k.len() == KEM_CT_LEN => k,
        Some(_) => return None,
        None => &[],
    };
    if wrapped.len() != WRAPPED_KEY_LEN {
        return None;
    }
    let kem_len = u16::try_from(kem.len()).ok()?;
    let mut v = Vec::new();
    v.extend_from_slice(WHISPER_KEY_SIG_LABEL);
    v.push(slot);
    v.push(kind_byte(kind));
    v.extend_from_slice(from_sid);
    v.extend_from_slice(to_sid);
    v.extend_from_slice(&epoch.to_be_bytes());
    v.extend_from_slice(&kem_len.to_be_bytes());
    v.extend_from_slice(kem);
    v.extend_from_slice(wrapped);
    Some(v)
}

/// `b"subraum-singularity-whisper-frame-v1" ‖ sender_user_id ‖ 0 ‖ sender_sid ‖ slot ‖ epoch`
///
/// The AAD of a whisper frame. The label keeps it apart from every
/// [`frame_aad`] (which starts with a channel id, a UUID). `sender` must not
/// contain a 0 byte.
pub fn whisper_frame_aad(sender: &str, sender_sid: &[u8; 8], slot: u8, epoch: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(WHISPER_FRAME_LABEL.len() + sender.len() + 1 + SID_LEN + 1 + 4);
    v.extend_from_slice(WHISPER_FRAME_LABEL);
    v.extend_from_slice(sender.as_bytes());
    v.push(0);
    v.extend_from_slice(sender_sid);
    v.push(slot);
    v.extend_from_slice(&epoch.to_be_bytes());
    v
}

/// `b"subraum-singularity-voice-wrap-v1" ‖ slot`: the HKDF info that derives
/// the key wrapping sender keys of one slot from a pair key. Every slot has
/// its own epoch chain, so under one shared wrap key two slots would reuse
/// the epoch nonce.
pub fn wrap_info(slot: u8) -> Vec<u8> {
    let mut v = WRAP_LABEL.to_vec();
    v.push(slot);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datagram_round_trip_and_tamper() {
        let (k, sid) = ([7u8; 32], [1u8; 8]);
        let mut body = vec![];
        encode_body(&Body::Ping, &mut body);
        let d = seal_datagram(&k, &sid, 9, &body);
        assert_eq!(d.len(), body.len() + OUTER_OVERHEAD);
        assert_eq!(peek_sid(&d), Some(sid));
        assert_eq!(open_datagram(&k, &d), Some((sid, 9, body.clone())));
        let mut bad = d.clone();
        bad[9] ^= 1; // counter is authenticated
        assert_eq!(open_datagram(&k, &bad), None);
        assert_eq!(open_datagram(&[8u8; 32], &d), None);
    }

    #[test]
    fn sid_is_authenticated() {
        let d = seal_datagram(&[7; 32], &[1; 8], 3, b"\x05");
        let mut bad = d.clone();
        bad[0] ^= 1;
        assert_eq!(open_datagram(&[7; 32], &bad), None);
        let mut bad = d;
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert_eq!(open_datagram(&[7; 32], &bad), None);
    }

    #[test]
    fn directions_use_different_keys_so_equal_counters_never_share_a_nonce() {
        let a = seal_datagram(&[1; 32], &[0; 8], 0, b"\x05");
        let b = seal_datagram(&[2; 32], &[0; 8], 0, b"\x06");
        assert_ne!(a[16..], b[16..]);
    }

    #[test]
    fn probe_is_not_smaller_than_the_cookie_reply() {
        let (mut p, mut c) = (vec![], vec![]);
        encode_body(&Body::Probe, &mut p);
        encode_body(&Body::Cookie([0; 16]), &mut c);
        assert!(p.len() >= c.len());
    }

    #[test]
    fn every_body_kind_round_trips() {
        let sealed = [9u8; 40];
        let inner = Inner { e2e: true, epoch: epoch(2, 7), counter: 11, sealed: &sealed };
        let mut entry = vec![];
        encode_inner(&inner, &mut entry);
        let bundle = pack_bundles(std::iter::once((3u16, 4u8, entry.as_slice())), 1000).remove(0);
        let Some(Body::Bundle(raw)) = parse_body(&bundle) else { panic!() };
        let all = [
            Body::Probe,
            Body::Cookie([1; 16]),
            Body::CookieEcho([2; 16]),
            Body::Ready,
            Body::Ping,
            Body::Pong,
            Body::Frame { target: TARGET_CHANNEL, inner: inner.clone() },
            Body::Bundle(raw),
        ];
        for b in &all {
            let mut v = vec![];
            encode_body(b, &mut v);
            assert_eq!(parse_body(&v).as_ref(), Some(b));
        }
        assert_eq!(bundle_entries(raw).collect::<Vec<_>>(), vec![(3, 4, inner)]);
    }

    #[test]
    fn fixed_size_bodies_reject_wrong_length_and_unknown_kinds() {
        assert!(parse_body(&[KIND_PING, 0]).is_none());
        assert!(parse_body(&[KIND_COOKIE; 16]).is_none());
        let mut probe = vec![KIND_PROBE];
        probe.extend([0u8; 23]);
        assert!(parse_body(&probe).is_none());
        probe.push(1);
        assert!(parse_body(&probe).is_none(), "probe padding must be zero");
        assert!(parse_body(&[0x7f]).is_none());
        assert!(parse_body(&[]).is_none());
    }

    #[test]
    fn bundles_respect_the_size_limit_and_lose_nothing() {
        let inner = {
            let mut v = vec![];
            encode_inner(&Inner { e2e: true, epoch: epoch(1, 0), counter: 5, sealed: &[0u8; 96] }, &mut v);
            v
        };
        let frames: Vec<(u16, u8, &[u8])> = (0..99u16).map(|i| (i, TARGET_CHANNEL, inner.as_slice())).collect();
        let max = MAX_DATAGRAM_BYTES - OUTER_OVERHEAD;
        let bodies = pack_bundles(frames.iter().cloned(), max);
        assert!(bodies.iter().all(|b| b.len() <= max));
        assert!(bodies.len() <= 11, "99 entries of 110 bytes fit in 11 datagrams, got {}", bodies.len());
        let mut seen = vec![];
        for b in &bodies {
            let Some(Body::Bundle(x)) = parse_body(b) else { panic!() };
            seen.extend(bundle_entries(x).map(|(s, _, _)| s));
        }
        assert_eq!(seen, (0..99).collect::<Vec<u16>>());
    }

    #[test]
    fn bundle_iteration_stops_at_the_first_malformed_entry() {
        let mut good = vec![];
        encode_inner(&Inner { e2e: false, epoch: 1, counter: 1, sealed: &[0u8; 16] }, &mut good);
        let mut b = vec![];
        b.extend(1u16.to_be_bytes());
        b.push(0);
        b.extend((good.len() as u16).to_be_bytes());
        b.extend(&good);
        b.extend(2u16.to_be_bytes());
        b.push(0);
        b.extend(500u16.to_be_bytes()); // claims more than is there
        b.extend(&good);
        b.extend(3u16.to_be_bytes());
        b.push(0);
        b.extend((good.len() as u16).to_be_bytes());
        b.extend(&good);
        assert_eq!(bundle_entries(&b).map(|(s, _, _)| s).collect::<Vec<_>>(), vec![1]);
    }

    fn entry(speaker: u16, slot: u8, inner: &[u8]) -> Vec<u8> {
        let mut b = speaker.to_be_bytes().to_vec();
        b.push(slot);
        b.extend((inner.len() as u16).to_be_bytes());
        b.extend(inner);
        b
    }

    #[test]
    fn bundle_round_trip_keeps_the_slot() {
        let mut inner = vec![];
        encode_inner(&Inner { e2e: true, epoch: 1, counter: 1, sealed: &[0u8; 16] }, &mut inner);
        let frames = [(7u16, TARGET_CHANNEL, inner.as_slice()), (300, 3, inner.as_slice()), (9, TARGET_COMMAND, inner.as_slice())];
        let bodies = pack_bundles(frames.iter().cloned(), 1000);
        assert_eq!(bodies.len(), 1);
        let Some(Body::Bundle(raw)) = parse_body(&bodies[0]) else { panic!() };
        assert_eq!(bundle_entries(raw).map(|(s, slot, _)| (s, slot)).collect::<Vec<_>>(), vec![(7, 0), (300, 3), (9, 9)]);
        assert_eq!(raw, [entry(7, 0, &inner), entry(300, 3, &inner), entry(9, 9, &inner)].concat());
    }

    #[test]
    fn bundle_entry_with_a_bad_slot_stops_the_iteration() {
        let mut inner = vec![];
        encode_inner(&Inner { e2e: true, epoch: 1, counter: 1, sealed: &[0u8; 16] }, &mut inner);
        let b = [entry(1, 2, &inner), entry(2, 10, &inner), entry(3, 0, &inner)].concat();
        assert_eq!(bundle_entries(&b).map(|(s, _, _)| s).collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn frame_with_slot_above_9_is_rejected() {
        let inner = Inner { e2e: true, epoch: 1, counter: 1, sealed: &[0u8; 16] };
        for slot in 0..=u8::MAX {
            let mut v = vec![KIND_FRAME, slot];
            encode_inner(&inner, &mut v);
            assert_eq!(parse_body(&v).is_some(), slot <= TARGET_COMMAND, "slot {slot}");
        }
        assert!(!is_whisper_slot(0) && is_whisper_slot(1) && is_whisper_slot(9) && !is_whisper_slot(10));
        assert!(!is_list_slot(0) && is_list_slot(1) && is_list_slot(8) && !is_list_slot(9));
    }

    #[test]
    fn whisper_aad_differs_by_slot_sender_sid_and_epoch() {
        let base = whisper_frame_aad("u1", &[1; 8], 3, 7);
        assert_each_field_matters(
            &base,
            &[
                whisper_frame_aad("u2", &[1; 8], 3, 7),
                whisper_frame_aad("u1", &[2; 8], 3, 7),
                whisper_frame_aad("u1", &[1; 8], 4, 7),
                whisper_frame_aad("u1", &[1; 8], 3, 8),
            ],
        );
        let mut want = b"subraum-singularity-whisper-frame-v1u1\0".to_vec();
        want.extend([1u8; 8]);
        want.push(3);
        want.extend(7u32.to_be_bytes());
        assert_eq!(base, want);
    }

    #[test]
    fn whisper_and_channel_aad_never_collide() {
        // A channel AAD starts with a channel id (a server-generated UUID),
        // a whisper AAD with the label. Even a channel id shaped like the
        // label gives other bytes: its two separators sit elsewhere.
        let w = whisper_frame_aad("u", &[1; 8], 1, 0);
        assert!(w.starts_with(WHISPER_FRAME_LABEL));
        for e2e in [false, true] {
            assert_ne!(frame_aad("c", "u", &[1; 8], e2e, 0), w);
            assert_ne!(frame_aad("subraum-singularity-whisper-frame-v1u", "", &[1; 8], e2e, 0), w);
        }
    }

    #[test]
    fn whisper_key_payload_binds_slot_and_kind() {
        let kem = [5u8; KEM_CT_LEN];
        let wrapped = [6u8; WRAPPED_KEY_LEN];
        let p = |slot, kind, from: u8, to: u8, epoch, kem: Option<&[u8]>| {
            whisper_key_sig_payload(slot, kind, &[from; 8], &[to; 8], epoch, kem, &wrapped).unwrap()
        };
        let base = p(2, WhisperKind::Direct, 1, 2, 9, Some(&kem));
        assert_each_field_matters(
            &base,
            &[
                p(3, WhisperKind::Direct, 1, 2, 9, Some(&kem)),
                p(2, WhisperKind::Announce, 1, 2, 9, Some(&kem)),
                p(2, WhisperKind::Command, 1, 2, 9, Some(&kem)),
                p(2, WhisperKind::Direct, 3, 2, 9, Some(&kem)),
                p(2, WhisperKind::Direct, 1, 3, 9, Some(&kem)),
                p(2, WhisperKind::Direct, 1, 2, 10, Some(&kem)),
                p(2, WhisperKind::Direct, 1, 2, 9, None),
            ],
        );
        assert!(base.starts_with(b"subraum-singularity-whisper-key-v1\x02\x01"));
        // Never the bytes of a channel key message.
        assert_ne!(Some(base), key_sig_payload("c", &[1; 8], &[2; 8], 9, Some(&kem), &wrapped));
    }

    #[test]
    fn whisper_key_payload_is_total() {
        let wrapped = [6u8; WRAPPED_KEY_LEN];
        let ok = |slot| whisper_key_sig_payload(slot, WhisperKind::Direct, &[1; 8], &[2; 8], 1, None, &wrapped).is_some();
        assert!(!ok(0) && ok(1) && ok(9) && !ok(10) && !ok(255));
        assert!(whisper_key_sig_payload(1, WhisperKind::Direct, &[1; 8], &[2; 8], 1, Some(&[0u8; 5]), &wrapped).is_none());
        assert!(whisper_key_sig_payload(1, WhisperKind::Direct, &[1; 8], &[2; 8], 1, None, &wrapped[1..]).is_none());
        assert!(whisper_key_sig_payload(1, WhisperKind::Direct, &[1; 8], &[2; 8], 1, None, &[]).is_none());
    }

    #[test]
    fn wrap_info_differs_per_slot() {
        let all: Vec<Vec<u8>> = (0..=TARGET_COMMAND).map(wrap_info).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(a.starts_with(b"subraum-singularity-voice-wrap-v1"));
            assert!(all.iter().skip(i + 1).all(|b| b != a));
        }
    }

    #[test]
    fn inner_rejects_oversized_and_truncated() {
        assert!(parse_inner(&[0u8; 8]).is_none());
        let mut v = vec![0u8; 9];
        v.extend(vec![0u8; MAX_OPUS_BYTES + 17]);
        assert!(parse_inner(&v).is_none());
    }

    #[test]
    fn inner_size_bounds_and_flags() {
        let mut v = vec![0u8; 9 + 15];
        assert!(parse_inner(&v).is_none(), "sealed shorter than a tag");
        v.push(0);
        assert!(parse_inner(&v).is_some());
        let mut max = vec![0u8; 9 + MAX_OPUS_BYTES + 16];
        assert!(parse_inner(&max).is_some());
        max[0] = 0x02;
        assert!(parse_inner(&max).is_none(), "unknown flag bits are rejected");
        max[0] = 0x01;
        assert!(parse_inner(&max).unwrap().e2e);
    }

    #[test]
    fn replay_window() {
        let mut w = ReplayWindow::new();
        assert!(w.check_and_set(5));
        assert!(!w.check_and_set(5));
        assert!(w.check_and_set(4));
        assert!(w.check_and_set(5000));
        assert!(!w.check_and_set(5000 - 1024));
    }

    #[test]
    fn replay_window_edges() {
        let mut w = ReplayWindow::new();
        assert!(w.check_and_set(0));
        assert!(!w.check_and_set(0));
        assert!(w.check_and_set(1023));
        // 1024 shares a bitmap slot with 0: advancing must clear it, and 0 is
        // now exactly out of the window.
        assert!(w.check_and_set(1024));
        assert!(!w.check_and_set(0));
        assert!(w.check_and_set(1), "1 was never seen and is still inside");
        assert!(!w.check_and_set(1));
        // A big jump forgets everything below the new window.
        assert!(w.check_and_set(1_000_000));
        assert!(w.check_and_set(1_000_000 - 1023));
        assert!(!w.check_and_set(1_000_000 - 1023));
        assert!(w.check_and_set(u64::MAX));
        assert!(!w.check_and_set(u64::MAX));
    }

    #[test]
    fn epoch_packing() {
        assert_eq!(epoch_parts(epoch(3, 9)), (3, 9));
        assert!(epoch(4, 0) > epoch(3, 65535));
    }

    #[test]
    fn sid_parsing() {
        assert_eq!(parse_sid("00112233aabbccdd").unwrap()[4], 0xaa);
        assert!(parse_sid("00112233AABBCCDD").is_none());
        assert!(parse_sid("0011").is_none());
        assert!(parse_sid("00112233aabbccdg").is_none());
        assert!(parse_sid("00112233aabbccdd0").is_none());
    }

    /// Flips each argument in turn and requires the output to change.
    fn assert_each_field_matters(base: &[u8], variants: &[Vec<u8>]) {
        for (i, v) in variants.iter().enumerate() {
            assert_ne!(v.as_slice(), base, "field {i} does not affect the payload");
        }
    }

    #[test]
    fn kem_sig_payload_layout() {
        let base = kem_sig_payload("ch", &[1; 8], &[2, 3]);
        let mut want = b"subraum-singularity-voice-kem-v1".to_vec();
        want.extend(b"ch\0");
        want.extend([1; 8]);
        want.extend([2, 3]);
        assert_eq!(base, want);
        assert_each_field_matters(
            &base,
            &[
                kem_sig_payload("cx", &[1; 8], &[2, 3]),
                kem_sig_payload("ch", &[9; 8], &[2, 3]),
                kem_sig_payload("ch", &[1; 8], &[2, 4]),
            ],
        );
    }

    #[test]
    fn key_sig_payload_layout() {
        let (kem, wrapped) = ([5u8; KEM_CT_LEN], [7u8; WRAPPED_KEY_LEN]);
        let (kem2, wrapped2) = ([6u8; KEM_CT_LEN], [8u8; WRAPPED_KEY_LEN]);
        let build = |ch: &str, from: u8, to: u8, ep: u32, kem: Option<&[u8]>, wrapped: &[u8]| {
            key_sig_payload(ch, &[from; 8], &[to; 8], ep, kem, wrapped).unwrap()
        };
        let base = build("ch", 1, 2, 0x0102_0304, Some(&kem), &wrapped);
        let mut want = b"subraum-singularity-voice-key-v1".to_vec();
        want.extend(b"ch\0");
        want.extend([1; 8]);
        want.extend([2; 8]);
        want.extend([1, 2, 3, 4]);
        want.extend((KEM_CT_LEN as u16).to_be_bytes());
        want.extend(kem);
        want.extend(wrapped);
        assert_eq!(base, want);
        assert_each_field_matters(
            &base,
            &[
                build("cx", 1, 2, 0x0102_0304, Some(&kem), &wrapped),
                build("ch", 9, 2, 0x0102_0304, Some(&kem), &wrapped),
                build("ch", 1, 9, 0x0102_0304, Some(&kem), &wrapped),
                build("ch", 1, 2, 0x0102_0305, Some(&kem), &wrapped),
                build("ch", 1, 2, 0x0102_0304, Some(&kem2), &wrapped),
                build("ch", 1, 2, 0x0102_0304, Some(&kem), &wrapped2),
                build("ch", 1, 2, 0x0102_0304, None, &wrapped),
            ],
        );
        // An absent kem is a zero length prefix and no bytes.
        let none = build("ch", 1, 2, 0x0102_0304, None, &wrapped);
        let mut want_none = want[..want.len() - 2 - KEM_CT_LEN - WRAPPED_KEY_LEN].to_vec();
        want_none.extend([0, 0]);
        want_none.extend(wrapped);
        assert_eq!(none, want_none);
    }

    #[test]
    fn key_sig_payload_rejects_wrong_lengths_without_panicking() {
        let wrapped = [7u8; WRAPPED_KEY_LEN];
        let huge = vec![0u8; 70_000];
        assert!(key_sig_payload("ch", &[1; 8], &[2; 8], 1, Some(&huge), &wrapped).is_none());
        assert!(key_sig_payload("ch", &[1; 8], &[2; 8], 1, Some(&[0u8; KEM_CT_LEN - 1]), &wrapped).is_none());
        assert!(key_sig_payload("ch", &[1; 8], &[2; 8], 1, Some(&[]), &wrapped).is_none());
        assert!(key_sig_payload("ch", &[1; 8], &[2; 8], 1, None, &wrapped[1..]).is_none());
        assert!(key_sig_payload("ch", &[1; 8], &[2; 8], 1, None, &huge).is_none());
        assert!(key_sig_payload("ch", &[1; 8], &[2; 8], 1, None, &[]).is_none());
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "cannot fit")]
    fn pack_bundles_flags_an_entry_that_cannot_fit_in_debug_builds() {
        let inner = [0u8; 200];
        let _ = pack_bundles(std::iter::once((1u16, 0u8, &inner[..])), 100);
    }

    #[test]
    fn frame_aad_layout() {
        let base = frame_aad("ch", "u1", &[1; 8], true, 0x0a0b_0c0d);
        let mut want = b"ch\0u1\0".to_vec();
        want.extend([1; 8]);
        want.extend([1, 0x0a, 0x0b, 0x0c, 0x0d]);
        assert_eq!(base, want);
        assert_each_field_matters(
            &base,
            &[
                frame_aad("cx", "u1", &[1; 8], true, 0x0a0b_0c0d),
                frame_aad("ch", "u2", &[1; 8], true, 0x0a0b_0c0d),
                frame_aad("ch", "u1", &[2; 8], true, 0x0a0b_0c0d),
                frame_aad("ch", "u1", &[1; 8], false, 0x0a0b_0c0d),
                frame_aad("ch", "u1", &[1; 8], true, 0x0a0b_0c0e),
            ],
        );
    }

    #[test]
    fn parsers_never_panic_on_garbage() {
        let mut seed: u32 = 0x1234_5678;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        };
        for len in 0..64 {
            let patterns: Vec<Vec<u8>> = vec![
                vec![0u8; len],
                vec![0xffu8; len],
                (0..len).map(|_| next()).collect(),
                (0..len).map(|i| [KIND_FRAME, KIND_BUNDLE, 0, 0xff][i % 4]).collect(),
            ];
            for mut p in patterns {
                for kind in [None, Some(KIND_FRAME), Some(KIND_BUNDLE), Some(KIND_PROBE)] {
                    if let (Some(k), Some(first)) = (kind, p.first_mut()) {
                        *first = k;
                    }
                    let _ = parse_body(&p);
                    let _ = parse_inner(&p);
                    let _ = open_datagram(&[0; 32], &p);
                    let _ = peek_sid(&p);
                    let _ = bundle_entries(&p).count();
                }
            }
        }
    }
}
