//! Command line of the load tool.

pub const USAGE: &str = "\
usage: sg-load --url <wss://host:port/ws> [--fp <sha256 hex>] --invite <code>
               --channel <voice channel name> --count <N> --secs <S>
               [--senders <M>] [--no-udp] [--min-delivery <percent>]
               [--max-p99-ms <ms>] [--settle-secs <s>] [--report-every <s>]

Simulates N voice participants (load-001 … load-N) in one voice channel of a
Singularity server, with real encryption and real packet sizes but no audio
devices, and measures delivery and latency. Each participant registers a
fresh identity with the invite (it needs at least N uses), joins the channel
and, if it is one of the first M (--senders, default N), sends an 80-byte
frame every 20 ms.

  --count N          participants, 2..=999
  --secs S           measured seconds, at least 2; the last second's frames
                     are not counted (they may still be in flight)
  --settle-secs S    seconds between \"all joined\" and the start of the
                     measurement, for the key exchange (default 3)
  --no-udp           never use UDP: every participant runs on the WebSocket
                     fallback from the start
  --min-delivery P   pass threshold for the worst (receiver, sender) pair,
                     percent (default 99.5)
  --max-p99-ms MS    pass threshold for the 99th latency percentile (default 40)
  --report-every S   a progress line on stderr every S seconds (default 0: off)

Prints one JSON line on stdout:
  {count,senders,secs,joined,e2e,udp,delivery_min,delivery_avg,
   latency_p50_ms,latency_p99_ms,sent,received,lost_markers}
Exit codes: 0 all joined and both thresholds met, 1 otherwise, 2 usage.

Measure with a release build only; a debug build is far too slow for the
crypto at scale:
  cargo build --release -p singularity-client --bin sg-load";

#[derive(Debug, Clone, PartialEq)]
pub struct Args {
    pub url: String,
    pub fp: Option<String>,
    pub invite: String,
    pub channel: String,
    pub count: usize,
    pub secs: u64,
    pub senders: usize,
    pub no_udp: bool,
    pub min_delivery: f64,
    pub max_p99_ms: f64,
    pub settle_secs: u64,
    pub report_every: u64,
}

#[derive(Debug, PartialEq)]
pub enum Parsed {
    Run(Args),
    Help,
}

const MAX_COUNT: usize = 999;

fn num<T: std::str::FromStr>(name: &str, v: &str) -> Result<T, String> {
    v.parse().map_err(|_| format!("--{name}: {v:?} is not a valid number"))
}

fn finite(name: &str, v: &str) -> Result<f64, String> {
    let x: f64 = num(name, v)?;
    if !x.is_finite() || x < 0.0 {
        return Err(format!("--{name} must be a non-negative number"));
    }
    Ok(x)
}

pub fn parse(argv: Vec<String>) -> Result<Parsed, String> {
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut no_udp = false;
    let mut it = argv.into_iter();
    while let Some(a) = it.next() {
        let Some(name) = a.strip_prefix("--") else { return Err(format!("unexpected argument {a:?}")) };
        match name {
            "help" => return Ok(Parsed::Help),
            "no-udp" if no_udp => return Err("--no-udp given twice".into()),
            "no-udp" => no_udp = true,
            "url" | "fp" | "invite" | "channel" | "count" | "secs" | "senders" | "min-delivery" | "max-p99-ms" | "settle-secs" | "report-every" => {
                if seen.iter().any(|(k, _)| k == name) {
                    return Err(format!("--{name} given twice"));
                }
                let Some(v) = it.next() else { return Err(format!("--{name} needs a value")) };
                seen.push((name.to_string(), v));
            }
            _ => return Err(format!("unknown option --{name}")),
        }
    }
    let get = |k: &str| seen.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let need = |k: &str| get(k).ok_or_else(|| format!("--{k} is required"));
    let count: usize = num("count", need("count")?)?;
    if !(2..=MAX_COUNT).contains(&count) {
        return Err(format!("--count must be between 2 and {MAX_COUNT}"));
    }
    let secs: u64 = num("secs", need("secs")?)?;
    if !(2..=86_400).contains(&secs) {
        return Err("--secs must be between 2 and 86400".into());
    }
    let senders = match get("senders") {
        Some(v) => num("senders", v)?,
        None => count,
    };
    if senders == 0 || senders > count {
        return Err(format!("--senders must be between 1 and --count ({count})"));
    }
    let settle_secs: u64 = get("settle-secs").map_or(Ok(3), |v| num("settle-secs", v))?;
    let report_every: u64 = get("report-every").map_or(Ok(0), |v| num("report-every", v))?;
    if settle_secs > 3600 || report_every > 86_400 {
        return Err("--settle-secs or --report-every is out of range".into());
    }
    Ok(Parsed::Run(Args {
        url: need("url")?.to_string(),
        fp: get("fp").map(str::to_string),
        invite: need("invite")?.to_string(),
        channel: need("channel")?.to_string(),
        count,
        secs,
        senders,
        no_udp,
        min_delivery: get("min-delivery").map_or(Ok(99.5), |v| finite("min-delivery", v))?,
        max_p99_ms: get("max-p99-ms").map_or(Ok(40.0), |v| finite("max-p99-ms", v))?,
        settle_secs,
        report_every,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(s: &[&str]) -> Vec<String> {
        s.iter().map(|a| a.to_string()).collect()
    }

    const BASE: &[&str] = &["--url", "wss://h:8443/ws", "--invite", "inv", "--channel", "Brücke", "--count", "4", "--secs", "6"];

    fn with(extra: &[&str]) -> Vec<String> {
        let mut v = argv(BASE);
        v.extend(argv(extra));
        v
    }

    #[test]
    fn parses_required_flags() {
        let Parsed::Run(a) = parse(argv(BASE)).unwrap() else { panic!("help") };
        assert_eq!(
            a,
            Args {
                url: "wss://h:8443/ws".into(),
                fp: None,
                invite: "inv".into(),
                channel: "Brücke".into(),
                count: 4,
                secs: 6,
                senders: 4,
                no_udp: false,
                min_delivery: 99.5,
                max_p99_ms: 40.0,
                settle_secs: 3,
                report_every: 0,
            }
        );
        let Parsed::Run(b) = parse(with(&[
            "--fp", "ab12", "--senders", "2", "--no-udp", "--min-delivery", "101", "--max-p99-ms", "80.5", "--settle-secs", "0", "--report-every", "1",
        ]))
        .unwrap() else {
            panic!("help")
        };
        assert_eq!((b.fp.as_deref(), b.senders, b.no_udp), (Some("ab12"), 2, true));
        assert_eq!((b.min_delivery, b.max_p99_ms, b.settle_secs, b.report_every), (101.0, 80.5, 0, 1));
        assert_eq!(parse(argv(&["--help"])), Ok(Parsed::Help));
        for missing in ["--url", "--invite", "--channel", "--count", "--secs"] {
            let i = BASE.iter().position(|a| *a == missing).unwrap();
            let mut v = argv(BASE);
            v.drain(i..i + 2);
            assert!(parse(v).unwrap_err().contains(missing), "{missing}");
        }
    }

    #[test]
    fn rejects_unknown_flags() {
        assert!(parse(with(&["--verbose", "1"])).unwrap_err().contains("--verbose"));
        assert!(parse(with(&["stray"])).is_err());
        assert!(parse(with(&["--count", "5"])).unwrap_err().contains("twice"));
        assert!(parse(with(&["--no-udp", "--no-udp"])).is_err());
        assert!(parse(with(&["--fp"])).unwrap_err().contains("needs a value"));
        for bad in [&["--min-delivery", "x"][..], &["--max-p99-ms", "-1"], &["--max-p99-ms", "NaN"], &["--settle-secs", "-2"]] {
            assert!(parse(with(bad)).is_err(), "{bad:?}");
        }
        let mut v = argv(BASE);
        v[7] = "1".into(); // --count 1: nobody to hear
        assert!(parse(v).is_err());
        let mut v = argv(BASE);
        v[9] = "1".into(); // --secs 1: the window would be empty
        assert!(parse(v).is_err());
    }

    #[test]
    fn senders_cannot_exceed_count() {
        assert!(parse(with(&["--senders", "5"])).unwrap_err().contains("--senders"));
        assert!(parse(with(&["--senders", "0"])).is_err());
        assert!(matches!(parse(with(&["--senders", "4"])), Ok(Parsed::Run(a)) if a.senders == 4));
        assert!(matches!(parse(with(&["--senders", "1"])), Ok(Parsed::Run(a)) if a.senders == 1));
    }
}
