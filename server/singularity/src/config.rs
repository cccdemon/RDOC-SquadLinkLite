//! Server configuration from environment variables.

use std::net::IpAddr;
use std::path::PathBuf;

use anyhow::{anyhow, bail, Result};
use ipnet::IpNet;

const MIN_DATA_KEY_LEN: usize = 16;

pub enum TlsMode {
    Provided { cert: PathBuf, key: PathBuf },
    SelfSigned { sans: Vec<String> },
    Plain,
}

pub struct Config {
    pub data_dir: PathBuf,
    pub port: u16,
    pub voice_port: u16,
    /// The UDP port clients are told to send voice to (behind NAT/port mapping).
    pub voice_public_port: u16,
    /// Hard cap on simultaneous participants in one voice channel.
    pub voice_channel_max: usize,
    /// Voice datagrams handed to the OS per send call: 1 = one by one,
    /// more = batched (`sendmmsg`, Linux only).
    pub voice_send_batch: usize,
    /// Seconds between two lines of voice send counters in the log; 0 = none.
    pub voice_stats_secs: u64,
    /// Bytes one attached file may have, and all stored files together.
    pub file_max_bytes: u64,
    pub files_max_bytes: u64,
    /// The server fetches the pages messages link to (`LINK_PREVIEW`).
    pub link_preview: bool,
    /// The operator's KLIPY key (`GIF_API_KEY`): handed to members so their
    /// clients can search GIFs at KLIPY themselves. `None`: no GIF search.
    pub gif_key: Option<String>,
    pub tls: TlsMode,
    pub server_password: Option<String>,
    pub data_key: Option<String>,
    /// Reverse proxies whose `X-Forwarded-For` is believed, besides loopback.
    pub trusted_proxies: Vec<IpNet>,
}

/// The raw environment values, so the rules can be tested without touching
/// process env.
pub struct RawEnv<'a> {
    pub data_dir: Option<&'a str>,
    pub port: Option<&'a str>,
    pub voice_port: Option<&'a str>,
    pub voice_public_port: Option<&'a str>,
    pub voice_channel_max: Option<&'a str>,
    pub voice_send_batch: Option<&'a str>,
    pub voice_stats_secs: Option<&'a str>,
    pub file_max_mb: Option<&'a str>,
    pub files_max_gb: Option<&'a str>,
    pub link_preview: Option<&'a str>,
    pub gif_api_key: Option<&'a str>,
    pub tls_cert: Option<&'a str>,
    pub tls_key: Option<&'a str>,
    pub tls_san: Option<&'a str>,
    pub plain_http: Option<&'a str>,
    pub server_password: Option<&'a str>,
    pub data_key: Option<&'a str>,
    pub allow_plaintext_data: Option<&'a str>,
    pub trusted_proxies: Option<&'a str>,
}

/// A value counts as set only when non-empty after trimming.
fn set(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|s| !s.is_empty())
}

fn flag(v: Option<&str>) -> bool {
    v == Some("1")
}

/// `TRUSTED_PROXIES`: comma-separated IPs and CIDRs, IPv4 and IPv6. A bare
/// address means that single host. Anything else is an error naming the entry.
pub fn parse_trusted_proxies(v: Option<&str>) -> Result<Vec<IpNet>> {
    let Some(list) = set(v) else { return Ok(Vec::new()) };
    list.split(',')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(|e| {
            e.parse::<IpNet>()
                .or_else(|_| e.parse::<IpAddr>().map(IpNet::from))
                .map_err(|_| anyhow!("TRUSTED_PROXIES: {e:?} is not an IP address or CIDR"))
        })
        .collect()
}

fn port(name: &str, v: Option<&str>, default: u16) -> Result<u16> {
    match set(v) {
        None => Ok(default),
        Some(s) => s.parse().map_err(|_| anyhow!("{name} is not a valid port: {s:?}")),
    }
}

const DEFAULT_VOICE_CHANNEL_MAX: usize = 100;

fn voice_channel_max(v: Option<&str>) -> Result<usize> {
    match set(v) {
        None => Ok(DEFAULT_VOICE_CHANNEL_MAX),
        Some(s) => s
            .parse::<usize>()
            .ok()
            .filter(|n| (2..=1000).contains(n))
            .ok_or_else(|| anyhow!("VOICE_CHANNEL_MAX must be a number from 2 to 1000: {s:?}")),
    }
}

/// `VOICE_SEND_BATCH`: 1 (the default) to [`crate::voice_send::MAX_BATCH`].
fn voice_send_batch(v: Option<&str>) -> Result<usize> {
    let max = crate::voice_send::MAX_BATCH;
    match set(v) {
        None => Ok(1),
        Some(s) => s
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=max).contains(n))
            .ok_or_else(|| anyhow!("VOICE_SEND_BATCH must be a number from 1 to {max}: {s:?}")),
    }
}

/// `VOICE_STATS_SECS`: 0 (the default, no counters in the log) to 3600.
fn voice_stats_secs(v: Option<&str>) -> Result<u64> {
    match set(v) {
        None => Ok(0),
        Some(s) => s.parse::<u64>().ok().filter(|n| *n <= 3600).ok_or_else(|| anyhow!("VOICE_STATS_SECS must be a number from 0 to 3600: {s:?}")),
    }
}

pub const DEFAULT_FILE_MAX_MB: u64 = 25;
pub const DEFAULT_FILES_MAX_GB: u64 = 10;

/// A whole number within `range`, or the default when unset.
fn bounded(name: &str, v: Option<&str>, default: u64, range: std::ops::RangeInclusive<u64>) -> Result<u64> {
    match set(v) {
        None => Ok(default),
        Some(s) => s
            .parse::<u64>()
            .ok()
            .filter(|n| range.contains(n))
            .ok_or_else(|| anyhow!("{name} must be a number from {} to {}: {s:?}", range.start(), range.end())),
    }
}

impl Config {
    pub fn from_env() -> Result<Config> {
        let get = |k: &str| std::env::var(k).ok();
        let (data_dir, port, voice_port) = (get("DATA_DIR"), get("PORT"), get("VOICE_PORT"));
        let (voice_public_port, voice_channel_max) = (get("VOICE_PUBLIC_PORT"), get("VOICE_CHANNEL_MAX"));
        let (tls_cert, tls_key, tls_san) = (get("TLS_CERT"), get("TLS_KEY"), get("TLS_SAN"));
        let (plain_http, server_password) = (get("PLAIN_HTTP"), get("SERVER_PASSWORD"));
        let (data_key, allow_plaintext_data) = (get("DATA_KEY"), get("ALLOW_PLAINTEXT_DATA"));
        let trusted_proxies = get("TRUSTED_PROXIES");
        let (voice_send_batch, voice_stats_secs) = (get("VOICE_SEND_BATCH"), get("VOICE_STATS_SECS"));
        let (file_max_mb, files_max_gb) = (get("FILE_MAX_MB"), get("FILES_MAX_GB"));
        let link_preview = get("LINK_PREVIEW");
        let gif_api_key = get("GIF_API_KEY");
        Self::from_values(RawEnv {
            data_dir: data_dir.as_deref(),
            port: port.as_deref(),
            voice_port: voice_port.as_deref(),
            voice_public_port: voice_public_port.as_deref(),
            voice_channel_max: voice_channel_max.as_deref(),
            voice_send_batch: voice_send_batch.as_deref(),
            voice_stats_secs: voice_stats_secs.as_deref(),
            file_max_mb: file_max_mb.as_deref(),
            files_max_gb: files_max_gb.as_deref(),
            link_preview: link_preview.as_deref(),
            gif_api_key: gif_api_key.as_deref(),
            tls_cert: tls_cert.as_deref(),
            tls_key: tls_key.as_deref(),
            tls_san: tls_san.as_deref(),
            plain_http: plain_http.as_deref(),
            server_password: server_password.as_deref(),
            data_key: data_key.as_deref(),
            allow_plaintext_data: allow_plaintext_data.as_deref(),
            trusted_proxies: trusted_proxies.as_deref(),
        })
    }

    pub fn from_values(raw: RawEnv) -> Result<Config> {
        let data_key = match set(raw.data_key) {
            Some(k) if k.len() < MIN_DATA_KEY_LEN => {
                bail!("DATA_KEY must be at least {MIN_DATA_KEY_LEN} characters")
            }
            Some(k) => Some(k.to_string()),
            None if flag(raw.allow_plaintext_data) => None,
            None => bail!(
                "DATA_KEY is not set - refusing to start with an unencrypted database. \
Set DATA_KEY=<at least 16 characters>, or ALLOW_PLAINTEXT_DATA=1 for local dev only."
            ),
        };

        let tls = match (set(raw.tls_cert), set(raw.tls_key), flag(raw.plain_http)) {
            (Some(_), _, true) | (_, Some(_), true) => {
                bail!("PLAIN_HTTP=1 conflicts with TLS_CERT/TLS_KEY")
            }
            (Some(cert), Some(key), false) => TlsMode::Provided { cert: cert.into(), key: key.into() },
            (Some(_), None, _) | (None, Some(_), _) => bail!("TLS_CERT and TLS_KEY must be set together"),
            (None, None, true) => TlsMode::Plain,
            (None, None, false) => TlsMode::SelfSigned {
                sans: set(raw.tls_san)
                    .map(|s| {
                        s.split(',')
                            .map(str::trim)
                            .filter(|p| !p.is_empty())
                            .map(String::from)
                            .collect()
                    })
                    .unwrap_or_default(),
            },
        };

        let main_port = port("PORT", raw.port, 8443)?;
        let voice_port = port("VOICE_PORT", raw.voice_port, main_port)?;
        // 0 would bind a random port that no client is told about (direct
        // construction in tests keeps 0 = "announce the bound port").
        if voice_port == 0 {
            bail!("VOICE_PORT must not be 0 (it defaults to PORT): clients could not reach voice");
        }
        let voice_public_port = port("VOICE_PUBLIC_PORT", raw.voice_public_port, voice_port)?;
        if voice_public_port == 0 {
            bail!("VOICE_PUBLIC_PORT must not be 0");
        }
        Ok(Config {
            data_dir: set(raw.data_dir).unwrap_or("/data").into(),
            port: main_port,
            voice_port,
            voice_public_port,
            voice_channel_max: voice_channel_max(raw.voice_channel_max)?,
            voice_send_batch: voice_send_batch(raw.voice_send_batch)?,
            voice_stats_secs: voice_stats_secs(raw.voice_stats_secs)?,
            // A whole file is held in memory while it is sealed: 512 MB is the ceiling.
            file_max_bytes: bounded("FILE_MAX_MB", raw.file_max_mb, DEFAULT_FILE_MAX_MB, 1..=512)? * 1024 * 1024,
            files_max_bytes: bounded("FILES_MAX_GB", raw.files_max_gb, DEFAULT_FILES_MAX_GB, 1..=100_000)? * 1024 * 1024 * 1024,
            // On unless switched off; anything but 0 or 1 is a start error.
            link_preview: match set(raw.link_preview) {
                None | Some("1") => true,
                Some("0") => false,
                Some(other) => bail!("LINK_PREVIEW must be 0 or 1: {other:?}"),
            },
            // It goes into an address at the provider: letters and digits only.
            gif_key: match set(raw.gif_api_key) {
                None => None,
                Some(k) if (16..=128).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric()) => Some(k.to_string()),
                Some(_) => bail!("GIF_API_KEY must be 16 to 128 letters and digits"),
            },
            tls,
            server_password: set(raw.server_password).map(String::from),
            data_key,
            trusted_proxies: parse_trusted_proxies(raw.trusted_proxies)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw<'a>() -> RawEnv<'a> {
        RawEnv {
            data_dir: None,
            port: None,
            voice_port: None,
            voice_public_port: None,
            voice_channel_max: None,
            voice_send_batch: None,
            voice_stats_secs: None,
            file_max_mb: None,
            files_max_gb: None,
            link_preview: None,
            gif_api_key: None,
            tls_cert: None,
            tls_key: None,
            tls_san: None,
            plain_http: None,
            server_password: None,
            data_key: Some("0123456789abcdef"),
            allow_plaintext_data: None,
            trusted_proxies: None,
        }
    }

    #[test]
    fn defaults() {
        let c = Config::from_values(raw()).unwrap();
        assert_eq!(c.data_dir, PathBuf::from("/data"));
        assert_eq!(c.port, 8443);
        assert_eq!(c.voice_port, 8443);
        assert!(matches!(c.tls, TlsMode::SelfSigned { .. }));
        assert!(c.server_password.is_none());
    }

    #[test]
    fn voice_settings() {
        let c = Config::from_values(RawEnv { port: Some("9000"), ..raw() }).unwrap();
        assert_eq!((c.voice_port, c.voice_public_port, c.voice_channel_max), (9000, 9000, 100));
        let c = Config::from_values(RawEnv {
            voice_port: Some("9001"),
            voice_public_port: Some("40000"),
            voice_channel_max: Some("250"),
            ..raw()
        })
        .unwrap();
        assert_eq!((c.voice_port, c.voice_public_port, c.voice_channel_max), (9001, 40000, 250));
        for bad in ["1", "1001", "x"] {
            let e = Config::from_values(RawEnv { voice_channel_max: Some(bad), ..raw() }).err().unwrap().to_string();
            assert!(e.contains("VOICE_CHANNEL_MAX"), "{bad}: {e}");
        }
    }

    #[test]
    fn voice_send_options_are_validated() {
        let c = Config::from_values(raw()).unwrap();
        assert_eq!((c.voice_send_batch, c.voice_stats_secs), (1, 0), "one by one and silent unless asked");
        let c = Config::from_values(RawEnv { voice_send_batch: Some(" 64 "), voice_stats_secs: Some("10"), ..raw() }).unwrap();
        assert_eq!((c.voice_send_batch, c.voice_stats_secs), (64, 10));
        assert_eq!(Config::from_values(RawEnv { voice_send_batch: Some("32"), ..raw() }).unwrap().voice_send_batch, 32);
        for bad in ["0", "65", "-1", "x", "1.5"] {
            let e = Config::from_values(RawEnv { voice_send_batch: Some(bad), ..raw() }).err().unwrap().to_string();
            assert!(e.contains("VOICE_SEND_BATCH"), "{bad}: {e}");
        }
        for bad in ["3601", "-1", "x"] {
            let e = Config::from_values(RawEnv { voice_stats_secs: Some(bad), ..raw() }).err().unwrap().to_string();
            assert!(e.contains("VOICE_STATS_SECS"), "{bad}: {e}");
        }
    }

    #[test]
    fn the_gif_key_is_optional_and_plain() {
        assert_eq!(Config::from_values(raw()).unwrap().gif_key, None);
        let key = "nNru7roHuMEyzOvP0123456789abcdef";
        assert_eq!(Config::from_values(RawEnv { gif_api_key: Some(key), ..raw() }).unwrap().gif_key.as_deref(), Some(key));
        for bad in ["kurz", "mit/schraegstrich0000000", "mit leerzeichen 00000000", &"x".repeat(129)] {
            let e = Config::from_values(RawEnv { gif_api_key: Some(bad), ..raw() }).err().unwrap().to_string();
            assert!(e.contains("GIF_API_KEY") && !e.contains(bad), "the message must not repeat the key: {e}");
        }
    }

    #[test]
    fn link_preview_is_on_unless_switched_off() {
        assert!(Config::from_values(raw()).unwrap().link_preview);
        assert!(Config::from_values(RawEnv { link_preview: Some("1"), ..raw() }).unwrap().link_preview);
        assert!(!Config::from_values(RawEnv { link_preview: Some(" 0 "), ..raw() }).unwrap().link_preview);
        for bad in ["ja", "true", "2"] {
            let e = Config::from_values(RawEnv { link_preview: Some(bad), ..raw() }).err().unwrap().to_string();
            assert!(e.contains("LINK_PREVIEW"), "{bad}: {e}");
        }
    }

    #[test]
    fn file_limits_are_validated() {
        let c = Config::from_values(raw()).unwrap();
        assert_eq!((c.file_max_bytes, c.files_max_bytes), (25 << 20, 10 << 30));
        let c = Config::from_values(RawEnv { file_max_mb: Some("100"), files_max_gb: Some("2"), ..raw() }).unwrap();
        assert_eq!((c.file_max_bytes, c.files_max_bytes), (100 << 20, 2 << 30));
        for bad in ["0", "513", "-1", "x", "2.5"] {
            let e = Config::from_values(RawEnv { file_max_mb: Some(bad), ..raw() }).err().unwrap().to_string();
            assert!(e.contains("FILE_MAX_MB"), "{bad}: {e}");
        }
        for bad in ["0", "100001", "x"] {
            let e = Config::from_values(RawEnv { files_max_gb: Some(bad), ..raw() }).err().unwrap().to_string();
            assert!(e.contains("FILES_MAX_GB"), "{bad}: {e}");
        }
    }

    #[test]
    fn zero_voice_ports_from_the_environment_are_errors() {
        let e = Config::from_values(RawEnv { voice_port: Some("0"), ..raw() }).err().expect("VOICE_PORT=0").to_string();
        assert!(e.contains("VOICE_PORT"), "{e}");
        let e = Config::from_values(RawEnv { voice_public_port: Some("0"), ..raw() }).err().expect("VOICE_PUBLIC_PORT=0").to_string();
        assert!(e.contains("VOICE_PUBLIC_PORT"), "{e}");
        // VOICE_PORT defaults to PORT: PORT=0 without VOICE_PORT would bind a random voice port.
        let e = Config::from_values(RawEnv { port: Some("0"), ..raw() }).err().expect("PORT=0 as the voice port").to_string();
        assert!(e.contains("VOICE_PORT"), "{e}");
        // An explicit voice port is fine with any PORT.
        assert!(Config::from_values(RawEnv { port: Some("0"), voice_port: Some("9001"), ..raw() }).is_ok());
    }

    #[test]
    fn refuses_to_start_without_data_key() {
        let e = Config::from_values(RawEnv { data_key: None, ..raw() }).err().unwrap().to_string();
        assert!(e.contains("DATA_KEY"));
    }

    #[test]
    fn plaintext_needs_explicit_opt_out() {
        let c = Config::from_values(RawEnv { data_key: None, allow_plaintext_data: Some("1"), ..raw() }).unwrap();
        assert!(c.data_key.is_none());
    }

    #[test]
    fn short_data_key_is_rejected() {
        assert!(Config::from_values(RawEnv { data_key: Some("short"), ..raw() }).is_err());
    }

    #[test]
    fn cert_without_key_is_rejected() {
        assert!(Config::from_values(RawEnv { tls_cert: Some("/c.pem"), ..raw() }).is_err());
    }

    #[test]
    fn plain_http_conflicts_with_cert() {
        assert!(Config::from_values(RawEnv {
            plain_http: Some("1"),
            tls_cert: Some("/c"),
            tls_key: Some("/k"),
            ..raw()
        })
        .is_err());
    }

    #[test]
    fn plain_http_selects_plain() {
        let c = Config::from_values(RawEnv { plain_http: Some("1"), ..raw() }).unwrap();
        assert!(matches!(c.tls, TlsMode::Plain));
    }

    #[test]
    fn tls_san_is_split_and_trimmed() {
        let c = Config::from_values(RawEnv { tls_san: Some(" a.example , ,b.example"), ..raw() }).unwrap();
        match c.tls {
            TlsMode::SelfSigned { sans } => assert_eq!(sans, vec!["a.example", "b.example"]),
            _ => panic!("expected self-signed"),
        }
    }

    #[test]
    fn bad_port_is_an_error() {
        assert!(Config::from_values(RawEnv { port: Some("abc"), ..raw() }).is_err());
    }

    #[test]
    fn empty_server_password_means_none() {
        let c = Config::from_values(RawEnv { server_password: Some(""), ..raw() }).unwrap();
        assert!(c.server_password.is_none());
    }

    #[test]
    fn trusted_proxies_default_to_none() {
        assert!(Config::from_values(raw()).unwrap().trusted_proxies.is_empty());
        assert!(Config::from_values(RawEnv { trusted_proxies: Some("  "), ..raw() }).unwrap().trusted_proxies.is_empty());
    }

    #[test]
    fn trusted_proxies_accept_ips_and_cidrs_of_both_families() {
        let c = Config::from_values(RawEnv {
            trusted_proxies: Some(" 172.18.0.0/16 , 10.0.0.5, ,fd00::/8, ::1 "),
            ..raw()
        })
        .unwrap();
        let want: Vec<IpNet> = ["172.18.0.0/16", "10.0.0.5/32", "fd00::/8", "::1/128"].iter().map(|s| s.parse().unwrap()).collect();
        assert_eq!(c.trusted_proxies, want);
    }

    #[test]
    fn invalid_trusted_proxy_entry_is_a_startup_error_naming_the_variable() {
        for bad in ["nonsense", "10.0.0.0/33", "1.2.3.4, 999.1.1.1", "10.0.0.0/8/9", "caddy"] {
            let e = Config::from_values(RawEnv { trusted_proxies: Some(bad), ..raw() }).err().unwrap_or_else(|| panic!("{bad:?} must fail")).to_string();
            assert!(e.contains("TRUSTED_PROXIES"), "{bad:?}: {e}");
        }
    }
}
