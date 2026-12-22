//! Hybrid X25519 + ML-KEM-768 key encapsulation for voice sessions.
//!
//! Public key: x25519 public (32) ‖ ML-KEM-768 encapsulation key (1184), the
//! same layout as `Identity::kem_pub`. Ciphertext: x25519 ephemeral public
//! (32) ‖ ML-KEM-768 ciphertext (1088). Shared secret (32), X-Wing style:
//! HKDF-SHA256(ikm = ss_kem ‖ ss_x ‖ eph_x_pub ‖ recipient_x_pub,
//! info = "subraum-singularity-voice-kem-combine-v1"). The ML-KEM ciphertext
//! is not hashed in: ML-KEM-768 is ciphertext-binding via its FO transform.
//! Every function here faces the network: malformed input yields `None`,
//! never a panic.

use hkdf::Hkdf;
use ml_kem::kem::{Decapsulate, Encapsulate};
use ml_kem::{Ciphertext, EncodedSizeUser, KemCore, MlKem768};
use rand_core::OsRng;
use sha2::Sha256;
use singularity_protocol::voice::KEM_CT_LEN;
use singularity_protocol::KEM_PUB_LEN;
use x25519_dalek::{EphemeralSecret, PublicKey, SharedSecret, StaticSecret};
use zeroize::{Zeroize, Zeroizing};

type Dk = <MlKem768 as KemCore>::DecapsulationKey;
type Ek = <MlKem768 as KemCore>::EncapsulationKey;

const X_LEN: usize = 32;
const PAIR_INFO: &[u8] = b"subraum-singularity-voice-pair-v1";
const COMBINE_INFO: &[u8] = b"subraum-singularity-voice-kem-combine-v1";

/// A key pair for one voice session. Never serialized; deliberately no
/// `Debug` or `Clone`. Both fields zeroize themselves on drop
/// (`StaticSecret` and the ML-KEM `DecapsulationKey` implement `ZeroizeOnDrop`).
pub struct SessionKem {
    x: StaticSecret,
    dk: Dk,
}

impl SessionKem {
    pub fn generate() -> SessionKem {
        let (dk, _ek) = MlKem768::generate(&mut OsRng);
        SessionKem { x: StaticSecret::random_from_rng(OsRng), dk }
    }

    /// x25519 public (32) ‖ ML-KEM-768 encapsulation key (1184).
    pub fn public(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(KEM_PUB_LEN);
        out.extend_from_slice(PublicKey::from(&self.x).as_bytes());
        out.extend_from_slice(&self.dk.encapsulation_key().as_bytes());
        out
    }

    /// Shared secret for a ciphertext made by `encapsulate` to `self.public()`.
    /// `None` if `ct` is not `KEM_CT_LEN` bytes or the x25519 result is all zero.
    /// A well-sized but foreign ciphertext yields an unrelated secret
    /// (ML-KEM implicit rejection), never an error.
    pub fn decapsulate(&self, ct: &[u8]) -> Option<Zeroizing<[u8; 32]>> {
        if ct.len() != KEM_CT_LEN {
            return None;
        }
        let eph: [u8; X_LEN] = ct[..X_LEN].try_into().ok()?;
        let ss_x = self.x.diffie_hellman(&PublicKey::from(eph));
        let ct_k = Ciphertext::<MlKem768>::try_from(&ct[X_LEN..]).ok()?;
        let ss_k = self.dk.decapsulate(&ct_k).ok()?;
        let recipient = PublicKey::from(&self.x);
        hybrid(ss_x, ss_k, &eph, recipient.as_bytes())
    }

    /// Same ML-KEM key, a different x25519 key: lets tests isolate the
    /// x25519 binding.
    #[cfg(test)]
    fn with_new_x25519(&self) -> SessionKem {
        let mut enc = self.dk.as_bytes();
        let dk = Dk::from_bytes(&enc);
        enc.as_mut_slice().zeroize();
        SessionKem { x: StaticSecret::random_from_rng(OsRng), dk }
    }

    /// Same x25519 key, a new ML-KEM key: lets tests isolate the ML-KEM half.
    #[cfg(test)]
    fn with_new_ml_kem(&self) -> SessionKem {
        let (dk, _ek) = MlKem768::generate(&mut OsRng);
        let x = Zeroizing::new(self.x.to_bytes());
        SessionKem { x: StaticSecret::from(*x), dk }
    }

    /// Rebuild from an `Identity`'s `kem_sk` (x25519 secret ‖ ML-KEM dk), to
    /// test that `Identity::kem_pub` interoperates.
    #[cfg(test)]
    fn from_identity_kem_sk(kem_sk: &[u8]) -> SessionKem {
        let x: [u8; X_LEN] = kem_sk[..X_LEN].try_into().unwrap();
        let dk = Dk::from_bytes(&ml_kem::Encoded::<Dk>::try_from(&kem_sk[X_LEN..]).unwrap());
        SessionKem { x: StaticSecret::from(x), dk }
    }

    /// An exact copy, so other modules' tests can vary one property of a
    /// session at a time.
    #[cfg(test)]
    pub(crate) fn duplicate(&self) -> SessionKem {
        let mut enc = self.dk.as_bytes();
        let dk = Dk::from_bytes(&enc);
        enc.as_mut_slice().zeroize();
        let x = Zeroizing::new(self.x.to_bytes());
        SessionKem { x: StaticSecret::from(*x), dk }
    }
}

/// Encapsulate to a peer's `SessionKem::public()` (or `Identity::kem_pub`).
/// Returns `(ciphertext, shared secret)`; `None` unless `peer_pub` is
/// `KEM_PUB_LEN` bytes, both halves are canonically encoded and the
/// x25519 result is not all zero.
pub fn encapsulate(peer_pub: &[u8]) -> Option<(Vec<u8>, Zeroizing<[u8; 32]>)> {
    if peer_pub.len() != KEM_PUB_LEN {
        return None;
    }
    let peer_x: [u8; X_LEN] = peer_pub[..X_LEN].try_into().ok()?;
    // Both sides hash the recipient's x25519 bytes; the decapsulating side
    // uses its canonical encoding, so a non-canonical one would silently
    // disagree.
    if !x25519_canonical(&peer_x) {
        return None;
    }
    let ek_bytes = &peer_pub[X_LEN..];
    let ek = Ek::from_bytes(&ml_kem::Encoded::<Ek>::try_from(ek_bytes).ok()?);
    // FIPS 203 modulus check: decoding reduces mod q, so a non-canonical
    // key does not survive the round trip.
    if ek.as_bytes().as_slice() != ek_bytes {
        return None;
    }
    let eph = EphemeralSecret::random_from_rng(OsRng);
    let eph_pub = PublicKey::from(&eph);
    let ss_x = eph.diffie_hellman(&PublicKey::from(peer_x));
    let (ct_k, ss_k) = ek.encapsulate(&mut OsRng).ok()?;
    let shared = hybrid(ss_x, ss_k, eph_pub.as_bytes(), &peer_x)?;
    let mut ct = Vec::with_capacity(KEM_CT_LEN);
    ct.extend_from_slice(eph_pub.as_bytes());
    ct.extend_from_slice(&ct_k);
    Some((ct, shared))
}

/// Little-endian x25519 u-coordinate: bit 255 clear and value < 2^255 - 19.
/// Public data, so not constant time.
fn x25519_canonical(b: &[u8; X_LEN]) -> bool {
    if b[31] & 0x80 != 0 {
        return false;
    }
    // With bit 255 clear, the only values >= p are 0x7fff..ff[ed..ff].
    let at_least_p = b[31] == 0x7f && b[1..31].iter().all(|&v| v == 0xff) && b[0] >= 0xed;
    !at_least_p
}

/// Hybrid step: `None` for a non-contributory (low-order) x25519 result,
/// else `combine`. Zeroizes the ML-KEM shared key; `SharedSecret` zeroizes
/// itself on drop.
fn hybrid(
    ss_x: SharedSecret,
    mut ss_k: ml_kem::SharedKey<MlKem768>,
    eph_x_pub: &[u8; X_LEN],
    recipient_x_pub: &[u8; X_LEN],
) -> Option<Zeroizing<[u8; 32]>> {
    let out = if ss_x.was_contributory() {
        let mut k = Zeroizing::new([0u8; 32]);
        k.copy_from_slice(&ss_k);
        Some(combine(&k, ss_x.as_bytes(), eph_x_pub, recipient_x_pub))
    } else {
        None
    };
    ss_k.as_mut_slice().zeroize();
    out
}

/// HKDF-SHA256(salt = none, ikm = ss_kem ‖ ss_x ‖ eph_x_pub ‖ recipient_x_pub,
/// info = "subraum-singularity-voice-kem-combine-v1") -> 32 bytes.
fn combine(
    ss_kem: &[u8; 32],
    ss_x: &[u8; 32],
    eph_x_pub: &[u8; X_LEN],
    recipient_x_pub: &[u8; X_LEN],
) -> Zeroizing<[u8; 32]> {
    let mut ikm = Zeroizing::new([0u8; 4 * 32]);
    ikm[..32].copy_from_slice(ss_kem);
    ikm[32..64].copy_from_slice(ss_x);
    ikm[64..96].copy_from_slice(eph_x_pub);
    ikm[96..].copy_from_slice(recipient_x_pub);
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(None, ikm.as_slice())
        .expand(COMBINE_INFO, out.as_mut_slice())
        .expect("32 bytes is a valid HKDF-SHA256 output length");
    out
}

/// HKDF-SHA256(salt = from_sid ‖ to_sid, ikm = shared,
/// info = "subraum-singularity-voice-pair-v1") -> 32 bytes.
pub fn pair_key(shared: &[u8; 32], from_sid: &[u8; 8], to_sid: &[u8; 8]) -> Zeroizing<[u8; 32]> {
    let mut salt = [0u8; 16];
    salt[..8].copy_from_slice(from_sid);
    salt[8..].copy_from_slice(to_sid);
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(&salt), shared)
        .expand(PAIR_INFO, out.as_mut_slice())
        .expect("32 bytes is a valid HKDF-SHA256 output length");
    out
}

/// The key that wraps sender keys of one `slot` under a pair key:
/// HKDF-SHA256(ikm = pair, info = "subraum-singularity-voice-wrap-v1" ‖ slot).
/// A wrapped key is sealed with its epoch as the nonce, and every slot has
/// its own epoch chain: under one shared wrap key two slots would use the
/// same (key, nonce) for different plaintexts. Slot 0 goes through it too.
pub fn wrap_key(pair: &[u8; 32], slot: u8) -> Zeroizing<[u8; 32]> {
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(None, pair)
        .expand(&singularity_protocol::voice::wrap_info(slot), out.as_mut_slice())
        .expect("32 bytes is a valid HKDF-SHA256 output length");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_core::RngCore;

    #[test]
    fn wrap_keys_differ_per_slot_and_from_the_pair() {
        let pair = [7u8; 32];
        let keys: Vec<[u8; 32]> = (0..=9).map(|slot| *wrap_key(&pair, slot)).collect();
        for (i, a) in keys.iter().enumerate() {
            assert_ne!(*a, pair, "slot {i}: never the pair key itself");
            for b in &keys[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(*wrap_key(&pair, 3), keys[3], "deterministic");
        assert_ne!(*wrap_key(&[8u8; 32], 3), keys[3], "bound to the pair");
    }

    #[test]
    fn both_sides_derive_the_same_secret() {
        let b = SessionKem::generate();
        let (ct, s1) = encapsulate(&b.public()).unwrap();
        assert_eq!(ct.len(), KEM_CT_LEN);
        assert_eq!(*b.decapsulate(&ct).unwrap(), *s1);
    }

    #[test]
    fn another_key_pair_gets_a_different_secret() {
        let (b, c) = (SessionKem::generate(), SessionKem::generate());
        let (ct, s1) = encapsulate(&b.public()).unwrap();
        // ML-KEM implicit rejection, and the x25519 half differs too.
        assert_ne!(*c.decapsulate(&ct).unwrap(), *s1);
    }

    #[test]
    fn malformed_input_is_refused() {
        assert!(encapsulate(&[0u8; 10]).is_none());
        assert!(encapsulate(&[]).is_none());
        let b = SessionKem::generate();
        let p = b.public();
        assert!(encapsulate(&p[..KEM_PUB_LEN - 1]).is_none());
        assert!(encapsulate(&[p.as_slice(), &[0]].concat()).is_none());
        assert!(b.decapsulate(&[0u8; 100]).is_none());
        assert!(b.decapsulate(&[]).is_none());
        let (ct, _) = encapsulate(&p).unwrap();
        assert!(b.decapsulate(&ct[..KEM_CT_LEN - 1]).is_none());
        assert!(b.decapsulate(&[ct.as_slice(), &[0]].concat()).is_none());
    }

    #[test]
    fn non_canonical_ml_kem_key_is_refused() {
        // FIPS 203 modulus check: a coefficient >= q does not decode.
        let mut p = SessionKem::generate().public();
        p[32] = 0xff;
        p[33] |= 0x0f;
        assert!(encapsulate(&p).is_none());
    }

    #[test]
    fn random_ciphertext_never_panics() {
        let b = SessionKem::generate();
        let (_, s1) = encapsulate(&b.public()).unwrap();
        for _ in 0..16 {
            let mut ct = vec![0u8; KEM_CT_LEN];
            OsRng.fill_bytes(&mut ct);
            if let Some(s) = b.decapsulate(&ct) {
                assert_ne!(*s, *s1);
            }
        }
    }

    #[test]
    fn low_order_x25519_point_is_refused() {
        let b = SessionKem::generate();
        // Valid ML-KEM half, all-zero x25519 public key.
        let mut p = b.public();
        p[..32].fill(0);
        assert!(encapsulate(&p).is_none());
        // Valid ML-KEM ciphertext, all-zero x25519 ephemeral key.
        let (mut ct, _) = encapsulate(&b.public()).unwrap();
        ct[..32].fill(0);
        assert!(b.decapsulate(&ct).is_none());
    }

    #[test]
    fn secret_is_bound_to_the_ephemeral_and_recipient_keys() {
        let b = SessionKem::generate();
        let (ct, s1) = encapsulate(&b.public()).unwrap();
        // One flipped bit in the x25519 ephemeral public key.
        let mut bad = ct.clone();
        bad[0] ^= 0x01;
        if let Some(s) = b.decapsulate(&bad) {
            assert_ne!(*s, *s1);
        }
        // Same ML-KEM key, different x25519 key: the ML-KEM half still
        // decapsulates correctly, the combined secret must not match.
        let c = b.with_new_x25519();
        assert_eq!(c.public()[32..], b.public()[32..]);
        assert_ne!(c.public()[..32], b.public()[..32]);
        assert_ne!(*c.decapsulate(&ct).unwrap(), *s1);
        assert_eq!(*b.decapsulate(&ct).unwrap(), *s1);
    }

    #[test]
    fn combine_depends_on_each_input() {
        let base = *combine(&[1; 32], &[2; 32], &[3; 32], &[4; 32]);
        assert_ne!(*combine(&[9; 32], &[2; 32], &[3; 32], &[4; 32]), base);
        assert_ne!(*combine(&[1; 32], &[9; 32], &[3; 32], &[4; 32]), base);
        assert_ne!(*combine(&[1; 32], &[2; 32], &[9; 32], &[4; 32]), base);
        assert_ne!(*combine(&[1; 32], &[2; 32], &[3; 32], &[9; 32]), base);
    }

    #[test]
    fn combine_known_answer_pins_order_and_label() {
        let mut ikm = Vec::new();
        for b in [1u8, 2, 3, 4] {
            ikm.extend_from_slice(&[b; 32]);
        }
        let mut want = [0u8; 32];
        hkdf::Hkdf::<sha2::Sha256>::new(None, &ikm)
            .expand(b"subraum-singularity-voice-kem-combine-v1", &mut want)
            .unwrap();
        assert_eq!(*combine(&[1; 32], &[2; 32], &[3; 32], &[4; 32]), want);
    }

    #[test]
    fn ml_kem_half_is_in_the_secret() {
        // Same ephemeral key (so same ss_x), different ML-KEM ciphertext.
        let b = SessionKem::generate();
        let (ct1, s1) = encapsulate(&b.public()).unwrap();
        let (ct2, s2) = encapsulate(&b.public()).unwrap();
        let spliced = [&ct1[..32], &ct2[32..]].concat();
        let s = b.decapsulate(&spliced).unwrap();
        assert_ne!(*s, *s1);
        assert_ne!(*s, *s2);
        // Same x25519 key, different ML-KEM key, same ciphertext.
        let c = b.with_new_ml_kem();
        assert_eq!(c.public()[..32], b.public()[..32]);
        assert_ne!(*c.decapsulate(&ct1).unwrap(), *s1);
    }

    #[test]
    fn non_canonical_x25519_key_is_refused() {
        let b = SessionKem::generate();
        let mut p = b.public();
        p[31] |= 0x80;
        assert!(encapsulate(&p).is_none());
        // p itself (2^255 - 19) and p + 1.
        for low in [0xedu8, 0xee] {
            let mut q = b.public();
            q[0] = low;
            q[1..31].fill(0xff);
            q[31] = 0x7f;
            assert!(encapsulate(&q).is_none());
        }
        assert!(x25519_canonical(&{
            let mut k = [0xffu8; 32];
            k[0] = 0xec; // p - 1
            k[31] = 0x7f;
            k
        }));
    }

    #[test]
    fn pair_key_binds_both_sessions_and_the_direction() {
        let s = [9u8; 32];
        assert_ne!(*pair_key(&s, &[1; 8], &[2; 8]), *pair_key(&s, &[2; 8], &[1; 8]));
        assert_ne!(*pair_key(&s, &[1; 8], &[2; 8]), *pair_key(&s, &[1; 8], &[3; 8]));
        assert_eq!(*pair_key(&s, &[1; 8], &[2; 8]), *pair_key(&s, &[1; 8], &[2; 8]));
        assert_ne!(*pair_key(&s, &[1; 8], &[2; 8]), *pair_key(&[8u8; 32], &[1; 8], &[2; 8]));
    }

    #[test]
    fn public_key_layout_matches_the_identity_layout() {
        let b = SessionKem::generate();
        let p = b.public();
        assert_eq!(p.len(), KEM_PUB_LEN);
        assert_eq!(p, b.public());
        assert_ne!(p, SessionKem::generate().public());
        let id = crate::identity::Identity::generate();
        let (ct, s1) = encapsulate(&id.kem_pub()).unwrap();
        let (_, kem_sk) = id.secret_parts();
        let session = SessionKem::from_identity_kem_sk(kem_sk);
        assert_eq!(session.public(), id.kem_pub());
        assert_eq!(*session.decapsulate(&ct).unwrap(), *s1);
    }
}
