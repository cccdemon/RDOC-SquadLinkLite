//! Sends and fetches attached files over HTTP on the server's own address,
//! with exactly the certificate rule of the control connection: the pinned
//! certificate for a self-signed server, the web PKI otherwise, plain TCP
//! only for a loopback `ws://` address. The webview never talks to a
//! server itself.
//!
//! Each transfer is one request on its own connection, authorised by a
//! one-time ticket from the control connection. A whole file is held in
//! memory; [`MAX_TRANSFER_BYTES`] bounds that.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{CONTENT_LENGTH, HOST};
use hyper::{Method, Request, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::Connector;

use crate::conn::dial;
use crate::tls::{connector, server_url_ok, Pin};

/// Largest file this client sends or fetches (it is held in memory).
pub const MAX_TRANSFER_BYTES: u64 = 512 * 1024 * 1024;
/// A whole transfer, connection included.
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(300);

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// Host (as it goes into the `Host` header and the TLS name), and whether
/// the address is `wss`.
fn target(url: &str) -> Result<(String, bool), String> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let req = url.into_client_request().map_err(|e| e.to_string())?;
    let uri = req.uri();
    let host = uri.host().ok_or("server address has no host")?.to_string();
    let tls = uri.scheme_str() == Some("wss");
    let authority = match uri.port_u16() {
        Some(p) => format!("{host}:{p}"),
        None => host.clone(),
    };
    Ok((authority, tls))
}

/// A connection to the server of `url` (its WebSocket address), under the
/// same certificate rule as the control connection.
async fn connect(url: &str, pin: Option<&str>) -> Result<(Box<dyn Io>, String), String> {
    let url = url.trim();
    if !server_url_ok(url) {
        return Err("invalid server address".into());
    }
    let (authority, tls) = target(url)?;
    let tcp = dial(url).await?;
    if !tls {
        return Ok((Box::new(tcp), authority));
    }
    let pin = match pin {
        Some(fp) => Pin::Sha256(fp.to_string()),
        None => Pin::WebPki,
    };
    let (conn, _seen) = connector(&pin)?;
    let Connector::Rustls(config) = conn else { return Err("no TLS configuration".into()) };
    let host = authority.rsplit_once(':').map_or(authority.as_str(), |(h, _)| h).trim_start_matches('[').trim_end_matches(']').to_string();
    let name = rustls::pki_types::ServerName::try_from(host).map_err(|e| e.to_string())?;
    let stream = tokio_rustls::TlsConnector::from(Arc::clone(&config)).connect(name, tcp).await.map_err(|e| e.to_string())?;
    Ok((Box::new(stream), authority))
}

/// One request; the answer's status and its body up to `max` bytes.
async fn request(url: &str, pin: Option<&str>, method: Method, path: &str, body: Vec<u8>, max: u64) -> Result<(StatusCode, Bytes), String> {
    let run = async {
        let (io, authority) = connect(url, pin).await?;
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(io)).await.map_err(|e| e.to_string())?;
        // Drives the connection; ends with it.
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header(HOST, authority)
            .header(CONTENT_LENGTH, body.len())
            .body(Full::new(Bytes::from(body)))
            .map_err(|e| e.to_string())?;
        let res = sender.send_request(req).await.map_err(|e| e.to_string())?;
        let status = res.status();
        let body = Limited::new(res.into_body(), max as usize).collect().await.map_err(|e| format!("reading the answer: {e}"))?.to_bytes();
        Ok::<_, String>((status, body))
    };
    tokio::time::timeout(TRANSFER_TIMEOUT, run).await.unwrap_or_else(|_| Err("the transfer took too long".into()))
}

/// A ticket is 64 hex characters; nothing else is put into a path.
fn token_ok(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Sends `bytes` as the file the upload `token` names.
pub(crate) async fn put(url: &str, pin: Option<&str>, token: &str, bytes: Vec<u8>) -> Result<(), String> {
    if !token_ok(token) {
        return Err("malformed ticket".into());
    }
    let (status, _) = request(url, pin, Method::PUT, &format!("/files/up/{token}"), bytes, 4096).await?;
    if status == StatusCode::NO_CONTENT {
        Ok(())
    } else {
        Err(format!("the server refused the upload ({})", status.as_u16()))
    }
}

/// Fetches the file the download `token` names; an answer longer than
/// `max` bytes is an error, not a truncated file.
pub(crate) async fn get(url: &str, pin: Option<&str>, token: &str, max: u64) -> Result<Vec<u8>, String> {
    if !token_ok(token) {
        return Err("malformed ticket".into());
    }
    let (status, body) = request(url, pin, Method::GET, &format!("/files/dl/{token}"), Vec::new(), max).await?;
    if status == StatusCode::OK {
        Ok(body.to_vec())
    } else {
        Err(format!("the server refused the download ({})", status.as_u16()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_http_target_follows_the_websocket_address() {
        assert_eq!(target("wss://sg.example:8443/ws").unwrap(), ("sg.example:8443".to_string(), true));
        assert_eq!(target("wss://sg.example/ws").unwrap(), ("sg.example".to_string(), true));
        assert_eq!(target("ws://127.0.0.1:9000/ws").unwrap(), ("127.0.0.1:9000".to_string(), false));
        assert!(target("kein url").is_err());
    }

    #[test]
    fn only_a_ticket_goes_into_the_path() {
        assert!(token_ok(&"0f".repeat(32)));
        for bad in ["", "abc", &"0f".repeat(31), &"zz".repeat(32), &format!("{}/../x", "0f".repeat(30)), &"0f".repeat(33)] {
            assert!(!token_ok(bad), "{bad:?}");
        }
    }

    #[tokio::test]
    async fn a_refused_address_never_connects() {
        assert!(put("http://example.org/ws", None, &"0f".repeat(32), vec![1]).await.is_err());
        assert!(get("ws://example.org/ws", None, &"0f".repeat(32), 10).await.is_err(), "plain ws only on loopback");
        assert!(get("ws://127.0.0.1:9/ws", None, "kein-ticket", 10).await.is_err());
    }
}
