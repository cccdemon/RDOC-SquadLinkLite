//! WebSocket signaling client.
//!
//! Encryption rule ("Nichts verlässt unverschlüsselt den Rechner"):
//!   - `ws://`  allowed ONLY for loopback (never leaves the machine).
//!   - `wss://` required for every other host; the server's self-signed cert
//!     is pinned by SHA-256 via env CERT_SHA256 (no CA needed).

use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use futures::{SinkExt, StreamExt};
use protocol::{ClientMsg, ServerMsg};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::Connector;

pub struct Signaling {
    pub out: mpsc::UnboundedSender<ClientMsg>,
    pub incoming: mpsc::UnboundedReceiver<ServerMsg>,
}

/// Extract the lowercased host from a ws(s):// URL (no deps). Handles
/// `user@host:port`, `[::1]:port`, trailing path. Returns None if malformed.
pub fn url_host(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit('@').next()?; // drop userinfo
    let host = if let Some(after) = hostport.strip_prefix('[') {
        after.split(']').next()? // [ipv6]
    } else {
        hostport.split(':').next()? // host:port
    };
    if host.is_empty() {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

/// True only when the URL's HOST is exactly a loopback address — parsed, not
/// substring-matched (so `ws://evil.example/127.0.0.1` is NOT loopback).
fn is_loopback(url: &str) -> bool {
    matches!(url_host(url).as_deref(), Some("localhost") | Some("127.0.0.1") | Some("::1"))
}

/// Acceptable signaling endpoint policy (shared with the Tauri command layer):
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

/// Verifier that trusts exactly one cert, matched by its SHA-256 fingerprint.
///
/// Only the chain and the host name are skipped. The certificate itself is
/// public (it travels in clear in every TLS 1.2 handshake and anyone who
/// connects once has it), so a matching fingerprint proves nothing about the
/// peer: it must still prove that it holds the certificate's private key. The
/// handshake signature is therefore verified against the pinned certificate's
/// key, in TLS 1.2 and in TLS 1.3.
#[derive(Debug)]
struct PinnedCert {
    sha256: [u8; 32],
    /// The signature algorithms of the provider the connection runs on.
    algs: WebPkiSupportedAlgorithms,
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
            Err(rustls::Error::General("certificate pin mismatch".into()))
        }
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

/// The crypto provider of the pinned connection, named explicitly so the
/// config does not depend on what the process default happens to be.
fn pinned_provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// Parses a SHA-256 pin: 64 hex characters, any case, surrounding whitespace
/// ignored.
fn parse_pin(cert_sha256: &str) -> Result<[u8; 32]> {
    let bytes = hex::decode(cert_sha256.trim()).map_err(|_| anyhow!("CERT_SHA256 ist kein gültiges Hex"))?;
    bytes.try_into().map_err(|_| anyhow!("CERT_SHA256 muss 32 Byte (64 Hex-Zeichen) sein"))
}

/// The TLS client config that accepts exactly the certificate with this
/// fingerprint, presented by a peer that holds its key.
fn pinned_config(cert_sha256: &str) -> Result<rustls::ClientConfig> {
    let sha256 = parse_pin(cert_sha256)?;
    let provider = pinned_provider();
    let algs = provider.signature_verification_algorithms;
    Ok(rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedCert { sha256, algs }))
        .with_no_client_auth())
}

fn pinned_connector(cert_sha256: &str) -> Result<Connector> {
    Ok(Connector::Rustls(Arc::new(pinned_config(cert_sha256)?)))
}

/// Budget for the whole WS handshake (TCP + TLS + upgrade). The engine runs
/// `connect` inline in its select loop, so without a bound a blackholed server
/// freezes PTT, chat and mesh events for the OS connect timeout.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Inbound silence after which the link counts as dead (server pongs every
/// 25 s ping, so a live link never gets near this).
const RECV_IDLE: Duration = Duration::from_secs(60);

pub async fn connect(url: &str, cert_sha256: Option<&str>) -> Result<Signaling> {
    connect_with_timeout(url, cert_sha256, CONNECT_TIMEOUT).await
}

pub async fn connect_with_timeout(url: &str, cert_sha256: Option<&str>, budget: Duration) -> Result<Signaling> {
    match tokio::time::timeout(budget, connect_inner(url, cert_sha256)).await {
        Ok(r) => r,
        Err(_) => bail!("Signaling-Server antwortet nicht (Timeout nach {} s)", budget.as_secs_f32()),
    }
}

async fn connect_inner(url: &str, cert_sha256: Option<&str>) -> Result<Signaling> {
    // Same policy as the IPC layer. Without this gate `WSS://host` skips the
    // `wss://` branch and would connect without honoring the certificate pin.
    if !server_url_ok(url) {
        bail!("ungültige Server-Adresse - erlaubt sind wss://host oder ws://127.0.0.1");
    }
    let ws = if url.starts_with("wss://") {
        if let Some(pin) = cert_sha256 {
            // Self-signed server → pin its cert by SHA-256 (no CA).
            let connector = pinned_connector(pin)?;
            let (ws, _) =
                tokio_tungstenite::connect_async_tls_with_config(url, None, false, Some(connector))
                    .await?;
            ws
        } else {
            // No pin → standard CA validation (webpki roots). Works for real
            // certs like Let's Encrypt (e.g. subraum.cc behind Caddy).
            let (ws, _) = tokio_tungstenite::connect_async(url).await?;
            ws
        }
    } else {
        // `server_url_ok` above already guarantees this is ws:// to a loopback
        // host, so no pin is needed: the frames never leave the machine.
        let (ws, _) = tokio_tungstenite::connect_async(url).await?;
        ws
    };

    let (mut sink, mut stream) = ws.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<ClientMsg>();
    let (in_tx, in_rx) = mpsc::unbounded_channel::<ServerMsg>();

    tokio::spawn(async move {
        // Heartbeat: an idle signaling WS is otherwise reaped by proxy/NAT idle
        // timeouts. Ping every 25s (the server auto-replies Pong) to keep it open
        // and to detect a dead connection promptly.
        let mut ping = tokio::time::interval(std::time::Duration::from_secs(25));
        ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                m = out_rx.recv() => {
                    match m {
                        Some(m) => {
                            if let Ok(s) = serde_json::to_string(&m) {
                                if sink.send(Message::Text(s)).await.is_err() {
                                    break;
                                }
                            }
                        }
                        None => {
                            // Owner dropped the handle: close the socket, or it
                            // lingers server-side until the idle reaper runs.
                            let _ = sink.close().await;
                            break;
                        }
                    }
                }
                _ = ping.tick() => {
                    if sink.send(Message::Ping(Vec::new())).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
    tokio::spawn(async move {
        // Dead-link watchdog: pings go out every 25 s, but a half-open TCP
        // connection answers nothing and `next()` would block until the OS
        // gives up. Silence past RECV_IDLE ends the connection; the engine
        // sees `incoming` close and runs its reconnect path.
        while let Ok(Some(Ok(msg))) = tokio::time::timeout(RECV_IDLE, stream.next()).await {
            if let Message::Text(t) = msg {
                if let Ok(sm) = serde_json::from_str::<ServerMsg>(&t) {
                    if in_tx.send(sm).is_err() {
                        break;
                    }
                }
            }
        }
    });

    Ok(Signaling { out: out_tx, incoming: in_rx })
}

#[cfg(test)]
mod tests {
    use super::{is_loopback, server_url_ok, url_host};

    #[test]
    fn server_policy() {
        assert!(server_url_ok("wss://subraum.cc/ws"));
        assert!(server_url_ok("ws://127.0.0.1:8080/ws"));
        assert!(server_url_ok("ws://localhost:8080/ws"));
        assert!(!server_url_ok("ws://evil.example/ws")); // plain ws, non-loopback
        assert!(!server_url_ok("ws://evil.example/127.0.0.1")); // spoof
        assert!(!server_url_ok("http://subraum.cc")); // wrong scheme
        assert!(!server_url_ok("wss://")); // empty host
    }

    #[test]
    fn host_parsing() {
        assert_eq!(url_host("ws://127.0.0.1:8080/ws").as_deref(), Some("127.0.0.1"));
        assert_eq!(url_host("wss://subraum.cc/ws").as_deref(), Some("subraum.cc"));
        assert_eq!(url_host("ws://[::1]:8080/ws").as_deref(), Some("::1"));
        assert_eq!(url_host("wss://user@Host.Example:443/x").as_deref(), Some("host.example"));
        // host is evil.example, NOT the loopback string in the path
        assert_eq!(url_host("ws://evil.example/127.0.0.1").as_deref(), Some("evil.example"));
    }

    #[test]
    fn loopback_allowed_hosts() {
        assert!(is_loopback("ws://127.0.0.1:8080/ws"));
        assert!(is_loopback("ws://localhost:8080/ws"));
        assert!(is_loopback("ws://[::1]:8080/ws"));
        assert!(is_loopback("ws://LOCALHOST/ws")); // case-insensitive
    }

    #[test]
    fn loopback_rejects_spoofed() {
        // The security finding: path/userinfo containing 127.0.0.1 must NOT pass.
        assert!(!is_loopback("ws://evil.example/127.0.0.1"));
        assert!(!is_loopback("ws://127.0.0.1.evil.example/ws"));
        assert!(!is_loopback("ws://localhost.evil.example/ws"));
        assert!(!is_loopback("ws://127.0.0.1@evil.example/ws"));
        assert!(!is_loopback("wss://subraum.cc/ws"));
    }
}

#[cfg(test)]
mod connect_tests {
    use super::*;
    use std::time::Duration;

    /// A server that accepts TCP but never finishes the WS handshake (black
    /// hole, broken proxy) must not stall the caller: the engine runs this
    /// inline in its select loop, so a hang freezes PTT, chat and the mesh.
    #[tokio::test]
    async fn connect_gives_up_when_the_server_never_answers() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((s, _)) = l.accept().await {
                held.push(s); // keep the socket open, say nothing
            }
        });
        let url = format!("ws://{addr}");
        let r = tokio::time::timeout(
            Duration::from_secs(3),
            connect_with_timeout(&url, None, Duration::from_millis(300)),
        )
        .await
        .expect("connect hung past its budget");
        let err = r.err().expect("connect succeeded against a silent server").to_string();
        assert!(err.contains("Timeout"), "unexpected error: {err}");
    }
}

#[cfg(test)]
mod scheme_gate_tests {
    use super::*;

    #[tokio::test]
    async fn connect_rejects_an_uppercase_scheme_instead_of_skipping_the_pin() {
        let err = match connect_inner("WSS://127.0.0.1:1/ws", Some("00")).await {
            Ok(_) => panic!("uppercase scheme must be rejected"),
            Err(e) => e.to_string(),
        };
        assert!(err.contains("wss://"), "{err}");
    }
    #[test]
    fn server_url_ok_rejects_uppercase_schemes() {
        assert!(!server_url_ok("WSS://subraum.cc/ws"));
        assert!(!server_url_ok("WS://127.0.0.1/ws"));
    }

    #[tokio::test]
    async fn connect_refuses_plain_ws_to_a_remote_host_before_dialing() {
        // No socket is opened: the policy gate fires first, whatever the host.
        let err = connect_inner("ws://evil.example:1/ws", None).await.err().unwrap().to_string();
        assert!(err.contains("ungültige Server-Adresse"), "{err}");
        let err = connect_inner("http://127.0.0.1:1/ws", None).await.err().unwrap().to_string();
        assert!(err.contains("ungültige Server-Adresse"), "{err}");
    }
}

#[cfg(test)]
mod url_and_pin_tests {
    use super::*;

    #[test]
    fn url_host_rejects_malformed_input() {
        assert_eq!(url_host("no-scheme-here"), None);
        assert_eq!(url_host("wss://"), None);
        assert_eq!(url_host("wss://:443/ws"), None);
        assert_eq!(url_host("wss://@/ws"), None);
        // Query and fragment terminate the authority like a path does.
        assert_eq!(url_host("wss://Host.Example?x=1").as_deref(), Some("host.example"));
        assert_eq!(url_host("wss://host.example#frag").as_deref(), Some("host.example"));
        assert_eq!(url_host("ws://[::1]").as_deref(), Some("::1"));
        assert_eq!(url_host("wss://a@b@host:1").as_deref(), Some("host"));
    }

    #[test]
    fn server_url_ok_trims_surrounding_whitespace() {
        assert!(server_url_ok("  wss://subraum.cc/ws\n"));
        assert!(server_url_ok("\tws://localhost:1420 "));
        assert!(!server_url_ok("   "));
    }

    #[test]
    fn pinned_connector_validates_the_fingerprint_format() {
        let err = |s: &str| pinned_connector(s).err().expect("must fail").to_string();
        assert!(err("zz").contains("Hex"));
        assert!(err(&"ab".repeat(31)).contains("32 Byte"));
        assert!(err(&"ab".repeat(33)).contains("32 Byte"));
        assert!(pinned_connector(&format!("  {}  ", "ab".repeat(32))).is_ok()); // trimmed
        assert!(matches!(pinned_connector(&"AB".repeat(32)).unwrap(), Connector::Rustls(_)));
    }

    #[test]
    fn pinned_cert_accepts_only_the_pinned_certificate() {
        let cert = CertificateDer::from(b"any DER bytes stand in for a cert".to_vec());
        let pin = PinnedCert {
            sha256: Sha256::digest(cert.as_ref()).into(),
            algs: pinned_provider().signature_verification_algorithms,
        };
        let name = ServerName::try_from("subraum.cc").unwrap();
        assert!(pin.verify_server_cert(&cert, &[], &name, &[], UnixTime::now()).is_ok());
        let other = CertificateDer::from(b"a different certificate".to_vec());
        let err = pin.verify_server_cert(&other, &[], &name, &[], UnixTime::now()).unwrap_err();
        assert!(err.to_string().contains("pin mismatch"), "{err}");
        // Intermediates and the server name play no part: the leaf hash is everything.
        assert!(pin.verify_server_cert(&cert, std::slice::from_ref(&other), &ServerName::try_from("evil.example").unwrap(), &[], UnixTime::now()).is_ok());
        assert!(!pin.supported_verify_schemes().is_empty());
    }
}

/// The pinned config against a real TLS server, in memory: no socket, no
/// mock. The point is the handshake signature: a peer that shows the pinned
/// certificate must also hold its key.
#[cfg(test)]
mod pinned_handshake_tests {
    use super::*;
    use rustls::pki_types::{PrivateKeyDer, PrivateSec1KeyDer};
    use rustls::server::{ClientHello, ResolvesServerCert};
    use rustls::sign::CertifiedKey;
    use rustls::{ClientConnection, ServerConfig, ServerConnection, SupportedProtocolVersion};

    // A throwaway self-signed ECDSA P-256 certificate (CN "subraum signaling
    // test", made with openssl for this test only) and its key, and a second
    // key that does not belong to it. None of them is used anywhere else.
    const CERT: &str = "308201b030820157a0030201020214400f8e570059a95c924835227be4fca180ebd1a6300a06082a8648ce3d04030230\
        21311f301d06035504030c167375627261756d207369676e616c696e6720746573743020170d32363132323531363239\
        34335a180f32313236313230313136323934335a3021311f301d06035504030c167375627261756d207369676e616c69\
        6e6720746573743059301306072a8648ce3d020106082a8648ce3d030107034200044e615fb7dc1c95bf46794a50a179\
        96b5c55a867f3aa32210f28eb81a91ef2149094d5a3a7c7cdf337373d5ed77fa55a05a144576579d7811550f43692138\
        83eea36b3069301d0603551d0e041604140f1e2f2379cbbecbf487146142af99d1f41ea72e301f0603551d2304183016\
        80140f1e2f2379cbbecbf487146142af99d1f41ea72e300f0603551d130101ff040530030101ff30160603551d11040f\
        300d820b70696e6e65642e74657374300a06082a8648ce3d0403020347003044021f224e7a90505dc0e2db7433476237\
        015c56d00ec75b522c599e2849c32c521b022100a8573081b2b88f64692e655e5e561aef0e89ec96b25cadf7463e22da\
        a28abf0c";
    const CERT_KEY: &str = "3077020101042085055a82c7612e7ad325db815ab509de86f225c98a00e100996f066a970fb73ca00a06082a8648ce3d\
        030107a144034200044e615fb7dc1c95bf46794a50a17996b5c55a867f3aa32210f28eb81a91ef2149094d5a3a7c7cdf\
        337373d5ed77fa55a05a144576579d7811550f4369213883ee";
    const OTHER_KEY: &str = "30770201010420a5c6d0750f8a0d8195b2dcb2bfdf28e6415e0bbf68655ca9bf31b39f96b02536a00a06082a8648ce3d\
        030107a144034200044f8884713d88c7376eb1369f59c2dfaeadd3ac8bfde4ddc694a520cc4b3d2d9f60cf7c6c062bb1\
        33728fb2e47c06233d6e76533d40ad868ae4fc5f6a6b1c7414";

    fn cert() -> CertificateDer<'static> {
        CertificateDer::from(hex::decode(CERT).unwrap())
    }

    fn fingerprint() -> String {
        hex::encode(Sha256::digest(cert().as_ref()))
    }

    /// Hands out one certificate with one key and does not ask whether they
    /// belong together: what a peer that only copied the certificate does.
    #[derive(Debug)]
    struct Presents(Arc<CertifiedKey>);
    impl ResolvesServerCert for Presents {
        fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
            Some(self.0.clone())
        }
    }

    /// A server that shows the test certificate and signs with `key_hex`.
    fn server(key_hex: &str, version: &'static SupportedProtocolVersion) -> ServerConfig {
        let provider = pinned_provider();
        let der = PrivateKeyDer::Sec1(PrivateSec1KeyDer::from(hex::decode(key_hex).unwrap()));
        let key = provider.key_provider.load_private_key(der).unwrap();
        ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[version])
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(Presents(Arc::new(CertifiedKey::new(vec![cert()], key)))))
    }

    /// Runs the handshake between the pinned client config and `server`,
    /// passing the bytes by hand. Ok is the negotiated protocol version, Err
    /// is the client's reason to refuse.
    fn handshake(pin: &str, server: ServerConfig) -> Result<rustls::ProtocolVersion, rustls::Error> {
        let client = Arc::new(pinned_config(pin).unwrap());
        let name = ServerName::try_from("pinned.test").unwrap();
        let mut c = ClientConnection::new(client, name).unwrap();
        let mut s = ServerConnection::new(Arc::new(server)).unwrap();
        for _ in 0..20 {
            if !c.is_handshaking() && !s.is_handshaking() {
                return Ok(c.protocol_version().expect("a finished handshake has a version"));
            }
            let mut wire = Vec::new();
            while c.wants_write() {
                c.write_tls(&mut wire).unwrap();
            }
            if !wire.is_empty() {
                s.read_tls(&mut wire.as_slice()).unwrap();
                // The server's view of a refused handshake is not the subject.
                let _ = s.process_new_packets();
            }
            let mut wire = Vec::new();
            while s.wants_write() {
                s.write_tls(&mut wire).unwrap();
            }
            if !wire.is_empty() {
                c.read_tls(&mut wire.as_slice()).unwrap();
                c.process_new_packets()?;
            }
        }
        panic!("the handshake neither finished nor failed");
    }

    const VERSIONS: [&SupportedProtocolVersion; 2] = [&rustls::version::TLS13, &rustls::version::TLS12];

    #[test]
    fn the_pinned_certificate_with_its_key_is_accepted() {
        for v in VERSIONS {
            assert_eq!(handshake(&fingerprint(), server(CERT_KEY, v)), Ok(v.version));
        }
        // The pin is read in any case and with whitespace around it.
        let pin = format!("  {}\n", fingerprint().to_uppercase());
        assert!(handshake(&pin, server(CERT_KEY, &rustls::version::TLS13)).is_ok());
    }

    #[test]
    fn another_fingerprint_is_refused() {
        // The server is honest and holds its key, but it is not the pinned one.
        let mut pin = fingerprint().into_bytes();
        pin[0] = if pin[0] == b'0' { b'1' } else { b'0' };
        let pin = String::from_utf8(pin).unwrap();
        for v in VERSIONS {
            let err = handshake(&pin, server(CERT_KEY, v)).unwrap_err();
            assert!(err.to_string().contains("pin mismatch"), "{v:?}: {err}");
        }
    }

    /// The finding: the certificate is public, so showing it proves nothing.
    /// A peer that presents the pinned certificate but signs the handshake
    /// with a key of its own must be refused.
    #[test]
    fn the_pinned_certificate_without_its_key_is_refused() {
        for v in VERSIONS {
            let err = handshake(&fingerprint(), server(OTHER_KEY, v)).unwrap_err();
            assert_eq!(
                err,
                rustls::Error::InvalidCertificate(rustls::CertificateError::BadSignature),
                "{v:?}"
            );
        }
    }

    #[test]
    fn the_verifier_offers_the_schemes_of_its_provider() {
        let provider = pinned_provider();
        let pin = PinnedCert { sha256: [0; 32], algs: provider.signature_verification_algorithms };
        let schemes = pin.supported_verify_schemes();
        assert_eq!(schemes, provider.signature_verification_algorithms.supported_schemes());
        assert!(schemes.contains(&SignatureScheme::ECDSA_NISTP256_SHA256));
        assert!(schemes.contains(&SignatureScheme::ED25519));
    }
}

#[cfg(test)]
mod relay_tests {
    use super::*;
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    /// A fake InitConnection on loopback: hands back the accepted socket.
    async fn fake_server() -> (String, TcpListener) {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/ws", l.local_addr().unwrap());
        (url, l)
    }

    /// Outbound `ClientMsg`s reach the server as JSON text; inbound text frames
    /// come back as `ServerMsg`s; anything that is not a `ServerMsg` is dropped
    /// without killing the link.
    #[tokio::test]
    async fn frames_are_relayed_both_ways_and_garbage_is_ignored() {
        let (url, l) = fake_server().await;
        let server = tokio::spawn(async move {
            let (s, _) = l.accept().await.unwrap();
            let mut ws = accept_async(s).await.unwrap();
            // Garbage first, then a binary frame, then a real message.
            ws.send(Message::Text("{\"t\":\"nope\"}".into())).await.unwrap();
            ws.send(Message::Binary(vec![1, 2, 3])).await.unwrap();
            ws.send(Message::Text(serde_json::to_string(&ServerMsg::Warn { size: 12, cap: 12 }).unwrap())).await.unwrap();
            // Then read what the client sent.
            let got = loop {
                match ws.next().await {
                    Some(Ok(Message::Text(t))) => break t,
                    Some(Ok(_)) => continue,
                    other => panic!("{other:?}"),
                }
            };
            got
        });

        let sig = connect(&url, None).await.unwrap();
        let mut incoming = sig.incoming;
        match tokio::time::timeout(Duration::from_secs(3), incoming.recv()).await.unwrap() {
            Some(ServerMsg::Warn { size, cap }) => assert_eq!((size, cap), (12, 12)),
            other => panic!("{other:?}"),
        }
        sig.out.send(ClientMsg::Ptt { active: true }).unwrap();
        let got = tokio::time::timeout(Duration::from_secs(3), server).await.unwrap().unwrap();
        assert!(matches!(serde_json::from_str::<ClientMsg>(&got).unwrap(), ClientMsg::Ptt { active: true }), "{got}");
    }

    /// A pin given for a plain loopback `ws://` URL is irrelevant and must not
    /// break the connection (the engine passes the configured pin through).
    #[tokio::test]
    async fn pin_is_ignored_for_loopback_ws() {
        let (url, l) = fake_server().await;
        tokio::spawn(async move {
            let (s, _) = l.accept().await.unwrap();
            let mut ws = accept_async(s).await.unwrap();
            while let Some(Ok(_)) = ws.next().await {}
        });
        assert!(connect(&url, Some("deadbeef")).await.is_ok());
    }

    /// Dropping the handle closes the socket, so the server sees us leave
    /// instead of waiting for its idle reaper.
    #[tokio::test]
    async fn dropping_the_handle_closes_the_socket() {
        let (url, l) = fake_server().await;
        let server = tokio::spawn(async move {
            let (s, _) = l.accept().await.unwrap();
            let mut ws = accept_async(s).await.unwrap();
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(_))) | None => return true,
                    Some(Ok(_)) => continue,
                    Some(Err(_)) => return true,
                }
            }
        });
        let sig = connect(&url, None).await.unwrap();
        drop(sig);
        assert!(tokio::time::timeout(Duration::from_secs(3), server).await.expect("server never saw the close").unwrap());
    }

    /// When the server closes, `incoming` ends — the engine's cue to reconnect.
    #[tokio::test]
    async fn server_close_ends_the_incoming_stream() {
        let (url, l) = fake_server().await;
        tokio::spawn(async move {
            let (s, _) = l.accept().await.unwrap();
            let mut ws = accept_async(s).await.unwrap();
            ws.close(None).await.unwrap();
        });
        let sig = connect(&url, None).await.unwrap();
        let mut incoming = sig.incoming;
        let end = tokio::time::timeout(Duration::from_secs(3), incoming.recv()).await.unwrap();
        assert!(end.is_none());
    }

    #[tokio::test]
    async fn connect_fails_fast_when_nothing_listens() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/ws", l.local_addr().unwrap());
        drop(l); // port is now closed
        let r = tokio::time::timeout(Duration::from_secs(5), connect(&url, None)).await.unwrap();
        assert!(r.is_err());
    }
}
