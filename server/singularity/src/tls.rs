//! Self-signed TLS (copied from `server/init/src/tls.rs`). Generates and
//! persists a cert on first run, so the pinned fingerprint stays stable across
//! restarts, and reports its SHA-256 so clients can pin it.

use std::path::Path;

use anyhow::{anyhow, Result};
use sha2::{Digest, Sha256};

pub const CERT_FILE: &str = "tls-cert.pem";
pub const KEY_FILE: &str = "tls-key.pem";

pub struct Tls {
    pub cert_pem: String,
    pub key_pem: String,
    /// SHA-256 of the cert DER, lower hex: the value clients pin.
    pub fingerprint: String,
}

/// Loads `<data_dir>/tls-cert.pem` + `tls-key.pem`, or generates and persists a
/// self-signed pair. SANs: localhost + 127.0.0.1 plus `sans`.
pub fn ensure(data_dir: &Path, sans: &[String]) -> Result<Tls> {
    ensure_with_sans(&data_dir.join(CERT_FILE), &data_dir.join(KEY_FILE), sans)
}

/// Load the pair if both files exist, otherwise generate both.
pub fn ensure_with_sans(cert_path: &Path, key_path: &Path, extra_sans: &[String]) -> Result<Tls> {
    if cert_path.exists() && key_path.exists() {
        let cert_pem = std::fs::read_to_string(cert_path)?;
        let key_pem = std::fs::read_to_string(key_path)?;
        let fingerprint = fingerprint_of(&cert_pem)?;
        return Ok(Tls { cert_pem, key_pem, fingerprint });
    }

    let mut sans = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    sans.extend(extra_sans.iter().cloned());
    let key = rcgen::generate_simple_self_signed(sans)?;
    let cert_pem = key.cert.pem();
    let key_pem = key.key_pair.serialize_pem();
    std::fs::write(cert_path, &cert_pem)?;
    write_private(key_path, &key_pem)?;
    let fingerprint = fingerprint_of(&cert_pem)?;
    Ok(Tls { cert_pem, key_pem, fingerprint })
}

/// Write the key readable by the owner only. `fs::write` inherits the umask
/// (0644 by default), which leaves the private key world-readable.
pub fn write_private(path: &Path, pem: &str) -> Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
        f.write_all(pem.as_bytes())?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, pem)?;
        Ok(())
    }
}

/// SHA-256 of the first certificate's DER, lower hex.
pub fn fingerprint_of(cert_pem: &str) -> Result<String> {
    let mut rd = std::io::Cursor::new(cert_pem.as_bytes());
    let der = rustls_pemfile::certs(&mut rd).next().ok_or_else(|| anyhow!("no CERTIFICATE in PEM"))??;
    Ok(hex::encode(Sha256::digest(der.as_ref())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn private_key_is_not_world_readable() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        ensure(d.path(), &[]).unwrap();
        let mode = std::fs::metadata(d.path().join(KEY_FILE)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "key mode is {mode:o}");
    }

    #[test]
    fn first_run_writes_cert_and_key_into_the_data_dir() {
        let d = tempfile::tempdir().unwrap();
        let t = ensure(d.path(), &[]).unwrap();
        assert!(t.cert_pem.starts_with("-----BEGIN CERTIFICATE-----"));
        assert!(t.key_pem.contains("PRIVATE KEY-----"));
        assert_eq!(std::fs::read_to_string(d.path().join(CERT_FILE)).unwrap(), t.cert_pem);
        assert_eq!(std::fs::read_to_string(d.path().join(KEY_FILE)).unwrap(), t.key_pem);
    }

    #[test]
    fn second_run_reloads_the_same_cert() {
        let d = tempfile::tempdir().unwrap();
        let a = ensure(d.path(), &[]).unwrap();
        let b = ensure(d.path(), &[]).unwrap();
        assert_eq!(a.fingerprint, b.fingerprint);
        assert_eq!(a.key_pem, b.key_pem);
        let other = tempfile::tempdir().unwrap();
        assert_ne!(a.fingerprint, ensure(other.path(), &[]).unwrap().fingerprint);
    }

    #[test]
    fn a_lone_cert_file_is_regenerated_as_a_pair() {
        let d = tempfile::tempdir().unwrap();
        let first = ensure(d.path(), &[]).unwrap();
        std::fs::remove_file(d.path().join(KEY_FILE)).unwrap();
        let second = ensure(d.path(), &[]).unwrap();
        assert_ne!(first.fingerprint, second.fingerprint);
        assert!(d.path().join(KEY_FILE).exists());
    }

    #[test]
    fn fingerprint_is_sha256_of_the_der_as_lowercase_hex() {
        let d = tempfile::tempdir().unwrap();
        let t = ensure(d.path(), &[]).unwrap();
        assert_eq!(t.fingerprint.len(), 64);
        assert!(t.fingerprint.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        let mut rd = std::io::Cursor::new(t.cert_pem.as_bytes());
        let der = rustls_pemfile::certs(&mut rd).next().unwrap().unwrap();
        assert_eq!(t.fingerprint, hex::encode(Sha256::digest(der.as_ref())));
    }

    #[test]
    fn fingerprint_of_rejects_pem_without_a_certificate() {
        assert!(fingerprint_of("").is_err());
        assert!(fingerprint_of("-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n").is_err());
        assert!(fingerprint_of("garbage").is_err());
    }

    #[test]
    fn extra_sans_end_up_in_the_certificate() {
        let d = tempfile::tempdir().unwrap();
        let t = ensure(d.path(), &["sg.example.org".to_string()]).unwrap();
        let mut rd = std::io::Cursor::new(t.cert_pem.as_bytes());
        let der = rustls_pemfile::certs(&mut rd).next().unwrap().unwrap();
        let has = |needle: &[u8]| der.as_ref().windows(needle.len()).any(|w| w == needle);
        assert!(has(b"sg.example.org"), "extra SAN missing");
        assert!(has(b"localhost"), "default SAN missing");
    }
}
