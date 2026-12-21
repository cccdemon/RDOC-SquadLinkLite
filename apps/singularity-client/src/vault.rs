//! The passphrase-encrypted file holding every identity.
//!
//! Layout: `magic(8) | m_cost_kib u32 LE | t_cost u32 LE | p u32 LE | salt(16) |
//! nonce(12) | ciphertext+tag | sha256(32)`. The trailing SHA-256 covers every
//! byte before it and is **unkeyed**: it only tells accidental damage apart
//! from a wrong passphrase. Tampering is caught by the AEAD (the 48 header
//! bytes are its AAD).

use std::fmt;
use std::io::Write;
use std::path::Path;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

pub const VAULT_FILE: &str = "identities.vault";
pub const VAULT_MAGIC: &[u8; 8] = b"SRVAULT1";

const HEADER_LEN: usize = 48;
const TAG_LEN: usize = 16;
const HASH_LEN: usize = 32;
const MIN_LEN: usize = HEADER_LEN + TAG_LEN + HASH_LEN;

const SEAL_M_COST_KIB: u32 = 19456;
const SEAL_T_COST: u32 = 2;
const SEAL_P: u32 = 1;

const M_COST_RANGE: std::ops::RangeInclusive<u32> = 8192..=131072;
const T_COST_RANGE: std::ops::RangeInclusive<u32> = 1..=10;
const P_RANGE: std::ops::RangeInclusive<u32> = 1..=4;

/// One server's identity as stored on disk. Keys are base64.
/// Only ever serialized inside `seal`.
///
/// Format rule (this struct and [`VaultData`]): the JSON inside the sealed
/// file IS the vault format. Any change to the serialized fields (adding,
/// removing, renaming or retyping one) requires a new magic (`SRVAULT2`, ...)
/// and an explicit migration from every older magic when the file is opened.
/// An older app must refuse a newer vault, and does: `open` answers any other
/// `SRVAULT?` magic with `UnsupportedVersion` and never writes over the file.
#[derive(Clone, Serialize, Deserialize, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct ServerEntry {
    pub url: String,
    pub cert_sha256: Option<String>,
    pub server_id: String,
    pub server_pub: String,
    pub server_name: String,
    pub user_id: String,
    pub name: String,
    pub sign_sk: String,
    pub kem_sk: String,
}

impl fmt::Debug for ServerEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerEntry")
            .field("url", &self.url)
            .field("cert_sha256", &self.cert_sha256)
            .field("server_id", &self.server_id)
            .field("server_pub", &self.server_pub)
            .field("server_name", &self.server_name)
            .field("user_id", &self.user_id)
            .field("name", &self.name)
            .field("sign_sk", &"<redacted>")
            .field("kem_sk", &"<redacted>")
            .finish()
    }
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
pub struct VaultData {
    pub servers: Vec<ServerEntry>,
}

#[derive(thiserror::Error, Debug, PartialEq)]
pub enum VaultError {
    #[error("wrong passphrase")]
    WrongPassphrase,
    #[error("vault file is damaged")]
    Corrupt,
    #[error("vault file was written by a newer version")]
    UnsupportedVersion,
    #[error("io: {0}")]
    Io(String),
}

pub fn seal(data: &VaultData, passphrase: &str) -> Vec<u8> {
    seal_with(data, passphrase, SEAL_M_COST_KIB, SEAL_T_COST, SEAL_P)
}

fn derive_key(
    passphrase: &str,
    salt: &[u8],
    m: u32,
    t: u32,
    p: u32,
) -> Result<Zeroizing<[u8; 32]>, ()> {
    let params = Params::new(m, t, p, Some(32)).map_err(|_| ())?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; 32]);
    argon.hash_password_into(passphrase.as_bytes(), salt, key.as_mut_slice()).map_err(|_| ())?;
    Ok(key)
}

fn seal_with(data: &VaultData, passphrase: &str, m: u32, t: u32, p: u32) -> Vec<u8> {
    // Pre-sized so the buffer never reallocates (a realloc would leave an unwiped
    // copy of the plaintext behind).
    let cap = 256 + data.servers.iter().map(|e| 512 + 2 * (e.url.len() + e.server_pub.len() + e.server_name.len() + e.name.len() + e.sign_sk.len() + e.kem_sk.len())).sum::<usize>();
    let mut plain = Zeroizing::new(Vec::with_capacity(cap));
    serde_json::to_writer(&mut *plain, data).expect("vault data serializes");
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce);

    let mut out = Vec::with_capacity(MIN_LEN + plain.len());
    out.extend_from_slice(VAULT_MAGIC);
    out.extend_from_slice(&m.to_le_bytes());
    out.extend_from_slice(&t.to_le_bytes());
    out.extend_from_slice(&p.to_le_bytes());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    debug_assert_eq!(out.len(), HEADER_LEN);

    let key = derive_key(passphrase, &salt, m, t, p).expect("argon2 parameters are valid");
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key.as_slice()));
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: &plain, aad: &out[..HEADER_LEN] })
        .expect("chacha20poly1305 encrypt");
    out.extend_from_slice(&ct);
    let hash = Sha256::digest(&out);
    out.extend_from_slice(&hash);
    out
}

pub fn open(bytes: &[u8], passphrase: &str) -> Result<VaultData, VaultError> {
    if bytes.len() < MIN_LEN {
        return Err(VaultError::Corrupt);
    }
    if &bytes[..7] == b"SRVAULT" && bytes[7] != b'1' {
        return Err(VaultError::UnsupportedVersion);
    }
    if &bytes[..8] != VAULT_MAGIC {
        return Err(VaultError::Corrupt);
    }
    let (body, hash) = bytes.split_at(bytes.len() - HASH_LEN);
    if Sha256::digest(body).as_slice() != hash {
        return Err(VaultError::Corrupt);
    }
    let u32_at = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().expect("4 bytes"));
    let (m, t, p) = (u32_at(8), u32_at(12), u32_at(16));
    if !M_COST_RANGE.contains(&m) || !T_COST_RANGE.contains(&t) || !P_RANGE.contains(&p) {
        return Err(VaultError::Corrupt);
    }
    // Argon2 allocates its memory with `vec!` (OOM aborts, it is not an error), so
    // the parameter window above is what bounds the allocation to 128 MiB.
    let key = derive_key(passphrase, &bytes[20..36], m, t, p).map_err(|_| VaultError::Corrupt)?;
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key.as_slice()));
    let plain = cipher
        .decrypt(
            Nonce::from_slice(&bytes[36..48]),
            Payload { msg: &body[HEADER_LEN..], aad: &body[..HEADER_LEN] },
        )
        .map(Zeroizing::new)
        .map_err(|_| VaultError::WrongPassphrase)?;
    serde_json::from_slice(&plain).map_err(|_| VaultError::Corrupt)
}

fn io(e: std::io::Error) -> VaultError {
    VaultError::Io(e.to_string())
}

/// Write `bytes` to a uniquely named temp file in the same directory (mode 0600
/// on Unix), fsync it, rename it over `path` (`fs::rename` replaces an existing
/// file on Windows too) and fsync the directory. No temp file survives, success or not.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let name = path.file_name().ok_or_else(|| VaultError::Io("path has no file name".into()))?;
    let mut rnd = [0u8; 8];
    OsRng.fill_bytes(&mut rnd);
    let suffix: String = rnd.iter().map(|b| format!("{b:02x}")).collect();
    let mut tmp_name = name.to_os_string();
    tmp_name.push(format!(".{suffix}.tmp"));
    let tmp = dir.join(tmp_name);
    let result = (|| {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.flush()?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)?;
        #[cfg(unix)]
        std::fs::File::open(dir)?.sync_all()?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(io(e));
    }
    Ok(())
}

/// `Ok(None)` when the file does not exist.
pub fn read(path: &Path) -> Result<Option<Vec<u8>>, VaultError> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn entry(n: &str) -> ServerEntry {
        ServerEntry {
            url: format!("wss://{n}.example"),
            cert_sha256: Some("ab".repeat(32)),
            server_id: format!("sid-{n}"),
            server_pub: "c2VydmVycHVi".into(),
            server_name: format!("Server {n}"),
            user_id: format!("user-id-{n}-unique-marker"),
            name: "Alice".into(),
            sign_sk: "U0lHTi1TRUNSRVQtTUFSS0VSLTEyMzQ1Ng==".into(),
            kem_sk: "S0VNLVNFQ1JFVC1NQVJLRVI=".into(),
        }
    }
    fn data() -> VaultData {
        VaultData { servers: vec![entry("a"), entry("b")] }
    }
    /// Recompute the trailing hash after the body was edited.
    fn rehash(mut v: Vec<u8>) -> Vec<u8> {
        let n = v.len() - HASH_LEN;
        let h = Sha256::digest(&v[..n]);
        v[n..].copy_from_slice(&h);
        v
    }
    fn with_params(m: u32, t: u32, p: u32) -> Vec<u8> {
        let mut v = seal(&data(), "pw");
        v[8..12].copy_from_slice(&m.to_le_bytes());
        v[12..16].copy_from_slice(&t.to_le_bytes());
        v[16..20].copy_from_slice(&p.to_le_bytes());
        rehash(v)
    }

    #[test]
    fn round_trip() {
        let d = data();
        assert_eq!(open(&seal(&d, "pw"), "pw"), Ok(d));
        let empty = VaultData::default();
        assert_eq!(open(&seal(&empty, "x"), "x"), Ok(empty));
    }

    #[test]
    fn wrong_passphrase() {
        assert_eq!(open(&seal(&data(), "pw"), "pW"), Err(VaultError::WrongPassphrase));
    }

    #[test]
    fn every_seal_differs() {
        let d = data();
        assert_ne!(seal(&d, "pw"), seal(&d, "pw"));
    }

    #[test]
    fn damage_is_reported_as_corrupt_not_as_wrong_passphrase() {
        let good = seal(&data(), "pw");
        let n = good.len();
        let positions = [
            ("salt", 20 + 3),
            ("nonce", 36 + 3),
            ("ciphertext", HEADER_LEN + (n - MIN_LEN) / 2),
            ("tag", n - HASH_LEN - 3),
            ("trailing hash", n - 3),
        ];
        for (what, pos) in positions {
            let mut bad = good.clone();
            bad[pos] ^= 0x01;
            assert_eq!(open(&bad, "pw"), Err(VaultError::Corrupt), "flip in {what}");
        }
    }

    #[test]
    fn tampering_with_a_recomputed_hash_still_fails() {
        let mut v = seal(&data(), "pw");
        let mid = HEADER_LEN + 4;
        v[mid] ^= 1;
        assert_eq!(open(&rehash(v), "pw"), Err(VaultError::WrongPassphrase));

        let mut v = seal(&data(), "pw");
        v[8..12].copy_from_slice(&8192u32.to_le_bytes());
        let r = open(&rehash(v), "pw");
        assert!(r.is_err(), "header is AAD and feeds the KDF, never Ok");
    }

    #[test]
    fn truncated_and_garbage_files_are_corrupt() {
        assert_eq!(open(b"", "pw"), Err(VaultError::Corrupt));
        assert_eq!(open(&[0u8; 47], "pw"), Err(VaultError::Corrupt));
        assert_eq!(open(&[0u8; 95], "pw"), Err(VaultError::Corrupt));
        let mut junk = vec![0u8; 4096];
        OsRng.fill_bytes(&mut junk);
        assert_eq!(open(&junk, "pw"), Err(VaultError::Corrupt));
        // valid magic but nothing else
        let mut v = vec![0u8; 96];
        v[..8].copy_from_slice(VAULT_MAGIC);
        assert_eq!(open(&v, "pw"), Err(VaultError::Corrupt));
    }

    #[test]
    fn newer_format_is_reported_as_such() {
        let mut v = b"SRVAULT2".to_vec();
        v.extend_from_slice(&[7u8; 100]);
        assert_eq!(open(&v, "pw"), Err(VaultError::UnsupportedVersion));
    }

    #[test]
    fn kdf_parameters_outside_the_window_are_rejected_before_allocating() {
        let cases = [
            (131073, 2, 1),
            (u32::MAX, 2, 1),
            (8191, 2, 1),
            (19456, 11, 1),
            (19456, 0, 1),
            (19456, 2, 5),
            (19456, 2, 0),
        ];
        for (m, t, p) in cases {
            let v = with_params(m, t, p);
            let start = Instant::now();
            assert_eq!(open(&v, "pw"), Err(VaultError::Corrupt), "m={m} t={t} p={p}");
            assert!(start.elapsed().as_millis() < 100, "m={m} t={t} p={p} was slow");
        }
    }

    #[test]
    fn upper_bound_of_the_window_is_inclusive() {
        let v = seal_with(&data(), "pw", 131072, 1, 1);
        assert_eq!(open(&v, "pw"), Ok(data()));
    }

    #[test]
    fn lower_bound_of_the_window_is_inclusive() {
        let v = seal_with(&data(), "pw", 8192, 1, 1);
        assert_eq!(open(&v, "pw"), Ok(data()));
    }

    #[test]
    fn plaintext_never_appears_in_the_file() {
        let d = data();
        let v = seal(&d, "pw");
        let has = |needle: &str| v.windows(needle.len()).any(|w| w == needle.as_bytes());
        assert!(!has(&d.servers[0].user_id));
        assert!(!has(&d.servers[0].sign_sk));
        assert!(!has("Alice"));
    }

    #[test]
    fn debug_redacts_secrets() {
        let e = entry("a");
        let s = format!("{e:?}");
        assert!(!s.contains(&e.sign_sk));
        assert!(!s.contains(&e.kem_sk));
        assert!(s.contains("<redacted>"));
        assert!(s.contains(&e.user_id));
        assert!(!format!("{:?}", data()).contains(&e.sign_sk));
    }

    #[test]
    fn write_atomic_replaces_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(VAULT_FILE);
        write_atomic(&path, b"A").unwrap();
        assert_eq!(read(&path).unwrap(), Some(b"A".to_vec()));
        write_atomic(&path, b"BB").unwrap();
        assert_eq!(read(&path).unwrap(), Some(b"BB".to_vec()));
        write_atomic(&path, b"CCC").unwrap();
        assert_eq!(read(&path).unwrap(), Some(b"CCC".to_vec()));
        // A temp file left by a crashed run must not block later writes.
        std::fs::write(dir.path().join(format!("{VAULT_FILE}.deadbeef.tmp")), b"stale").unwrap();
        write_atomic(&path, b"D").unwrap();
        assert_eq!(read(&path).unwrap(), Some(b"D".to_vec()));
        let mut names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, vec![VAULT_FILE.to_string(), format!("{VAULT_FILE}.deadbeef.tmp")]);
    }

    #[cfg(unix)]
    #[test]
    fn vault_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(VAULT_FILE);
        write_atomic(&path, b"A").unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        // Replacing an existing world-readable file must yield a private one.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_atomic(&path, b"B").unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    }

    #[test]
    fn write_atomic_into_missing_dir_fails_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let r = write_atomic(&dir.path().join("nope").join(VAULT_FILE), b"A");
        assert!(matches!(r, Err(VaultError::Io(_))));
    }

    #[test]
    fn read_missing_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(&dir.path().join("absent")).unwrap(), None);
    }
}
