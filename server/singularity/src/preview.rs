//! Link previews: the server fetches a page a message links to and reads
//! its title, description, site name and one picture.
//!
//! The members' clients never fetch a foreign address because a message
//! contains it; this server does it in their place, once per message. That
//! makes the server a fetcher of addresses strangers choose, so every
//! request is fenced in:
//!
//! - only `http` and `https`, only the standard ports;
//! - the host is resolved here and every address it resolves to must be a
//!   public one (no loopback, private, link-local, carrier-NAT, multicast
//!   or reserved range, IPv4 or IPv6); the connection then goes to exactly
//!   the address that was checked, so a second DNS answer cannot move it;
//! - a redirect is followed at most [`MAX_REDIRECTS`] times and each hop is
//!   checked the same way;
//! - at most [`MAX_PAGE_BYTES`] of a page and [`MAX_IMAGE_BYTES`] of a
//!   picture are read, and one preview takes at most [`TIMEOUT`];
//! - a page must say it is HTML; a picture must be PNG, JPEG, GIF or WebP
//!   by its first bytes.
//!
//! What a page says is text from a stranger: it is cleaned to plain text
//! here and shown as plain text by the client. The picture is passed on as
//! it came (the server never decodes it).

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::header::{ACCEPT, CONTENT_TYPE, HOST, LOCATION, USER_AGENT};
use hyper::{Request, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use singularity_protocol::sniff_image;
use tokio::io::{AsyncRead, AsyncWrite};

pub const MAX_REDIRECTS: usize = 3;
pub const MAX_PAGE_BYTES: usize = 512 * 1024;
pub const MAX_IMAGE_BYTES: usize = 1024 * 1024;
pub const TIMEOUT: Duration = Duration::from_secs(5);
const TITLE_CHARS: usize = 200;
const DESCRIPTION_CHARS: usize = 300;
const SITE_CHARS: usize = 80;
const AGENT: &str = "subraum-singularity-linkpreview";

/// What was read from one link.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Found {
    pub site: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    /// The picture's bytes and its type (`sniff_image`).
    pub image: Option<(Vec<u8>, &'static str)>,
}

impl Found {
    pub fn is_empty(&self) -> bool {
        self.site.is_none() && self.title.is_none() && self.description.is_none() && self.image.is_none()
    }
}

/// Whether `ip` is an address on the public internet. Everything a server
/// could reach only from the inside is refused.
pub fn ip_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_unspecified()
                || v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_documentation()
                || o[0] == 0
                // Carrier-grade NAT 100.64.0.0/10.
                || (o[0] == 100 && (o[1] & 0xC0) == 64)
                // IETF protocol assignments 192.0.0.0/24, benchmarking 198.18.0.0/15.
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (o[1] & 0xFE) == 18)
                // Reserved 240.0.0.0/4.
                || o[0] >= 240)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return ip_public(IpAddr::V4(v4));
            }
            let s = v6.segments();
            !(v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                // Unique local fc00::/7, link-local fe80::/10.
                || (s[0] & 0xFE00) == 0xFC00
                || (s[0] & 0xFFC0) == 0xFE80
                // IPv4-compatible ::/96, NAT64 64:ff9b::/96, documentation 2001:db8::/32.
                || (s[0] == 0 && s[1] == 0 && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0)
                || (s[0] == 0x64 && s[1] == 0xFF9B)
                || (s[0] == 0x2001 && s[1] == 0x0DB8))
        }
    }
}

/// Where one request goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    /// Path and query, starting with `/`.
    pub path: String,
}

/// Reads an address into a target. Only `http`/`https`, a host, no user
/// name; `standard_ports`: only 80 for `http` and 443 for `https`.
pub fn target_of(url: &str, standard_ports: bool) -> Option<Target> {
    if url.len() > 2000 || url.bytes().any(|b| b <= 0x20 || b >= 0x7F) {
        return None;
    }
    let uri: Uri = url.parse().ok()?;
    let tls = match uri.scheme_str()? {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    let authority = uri.authority()?;
    if authority.as_str().contains('@') {
        return None;
    }
    let host = uri.host()?.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let default = if tls { 443 } else { 80 };
    let port = uri.port_u16().unwrap_or(default);
    if standard_ports && port != default {
        return None;
    }
    let path = uri.path_and_query().map_or("/", |p| p.as_str());
    let path = if path.is_empty() { "/".to_string() } else { path.to_string() };
    Some(Target { tls, host, port, path })
}

impl Target {
    fn url(&self) -> String {
        let default = if self.tls { 443 } else { 80 };
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        let port = if self.port == default { String::new() } else { format!(":{}", self.port) };
        format!("{}://{host}{port}{}", if self.tls { "https" } else { "http" }, self.path)
    }

    fn host_header(&self) -> String {
        let default = if self.tls { 443 } else { 80 };
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == default {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

/// The address a `Location` header (or a picture named by a page) points
/// to, seen from `base`: absolute, scheme-relative, root-relative or
/// relative to the base's directory.
pub fn resolve(base: &Target, location: &str) -> Option<String> {
    let l = location.trim();
    if l.is_empty() {
        return None;
    }
    let lower = l.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(l.to_string());
    }
    // Any other scheme (javascript:, data:, file: …) is not followed.
    if let Some(colon) = l.find(':') {
        if !l[..colon].contains('/') && !l[..colon].contains('?') && !l[..colon].contains('#') {
            return None;
        }
    }
    let origin = base.url();
    let origin = &origin[..origin.len() - base.path.len()];
    if let Some(rest) = l.strip_prefix("//") {
        return Some(format!("{}://{rest}", if base.tls { "https" } else { "http" }));
    }
    if l.starts_with('/') {
        return Some(format!("{origin}{l}"));
    }
    let dir = base.path.split(['?', '#']).next().unwrap_or("/");
    let dir = &dir[..dir.rfind('/').map_or(0, |i| i + 1)];
    Some(format!("{origin}{dir}{l}"))
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[..rest.len().min(12)].find(';');
        let replaced = end.and_then(|e| {
            let name = &rest[1..e];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, e + 1))
        });
        match replaced {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Text from a page as it may be shown: entities decoded, control and
/// bidi-override characters dropped, whitespace as single spaces, at most
/// `max` characters. `None` if nothing is left.
pub fn clean_meta(raw: &str, max: usize) -> Option<String> {
    let decoded = decode_entities(raw);
    let kept: String = decoded
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control() && !('\u{202A}'..='\u{202E}').contains(c) && !('\u{2066}'..='\u{2069}').contains(c))
        .collect();
    let flat = kept.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if flat.is_empty() {
        return None;
    }
    if flat.chars().count() <= max {
        return Some(flat);
    }
    let mut cut: String = flat.chars().take(max - 1).collect();
    cut.push('…');
    Some(cut)
}

/// The value of attribute `name` in the inside of a tag (`lower` is the
/// same text in ASCII lower case, so the indexes match).
fn attr<'a>(tag: &'a str, lower: &str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        // A whole attribute name: preceded by whitespace, followed by `=`.
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let after = lower[from..].trim_start();
        if !before_ok || !after.starts_with('=') {
            continue;
        }
        let value_at = lower.len() - after.len() + 1;
        let value = tag[value_at..].trim_start();
        return Some(match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or(""),
            _ => value.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or(""),
        });
    }
    None
}

/// Bytes up to the `>` that closes a tag; one inside a quoted attribute
/// value does not close it. `None` if the tag never ends.
fn tag_len(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (None, '>') => return Some(i),
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if c == q => quote = None,
            _ => {}
        }
    }
    None
}

/// What a page says about itself, and the address of the picture it names
/// (as written there).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Meta {
    pub site: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
}

/// Reads the OpenGraph tags of `html`, falling back to `<title>` and the
/// plain description. Only tags; nothing is run and no markup is kept.
pub fn parse_meta(html: &str) -> Meta {
    let lower = html.to_ascii_lowercase();
    let mut m = Meta::default();
    let mut plain_description = None;
    let mut from = 0;
    while let Some(i) = lower[from..].find("<meta") {
        let start = from + i + 5;
        let Some(len) = tag_len(&lower[start..]) else { break };
        let (tag, tag_lower) = (&html[start..start + len], &lower[start..start + len]);
        from = start + len;
        let key = attr(tag, tag_lower, "property").or_else(|| attr(tag, tag_lower, "name")).map(|k| k.trim().to_ascii_lowercase());
        let Some(content) = attr(tag, tag_lower, "content") else { continue };
        match key.as_deref() {
            Some("og:title") if m.title.is_none() => m.title = clean_meta(content, TITLE_CHARS),
            Some("og:description") if m.description.is_none() => m.description = clean_meta(content, DESCRIPTION_CHARS),
            Some("og:site_name") if m.site.is_none() => m.site = clean_meta(content, SITE_CHARS),
            Some("og:image" | "og:image:url" | "og:image:secure_url") if m.image.is_none() => {
                m.image = Some(decode_entities(content.trim())).filter(|u| !u.is_empty() && u.len() <= 2000)
            }
            Some("description") if plain_description.is_none() => plain_description = clean_meta(content, DESCRIPTION_CHARS),
            _ => {}
        }
    }
    if m.title.is_none() {
        if let Some(i) = lower.find("<title") {
            if let Some(open) = lower[i..].find('>') {
                let body = i + open + 1;
                if let Some(end) = lower[body..].find("</title") {
                    m.title = clean_meta(&html[body..body + end], TITLE_CHARS);
                }
            }
        }
    }
    if m.description.is_none() {
        m.description = plain_description;
    }
    m
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// One answer: status, content type, `Location`, and the body's beginning.
struct Answer {
    status: StatusCode,
    content_type: String,
    location: Option<String>,
    body: Vec<u8>,
    /// The body was longer than what was read.
    cut: bool,
}

pub struct Fetcher {
    tls: Arc<rustls::ClientConfig>,
    /// Tests only: local addresses and any port are allowed.
    lenient: bool,
    slots: tokio::sync::Semaphore,
}

impl Fetcher {
    pub fn new() -> Fetcher {
        Fetcher::with(false)
    }

    /// A fetcher without the address fence, for tests against a local
    /// server. Never used by the running server.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn lenient() -> Fetcher {
        Fetcher::with(true)
    }

    fn with(lenient: bool) -> Fetcher {
        let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .expect("the ring provider supports the default protocol versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Fetcher { tls: Arc::new(tls), lenient, slots: tokio::sync::Semaphore::new(4) }
    }

    /// Resolves the target's host and returns the address to connect to:
    /// the first one, and only if every address is public.
    async fn address(&self, t: &Target) -> Option<SocketAddr> {
        let addrs: Vec<SocketAddr> = match t.host.parse::<IpAddr>() {
            Ok(ip) => vec![SocketAddr::new(ip, t.port)],
            Err(_) => tokio::net::lookup_host((t.host.as_str(), t.port)).await.ok()?.collect(),
        };
        if addrs.is_empty() || (!self.lenient && !addrs.iter().all(|a| ip_public(a.ip()))) {
            return None;
        }
        addrs.into_iter().next()
    }

    /// One GET to an already checked target, reading at most `max` bytes.
    async fn get(&self, t: &Target, accept: &'static str, max: usize) -> Option<Answer> {
        let addr = self.address(t).await?;
        let tcp = tokio::net::TcpStream::connect(addr).await.ok()?;
        let io: Box<dyn Io> = if t.tls {
            let name = rustls::pki_types::ServerName::try_from(t.host.clone()).ok()?;
            Box::new(tokio_rustls::TlsConnector::from(Arc::clone(&self.tls)).connect(name, tcp).await.ok()?)
        } else {
            Box::new(tcp)
        };
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(io)).await.ok()?;
        let driver = tokio::spawn(async move {
            let _ = conn.await;
        });
        let req = Request::builder()
            .uri(t.path.as_str())
            .header(HOST, t.host_header())
            .header(USER_AGENT, AGENT)
            .header(ACCEPT, accept)
            .body(Empty::<Bytes>::new())
            .ok()?;
        let res = sender.send_request(req).await.ok()?;
        let status = res.status();
        let header = |name| res.headers().get(name).and_then(|v: &hyper::header::HeaderValue| v.to_str().ok()).map(String::from);
        let content_type = header(CONTENT_TYPE).unwrap_or_default().to_ascii_lowercase();
        let location = header(LOCATION);
        let mut body = Vec::new();
        let mut cut = false;
        let mut incoming = res.into_body();
        while let Some(frame) = incoming.frame().await {
            let Ok(frame) = frame else { break };
            if let Some(data) = frame.data_ref() {
                let room = max - body.len();
                if data.len() > room {
                    body.extend_from_slice(&data[..room]);
                    cut = true;
                    break;
                }
                body.extend_from_slice(data);
            }
        }
        // The rest of a longer answer is not read.
        driver.abort();
        Some(Answer { status, content_type, location, body, cut })
    }

    /// GET with redirects, every hop checked. Returns the final target too.
    async fn follow(&self, url: &str, accept: &'static str, max: usize) -> Option<(Target, Answer)> {
        let mut target = target_of(url, !self.lenient)?;
        for _ in 0..=MAX_REDIRECTS {
            let a = self.get(&target, accept, max).await?;
            if a.status.is_redirection() {
                let next = resolve(&target, a.location.as_deref()?)?;
                target = target_of(&next, !self.lenient)?;
                continue;
            }
            return a.status.is_success().then_some((target, a));
        }
        None
    }

    async fn page(&self, url: &str) -> Option<Found> {
        let (target, a) = self.follow(url, "text/html", MAX_PAGE_BYTES).await?;
        if !a.content_type.starts_with("text/html") && !a.content_type.starts_with("application/xhtml") {
            return None;
        }
        let meta = parse_meta(&String::from_utf8_lossy(&a.body));
        let mut found = Found { site: meta.site, title: meta.title, description: meta.description, image: None };
        if let Some(image_url) = meta.image.and_then(|u| resolve(&target, &u)) {
            if let Some((_, img)) = self.follow(&image_url, "image/*", MAX_IMAGE_BYTES).await {
                // A picture that did not fit is not shown in part.
                if !img.cut {
                    if let Some(kind) = sniff_image(&img.body[..img.body.len().min(16)]) {
                        found.image = Some((img.body, kind));
                    }
                }
            }
        }
        (!found.is_empty()).then_some(found)
    }

    /// The preview of `url`, or `None` if the address is not allowed, does
    /// not answer in time, is no HTML page or says nothing about itself.
    pub async fn preview(&self, url: &str) -> Option<Found> {
        let _slot = self.slots.acquire().await.ok()?;
        tokio::time::timeout(TIMEOUT, self.page(url)).await.ok().flatten()
    }
}

impl Default for Fetcher {
    fn default() -> Self {
        Fetcher::new()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn only_public_addresses_pass() {
        for ok in ["1.1.1.1", "85.215.253.135", "2606:4700:4700::1111", "2a00:1158::14"] {
            assert!(ip_public(ok.parse().unwrap()), "{ok}");
        }
        for bad in [
            "0.0.0.0", "0.1.2.3", "127.0.0.1", "127.255.255.254", "10.0.0.1", "10.10.10.115", "172.16.0.1", "172.31.255.255", "192.168.1.1", "169.254.169.254",
            "100.64.0.1", "100.127.255.255", "192.0.0.1", "192.0.2.5", "198.18.0.1", "198.51.100.7", "203.0.113.9", "224.0.0.1", "240.0.0.1", "255.255.255.255",
            "::", "::1", "fc00::1", "fd12:3456::1", "fe80::1", "ff02::1", "::ffff:127.0.0.1", "::ffff:10.0.0.1", "::ffff:169.254.169.254", "::10.0.0.1", "64:ff9b::a00:1", "2001:db8::1",
        ] {
            assert!(!ip_public(bad.parse().unwrap()), "{bad}");
        }
        // Just outside the fenced ranges.
        for ok in ["100.63.255.255", "100.128.0.1", "172.32.0.1", "198.20.0.1", "::ffff:1.1.1.1"] {
            assert!(ip_public(ok.parse().unwrap()), "{ok}");
        }
    }

    #[test]
    fn only_plain_web_addresses_become_targets() {
        let t = target_of("https://Subraum.cc/get?x=1", true).unwrap();
        assert_eq!(t, Target { tls: true, host: "subraum.cc".into(), port: 443, path: "/get?x=1".into() });
        assert_eq!(target_of("http://a.example", true).unwrap(), Target { tls: false, host: "a.example".into(), port: 80, path: "/".into() });
        assert_eq!(target_of("https://[2606:4700::1111]/x", true).unwrap().host, "2606:4700::1111");
        for bad in [
            "", "ftp://a.example/", "file:///etc/passwd", "javascript:alert(1)", "//a.example/", "/relativ", "https://", "https://user:pw@a.example/", "https://user@a.example/",
            "https://a.example:8443/", "http://a.example:22/", "http://a.example:443/", "https://a.example/ leer", "https://ä.example/", "https://a.example/\n",
        ] {
            assert_eq!(target_of(bad, true), None, "{bad:?}");
        }
        // Tests may use any port; the running server may not.
        assert_eq!(target_of("http://127.0.0.1:9000/x", false).unwrap().port, 9000);
        assert_eq!(target_of(&format!("https://a.example/{}", "x".repeat(2000)), true), None);
        assert_eq!(t.url(), "https://subraum.cc/get?x=1");
        assert_eq!(target_of("http://[::1]:8080/", false).unwrap().host_header(), "[::1]:8080");
    }

    #[test]
    fn locations_are_resolved_against_the_page() {
        let base = target_of("https://a.example/dir/page.html?q=1", true).unwrap();
        assert_eq!(resolve(&base, "https://b.example/x").as_deref(), Some("https://b.example/x"));
        assert_eq!(resolve(&base, "HTTP://b.example/x").as_deref(), Some("HTTP://b.example/x"));
        assert_eq!(resolve(&base, "//cdn.example/i.png").as_deref(), Some("https://cdn.example/i.png"));
        assert_eq!(resolve(&base, "/bild.png").as_deref(), Some("https://a.example/bild.png"));
        assert_eq!(resolve(&base, "bild.png").as_deref(), Some("https://a.example/dir/bild.png"));
        assert_eq!(resolve(&base, " /x ").as_deref(), Some("https://a.example/x"));
        for bad in ["", "javascript:alert(1)", "data:image/png;base64,AAAA", "file:///etc/passwd", "mailto:a@b"] {
            assert_eq!(resolve(&base, bad), None, "{bad:?}");
        }
    }

    #[test]
    fn page_text_is_cleaned_to_plain_text() {
        assert_eq!(clean_meta("  Ein &amp; zwei\n\t &lt;b&gt;drei&lt;/b&gt; &quot;x&quot; &#228; &#xE4; &nbsp;", 100).as_deref(), Some("Ein & zwei <b>drei</b> \"x\" ä ä"));
        assert_eq!(clean_meta("a\u{0}b\u{202E}c\u{1b}[31m", 100).as_deref(), Some("abc[31m"));
        assert_eq!(clean_meta("&unbekannt; & &#99999999; &", 100).as_deref(), Some("&unbekannt; & &#99999999; &"));
        assert_eq!(clean_meta("   \n ", 100), None);
        let cut = clean_meta(&"ä".repeat(500), 200).unwrap();
        assert!(cut.chars().count() == 200 && cut.ends_with('…'));
    }

    #[test]
    fn open_graph_tags_are_read_and_nothing_else() {
        let html = r#"<!doctype html><html><head>
            <TITLE>Seitentitel &amp; mehr</TITLE>
            <meta name="description" content="Schlichte Beschreibung">
            <meta property="og:title" content="OG-Titel">
            <meta content='Die Beschreibung' property='og:description'>
            <META PROPERTY=og:site_name CONTENT=Beispiel>
            <meta property="og:image" content="/bild.png?a=1&amp;b=2">
            <meta property="og:title" content="zweiter Titel zählt nicht">
            <meta name="data-content" content="x"><meta property="og:image">
            </head><body><script>alert(1)</script></body></html>"#;
        assert_eq!(
            parse_meta(html),
            Meta { site: Some("Beispiel".into()), title: Some("OG-Titel".into()), description: Some("Die Beschreibung".into()), image: Some("/bild.png?a=1&b=2".into()) }
        );
        // Without OpenGraph: the title tag and the plain description.
        assert_eq!(
            parse_meta("<html><head><title>\n Nur Titel </title><meta name=description content='plain'></head></html>"),
            Meta { site: None, title: Some("Nur Titel".into()), description: Some("plain".into()), image: None }
        );
        // Markup inside the values stays text; broken pages give nothing and do not panic.
        let m = parse_meta(r#"<meta property="og:title" content="<script>alert(1)</script>">"#);
        assert_eq!(m.title.as_deref(), Some("<script>alert(1)</script>"));
        for broken in ["", "<meta", "<meta property=og:title", "<title>offen", "<meta property=\"og:title\" content=\"offen", &"<meta ".repeat(10_000), "\u{feff}<mETa pRoperty=og:title cOntent=ä>"] {
            let _ = parse_meta(broken);
        }
        assert_eq!(parse_meta("<meta property=og:title content=ä>").title.as_deref(), Some("ä"));
    }

    /// A tiny HTTP server for one test: answers every request with what
    /// `route` says for its path. Returns its base address.
    pub(crate) async fn serve(route: impl Fn(&str) -> (u16, Vec<(&'static str, String)>, Vec<u8>) + Send + Sync + 'static) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let route = Arc::new(route);
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else { break };
                let route = route.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let mut n = 0;
                    while !buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                        match s.read(&mut buf[n..]).await {
                            Ok(0) | Err(_) => return,
                            Ok(k) => n += k,
                        }
                    }
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                    let (status, headers, body) = route(&path);
                    let mut out = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
                    for (k, v) in headers {
                        out.push_str(&format!("{k}: {v}\r\n"));
                    }
                    out.push_str("\r\n");
                    let _ = s.write_all(out.as_bytes()).await;
                    let _ = s.write_all(&body).await;
                });
            }
        });
        base
    }

    pub(crate) fn html(body: &str) -> (u16, Vec<(&'static str, String)>, Vec<u8>) {
        (200, vec![("Content-Type", "text/html; charset=utf-8".into())], body.as_bytes().to_vec())
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR....";

    #[tokio::test]
    async fn a_page_and_its_picture_are_fetched_through_redirects() {
        let base = serve(|path| match path {
            "/start" => (302, vec![("Location", "/seite".into())], Vec::new()),
            "/seite" => html(r#"<title>T</title><meta property="og:title" content="Der Titel"><meta property="og:site_name" content="Seite"><meta property="og:image" content="bild">"#),
            "/bild" => (301, vec![("Location", "/echt.png".into())], Vec::new()),
            "/echt.png" => (200, vec![("Content-Type", "image/png".into())], PNG.to_vec()),
            _ => (404, vec![], Vec::new()),
        })
        .await;
        let f = Fetcher::lenient();
        let found = f.preview(&format!("{base}/start")).await.unwrap();
        assert_eq!((found.site.as_deref(), found.title.as_deref(), found.description), (Some("Seite"), Some("Der Titel"), None));
        assert_eq!(found.image, Some((PNG.to_vec(), "image/png")));
        assert_eq!(f.preview(&format!("{base}/nichts")).await, None);
    }

    #[tokio::test]
    async fn what_is_no_page_or_no_picture_gives_no_preview() {
        let base = serve(|path| match path {
            "/json" => (200, vec![("Content-Type", "application/json".into())], b"{\"title\":\"x\"}".to_vec()),
            "/leer" => html("<html><body>nichts über sich</body></html>"),
            "/falsches-bild" => html(r#"<meta property="og:title" content="T"><meta property="og:image" content="/svg">"#),
            "/svg" => (200, vec![("Content-Type", "image/png".into())], b"<svg onload=alert(1)>".to_vec()),
            "/zu-gross" => html(r#"<meta property="og:title" content="G"><meta property="og:image" content="/riesig">"#),
            "/riesig" => (200, vec![("Content-Type", "image/png".into())], [PNG, &vec![0u8; MAX_IMAGE_BYTES][..]].concat()),
            "/schleife" => (302, vec![("Location", "/schleife".into())], Vec::new()),
            "/raus" => (302, vec![("Location", "javascript:alert(1)".into())], Vec::new()),
            "/lang" => html(&format!("{}<meta property=\"og:title\" content=\"zu spät\">", " ".repeat(MAX_PAGE_BYTES))),
            _ => (404, vec![], Vec::new()),
        })
        .await;
        let f = Fetcher::lenient();
        assert_eq!(f.preview(&format!("{base}/json")).await, None, "not HTML");
        assert_eq!(f.preview(&format!("{base}/leer")).await, None, "says nothing about itself");
        // A picture that is none, or too large, is left out; the text stays.
        let found = f.preview(&format!("{base}/falsches-bild")).await.unwrap();
        assert_eq!((found.title.as_deref(), found.image), (Some("T"), None));
        let found = f.preview(&format!("{base}/zu-gross")).await.unwrap();
        assert_eq!((found.title.as_deref(), found.image), (Some("G"), None));
        assert_eq!(f.preview(&format!("{base}/schleife")).await, None, "more redirects than allowed");
        assert_eq!(f.preview(&format!("{base}/raus")).await, None, "a redirect to another scheme");
        assert_eq!(f.preview(&format!("{base}/lang")).await, None, "only the beginning of a page is read");
    }

    #[tokio::test]
    async fn the_running_server_never_fetches_inside_addresses() {
        // The same local page: the lenient test fetcher reads it, the real one refuses.
        let base = serve(|_| html(r#"<meta property="og:title" content="intern">"#)).await;
        assert!(Fetcher::lenient().preview(&format!("{base}/")).await.is_some());
        let strict = Fetcher::new();
        assert_eq!(strict.preview(&format!("{base}/")).await, None, "a port other than 80");
        for inside in ["http://127.0.0.1/", "http://localhost/", "http://10.10.10.115/", "http://169.254.169.254/latest/meta-data/", "http://[::1]/", "http://[::ffff:127.0.0.1]/", "https://192.168.1.1/"] {
            assert_eq!(strict.preview(inside).await, None, "{inside}");
        }
        // A redirect from an allowed-looking start to the inside is checked as well.
        let hop = target_of("http://a.example/", true).unwrap();
        assert_eq!(resolve(&hop, "http://127.0.0.1/").and_then(|u| target_of(&u, true)).map(|t| t.host), Some("127.0.0.1".into()));
        assert_eq!(strict.address(&target_of("http://127.0.0.1/", true).unwrap()).await, None);
    }
}
