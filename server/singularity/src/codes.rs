//! Owner/invite code generation, hashing and constant-time comparison.

use rand::RngCore;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const RFC4648_LOWER: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// Encodes `bytes` as base32 (5 bits per char, high bits first), `chars` long.
fn base32(bytes: &[u8], alphabet: &[u8; 32], chars: usize) -> String {
    let mut out = String::with_capacity(chars);
    let (mut acc, mut bits) = (0u32, 0u32);
    let mut iter = bytes.iter();
    while out.len() < chars {
        if bits < 5 {
            acc = (acc << 8) | u32::from(iter.next().copied().unwrap_or(0));
            bits += 8;
        }
        bits -= 5;
        out.push(alphabet[((acc >> bits) & 31) as usize] as char);
        acc &= (1 << bits) - 1;
    }
    out
}

/// `XXXX-XXXX-XXXX`: Crockford base32, upper case, 60 random bits.
pub fn new_owner_code() -> String {
    let mut b = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut b);
    let s = base32(&b, CROCKFORD, 12);
    format!("{}-{}-{}", &s[0..4], &s[4..8], &s[8..12])
}

/// 26 chars, lower-case base32, 128 random bits.
pub fn new_invite_code() -> String {
    let mut b = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut b);
    base32(&b, RFC4648_LOWER, 26)
}

/// Lower hex SHA-256 of the code, upper-cased, with `-` and whitespace removed.
pub fn hash_code(code: &str) -> String {
    let norm: String = code.chars().filter(|c| *c != '-' && !c.is_whitespace()).flat_map(char::to_uppercase).collect();
    hex::encode(Sha256::digest(norm.as_bytes()))
}

/// Constant-time equality of two strings (different lengths are simply unequal).
pub fn password_matches(expected: &str, given: &str) -> bool {
    expected.as_bytes().ct_eq(given.as_bytes()).into()
}

/// The server password a newcomer must give: the operator's start value
/// as it was configured, or one set from the app, of which only a salted
/// hash is kept. SHA-256 is fast: this keeps the password out of the
/// database in the clear, it does not make a weak one hard to guess. The
/// guard against guessing is the per-IP throttle.
#[derive(Clone, Debug, PartialEq)]
pub enum Password {
    Plain(String),
    Hashed { salt: [u8; 16], hash: [u8; 32] },
}

fn salted(salt: &[u8; 16], password: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"subraum-singularity server password v1");
    h.update(salt);
    h.update(password.as_bytes());
    h.finalize().into()
}

impl Password {
    pub fn hashed(password: &str) -> Password {
        let mut salt = [0u8; 16];
        rand::rngs::OsRng.fill_bytes(&mut salt);
        Password::Hashed { salt, hash: salted(&salt, password) }
    }

    pub fn matches(&self, given: &str) -> bool {
        match self {
            Password::Plain(expected) => password_matches(expected, given),
            Password::Hashed { salt, hash } => salted(salt, given).ct_eq(hash).into(),
        }
    }

    /// What the database keeps for a password set from the app.
    pub fn to_stored(&self) -> Option<String> {
        match self {
            Password::Plain(_) => None,
            Password::Hashed { salt, hash } => Some(format!("{}:{}", hex::encode(salt), hex::encode(hash))),
        }
    }

    pub fn from_stored(s: &str) -> Option<Password> {
        let (salt, hash) = s.split_once(':')?;
        Some(Password::Hashed { salt: hex::decode(salt).ok()?.try_into().ok()?, hash: hex::decode(hash).ok()?.try_into().ok()? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hashed_password_matches_only_itself_and_survives_storing() {
        let p = Password::hashed("Raid 2026!");
        assert!(p.matches("Raid 2026!"));
        assert!(!p.matches("raid 2026!"));
        assert!(!p.matches(""));
        let stored = p.to_stored().unwrap();
        assert!(!stored.contains("Raid"));
        assert_eq!(Password::from_stored(&stored), Some(p));
        // Two settings of the same password are stored differently.
        assert_ne!(Password::hashed("Raid 2026!").to_stored(), Some(stored));
        assert_eq!(Password::from_stored("nope"), None);
        assert_eq!(Password::from_stored("00:11"), None);
        assert!(Password::Plain("x".into()).matches("x"));
        assert_eq!(Password::Plain("x".into()).to_stored(), None);
    }

    #[test]
    fn owner_code_format_and_hash_normalisation() {
        let c = new_owner_code();
        assert_eq!(c.len(), 14);
        assert_eq!(c.matches('-').count(), 2);
        assert!(c.chars().all(|ch| ch == '-' || CROCKFORD.contains(&(ch as u8))));
        assert_eq!(hash_code("abcd-efgh-jkmn"), hash_code(" ABCDEFGHJKMN "));
    }

    #[test]
    fn invite_codes_are_unique_and_26_chars() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..1000 {
            let c = new_invite_code();
            assert_eq!(c.len(), 26);
            assert!(c.bytes().all(|b| RFC4648_LOWER.contains(&b)));
            assert!(seen.insert(c));
        }
    }

    #[test]
    fn password_matches_is_exact() {
        assert!(password_matches("a b", "a b"));
        assert!(!password_matches("a b", "a b "));
        assert!(!password_matches("x", ""));
    }
}
