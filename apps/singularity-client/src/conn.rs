//! One WebSocket connection to a Singularity server: TLS with pinning, the
//! `Hello`/`Challenge` exchange, and framed send/receive.

use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use futures::stream::{SplitSink, SplitStream};
use futures::{SinkExt, StreamExt};
use singularity_protocol::{server_id_of, ClientFrame, ClientMsg, ServerMsg, NONCE_LEN, SINGULARITY_PROTOCOL_VERSION};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::tls::{connector, server_url_ok, Pin};

/// Budget for TCP + TLS + upgrade + `Hello`/`Challenge`.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a request (or the auth reply) may take.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Keepalive interval on an authenticated socket (the server drops idle ones after 90 s).
pub const PING_EVERY: Duration = Duration::from_secs(30);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The decoded `Challenge`. `server_id == server_id_of(server_pub)` is
/// already checked by [`open`].
#[derive(Debug, Clone)]
pub struct Challenge {
    pub nonce: Vec<u8>,
    pub server_id: String,
    /// Standard base64, as on the wire.
    pub server_pub: String,
    pub server_name: String,
    pub has_owner: bool,
    pub password_required: bool,
}

#[derive(thiserror::Error, Debug)]
pub enum ConnectError {
    #[error("certificate not trusted")]
    UntrustedCert { sha256: String },
    #[error("certificate changed")]
    CertChanged { sha256: String },
    #[error("{code}: {text}")]
    Refused { code: String, text: String },
    #[error("server identity changed")]
    ServerIdChanged,
    #[error("{0}")]
    Io(String),
}

/// What [`Socket::recv_any`] read.
#[derive(Debug)]
pub enum Incoming {
    /// Boxed: a server message is many times the size of a voice body's
    /// handle, and voice bodies are the frequent case on the fallback.
    Msg(Box<ServerMsg>),
    /// A binary message: a voice body (WebSocket fallback, no outer layer).
    Voice(Vec<u8>),
}

/// An open WebSocket to a server, split so a reader can wait while frames
/// are written. Exactly one owner at a time.
pub struct Socket {
    sink: SplitSink<Ws, Message>,
    stream: SplitStream<Ws>,
}

impl Socket {
    /// Writes one frame (bounded by `REQUEST_TIMEOUT`).
    pub async fn send(&mut self, frame: &ClientFrame) -> Result<(), ConnectError> {
        let text = serde_json::to_string(frame).map_err(|e| ConnectError::Io(e.to_string()))?;
        match tokio::time::timeout(REQUEST_TIMEOUT, self.sink.send(Message::Text(text))).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(ConnectError::Io(e.to_string())),
            Err(_) => Err(ConnectError::Io("send timed out".into())),
        }
    }

    /// Writes one binary message: a voice body for the WebSocket fallback
    /// (bounded by `REQUEST_TIMEOUT`).
    pub async fn send_voice(&mut self, body: &[u8]) -> Result<(), ConnectError> {
        match tokio::time::timeout(REQUEST_TIMEOUT, self.sink.send(Message::Binary(body.to_vec()))).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(ConnectError::Io(e.to_string())),
            Err(_) => Err(ConnectError::Io("send timed out".into())),
        }
    }

    /// The next server message; `Err` once the socket is closed or broken.
    /// Frames that are not a `ServerMsg` (binary voice included) are skipped.
    /// Cancel-safe: the only await point is the stream's `next()`.
    pub async fn recv(&mut self) -> Result<ServerMsg, ConnectError> {
        loop {
            if let Incoming::Msg(m) = self.recv_any().await? {
                return Ok(*m);
            }
        }
    }

    /// The next server message or binary voice body; `Err` once the socket
    /// is closed or broken. Unparseable text frames are skipped. Cancel-safe
    /// like [`Socket::recv`].
    pub async fn recv_any(&mut self) -> Result<Incoming, ConnectError> {
        loop {
            match self.stream.next().await {
                Some(Ok(Message::Text(t))) => match serde_json::from_str::<ServerMsg>(&t) {
                    Ok(m) => return Ok(Incoming::Msg(Box::new(m))),
                    Err(e) => tracing::debug!("ignoring an unparseable frame: {e}"),
                },
                Some(Ok(Message::Binary(b))) => return Ok(Incoming::Voice(b)),
                Some(Ok(Message::Close(_))) | None => return Err(ConnectError::Io("connection closed".into())),
                Some(Ok(_)) => continue,
                Some(Err(e)) => return Err(ConnectError::Io(e.to_string())),
            }
        }
    }

    /// `recv` bounded by `REQUEST_TIMEOUT`.
    pub async fn recv_timeout(&mut self) -> Result<ServerMsg, ConnectError> {
        tokio::time::timeout(REQUEST_TIMEOUT, self.recv()).await.unwrap_or_else(|_| Err(ConnectError::Io("no reply".into())))
    }

    /// Sends a Close frame (bounded) and drops the socket.
    pub async fn close(mut self) {
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, self.sink.send(Message::Close(None))).await;
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, self.sink.close()).await;
    }
}

/// 1 s, 2 s, 4 s … capped at 60 s.
pub fn backoff(attempt: u32) -> Duration {
    Duration::from_secs((1u64 << attempt.min(6)).min(60))
}

/// Connects, sends `Hello`, returns the `Challenge`.
///
/// `wss://` with `pin: None` validates against the WebPKI roots; a certificate
/// that fails is reported as `UntrustedCert` with its fingerprint (recorded
/// during the refused handshake, so nothing is ever sent over it). With
/// `pin: Some(fp)` a different certificate is `CertChanged` with the one
/// actually presented. `ws://` (loopback only) ignores the pin.
pub async fn open(url: &str, pin: Option<&str>) -> Result<(Socket, Challenge), ConnectError> {
    open_with(url, pin, CONNECT_TIMEOUT).await
}

pub(crate) async fn open_with(url: &str, pin: Option<&str>, budget: Duration) -> Result<(Socket, Challenge), ConnectError> {
    let url = url.trim();
    if !server_url_ok(url) {
        return Err(ConnectError::Io("invalid server address: use wss://host or ws://127.0.0.1".into()));
    }
    let tls_pin = if url.starts_with("wss://") {
        Some(match pin {
            Some(fp) => Pin::Sha256(fp.to_string()),
            None => Pin::WebPki,
        })
    } else {
        None
    };
    match tokio::time::timeout(budget, open_inner(url, tls_pin)).await {
        Ok(r) => r,
        Err(_) => Err(ConnectError::Io(format!("no answer within {} s", budget.as_secs_f32()))),
    }
}

/// How long one resolved address may take to accept the TCP connection
/// before the next one is tried.
const PER_ADDRESS: Duration = Duration::from_secs(2);

/// Resolves the host of `url` and connects to the first address that answers.
///
/// A host may resolve to an address that silently drops packets (an AAAA
/// record with no IPv6 route behind it). The OS connect timeout on such an
/// address is far longer than [`CONNECT_TIMEOUT`], so each address gets
/// [`PER_ADDRESS`] and the next one is tried.
pub(crate) async fn dial(url: &str) -> Result<TcpStream, String> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let req = url.into_client_request().map_err(|e| e.to_string())?;
    let uri = req.uri();
    let host = uri.host().ok_or("server address has no host")?;
    let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("wss") { 443 } else { 80 });
    let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.trim_start_matches('[').trim_end_matches(']'), port)).await.map_err(|e| e.to_string())?.collect();
    connect_any(&addrs, PER_ADDRESS).await
}

/// Tries `addrs` in order, each for at most `per`; the last error is reported.
async fn connect_any(addrs: &[std::net::SocketAddr], per: Duration) -> Result<TcpStream, String> {
    let mut last = "server address did not resolve".to_string();
    for addr in addrs {
        match tokio::time::timeout(per, TcpStream::connect(addr)).await {
            Ok(Ok(s)) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Ok(Err(e)) => last = e.to_string(),
            Err(_) => last = format!("{addr} did not answer"),
        }
    }
    Err(last)
}

async fn open_inner(url: &str, pin: Option<Pin>) -> Result<(Socket, Challenge), ConnectError> {
    let tcp = dial(url).await.map_err(ConnectError::Io)?;
    let ws = match &pin {
        None => tokio_tungstenite::client_async_tls_with_config(url, tcp, None, None).await.map_err(|e| ConnectError::Io(e.to_string()))?.0,
        Some(p) => {
            let (conn, seen) = connector(p).map_err(ConnectError::Io)?;
            match tokio_tungstenite::client_async_tls_with_config(url, tcp, None, Some(conn)).await {
                Ok((ws, _)) => ws,
                Err(e) => {
                    let refused = seen.lock().ok().and_then(|g| g.clone());
                    return Err(match (p, refused) {
                        (Pin::Sha256(_), Some(sha256)) => ConnectError::CertChanged { sha256 },
                        (Pin::WebPki, Some(sha256)) => ConnectError::UntrustedCert { sha256 },
                        _ => ConnectError::Io(e.to_string()),
                    });
                }
            }
        }
    };
    let (sink, stream) = ws.split();
    let mut sock = Socket { sink, stream };
    sock.send(&ClientFrame { req: 0, msg: ClientMsg::Hello { proto: SINGULARITY_PROTOCOL_VERSION } }).await?;
    let ch = match sock.recv().await? {
        ServerMsg::Challenge { nonce, server_id, server_pub, server_name, has_owner, password_required } => {
            let nonce = B64.decode(nonce).map_err(|_| ConnectError::Io("malformed challenge".into()))?;
            let pub_bytes = B64.decode(&server_pub).map_err(|_| ConnectError::Io("malformed challenge".into()))?;
            if nonce.len() != NONCE_LEN {
                return Err(ConnectError::Io("malformed challenge".into()));
            }
            // A server that cannot back its id with its key is not that server.
            if server_id_of(&pub_bytes) != server_id {
                return Err(ConnectError::ServerIdChanged);
            }
            Challenge { nonce, server_id, server_pub, server_name, has_owner, password_required }
        }
        ServerMsg::Error { code, text, .. } => return Err(ConnectError::Refused { code, text }),
        other => return Err(ConnectError::Io(format!("unexpected first message: {}", msg_kind(&other)))),
    };
    Ok((sock, ch))
}

/// The wire tag of a message, for log and error text (never its content).
pub(crate) fn msg_kind(m: &ServerMsg) -> String {
    serde_json::to_value(m).ok().and_then(|v| v.get("t").and_then(|t| t.as_str()).map(String::from)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn connect_any_moves_on_from_an_address_that_does_not_answer() {
        let live = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let good = live.local_addr().unwrap();
        // A closed port: refused at once.
        let closed = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            l.local_addr().unwrap()
        };
        // TEST-NET-1 is never routed: the connect hangs or fails, never succeeds.
        let dead: std::net::SocketAddr = "192.0.2.1:9".parse().unwrap();
        let per = Duration::from_millis(300);
        let s = tokio::time::timeout(Duration::from_secs(3), connect_any(&[dead, closed, good], per)).await.expect("bounded").expect("reaches the live address");
        assert_eq!(s.peer_addr().unwrap(), good);
        assert!(connect_any(&[dead, closed], per).await.is_err());
        assert!(connect_any(&[], per).await.is_err());
    }
    use crate::test_util::{server, wait_unauth};

    #[test]
    fn backoff_doubles_and_caps() {
        assert_eq!(backoff(0), Duration::from_secs(1));
        assert_eq!(backoff(1), Duration::from_secs(2));
        assert_eq!(backoff(3), Duration::from_secs(8));
        assert_eq!(backoff(5), Duration::from_secs(32));
        assert_eq!(backoff(6), Duration::from_secs(60));
        assert_eq!(backoff(20), Duration::from_secs(60));
        assert_eq!(backoff(u32::MAX), Duration::from_secs(60));
    }

    #[tokio::test]
    async fn plain_loopback_connects_and_reads_the_challenge() {
        let (run, _dir) = server(false).await;
        let (sock, ch) = open(&run.local_url(), None).await.unwrap();
        assert_eq!(ch.server_id, run.server_id);
        assert_eq!(ch.nonce.len(), singularity_protocol::NONCE_LEN);
        assert!(!ch.has_owner && !ch.password_required);
        sock.close().await;
        wait_unauth(&run, 0).await;
        run.shutdown().await;
    }

    #[tokio::test]
    async fn self_signed_cert_without_pin_reports_its_fingerprint() {
        let (run, _dir) = server(true).await;
        let fp = run.cert_sha256.clone().unwrap();
        match open(&run.local_url(), None).await {
            Err(ConnectError::UntrustedCert { sha256 }) => assert_eq!(sha256, fp),
            other => panic!("expected UntrustedCert, got {:?}", other.map(|(_, c)| c.server_id)),
        }
        // Nothing reached the application layer.
        wait_unauth(&run, 0).await;
        run.shutdown().await;
    }

    #[tokio::test]
    async fn pinned_cert_connects() {
        let (run, _dir) = server(true).await;
        let fp = run.cert_sha256.clone().unwrap();
        let (sock, ch) = open(&run.local_url(), Some(&fp)).await.unwrap();
        assert_eq!(ch.server_id, run.server_id);
        // Upper-case pins are the same pin.
        let (sock2, _) = open(&run.local_url(), Some(&fp.to_uppercase())).await.unwrap();
        sock.close().await;
        sock2.close().await;
        run.shutdown().await;
    }

    #[tokio::test]
    async fn changed_cert_is_a_hard_failure() {
        let (run, _dir) = server(true).await;
        let fp = run.cert_sha256.clone().unwrap();
        match open(&run.local_url(), Some(&"00".repeat(32))).await {
            Err(ConnectError::CertChanged { sha256 }) => assert_eq!(sha256, fp),
            other => panic!("expected CertChanged, got {:?}", other.map(|(_, c)| c.server_id)),
        }
        wait_unauth(&run, 0).await;
        run.shutdown().await;
    }

    #[tokio::test]
    async fn bad_urls_are_refused_before_dialing() {
        for url in ["ws://evil.example:1/ws", "http://127.0.0.1:1/ws", "WSS://127.0.0.1:1/ws"] {
            assert!(matches!(open(url, None).await, Err(ConnectError::Io(_))), "{url}");
        }
        assert!(matches!(open("wss://127.0.0.1:1/ws", Some("zz")).await, Err(ConnectError::Io(_))));
    }

    #[tokio::test]
    async fn nothing_listening_is_an_io_error() {
        let port = crate::test_util::free_port();
        let r = tokio::time::timeout(Duration::from_secs(5), open(&format!("ws://127.0.0.1:{port}/ws"), None)).await.unwrap();
        assert!(matches!(r, Err(ConnectError::Io(_))));
    }

    #[tokio::test]
    async fn silent_server_times_out() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((s, _)) = l.accept().await {
                held.push(s);
            }
        });
        let r = tokio::time::timeout(Duration::from_secs(3), open_with(&format!("ws://{addr}/ws"), None, Duration::from_millis(300)))
            .await
            .expect("open hung past its budget");
        assert!(matches!(r, Err(ConnectError::Io(_))));
    }

    use std::sync::Arc;

    /// Serves `cert` but signs the handshake with an unrelated key.
    #[derive(Debug)]
    struct Impostor(Arc<rustls::sign::CertifiedKey>);
    impl rustls::server::ResolvesServerCert for Impostor {
        fn resolve(&self, _: rustls::server::ClientHello<'_>) -> Option<Arc<rustls::sign::CertifiedKey>> {
            Some(self.0.clone())
        }
    }

    #[tokio::test]
    async fn a_stolen_certificate_without_its_key_is_refused_before_hello() {
        use rustls::pki_types::PrivateKeyDer;
        use sha2::{Digest, Sha256};
        // The genuine certificate (public: it travels in clear) and its pin.
        let genuine = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into(), "localhost".into()]).unwrap();
        let cert = genuine.cert.der().clone();
        let pin = hex::encode(Sha256::digest(cert.as_ref()));
        // The attacker's own key.
        let other = rcgen::KeyPair::generate().unwrap();
        let key = rustls::crypto::ring::sign::any_supported_type(&PrivateKeyDer::Pkcs8(other.serialize_der().into())).unwrap();
        let ck = Arc::new(rustls::sign::CertifiedKey::new(vec![cert], key));
        let cfg = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(Impostor(ck)));
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(cfg));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let (got_tx, mut got_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = l.accept().await {
                let (acceptor, got_tx) = (acceptor.clone(), got_tx.clone());
                tokio::spawn(async move {
                    let Ok(tls) = acceptor.accept(tcp).await else { return };
                    let Ok(mut ws) = tokio_tungstenite::accept_async(tls).await else { return };
                    while let Some(Ok(m)) = ws.next().await {
                        if let Message::Text(t) = m {
                            let _ = got_tx.send(t);
                        }
                    }
                });
            }
        });
        let r = open_with(&format!("wss://127.0.0.1:{port}/ws"), Some(&pin), Duration::from_secs(2)).await;
        assert!(r.is_err(), "a server without the certificate's key was accepted");
        assert!(got_rx.try_recv().is_err(), "the client sent application data to the impostor");
        // Give a late frame a moment to show up, then check again.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(got_rx.try_recv().is_err(), "the client sent application data to the impostor");
    }

    #[tokio::test]
    async fn frames_round_trip() {
        let (run, _dir) = server(false).await;
        let (mut sock, _ch) = open(&run.local_url(), None).await.unwrap();
        // A non-auth message during the handshake is refused by the server.
        sock.send(&ClientFrame { req: 1, msg: ClientMsg::Ping }).await.unwrap();
        match sock.recv().await.unwrap() {
            ServerMsg::Error { code, .. } => assert_eq!(code, singularity_protocol::ERR_INVALID),
            other => panic!("{other:?}"),
        }
        assert!(sock.recv().await.is_err(), "the server closes after the refusal");
        run.shutdown().await;
    }
}
