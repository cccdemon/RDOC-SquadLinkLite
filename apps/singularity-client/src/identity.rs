//! Per-server key material: an Ed25519 signing key and a hybrid
//! X25519 + ML-KEM-768 key-agreement key.

use ed25519_dalek::{Signer, SigningKey};
use ml_kem::{EncodedSizeUser, KemCore, MlKem768};
use rand_core::OsRng;
use singularity_protocol::member_fingerprint;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Secret half of one identity. Deliberately no `Debug`, `Clone` or `Serialize`.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct Identity {
    pub sign_sk: [u8; 32],
    /// x25519 secret (32) || ML-KEM-768 decapsulation key.
    pub kem_sk: Vec<u8>,
}

impl Identity {
    pub fn generate() -> Identity {
        let sign = SigningKey::generate(&mut OsRng);
        let x = StaticSecret::random_from_rng(OsRng);
        let (dk, _ek) = MlKem768::generate(&mut OsRng);
        let mut kem_sk = x.to_bytes().to_vec();
        kem_sk.extend_from_slice(dk.as_bytes().as_slice());
        // The public ML-KEM half is not stored: it is embedded in the dk encoding.
        Identity { sign_sk: sign.to_bytes(), kem_sk }
    }

    pub fn sign_pub(&self) -> [u8; 32] {
        SigningKey::from_bytes(&self.sign_sk).verifying_key().to_bytes()
    }

    /// x25519 public (32) || ML-KEM-768 encapsulation key.
    pub fn kem_pub(&self) -> Vec<u8> {
        let mut x = [0u8; 32];
        x.copy_from_slice(&self.kem_sk[..32]);
        let mut out = PublicKey::from(&StaticSecret::from(x)).as_bytes().to_vec();
        x.zeroize();
        out.extend_from_slice(&self.kem_ek_bytes());
        out
    }

    pub fn sign(&self, payload: &[u8]) -> [u8; 64] {
        SigningKey::from_bytes(&self.sign_sk).sign(payload).to_bytes()
    }

    pub fn fingerprint(&self) -> String {
        member_fingerprint(&self.sign_pub(), &self.kem_pub())
    }

    /// The encapsulation key is embedded in the decapsulation key encoding
    /// (FIPS 203: dk = dk_pke || ek || H(ek) || z).
    fn kem_ek_bytes(&self) -> Vec<u8> {
        // dk_pke is 384*k = 1152 bytes, ek is 1184 bytes.
        self.kem_sk[32 + 1152..32 + 1152 + 1184].to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    use singularity_protocol::{KEM_PUB_LEN, SIGN_PUB_LEN};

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
}
