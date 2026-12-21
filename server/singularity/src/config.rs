//! Server configuration from environment variables.

use std::path::PathBuf;

use anyhow::{anyhow, bail, Result};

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
    pub tls: TlsMode,
    pub server_password: Option<String>,
    pub data_key: Option<String>,
}

/// The raw environment values, so the rules can be tested without touching
/// process env.
pub struct RawEnv<'a> {
    pub data_dir: Option<&'a str>,
    pub port: Option<&'a str>,
    pub voice_port: Option<&'a str>,
    pub tls_cert: Option<&'a str>,
    pub tls_key: Option<&'a str>,
    pub tls_san: Option<&'a str>,
    pub plain_http: Option<&'a str>,
    pub server_password: Option<&'a str>,
    pub data_key: Option<&'a str>,
    pub allow_plaintext_data: Option<&'a str>,
}

/// A value counts as set only when non-empty after trimming.
fn set(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|s| !s.is_empty())
}

fn flag(v: Option<&str>) -> bool {
    v == Some("1")
}

fn port(name: &str, v: Option<&str>) -> Result<u16> {
    match set(v) {
        None => Ok(8443),
        Some(s) => s.parse().map_err(|_| anyhow!("{name} is not a valid port: {s:?}")),
    }
}

impl Config {
    pub fn from_env() -> Result<Config> {
        let get = |k: &str| std::env::var(k).ok();
        let (data_dir, port, voice_port) = (get("DATA_DIR"), get("PORT"), get("VOICE_PORT"));
        let (tls_cert, tls_key, tls_san) = (get("TLS_CERT"), get("TLS_KEY"), get("TLS_SAN"));
        let (plain_http, server_password) = (get("PLAIN_HTTP"), get("SERVER_PASSWORD"));
        let (data_key, allow_plaintext_data) = (get("DATA_KEY"), get("ALLOW_PLAINTEXT_DATA"));
        Self::from_values(RawEnv {
            data_dir: data_dir.as_deref(),
            port: port.as_deref(),
            voice_port: voice_port.as_deref(),
            tls_cert: tls_cert.as_deref(),
            tls_key: tls_key.as_deref(),
            tls_san: tls_san.as_deref(),
            plain_http: plain_http.as_deref(),
            server_password: server_password.as_deref(),
            data_key: data_key.as_deref(),
            allow_plaintext_data: allow_plaintext_data.as_deref(),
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

        Ok(Config {
            data_dir: set(raw.data_dir).unwrap_or("/data").into(),
            port: port("PORT", raw.port)?,
            voice_port: port("VOICE_PORT", raw.voice_port)?,
            tls,
            server_password: set(raw.server_password).map(String::from),
            data_key,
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
            tls_cert: None,
            tls_key: None,
            tls_san: None,
            plain_http: None,
            server_password: None,
            data_key: Some("0123456789abcdef"),
            allow_plaintext_data: None,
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
}
