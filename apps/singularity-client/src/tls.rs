//! URL policy and certificate verification for the server connection.
//!
//! `url_host`, `is_loopback`, `server_url_ok` and the pinned verifier are
//! copied from `apps/companion-core/src/signaling.rs` (same rule: `ws://` only
//! to a loopback host, otherwise `wss://`), extended so every verifier records
//! the certificate it refused.

use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, RootCertStore, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio_tungstenite::Connector;

/// Where a verifier writes the SHA-256 (lower hex) of a certificate it saw.
pub type Seen = Arc<Mutex<Option<String>>>;

/// How the server certificate is checked.
#[derive(Debug, Clone)]
pub enum Pin {
    /// Standard CA validation against the webpki roots.
    WebPki,
    /// Exactly this certificate, by SHA-256 of its DER (hex, any case).
    Sha256(String),
    /// Accepts any certificate and records its SHA-256. Only for reading a
    /// fingerprint: a connection made this way must never carry credentials.
    Observe(Seen),
}

/// Lowercased host of a ws(s):// URL. Handles `user@host:port`, `[::1]:port`,
/// a trailing path, query or fragment. None if malformed.
pub fn url_host(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit('@').next()?;
    let host = if let Some(after) = hostport.strip_prefix('[') {
        after.split(']').next()?
    } else {
        hostport.split(':').next()?
    };
    if host.is_empty() {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

/// True only when the URL's HOST is exactly a loopback address — parsed, not
/// substring-matched.
fn is_loopback(url: &str) -> bool {
    matches!(url_host(url).as_deref(), Some("localhost") | Some("127.0.0.1") | Some("::1"))
}

/// `wss://` to any valid host, or `ws://` only to a loopback host.
pub fn server_url_ok(url: &str) -> bool {
    let u = url.trim();
    if let Some(stripped) = u.strip_prefix("wss://") {
        !stripped.is_empty() && url_host(u).is_some()
    } else if u.starts_with("ws://") {
        is_loopback(u)
    } else {
        false
    }
}

fn provider() -> Arc<CryptoProvider> {
    // Installed once for anything else in the process that uses the default;
    // our own configs name the provider explicitly.
    let _ = rustls::crypto::ring::default_provider().install_default();
    Arc::new(rustls::crypto::ring::default_provider())
}

fn sha256_hex(cert: &CertificateDer<'_>) -> String {
    hex::encode(Sha256::digest(cert.as_ref()))
}

fn record(seen: &Seen, cert: &CertificateDer<'_>) {
    if let Ok(mut g) = seen.lock() {
        *g = Some(sha256_hex(cert));
    }
}

fn schemes() -> Vec<SignatureScheme> {
    rustls::crypto::ring::default_provider().signature_verification_algorithms.supported_schemes()
}

/// Trusts exactly one certificate, matched by its SHA-256; records any other.
#[derive(Debug)]
pub(crate) struct PinnedCert {
    pub(crate) sha256: [u8; 32],
    pub(crate) seen: Seen,
}

impl ServerCertVerifier for PinnedCert {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if Sha256::digest(end_entity.as_ref()).as_slice() == self.sha256 {
            Ok(ServerCertVerified::assertion())
        } else {
            record(&self.seen, end_entity);
            Err(rustls::Error::General("certificate pin mismatch".into()))
        }
    }
    // The certificate itself is pinned, so its handshake signatures are accepted.
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        schemes()
    }
}

/// Accepts every certificate and records it.
#[derive(Debug)]
pub(crate) struct Observer {
    pub(crate) seen: Seen,
}

impl ServerCertVerifier for Observer {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        record(&self.seen, end_entity);
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        schemes()
    }
}

/// Standard WebPKI validation; a certificate it refuses is recorded, so the
/// caller can offer it to the user for pinning without a second connection.
#[derive(Debug)]
pub(crate) struct WebPkiObserving {
    inner: Arc<WebPkiServerVerifier>,
    seen: Seen,
}

impl WebPkiObserving {
    pub(crate) fn new(seen: Seen) -> WebPkiObserving {
        let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let inner = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider())
            .build()
            .expect("the webpki root store is not empty");
        WebPkiObserving { inner, seen }
    }
}

impl ServerCertVerifier for WebPkiObserving {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let r = self.inner.verify_server_cert(end_entity, intermediates, server_name, ocsp, now);
        if r.is_err() {
            record(&self.seen, end_entity);
        }
        r
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(m, c, d)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(m, c, d)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

/// Parses a SHA-256 pin (64 hex chars, any case, surrounding whitespace ignored).
pub fn parse_pin(pin: &str) -> Option<[u8; 32]> {
    hex::decode(pin.trim()).ok()?.try_into().ok()
}

/// A rustls connector for `pin`, plus the slot that receives the fingerprint
/// of a refused certificate (`Observe`: of every certificate).
pub fn connector(pin: &Pin) -> Result<(Connector, Seen), String> {
    let (verifier, seen): (Arc<dyn ServerCertVerifier>, Seen) = match pin {
        Pin::WebPki => {
            let seen = Seen::default();
            (Arc::new(WebPkiObserving::new(seen.clone())), seen)
        }
        Pin::Sha256(fp) => {
            let sha256 = parse_pin(fp).ok_or_else(|| "certificate fingerprint must be 64 hex characters".to_string())?;
            let seen = Seen::default();
            (Arc::new(PinnedCert { sha256, seen: seen.clone() }), seen)
        }
        Pin::Observe(seen) => (Arc::new(Observer { seen: seen.clone() }), seen.clone()),
    };
    let config = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok((Connector::Rustls(Arc::new(config)), seen))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::client::danger::ServerCertVerifier;
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use sha2::{Digest, Sha256};

    #[test]
    fn ws_only_for_loopback() {
        assert!(server_url_ok("ws://127.0.0.1:1/ws"));
        assert!(server_url_ok("ws://[::1]:1/ws"));
        assert!(server_url_ok("wss://a.example/ws"));
        assert!(!server_url_ok("ws://a.example/ws"));
        assert!(!server_url_ok("ws://127.0.0.1.evil.example/ws"));
        assert!(!server_url_ok("http://a/"));
    }

    #[test]
    fn uppercase_schemes_and_blank_input_are_refused() {
        assert!(!server_url_ok("WSS://a.example/ws"));
        assert!(!server_url_ok("WS://127.0.0.1/ws"));
        assert!(!server_url_ok("   "));
        assert!(server_url_ok("  wss://a.example/ws\n"));
        assert!(!server_url_ok("ws://evil.example/127.0.0.1"));
    }

    #[test]
    fn url_host_rejects_malformed_input() {
        assert_eq!(url_host("no-scheme-here"), None);
        assert_eq!(url_host("wss://"), None);
        assert_eq!(url_host("wss://:443/ws"), None);
        assert_eq!(url_host("wss://@/ws"), None);
        assert_eq!(url_host("wss://Host.Example?x=1").as_deref(), Some("host.example"));
        assert_eq!(url_host("wss://host.example#frag").as_deref(), Some("host.example"));
        assert_eq!(url_host("ws://[::1]").as_deref(), Some("::1"));
        assert_eq!(url_host("wss://a@b@host:1").as_deref(), Some("host"));
    }

    #[test]
    fn pin_format_is_validated() {
        assert!(connector(&Pin::Sha256("zz".into())).is_err());
        assert!(connector(&Pin::Sha256("ab".repeat(31))).is_err());
        assert!(connector(&Pin::Sha256("ab".repeat(33))).is_err());
        assert!(connector(&Pin::Sha256(format!("  {}  ", "AB".repeat(32)))).is_ok());
        assert!(connector(&Pin::WebPki).is_ok());
        assert!(connector(&Pin::Observe(Default::default())).is_ok());
    }

    fn fp(cert: &CertificateDer<'_>) -> String {
        hex::encode(Sha256::digest(cert.as_ref()))
    }

    #[test]
    fn pinned_cert_accepts_only_the_pin_and_records_what_it_refused() {
        let cert = CertificateDer::from(b"any DER bytes stand in for a cert".to_vec());
        let other = CertificateDer::from(b"a different certificate".to_vec());
        let seen = Seen::default();
        let pin = PinnedCert { sha256: Sha256::digest(cert.as_ref()).into(), seen: seen.clone() };
        let name = ServerName::try_from("subraum.cc").unwrap();
        assert!(pin.verify_server_cert(&cert, &[], &name, &[], UnixTime::now()).is_ok());
        assert_eq!(*seen.lock().unwrap(), None, "an accepted certificate is not recorded");
        assert!(pin.verify_server_cert(&other, &[], &name, &[], UnixTime::now()).is_err());
        assert_eq!(seen.lock().unwrap().clone(), Some(fp(&other)));
        assert!(!pin.supported_verify_schemes().is_empty());
    }

    #[test]
    fn observer_accepts_anything_and_records_it() {
        let cert = CertificateDer::from(b"whatever".to_vec());
        let seen = Seen::default();
        let o = Observer { seen: seen.clone() };
        let name = ServerName::try_from("x.example").unwrap();
        assert!(o.verify_server_cert(&cert, &[], &name, &[], UnixTime::now()).is_ok());
        assert_eq!(seen.lock().unwrap().clone(), Some(fp(&cert)));
    }

    #[test]
    fn webpki_refuses_a_self_signed_cert_and_records_it() {
        let cert = CertificateDer::from(b"not a real certificate".to_vec());
        let seen = Seen::default();
        let v = WebPkiObserving::new(seen.clone());
        let name = ServerName::try_from("x.example").unwrap();
        assert!(v.verify_server_cert(&cert, &[], &name, &[], UnixTime::now()).is_err());
        assert_eq!(seen.lock().unwrap().clone(), Some(fp(&cert)));
    }
}
