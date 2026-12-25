//! Per-server key material: an Ed25519 signing key and a hybrid
//! X25519 + ML-KEM-768 key-agreement key.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use ml_kem::{EncodedSizeUser, KemCore, MlKem768};
use rand_core::{OsRng, RngCore};
use singularity_protocol::member_fingerprint;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

const X_LEN: usize = 32;
const DK_PKE_LEN: usize = 1152;
const EK_LEN: usize = 1184;
/// FIPS 203 decapsulation key: dk_pke || ek || H(ek) || z.
const DK_LEN: usize = DK_PKE_LEN + EK_LEN + 32 + 32;
const KEM_SK_LEN: usize = X_LEN + DK_LEN;

/// Secret half of one identity. Deliberately no `Debug`, `Clone` or `Serialize`.
/// Fields are private; every instance has valid lengths, so no method panics.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct Identity {
    sign_sk: [u8; 32],
    /// x25519 secret (32) || ML-KEM-768 decapsulation key (2400).
    kem_sk: Vec<u8>,
}

impl Identity {
    pub fn generate() -> Identity {
        let mut seed = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(seed.as_mut_slice());
        let sign = SigningKey::from_bytes(&seed);
        let x = StaticSecret::random();
        let (dk, _ek) = MlKem768::generate(&mut OsRng);
        let x_bytes = Zeroizing::new(x.to_bytes());
        let mut dk_bytes = dk.as_bytes();
        let mut kem_sk = Vec::with_capacity(KEM_SK_LEN);
        kem_sk.extend_from_slice(x_bytes.as_slice());
        kem_sk.extend_from_slice(dk_bytes.as_slice());
        dk_bytes.as_mut_slice().zeroize();
        // The public ML-KEM half is not stored: it is embedded in the dk encoding.
        Identity { sign_sk: sign.to_bytes(), kem_sk }
    }

    /// Rebuild from stored secrets; `None` unless both have exactly the right length.
    pub fn from_parts(sign_sk: &[u8], kem_sk: &[u8]) -> Option<Identity> {
        if kem_sk.len() != KEM_SK_LEN {
            return None;
        }
        let sign_sk: [u8; 32] = sign_sk.try_into().ok()?;
        let mut v = Vec::with_capacity(KEM_SK_LEN);
        v.extend_from_slice(kem_sk);
        Some(Identity { sign_sk, kem_sk: v })
    }

    /// Rebuild from the vault's base64 strings.
    pub fn from_b64(sign_sk: &str, kem_sk: &str) -> Option<Identity> {
        let s = Zeroizing::new(B64.decode(sign_sk).ok()?);
        let k = Zeroizing::new(B64.decode(kem_sk).ok()?);
        Identity::from_parts(&s, &k)
    }

    /// Secrets as base64 for the vault: `(sign_sk, kem_sk)`.
    pub fn to_b64(&self) -> (Zeroizing<String>, Zeroizing<String>) {
        (
            Zeroizing::new(B64.encode(self.sign_sk)),
            Zeroizing::new(B64.encode(&self.kem_sk)),
        )
    }

    /// Raw secrets `(sign_sk, kem_sk)`, for callers that must hand them to a crypto API.
    pub fn secret_parts(&self) -> (&[u8; 32], &[u8]) {
        (&self.sign_sk, &self.kem_sk)
    }

    pub fn sign_pub(&self) -> [u8; 32] {
        SigningKey::from_bytes(&self.sign_sk).verifying_key().to_bytes()
    }

    /// x25519 public (32) || ML-KEM-768 encapsulation key.
    pub fn kem_pub(&self) -> Vec<u8> {
        let mut x = Zeroizing::new([0u8; X_LEN]);
        x.copy_from_slice(&self.kem_sk[..X_LEN]);
        let mut out = PublicKey::from(&StaticSecret::from(*x)).as_bytes().to_vec();
        out.extend_from_slice(&self.kem_sk[X_LEN + DK_PKE_LEN..X_LEN + DK_PKE_LEN + EK_LEN]);
        out
    }

    pub fn sign(&self, payload: &[u8]) -> [u8; 64] {
        SigningKey::from_bytes(&self.sign_sk).sign(payload).to_bytes()
    }

    pub fn fingerprint(&self) -> String {
        member_fingerprint(&self.sign_pub(), &self.kem_pub())
    }
}

/// Strict Ed25519 verification; `false` for a malformed key or signature.
pub fn verify(sign_pub: &[u8; 32], payload: &[u8], sig: &[u8]) -> bool {
    let Ok(vk) = VerifyingKey::from_bytes(sign_pub) else {
        return false;
    };
    let Ok(sig) = Signature::from_slice(sig) else {
        return false;
    };
    vk.verify_strict(payload, &sig).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::Verifier;
    use singularity_protocol::{KEM_PUB_LEN, SIGN_PUB_LEN};

    /// Stored identities and every other build depend on these two
    /// primitives giving the same bytes after a library update: the first
    /// test vectors of RFC 8032 (Ed25519) and RFC 7748 (X25519).
    #[test]
    fn the_curve_libraries_give_the_standard_answers() {
        let b32 = |h: &str| -> [u8; 32] { hex::decode(h).unwrap().try_into().unwrap() };
        let sign = SigningKey::from_bytes(&b32("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60"));
        assert_eq!(hex::encode(sign.verifying_key().to_bytes()), "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        assert_eq!(
            hex::encode(sign.sign(b"").to_bytes()),
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
             5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
        );
        let alice = StaticSecret::from(b32("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a"));
        let bob = StaticSecret::from(b32("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb"));
        assert_eq!(hex::encode(PublicKey::from(&alice).as_bytes()), "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a");
        assert_eq!(hex::encode(PublicKey::from(&bob).as_bytes()), "de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
        assert_eq!(
            hex::encode(alice.diffie_hellman(&PublicKey::from(&bob)).as_bytes()),
            "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742"
        );
    }

    #[test]
    fn verify_accepts_only_the_signers_signature_over_the_payload() {
        let (i, j) = (Identity::generate(), Identity::generate());
        let sig = i.sign(b"payload");
        assert!(verify(&i.sign_pub(), b"payload", &sig));
        assert!(!verify(&j.sign_pub(), b"payload", &sig));
        assert!(!verify(&i.sign_pub(), b"payloaD", &sig));
        assert!(!verify(&i.sign_pub(), b"payload", &sig[..63]));
        assert!(!verify(&i.sign_pub(), b"payload", &[sig.as_slice(), &[0]].concat()));
        assert!(!verify(&i.sign_pub(), b"payload", &[]));
    }

    #[test]
    fn key_lengths_match_the_protocol() {
        let i = Identity::generate();
        assert_eq!(i.sign_pub().len(), SIGN_PUB_LEN);
        assert_eq!(i.kem_pub().len(), KEM_PUB_LEN);
    }

    #[test]
    fn signature_verifies_with_the_public_key() {
        let i = Identity::generate();
        let payload = b"hello singularity";
        let sig = Signature::from_bytes(&i.sign(payload));
        let vk = VerifyingKey::from_bytes(&i.sign_pub()).unwrap();
        assert!(vk.verify(payload, &sig).is_ok());
        let mut bad = payload.to_vec();
        bad[0] ^= 1;
        assert!(vk.verify(&bad, &sig).is_err());
    }

    #[test]
    fn two_identities_differ() {
        let (a, b) = (Identity::generate(), Identity::generate());
        assert_ne!(a.sign_pub(), b.sign_pub());
        assert_ne!(a.kem_pub(), b.kem_pub());
        assert_ne!(a.fingerprint(), b.fingerprint());
    }

    #[test]
    fn fingerprint_matches_protocol_function() {
        let i = Identity::generate();
        assert_eq!(i.fingerprint(), member_fingerprint(&i.sign_pub(), &i.kem_pub()));
    }

    #[test]
    fn kem_pub_is_the_real_encapsulation_key() {
        // The ML-KEM half must really encapsulate to the stored decapsulation key.
        use ml_kem::kem::{Decapsulate, Encapsulate};
        type Dk = <MlKem768 as KemCore>::DecapsulationKey;
        type Ek = <MlKem768 as KemCore>::EncapsulationKey;
        let i = Identity::generate();
        let ek_enc = ml_kem::Encoded::<Ek>::try_from(&i.kem_pub()[32..]).unwrap();
        let ek = Ek::from_bytes(&ek_enc);
        let dk_enc = ml_kem::Encoded::<Dk>::try_from(&i.kem_sk[32..]).unwrap();
        let dk = Dk::from_bytes(&dk_enc);
        let (ct, ss1) = ek.encapsulate(&mut OsRng).unwrap();
        let ss2 = dk.decapsulate(&ct).unwrap();
        assert_eq!(ss1.as_slice(), ss2.as_slice());
    }

    #[test]
    fn x25519_public_matches_secret() {
        let i = Identity::generate();
        let mut s = [0u8; 32];
        s.copy_from_slice(&i.kem_sk[..32]);
        assert_eq!(&i.kem_pub()[..32], PublicKey::from(&StaticSecret::from(s)).as_bytes());
    }

    #[test]
    fn from_parts_rejects_wrong_lengths() {
        let i = Identity::generate();
        let (s, k) = i.secret_parts();
        assert!(Identity::from_parts(s, k).is_some());
        assert!(Identity::from_parts(&s[..31], k).is_none());
        assert!(Identity::from_parts(&[s.as_slice(), &[0]].concat(), k).is_none());
        assert!(Identity::from_parts(s, &k[..k.len() - 1]).is_none());
        assert!(Identity::from_parts(s, &[k, &[0u8][..]].concat()).is_none());
        assert!(Identity::from_parts(s, &[]).is_none());
        assert!(Identity::from_parts(&[], &[]).is_none());
        assert!(Identity::from_b64("!!!", "###").is_none());
        // Any byte content of the right length is usable without panicking.
        let odd = Identity::from_parts(&[0u8; 32], &vec![0xffu8; KEM_SK_LEN]).unwrap();
        let _ = (odd.sign_pub(), odd.kem_pub(), odd.fingerprint(), odd.sign(b"x"));
    }

    #[test]
    fn parts_round_trip_keeps_identity() {
        let i = Identity::generate();
        let (s, k) = i.secret_parts();
        let j = Identity::from_parts(s, k).unwrap();
        assert_eq!(i.sign_pub(), j.sign_pub());
        assert_eq!(i.kem_pub(), j.kem_pub());
        assert_eq!(i.fingerprint(), j.fingerprint());
        let (sb, kb) = i.to_b64();
        let l = Identity::from_b64(&sb, &kb).unwrap();
        assert_eq!(i.fingerprint(), l.fingerprint());
    }
}
