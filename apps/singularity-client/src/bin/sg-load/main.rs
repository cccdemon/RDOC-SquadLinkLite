//! `sg-load`: a headless load generator for Singularity server voice. It
//! simulates N participants with real encryption and real packet sizes (no
//! audio devices) in one process and measures delivery and latency. Prints
//! exactly one JSON line on stdout; see `args::USAGE`.
//!
//! Only meaningful in a release build:
//! `cargo build --release -p singularity-client --bin sg-load`.

mod args;
mod participant;
mod stats;

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use serde::Serialize;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

use args::{Args, Parsed};
use participant::{Job, Live, Note, Plan, Schedule, Shared};
use stats::{mode_of, stray_frames, summarize, Mode, Part, Window};

/// Registrations in flight at once: below the server's limit of 8
/// unauthenticated sockets per IP (`MAX_UNAUTH_CONNS_PER_IP`).
const REGISTER_PARALLEL: usize = 6;
/// After the last registration, how long the voice joins may take.
const JOIN_WAIT: Duration = Duration::from_secs(30);
/// The last second's frames may still be in flight: not counted.
const TAIL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub count: usize,
    pub senders: usize,
    pub secs: u64,
    pub joined: usize,
    /// Participants that reached the end of the run with a live session.
    pub finished: usize,
    /// `true`/`false` if all participants ended in that mode, else `"mixed"`.
    pub e2e: Option<Mode>,
    pub udp: usize,
    /// UDP → WebSocket switches after the settle time, all participants.
    pub fallbacks: u64,
    pub delivery_min: f64,
    pub delivery_avg: f64,
    pub latency_p50_ms: f64,
    pub latency_p99_ms: f64,
    /// The exact maximum (p50/p99 are histogram bucket edges).
    pub latency_max_ms: f64,
    /// Frames the senders should have sent inside the window at 50/s.
    pub expected_sent: u64,
    pub sent: u64,
    /// `sent` / `expected_sent`, percent, one decimal.
    pub send_rate_pct: f64,
    /// Distinct frames counted as delivered.
    pub received: u64,
    pub duplicates: u64,
    pub misattributed: u64,
    pub lost_markers: u64,
    /// The kind of a whisper run, `null` for the channel run.
    pub whisper: Option<&'static str>,
    /// Whisper run: how many participants had to hear the sender.
    pub recipients: usize,
    /// Whisper run: the sender's own client released its keys to exactly
    /// the expected recipients.
    pub target_ok: Option<bool>,
    /// Whisper run: frames played at anybody who is no recipient.
    pub stray_frames: u64,
}

impl Report {
    fn empty(a: &Args, joined: usize, e2e: Option<Mode>) -> Report {
        Report {
            count: a.count,
            senders: a.senders,
            secs: a.secs,
            joined,
            finished: 0,
            e2e,
            udp: 0,
            fallbacks: 0,
            delivery_min: 0.0,
            delivery_avg: 0.0,
            latency_p50_ms: 0.0,
            latency_p99_ms: 0.0,
            latency_max_ms: 0.0,
            expected_sent: 0,
            sent: 0,
            send_rate_pct: 0.0,
            received: 0,
            duplicates: 0,
            misattributed: 0,
            lost_markers: 0,
            whisper: a.whisper.map(args::Whisper::word),
            recipients: 0,
            target_ok: None,
            stray_frames: 0,
        }
    }

    /// Why this run fails, empty if it passes.
    pub fn failures(&self, a: &Args) -> Vec<String> {
        let mut f = Vec::new();
        if self.joined != a.total() {
            f.push(format!("only {} of {} joined", self.joined, a.total()));
        }
        if self.finished != a.total() {
            f.push(format!("only {} of {} finished with a live voice session", self.finished, a.total()));
        }
        if a.whisper.is_some() {
            if self.recipients == 0 {
                f.push("the whisper run has no recipient".into());
            }
            if self.target_ok != Some(true) {
                f.push("the sender's client did not release its keys to exactly the expected recipients".into());
            }
            if self.stray_frames > 0 {
                f.push(format!("{} frames were played at participants outside the target", self.stray_frames));
            }
        }
        // A whisper run spans channels, which may differ in their mode.
        if a.whisper.is_none() && !matches!(self.e2e, Some(Mode::Same(_))) {
            f.push("the participants did not all end in the same mode".into());
        }
        if self.delivery_min < a.min_delivery {
            f.push(format!("delivery_min {} < {}", self.delivery_min, a.min_delivery));
        }
        if self.latency_p99_ms > a.max_p99_ms {
            f.push(format!("latency_p99_ms {} > {}", self.latency_p99_ms, a.max_p99_ms));
        }
        if self.send_rate_pct < a.min_send_rate {
            f.push(format!("send_rate_pct {} < {} (the host could not keep the 20 ms pace)", self.send_rate_pct, a.min_send_rate));
        }
        if a.require_udp && (self.udp != a.total() || self.fallbacks > 0) {
            f.push(format!("--require-udp: {} of {} on UDP at the end, {} fallbacks", self.udp, a.total(), self.fallbacks));
        }
        f
    }

    /// 0 iff [`Report::failures`] is empty, else 1.
    pub fn exit_code(&self, a: &Args) -> i32 {
        if self.failures(a).is_empty() {
            0
        } else {
            1
        }
    }
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn say(msg: impl std::fmt::Display) {
    eprintln!("sg-load: {msg}");
}

/// Registers, joins and measures; never panics on a server problem (that is
/// a failed report).
pub async fn run(a: &Args) -> Report {
    let shared = Arc::new(Shared { epoch: Instant::now(), live: Live::default(), progress: a.report_every > 0 });
    let (notes_tx, mut notes) = mpsc::unbounded_channel();
    let (start_tx, start_rx) = watch::channel(None::<Schedule>);
    let mut tasks: JoinSet<(Part, Option<String>)> = JoinSet::new();
    let total = a.total();
    let mut ids: Vec<String> = vec![String::new(); total + 1];
    // The channel of participant `i`: the run's one channel, or in a
    // whisper run spread over `--channels`, outsiders in their own.
    let channel_of = |i: usize| -> &str {
        match a.whisper {
            None => &a.channel,
            Some(_) if i > a.count => a.outsider_channel.as_deref().unwrap_or(&a.channel),
            Some(_) => &a.channels[(i - 1) % a.channels.len()],
        }
    };
    let mut channel_ids: Vec<(String, String)> = Vec::new();

    // Register in small parallel batches; each participant joins voice as
    // soon as it is registered.
    let t0 = Instant::now();
    let mut regs = futures::stream::iter(1..=total)
        .map(|i| async move { (i, participant::register(&a.url, a.fp.as_deref(), &a.invite, &format!("load-{i:03}")).await) })
        .buffer_unordered(REGISTER_PARALLEL);
    let mut registered = 0;
    while let Some((i, r)) = regs.next().await {
        let member = match r {
            Ok(m) => m,
            Err(e) => {
                say(format!("load-{i:03}: {e}"));
                break;
            }
        };
        let Some(channel) = member.channel(channel_of(i)) else {
            say(format!("no voice channel named {:?}", channel_of(i)));
            break;
        };
        if let Some(missing) = a.channels.iter().find(|c| member.channel(c).is_none()) {
            say(format!("no voice channel named {missing:?}"));
            break;
        }
        if channel_ids.is_empty() {
            channel_ids = a.channels.iter().filter_map(|c| member.channel(c).map(|ch| (c.clone(), ch.id))).collect();
        }
        ids[i] = member.user_id().to_string();
        let plan = Plan {
            number: i as u32,
            count: total,
            sends: i <= a.senders,
            no_udp: a.no_udp,
            url: a.url.clone(),
            channel,
            leave: !a.keep_members,
            whisper: a.whisper.is_some(),
            owner_code: if i == 1 { a.owner_code.clone() } else { None },
        };
        tasks.spawn(participant::run(member, plan, shared.clone(), notes_tx.clone(), start_rx.clone()));
        registered += 1;
    }
    drop(regs);
    drop(notes_tx);
    say(format!("{registered} registered in {} ms", t0.elapsed().as_millis()));

    // Wait for every voice join.
    let mut joined = 0;
    let mut e2e = None;
    let deadline = tokio::time::Instant::now() + JOIN_WAIT;
    let failed = |r: Result<(Part, Option<String>), tokio::task::JoinError>| match r {
        Ok((p, Some(e))) => say(format!("load-{:03} failed: {e}", p.number)),
        Ok((p, None)) => say(format!("load-{:03} ended early", p.number)),
        Err(e) => say(format!("a participant task died: {e}")),
    };
    while registered == total && joined < total {
        tokio::select! {
            n = notes.recv() => match n {
                Some(Note::Joined { e2e: m, .. }) => {
                    joined += 1;
                    e2e = match e2e {
                        None => Some(Mode::Same(m)),
                        Some(Mode::Same(x)) if x == m => e2e,
                        _ => Some(stats::MIXED),
                    };
                }
                None => break,
            },
            Some(r) = tasks.join_next() => {
                failed(r);
                break;
            },
            _ = tokio::time::sleep_until(deadline) => {
                say(format!("only {joined} of {total} joined within {} s", JOIN_WAIT.as_secs()));
                break;
            }
        }
    }
    if joined < total {
        while let Some(r) = tasks.try_join_next() {
            failed(r);
        }
        tasks.shutdown().await;
        return Report::empty(a, joined, e2e);
    }
    say(format!("all {joined} joined in {} ms", t0.elapsed().as_millis()));

    // Send for settle + secs; measure frames stamped after the settle time
    // and before the last second.
    let start = Instant::now();
    let from = start + Duration::from_secs(a.settle_secs);
    let stop = from + Duration::from_secs(a.secs);
    let window = Window { from_us: shared.us(from), to_us: shared.us(stop - TAIL) };
    // Whisper run: who has to hear participant 1, and what it sets up.
    let n = a.channels.len().max(1);
    let recipients: Vec<u32> = match a.whisper {
        None => Vec::new(),
        Some(args::Whisper::Direct | args::Whisper::Announce) => (2..=a.count as u32).collect(),
        // The first participant of every other channel (participant k + 1
        // is the first one in channel k).
        Some(args::Whisper::Circle) => (2..=n as u32).collect(),
    };
    let ids_of = |numbers: &[u32]| -> Vec<String> { numbers.iter().map(|&i| ids[i as usize].clone()).collect() };
    let job = a.whisper.map(|w| {
        Arc::new(match w {
            args::Whisper::Direct => Job { slot: 1, channels: vec![], users: ids_of(&recipients), appoint: vec![] },
            args::Whisper::Announce => Job { slot: 1, channels: channel_ids.iter().map(|(_, id)| id.clone()).collect(), users: vec![], appoint: vec![] },
            args::Whisper::Circle => {
                let mut appoint = vec![ids[1].clone()];
                appoint.extend(ids_of(&recipients));
                Job { slot: singularity_protocol::voice::TARGET_COMMAND, channels: vec![], users: vec![], appoint }
            }
        })
    });
    let mut expected_target = ids_of(&recipients);
    expected_target.sort();
    let _ = start_tx.send(Some(Schedule { start, stop, window, ids: Arc::new(ids), job }));

    // Every participant comes back, finished or not: one that dropped out
    // still counts (as not finished, and as a receiver that missed frames).
    let mut parts = Vec::new();
    let mut progress = (a.report_every > 0).then(|| {
        let every = Duration::from_secs(a.report_every);
        tokio::time::interval_at((start + every).into(), every)
    });
    loop {
        tokio::select! {
            r = tasks.join_next() => match r {
                None => break,
                Some(Ok((p, err))) => {
                    if let Some(e) = err {
                        say(format!("load-{:03} failed: {e}", p.number));
                    }
                    parts.push(p);
                }
                Some(Err(e)) => say(format!("a participant task died: {e}")),
            },
            _ = async { progress.as_mut().unwrap().tick().await }, if progress.is_some() => {
                let l = &shared.live;
                say(format!(
                    "{:.0} s: sent {}, received {}",
                    start.elapsed().as_secs_f64(),
                    l.sent.load(std::sync::atomic::Ordering::Relaxed),
                    l.received.load(std::sync::atomic::Ordering::Relaxed)
                ));
            }
        }
    }
    parts.sort_by_key(|p| p.number);
    let senders: Vec<u32> = (1..=a.senders as u32).collect();
    // A whisper run measures the sender against its recipients only; what
    // anybody else played is counted apart, and must be nothing.
    let measured: Vec<Part> = match a.whisper {
        None => parts.clone(),
        Some(_) => parts.iter().filter(|p| p.number == 1 || recipients.contains(&p.number)).cloned().collect(),
    };
    let s = summarize(&measured, &senders);
    let target_ok = a.whisper.map(|_| parts.iter().find(|p| p.number == 1).and_then(|p| p.target.as_ref()) == Some(&expected_target));
    let expected_sent = a.senders as u64 * window.expected_frames();
    let r = Report {
        count: a.count,
        senders: a.senders,
        secs: a.secs,
        joined,
        finished: parts.iter().filter(|p| p.finished).count(),
        e2e: mode_of(&parts),
        udp: parts.iter().filter(|p| p.udp).count(),
        fallbacks: s.fallbacks,
        delivery_min: round3(s.delivery_min),
        delivery_avg: round3(s.delivery_avg),
        latency_p50_ms: round3(s.latency_p50_ms),
        latency_p99_ms: round3(s.latency_p99_ms),
        latency_max_ms: round3(s.latency_max_ms),
        expected_sent,
        sent: s.sent,
        send_rate_pct: if expected_sent == 0 { 0.0 } else { (1000.0 * s.sent as f64 / expected_sent as f64).round() / 10.0 },
        received: s.received,
        duplicates: s.duplicates,
        misattributed: s.misattributed,
        lost_markers: s.lost_markers,
        whisper: a.whisper.map(args::Whisper::word),
        recipients: recipients.len(),
        target_ok,
        stray_frames: if a.whisper.is_some() { stray_frames(&parts, &recipients, 1) } else { 0 },
    };
    for f in r.failures(a) {
        say(format!("FAIL: {f}"));
    }
    r
}

#[tokio::main]
async fn main() {
    let code = match args::parse(std::env::args().skip(1).collect()) {
        Ok(Parsed::Help) => {
            println!("{}", args::USAGE);
            0
        }
        Err(e) => {
            eprintln!("sg-load: {e}\n\n{}", args::USAGE);
            2
        }
        Ok(Parsed::Run(a)) => {
            let r = run(&a).await;
            match serde_json::to_string(&r) {
                Ok(line) => println!("{line}"),
                Err(e) => say(e),
            }
            r.exit_code(&a)
        }
    };
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use base64::engine::general_purpose::STANDARD as B64;
    use base64::Engine;
    use singularity_client::conn::{self, Socket};
    use singularity_client::identity::Identity;
    use singularity_protocol::{register_payload, ChannelKind, ClientFrame, ClientMsg, ServerMsg};
    use subraum_singularity::config::{Config, TlsMode};
    use subraum_singularity::{start, Running};

    use super::*;

    async fn server() -> (Running, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config {
            data_dir: dir.path().to_path_buf(),
            port: 0,
            voice_port: 0,
            voice_public_port: 0,
            voice_channel_max: 100,
            voice_send_batch: std::env::var("SG_TEST_SEND_BATCH").ok().and_then(|v| v.parse().ok()).unwrap_or(1),
            voice_stats_secs: 0,
            file_max_bytes: 25 << 20,
            files_max_bytes: 10 << 30,
            link_preview: false,
            gif_key: None,
            tls: TlsMode::Plain,
            server_password: None,
            data_key: Some("0123456789abcdef".into()),
            trusted_proxies: Vec::new(),
        };
        (start(cfg).await.unwrap(), dir)
    }

    /// Sends `msg` and reads until its `Ok`; returns everything read.
    async fn ask(sock: &mut Socket, req: u32, msg: ClientMsg) -> Vec<ServerMsg> {
        sock.send(&ClientFrame { req, msg }).await.unwrap();
        let mut seen = Vec::new();
        loop {
            let m = sock.recv_timeout().await.unwrap();
            assert!(!matches!(&m, ServerMsg::Error { .. }), "{m:?}");
            let done = matches!(&m, ServerMsg::Ok { req: r } if *r == req);
            seen.push(m);
            if done {
                return seen;
            }
        }
    }

    /// The owner, a category and one voice channel per `(name, e2e)`.
    async fn setup(run: &Running, channels: &[(&str, bool)]) {
        let id = Identity::generate();
        let (mut sock, ch) = conn::open(&run.local_url(), None).await.unwrap();
        let (sp, kp) = (id.sign_pub(), id.kem_pub());
        let sig = id.sign(&register_payload(&ch.nonce, &ch.server_id, &sp, &kp));
        let reg = ClientMsg::Register {
            invite: run.mint_invite().await.unwrap(),
            password: None,
            name: "Owner".into(),
            sign_pub: B64.encode(sp),
            kem_pub: B64.encode(&kp),
            sig: B64.encode(sig),
        };
        sock.send(&ClientFrame { req: 0, msg: reg }).await.unwrap();
        assert!(matches!(sock.recv_timeout().await.unwrap(), ServerMsg::Welcome { .. }));
        ask(&mut sock, 1, ClientMsg::ClaimOwner { code: run.new_owner_code().await.unwrap() }).await;
        let seen = ask(&mut sock, 2, ClientMsg::CreateCategory { name: "Einsatz".into() }).await;
        let mut cat = seen.iter().find_map(|m| if let ServerMsg::CategoryUpserted { category } = m { Some(category.id.clone()) } else { None });
        while cat.is_none() {
            if let ServerMsg::CategoryUpserted { category } = sock.recv_timeout().await.unwrap() {
                cat = Some(category.id);
            }
        }
        let cat = cat.unwrap();
        let mut req = 2;
        for (name, e2e) in channels {
            req += 1;
            let seen = ask(&mut sock, req, ClientMsg::CreateChannel { category_id: cat.clone(), kind: ChannelKind::Voice, name: name.to_string(), access: singularity_protocol::Access::Inherit }).await;
            let pick = |m: &ServerMsg| match m {
                ServerMsg::ChannelUpserted { channel } if channel.name == *name => Some(channel.id.clone()),
                _ => None,
            };
            let mut id = seen.iter().find_map(pick);
            while id.is_none() {
                id = pick(&sock.recv_timeout().await.unwrap());
            }
            if *e2e {
                req += 1;
                ask(&mut sock, req, ClientMsg::SetVoiceEncryption { channel_id: id.unwrap(), on: true }).await;
            }
        }
        sock.close().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn load_of_eight_participants_passes_locally() {
        let (run, _d) = server().await;
        setup(&run, &[("Brücke", false), ("Geheim", true)]).await;
        // Standard, end-to-end, and end-to-end without UDP (the fallback).
        // A debug build on a busy box may not keep the 20 ms pace exactly:
        // --min-send-rate 50 here, and at least 90 % asserted below.
        for (channel, e2e, no_udp) in [("Brücke", false, false), ("Geheim", true, false), ("Geheim", true, true)] {
            let a = Args {
                url: run.local_url(),
                fp: None,
                invite: run.mint_invite().await.unwrap(),
                channel: channel.into(),
                count: 8,
                secs: 4,
                senders: 8,
                no_udp,
                min_delivery: 99.5,
                // Not a latency test: a debug build on a shared CI runner
                // measured 41.9 ms on the fallback path against the tool's
                // default of 40.
                max_p99_ms: 250.0,
                min_send_rate: 50.0,
                require_udp: !no_udp,
                settle_secs: 3,
                report_every: 0,
                keep_members: false,
                whisper: None,
                channels: vec![],
                owner_code: None,
                outsiders: 0,
                outsider_channel: None,
            };
            let r = super::run(&a).await;
            eprintln!("{}", serde_json::to_string(&r).unwrap());
            assert_eq!(r.joined, 8, "{r:?}");
            assert_eq!(r.finished, 8, "{r:?}");
            assert_eq!(r.e2e, Some(Mode::Same(e2e)), "{r:?}");
            assert!(r.received > 0, "{r:?}");
            assert_eq!(r.udp, if no_udp { 0 } else { 8 }, "{r:?}");
            assert_eq!(r.fallbacks, 0, "{r:?}");
            assert_eq!(r.expected_sent, 8 * 3 * 50, "{r:?}");
            assert!(r.send_rate_pct >= 90.0, "{r:?}");
            assert_eq!((r.duplicates, r.misattributed), (0, 0), "{r:?}");
            assert_eq!(r.exit_code(&a), 0, "{r:?}");
        }
        // Every participant left the server again.
        assert_eq!(load_members(&run).await, 0);
        // With --keep-members they stay.
        let a = Args {
            url: run.local_url(),
            fp: None,
            invite: run.mint_invite().await.unwrap(),
            channel: "Brücke".into(),
            count: 2,
            secs: 2,
            senders: 2,
            no_udp: false,
            min_delivery: 0.0,
            max_p99_ms: 1000.0,
            min_send_rate: 0.0,
            require_udp: false,
            settle_secs: 0,
            report_every: 0,
            keep_members: true,
            whisper: None,
            channels: vec![],
            owner_code: None,
            outsiders: 0,
            outsider_channel: None,
        };
        let r = super::run(&a).await;
        assert_eq!(r.finished, 2, "{r:?}");
        assert_eq!(load_members(&run).await, 2);
        run.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn whisper_runs_pass_locally_and_reach_nobody_else() {
        let (run, _d) = server().await;
        setup(&run, &[("A", false), ("B", false), ("C", true), ("Z", false)]).await;
        for (kind, recipients, no_udp) in [
            (args::Whisper::Direct, 5, false),
            (args::Whisper::Announce, 5, false),
            (args::Whisper::Circle, 2, false),
            (args::Whisper::Direct, 5, true),
        ] {
            let a = Args {
                url: run.local_url(),
                fp: None,
                invite: run.mint_invite().await.unwrap(),
                channel: "A".into(),
                count: 6,
                secs: 4,
                senders: 1,
                no_udp,
                min_delivery: 99.5,
                max_p99_ms: 250.0,
                min_send_rate: 50.0,
                require_udp: !no_udp,
                settle_secs: 3,
                report_every: 0,
                keep_members: false,
                whisper: Some(kind),
                channels: vec!["A".into(), "B".into(), "C".into()],
                owner_code: Some(run.new_owner_code().await.unwrap()),
                outsiders: 2,
                outsider_channel: Some("Z".into()),
            };
            let r = super::run(&a).await;
            eprintln!("{}", serde_json::to_string(&r).unwrap());
            assert_eq!((r.joined, r.finished), (8, 8), "{r:?}");
            assert_eq!(r.whisper, Some(kind.word()), "{r:?}");
            assert_eq!(r.recipients, recipients, "{r:?}");
            assert_eq!(r.target_ok, Some(true), "{r:?}");
            assert_eq!(r.stray_frames, 0, "{r:?}");
            assert_eq!(r.expected_sent, 3 * 50, "{r:?}");
            assert!(r.received >= recipients as u64 * 100, "{r:?}");
            assert_eq!(r.exit_code(&a), 0, "{r:?}");
        }
        run.shutdown().await;
    }

    #[test]
    fn a_whisper_report_fails_on_a_wrong_target_or_a_stray_frame() {
        let a = match args::parse(
            ["--url", "wss://h/ws", "--invite", "i", "--count", "4", "--secs", "4", "--whisper", "direct", "--channels", "A"].iter().map(|s| s.to_string()).collect(),
        ) {
            Ok(Parsed::Run(a)) => a,
            _ => panic!("args"),
        };
        let mut ok = Report::empty(&a, 4, Some(Mode::Same(false)));
        ok.finished = 4;
        ok.delivery_min = 100.0;
        ok.send_rate_pct = 100.0;
        ok.recipients = 3;
        ok.target_ok = Some(true);
        assert!(ok.failures(&a).is_empty(), "{:?}", ok.failures(&a));
        for spoil in [|r: &mut Report| r.target_ok = Some(false), |r: &mut Report| r.target_ok = None, |r: &mut Report| r.stray_frames = 1, |r: &mut Report| r.recipients = 0] {
            let mut r = ok.clone();
            spoil(&mut r);
            assert_eq!(r.exit_code(&a), 1, "{r:?}");
        }
    }

    /// The `load-…` members the server has, as a new member sees them.
    async fn load_members(run: &Running) -> usize {
        let id = Identity::generate();
        let (mut sock, ch) = conn::open(&run.local_url(), None).await.unwrap();
        let (sp, kp) = (id.sign_pub(), id.kem_pub());
        let sig = id.sign(&register_payload(&ch.nonce, &ch.server_id, &sp, &kp));
        let reg = ClientMsg::Register {
            invite: run.mint_invite().await.unwrap(),
            password: None,
            name: "Observer".into(),
            sign_pub: B64.encode(sp),
            kem_pub: B64.encode(&kp),
            sig: B64.encode(sig),
        };
        sock.send(&ClientFrame { req: 0, msg: reg }).await.unwrap();
        let ServerMsg::Welcome { snapshot, .. } = sock.recv_timeout().await.unwrap() else { panic!("no Welcome") };
        sock.close().await;
        snapshot.members.iter().filter(|m| m.name.starts_with("load-")).count()
    }

    fn args(extra: &[&str]) -> Args {
        let mut v: Vec<String> =
            ["--url", "ws://127.0.0.1:1/ws", "--invite", "i", "--channel", "c", "--count", "2", "--secs", "2"].iter().map(|s| s.to_string()).collect();
        v.extend(extra.iter().map(|s| s.to_string()));
        let Parsed::Run(a) = args::parse(v).unwrap() else { panic!("help") };
        a
    }

    fn good(a: &Args) -> Report {
        Report {
            finished: 2,
            udp: 2,
            delivery_min: 99.5,
            delivery_avg: 100.0,
            latency_p99_ms: 40.0,
            expected_sent: 100,
            sent: 98,
            send_rate_pct: 98.0,
            received: 98,
            ..Report::empty(a, 2, Some(Mode::Same(false)))
        }
    }

    #[test]
    fn exit_code_needs_every_join_and_both_thresholds() {
        let a = args(&[]);
        let good = good(&a);
        assert_eq!(good.exit_code(&a), 0, "{:?}", good.failures(&a));
        assert_eq!(Report { joined: 1, ..good.clone() }.exit_code(&a), 1);
        assert_eq!(Report { delivery_min: 99.4, ..good.clone() }.exit_code(&a), 1);
        assert_eq!(Report { latency_p99_ms: 40.1, ..good.clone() }.exit_code(&a), 1);
        let strict = Args { min_delivery: 101.0, ..a.clone() };
        assert_eq!(Report { delivery_min: 100.0, ..good }.exit_code(&strict), 1);
    }

    #[test]
    fn a_slow_sender_fails_the_send_rate() {
        let a = args(&[]);
        let slow = Report { sent: 60, send_rate_pct: 60.0, ..good(&a) };
        // Full delivery of a lighter load is still a failure.
        assert_eq!(Report { delivery_min: 100.0, ..slow.clone() }.exit_code(&a), 1);
        assert_eq!(slow.exit_code(&args(&["--min-send-rate", "50"])), 0);
        assert_eq!(Report { send_rate_pct: 97.9, ..good(&a) }.exit_code(&a), 1);
    }

    #[test]
    fn require_udp_fails_on_websocket_and_on_a_mid_run_fallback() {
        let a = args(&["--require-udp"]);
        assert_eq!(good(&a).exit_code(&a), 0);
        assert_eq!(Report { udp: 1, ..good(&a) }.exit_code(&a), 1);
        // Back on UDP at the end, but it fell back while measuring.
        assert_eq!(Report { fallbacks: 1, ..good(&a) }.exit_code(&a), 1);
        // Without the flag the same runs pass on delivery alone.
        let plain = args(&[]);
        assert_eq!(Report { udp: 1, fallbacks: 1, ..good(&plain) }.exit_code(&plain), 0);
    }

    #[test]
    fn a_participant_that_did_not_finish_fails_the_run() {
        let a = args(&[]);
        assert_eq!(Report { finished: 1, ..good(&a) }.exit_code(&a), 1);
    }

    #[test]
    fn a_mixed_mode_fails_the_run() {
        let a = args(&[]);
        let r = Report { e2e: Some(stats::MIXED), ..good(&a) };
        assert_eq!(r.exit_code(&a), 1);
        assert!(serde_json::to_string(&r).unwrap().contains(r#""e2e":"mixed""#));
        assert_eq!(Report { e2e: None, ..good(&a) }.exit_code(&a), 1);
        assert_eq!(Report { e2e: Some(Mode::Same(true)), ..good(&a) }.exit_code(&a), 0);
    }
}
