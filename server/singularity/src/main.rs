//! `subraum-singularity` — the server (`serve`, the default) and two
//! maintenance commands that open the database directly (`owner-code`,
//! `invite`). The commands read `DATA_DIR` / `DATA_KEY` like the server does
//! and may run while the server is up (the second connection waits for the
//! server's writes instead of failing).

use std::process::ExitCode;

use anyhow::{anyhow, Context, Result};
use subraum_singularity::config::{Config, TlsMode};
use subraum_singularity::db::Db;
use subraum_singularity::{codes, start, store, unix_now};

const USAGE: &str = "\
usage: subraum-singularity [serve]
       subraum-singularity owner-code
       subraum-singularity invite [--max-uses N] [--expires-hours H]

  serve        run the server (default); configured by environment variables
  owner-code   store a new one-time owner code and print it
  invite       create an invite and print its code
                 --max-uses N        N >= 1 (default: unlimited)
                 --expires-hours H   1..=8760 (default: never)";

const MAX_EXPIRES_HOURS: u64 = 8760;

#[derive(Debug, PartialEq, Eq)]
enum Cmd {
    Serve,
    OwnerCode,
    Invite { max_uses: Option<u32>, expires_hours: Option<u64> },
}

fn parse_args(args: &[String]) -> Result<Cmd, String> {
    let rest = |n: usize| &args[n.min(args.len())..];
    match args.first().map(String::as_str) {
        None => Ok(Cmd::Serve),
        Some("serve") if rest(1).is_empty() => Ok(Cmd::Serve),
        Some("owner-code") if rest(1).is_empty() => Ok(Cmd::OwnerCode),
        Some("serve" | "owner-code") => Err(format!("{} takes no arguments", args[0])),
        Some("invite") => {
            let (mut max_uses, mut expires_hours) = (None, None);
            let mut it = rest(1).iter();
            while let Some(flag) = it.next() {
                let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
                match flag.as_str() {
                    "--max-uses" => {
                        let n: u32 = value.parse().map_err(|_| format!("--max-uses: {value:?} is not a number"))?;
                        if n < 1 {
                            return Err("--max-uses must be at least 1".into());
                        }
                        max_uses = Some(n);
                    }
                    "--expires-hours" => {
                        let h: u64 = value.parse().map_err(|_| format!("--expires-hours: {value:?} is not a number"))?;
                        if !(1..=MAX_EXPIRES_HOURS).contains(&h) {
                            return Err(format!("--expires-hours must be between 1 and {MAX_EXPIRES_HOURS}"));
                        }
                        expires_hours = Some(h);
                    }
                    other => return Err(format!("unknown option {other:?}")),
                }
            }
            Ok(Cmd::Invite { max_uses, expires_hours })
        }
        Some(other) => Err(format!("unknown command {other:?}")),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = match parse_args(&args) {
        Ok(cmd) => cmd,
        Err(e) => {
            eprintln!("error: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(cmd) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// Logged at start while the server has no owner. The code itself goes to
/// the terminal of whoever runs the subcommand, never into the service log.
const NO_OWNER_HINT: &str = "no owner yet: run `subraum-singularity owner-code` on this host to get a one-time code";

fn run(cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Serve => serve(),
        Cmd::OwnerCode => {
            let db = open_db()?;
            let code = codes::new_owner_code();
            let stored = code.clone();
            db.call_blocking(move |c| Ok(store::set_owner_code(c, &stored)?))?;
            println!("{code}");
            Ok(())
        }
        Cmd::Invite { max_uses, expires_hours } => {
            let db = open_db()?;
            let now = unix_now();
            let secs = expires_hours
                .map(|h| h.checked_mul(3600).ok_or_else(|| anyhow!("--expires-hours overflows")))
                .transpose()?;
            let (_, code) = db.call_blocking(move |c| {
                let expires_at = store::invite_expiry(now, secs)?;
                Ok(store::create_invite(c, None, expires_at, max_uses, now)?)
            })?;
            println!("{code}");
            Ok(())
        }
    }
}

fn open_db() -> Result<Db> {
    let cfg = Config::from_env()?;
    Db::open(&cfg.data_dir, cfg.data_key.as_deref())
}

fn serve() -> Result<()> {
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "subraum_singularity=info".into()))
        .init();
    let cfg = Config::from_env()?;
    let mode = match &cfg.tls {
        TlsMode::Plain => "plain ws, TLS is terminated by the proxy",
        TlsMode::SelfSigned { .. } => "wss, self-signed certificate",
        TlsMode::Provided { .. } => "wss, provided certificate",
    };
    if !cfg.trusted_proxies.is_empty() {
        let list: Vec<String> = cfg.trusted_proxies.iter().map(ToString::to_string).collect();
        tracing::info!("trusting X-Forwarded-For from loopback and {}", list.join(", "));
    }
    tokio::runtime::Runtime::new().context("starting the async runtime")?.block_on(async {
        let mut run = start(cfg).await?;
        tracing::info!("listening on {} ({mode})", run.addr);
        tracing::info!("voice on udp {}, clients are told port {}", run.voice_addr, run.voice_public_port);
        tracing::info!("server id: {}", run.server_id);
        if let Some(fp) = &run.cert_sha256 {
            tracing::info!("TLS fingerprint (SHA-256): {fp}");
        }
        if run.needs_owner {
            tracing::info!("{NO_OWNER_HINT}");
        }
        let failed = tokio::select! {
            _ = wait_for_shutdown() => None,
            why = run.failed() => Some(why),
        };
        tracing::info!("shutting down");
        run.shutdown().await;
        match failed {
            None => Ok(()),
            Some(why) => Err(anyhow!("{why}")),
        }
    })
}

/// SIGTERM (`docker stop`) or Ctrl-C.
async fn wait_for_shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = term.recv() => {}
                    _ = tokio::signal::ctrl_c() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_argument_and_serve_run_the_server() {
        assert_eq!(parse_args(&[]), Ok(Cmd::Serve));
        assert_eq!(parse_args(&args(&["serve"])), Ok(Cmd::Serve));
    }

    #[test]
    fn owner_code_command() {
        assert_eq!(parse_args(&args(&["owner-code"])), Ok(Cmd::OwnerCode));
    }

    #[test]
    fn invite_options() {
        assert_eq!(parse_args(&args(&["invite"])), Ok(Cmd::Invite { max_uses: None, expires_hours: None }));
        assert_eq!(
            parse_args(&args(&["invite", "--max-uses", "5", "--expires-hours", "24"])),
            Ok(Cmd::Invite { max_uses: Some(5), expires_hours: Some(24) })
        );
        assert_eq!(
            parse_args(&args(&["invite", "--expires-hours", "8760", "--max-uses", "1"])),
            Ok(Cmd::Invite { max_uses: Some(1), expires_hours: Some(8760) })
        );
    }

    #[test]
    fn bad_arguments_are_errors() {
        for bad in [
            &["bogus"][..],
            &["--help"],
            &["serve", "extra"],
            &["owner-code", "x"],
            &["invite", "--bogus", "1"],
            &["invite", "stray"],
            &["invite", "--max-uses"],
            &["invite", "--max-uses", "abc"],
            &["invite", "--max-uses", "-1"],
            &["invite", "--max-uses", "0"],
            &["invite", "--max-uses", "4294967296"],
            &["invite", "--expires-hours", "0"],
            &["invite", "--expires-hours", "8761"],
            &["invite", "--expires-hours", "18446744073709551615"],
            &["invite", "--expires-hours", "1.5"],
        ] {
            assert!(parse_args(&args(bad)).is_err(), "{bad:?}");
        }
    }
}
