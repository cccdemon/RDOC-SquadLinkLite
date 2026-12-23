//! Command line of the load tool.

pub const USAGE: &str = "\
usage: sg-load --url <wss://host:port/ws> [--fp <sha256 hex>] --invite <code>
               --channel <voice channel name> --count <N> --secs <S>
               [--senders <M>] [--no-udp | --require-udp] [--min-delivery <percent>]
               [--max-p99-ms <ms>] [--min-send-rate <percent>]
               [--settle-secs <s>] [--report-every <s>] [--keep-members]
       sg-load … --whisper direct|announce|circle --channels <a,b,c>
               [--owner-code <code>] [--outsiders <n> --outsider-channel <name>]
               (instead of --channel and --senders)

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
  --require-udp      fail unless every participant is on UDP at the end and
                     none fell back to the WebSocket while measuring
  --min-delivery P   pass threshold for the worst (receiver, sender) pair,
                     percent (default 99.5)
  --max-p99-ms MS    pass threshold for the 99th latency percentile (default 40);
                     latency runs from creating a frame to the receiving
                     participant taking it from the driver's play channel, so
                     it includes the server's 10 ms bundling tick and the
                     client's jitter buffer. p50/p99 come from a histogram
                     (0.1 ms buckets up to 100 ms, 1 ms buckets up to 2 s)
                     and are the bucket's upper edge; latency_max_ms is exact
  --min-send-rate P  pass threshold for the frames actually sent inside the
                     window, percent of 50 per second per sender (default 98);
                     a host too slow to keep the 20 ms pace fails instead of
                     quietly measuring a lighter load
  --report-every S   a progress line on stderr every S seconds (default 0: off)
  --keep-members     do not leave the server at the end; without it every
                     participant leaves the server after the measurement (the
                     server removes the member), so a run leaves no load-…
                     members behind. A leave that fails is reported on stderr
                     and does not change the exit code

Whisper run (--whisper): the N participants are spread evenly over the
voice channels of --channels (participant i in channel (i-1) mod their
number); participant 1 is the only sender and nobody talks into a channel.
  direct     participant 1 whispers to all other participants through one
             list of persons (N-1 at most 64)
  announce   through one list that names every channel of --channels;
             needs --owner-code (participant 1 claims ownership for the right)
  circle     participant 1 makes itself and the first participant of every
             other channel commanders and sends to the command circle;
             needs --owner-code, at least two channels, all in one category
  --outsiders n --outsider-channel <name>
             n more participants in a channel that is in no target
A whisper run passes only if, besides the thresholds, the sender's own
client released its keys to exactly the expected recipients (target_ok),
delivery holds at every recipient, and nobody else played a single frame
(stray_frames 0: other participants in the channels and the outsiders).

Prints one JSON line on stdout:
  {count,senders,secs,joined,finished,e2e,udp,fallbacks,delivery_min,
   delivery_avg,latency_p50_ms,latency_p99_ms,latency_max_ms,expected_sent,sent,
   send_rate_pct,received,duplicates,misattributed,lost_markers,
   whisper,recipients,target_ok,stray_frames}
e2e is true/false when every participant ended in that mode, else \"mixed\";
received counts distinct frames (dedupe per sender over the last 256
sequences; older repeats count as duplicates); a frame the driver attributes to the wrong
speaker is misattributed and never counted as delivered.
Exit codes: 0 if every participant joined and finished with a live voice
session, the mode is not mixed, and every threshold (and --require-udp) holds;
1 otherwise; 2 usage.

Measure with a release build only; a debug build is far too slow for the
crypto at scale:
  cargo build --release -p singularity-client --bin sg-load";

/// The kind of a whisper run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whisper {
    Direct,
    Announce,
    Circle,
}

impl Whisper {
    pub fn word(self) -> &'static str {
        match self {
            Whisper::Direct => "direct",
            Whisper::Announce => "announce",
            Whisper::Circle => "circle",
        }
    }
}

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
    pub min_send_rate: f64,
    pub require_udp: bool,
    pub settle_secs: u64,
    pub report_every: u64,
    pub keep_members: bool,
    /// A whisper run instead of the channel run.
    pub whisper: Option<Whisper>,
    /// Whisper run: the channels the participants are spread over.
    pub channels: Vec<String>,
    pub owner_code: Option<String>,
    pub outsiders: usize,
    pub outsider_channel: Option<String>,
}

impl Args {
    /// Everybody the run registers.
    pub fn total(&self) -> usize {
        self.count + self.outsiders
    }
}

// Parsed once per process: the size of `Args` does not matter here.
#[allow(clippy::large_enum_variant)]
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
    let (mut no_udp, mut require_udp, mut keep_members) = (false, false, false);
    let mut it = argv.into_iter();
    while let Some(a) = it.next() {
        let Some(name) = a.strip_prefix("--") else { return Err(format!("unexpected argument {a:?}")) };
        match name {
            "help" => return Ok(Parsed::Help),
            "no-udp" if no_udp => return Err("--no-udp given twice".into()),
            "no-udp" => no_udp = true,
            "require-udp" if require_udp => return Err("--require-udp given twice".into()),
            "require-udp" => require_udp = true,
            "keep-members" if keep_members => return Err("--keep-members given twice".into()),
            "keep-members" => keep_members = true,
            "url" | "fp" | "invite" | "channel" | "count" | "secs" | "senders" | "min-delivery" | "max-p99-ms" | "min-send-rate" | "settle-secs" | "report-every" | "whisper"
            | "channels" | "owner-code" | "outsiders" | "outsider-channel" => {
                if seen.iter().any(|(k, _)| k == name) {
                    return Err(format!("--{name} given twice"));
                }
                let Some(v) = it.next() else { return Err(format!("--{name} needs a value")) };
                seen.push((name.to_string(), v));
            }
            _ => return Err(format!("unknown option --{name}")),
        }
    }
    if no_udp && require_udp {
        return Err("--no-udp and --require-udp exclude each other".into());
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
    let whisper = match get("whisper") {
        None => None,
        Some("direct") => Some(Whisper::Direct),
        Some("announce") => Some(Whisper::Announce),
        Some("circle") => Some(Whisper::Circle),
        Some(other) => return Err(format!("--whisper must be direct, announce or circle, not {other:?}")),
    };
    let channels: Vec<String> = get("channels").map(|v| v.split(',').map(|c| c.trim().to_string()).collect()).unwrap_or_default();
    let outsiders: usize = get("outsiders").map_or(Ok(0), |v| num("outsiders", v))?;
    let outsider_channel = get("outsider-channel").map(str::to_string);
    let owner_code = get("owner-code").map(str::to_string);
    let (channel, senders) = match whisper {
        None => {
            for k in ["channels", "owner-code", "outsiders", "outsider-channel"] {
                if get(k).is_some() {
                    return Err(format!("--{k} belongs to a whisper run (--whisper)"));
                }
            }
            (need("channel")?.to_string(), senders)
        }
        Some(w) => {
            if get("channel").is_some() || get("senders").is_some() {
                return Err("--channel and --senders do not go with --whisper: use --channels, participant 1 is the only sender".into());
            }
            if channels.is_empty() || channels.len() > singularity_protocol::MAX_LIST_CHANNELS || channels.iter().any(String::is_empty) {
                return Err(format!("--channels needs 1 to {} channel names", singularity_protocol::MAX_LIST_CHANNELS));
            }
            if channels.iter().enumerate().any(|(i, c)| channels[..i].contains(c)) {
                return Err("--channels names a channel twice".into());
            }
            if w != Whisper::Direct && owner_code.is_none() {
                return Err(format!("--whisper {} needs --owner-code", w.word()));
            }
            if w == Whisper::Direct && count - 1 > singularity_protocol::MAX_LIST_USERS {
                return Err(format!("--whisper direct takes at most {} participants", singularity_protocol::MAX_LIST_USERS + 1));
            }
            if w == Whisper::Circle && (channels.len() < 2 || count < channels.len()) {
                return Err("--whisper circle needs at least two channels and a participant in each".into());
            }
            match (&outsider_channel, outsiders) {
                (None, 0) => {}
                (Some(c), n) if n > 0 && !channels.contains(c) => {}
                _ => return Err("--outsiders and --outsider-channel go together, and that channel must not be one of --channels".into()),
            }
            if count + outsiders > MAX_COUNT {
                return Err(format!("--count plus --outsiders must not exceed {MAX_COUNT}"));
            }
            (channels[0].clone(), 1)
        }
    };
    Ok(Parsed::Run(Args {
        url: need("url")?.to_string(),
        fp: get("fp").map(str::to_string),
        invite: need("invite")?.to_string(),
        channel,
        count,
        secs,
        senders,
        no_udp,
        min_delivery: get("min-delivery").map_or(Ok(99.5), |v| finite("min-delivery", v))?,
        max_p99_ms: get("max-p99-ms").map_or(Ok(40.0), |v| finite("max-p99-ms", v))?,
        min_send_rate: get("min-send-rate").map_or(Ok(98.0), |v| finite("min-send-rate", v))?,
        require_udp,
        settle_secs,
        report_every,
        keep_members,
        whisper,
        channels,
        owner_code,
        outsiders,
        outsider_channel,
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
                min_send_rate: 98.0,
                require_udp: false,
                settle_secs: 3,
                report_every: 0,
                keep_members: false,
                whisper: None,
                channels: vec![],
                owner_code: None,
                outsiders: 0,
                outsider_channel: None,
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
        let Parsed::Run(c) = parse(with(&["--require-udp", "--min-send-rate", "50"])).unwrap() else { panic!("help") };
        assert_eq!((c.require_udp, c.no_udp, c.min_send_rate), (true, false, 50.0));
        let Parsed::Run(k) = parse(with(&["--keep-members"])).unwrap() else { panic!("help") };
        assert!(k.keep_members);
        assert!(parse(with(&["--keep-members", "--keep-members"])).unwrap_err().contains("twice"));
        assert!(USAGE.contains("--keep-members"));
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
        assert!(parse(with(&["--require-udp", "--require-udp"])).is_err());
        assert!(parse(with(&["--min-send-rate", "-5"])).is_err());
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
    fn require_udp_and_no_udp_exclude_each_other() {
        assert!(parse(with(&["--no-udp", "--require-udp"])).unwrap_err().contains("exclude"));
        assert!(parse(with(&["--require-udp", "--no-udp"])).unwrap_err().contains("exclude"));
    }

    #[test]
    fn senders_cannot_exceed_count() {
        assert!(parse(with(&["--senders", "5"])).unwrap_err().contains("--senders"));
        assert!(parse(with(&["--senders", "0"])).is_err());
        assert!(matches!(parse(with(&["--senders", "4"])), Ok(Parsed::Run(a)) if a.senders == 4));
        assert!(matches!(parse(with(&["--senders", "1"])), Ok(Parsed::Run(a)) if a.senders == 1));
    }
    const WBASE: &[&str] = &["--url", "wss://h:8443/ws", "--invite", "inv", "--count", "6", "--secs", "6"];

    fn wwith(extra: &[&str]) -> Vec<String> {
        let mut v = argv(WBASE);
        v.extend(argv(extra));
        v
    }

    #[test]
    fn parses_a_whisper_run() {
        let Parsed::Run(a) = parse(wwith(&["--whisper", "announce", "--channels", "A, B,C", "--owner-code", "X", "--outsiders", "2", "--outsider-channel", "Z"])).unwrap() else {
            panic!("help")
        };
        assert_eq!(a.whisper, Some(Whisper::Announce));
        assert_eq!(a.channels, vec!["A", "B", "C"]);
        assert_eq!((a.senders, a.outsiders, a.total()), (1, 2, 8));
        assert_eq!((a.owner_code.as_deref(), a.outsider_channel.as_deref()), (Some("X"), Some("Z")));
        let Parsed::Run(d) = parse(wwith(&["--whisper", "direct", "--channels", "A"])).unwrap() else { panic!("help") };
        assert_eq!((d.whisper, d.senders, d.total()), (Some(Whisper::Direct), 1, 6));
    }

    #[test]
    fn a_whisper_run_refuses_what_does_not_fit() {
        for bad in [
            &["--whisper", "shout", "--channels", "A"][..],
            &["--whisper", "direct"],
            &["--whisper", "direct", "--channels", "A,A"],
            &["--whisper", "direct", "--channels", "A,,B"],
            &["--whisper", "direct", "--channels", "A", "--channel", "A"],
            &["--whisper", "direct", "--channels", "A", "--senders", "2"],
            &["--whisper", "announce", "--channels", "A"],
            &["--whisper", "circle", "--channels", "A,B"],
            &["--whisper", "circle", "--channels", "A", "--owner-code", "X"],
            &["--whisper", "direct", "--channels", "A", "--outsiders", "2"],
            &["--whisper", "direct", "--channels", "A", "--outsider-channel", "Z"],
            &["--whisper", "direct", "--channels", "A", "--outsiders", "2", "--outsider-channel", "A"],
            &["--whisper", "direct", "--channels", "A", "--outsiders", "999", "--outsider-channel", "Z"],
        ] {
            assert!(parse(wwith(bad)).is_err(), "{bad:?}");
        }
        // More participants than one list of persons holds.
        let mut many = argv(&["--url", "wss://h/ws", "--invite", "i", "--count", "66", "--secs", "6", "--whisper", "direct", "--channels", "A"]);
        assert!(parse(many.clone()).is_err());
        many[5] = "65".into();
        assert!(parse(many).is_ok());
        // Whisper options without --whisper.
        for bad in [&["--channels", "A"][..], &["--owner-code", "X"], &["--outsiders", "1"], &["--outsider-channel", "Z"]] {
            assert!(parse(with(bad)).is_err(), "{bad:?}");
        }
        assert!(USAGE.contains("--whisper direct|announce|circle"));
    }
}
