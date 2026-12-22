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
use participant::{Live, Note, Plan, Schedule, Shared};
use stats::{summarize, Part, Window};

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
    pub e2e: Option<bool>,
    pub udp: usize,
    pub delivery_min: f64,
    pub delivery_avg: f64,
    pub latency_p50_ms: f64,
    pub latency_p99_ms: f64,
    pub sent: u64,
    pub received: u64,
    pub lost_markers: u64,
}

impl Report {
    fn empty(a: &Args, joined: usize, e2e: Option<bool>) -> Report {
        Report {
            count: a.count,
            senders: a.senders,
            secs: a.secs,
            joined,
            e2e,
            udp: 0,
            delivery_min: 0.0,
            delivery_avg: 0.0,
            latency_p50_ms: 0.0,
            latency_p99_ms: 0.0,
            sent: 0,
            received: 0,
            lost_markers: 0,
        }
    }

    /// 0 iff everybody joined and both thresholds hold, else 1.
    pub fn exit_code(&self, a: &Args) -> i32 {
        let ok = self.joined == a.count && self.delivery_min >= a.min_delivery && self.latency_p99_ms <= a.max_p99_ms;
        if ok {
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
    let shared = Arc::new(Shared { epoch: Instant::now(), live: Live::default() });
    let (notes_tx, mut notes) = mpsc::unbounded_channel();
    let (start_tx, start_rx) = watch::channel(None::<Schedule>);
    let mut tasks: JoinSet<Result<Part, String>> = JoinSet::new();

    // Register in small parallel batches; each participant joins voice as
    // soon as it is registered.
    let t0 = Instant::now();
    let mut regs = futures::stream::iter(1..=a.count)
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
        let Some(channel) = member.channel(&a.channel) else {
            say(format!("no voice channel named {:?}", a.channel));
            break;
        };
        let plan = Plan { number: i as u32, sends: i <= a.senders, no_udp: a.no_udp, url: a.url.clone(), channel };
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
    while registered == a.count && joined < a.count {
        tokio::select! {
            n = notes.recv() => match n {
                Some(Note::Joined { number, e2e: m }) => {
                    joined += 1;
                    if number == 1 || e2e.is_none() {
                        e2e = Some(m);
                    }
                }
                None => break,
            },
            Some(r) = tasks.join_next() => {
                if let Ok(Err(e)) | Err(e) = r.map_err(|e| e.to_string()) {
                    say(format!("a participant failed: {e}"));
                }
                break;
            },
            _ = tokio::time::sleep_until(deadline) => {
                say(format!("only {joined} of {} joined within {} s", a.count, JOIN_WAIT.as_secs()));
                break;
            }
        }
    }
    if joined < a.count {
        while let Some(r) = tasks.try_join_next() {
            if let Ok(Err(e)) | Err(e) = r.map_err(|e| e.to_string()) {
                say(format!("a participant failed: {e}"));
            }
        }
        tasks.shutdown().await;
        return Report::empty(a, joined, e2e);
    }
    say(format!("all {joined} joined in {} ms (e2e: {})", t0.elapsed().as_millis(), e2e.unwrap_or(false)));

    // Send for settle + secs; measure frames stamped after the settle time
    // and before the last second.
    let start = Instant::now();
    let from = start + Duration::from_secs(a.settle_secs);
    let stop = from + Duration::from_secs(a.secs);
    let window = Window { from_us: shared.us(from), to_us: shared.us(stop - TAIL) };
    let _ = start_tx.send(Some(Schedule { start, stop, window }));

    let mut parts = Vec::new();
    let mut progress = (a.report_every > 0).then(|| {
        let every = Duration::from_secs(a.report_every);
        tokio::time::interval_at((start + every).into(), every)
    });
    loop {
        tokio::select! {
            r = tasks.join_next() => match r {
                None => break,
                Some(Ok(Ok(p))) => parts.push(p),
                Some(Ok(Err(e))) => say(format!("a participant failed: {e}")),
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
    let s = summarize(&parts, &senders);
    Report {
        count: a.count,
        senders: a.senders,
        secs: a.secs,
        joined,
        e2e: parts.iter().find_map(|p| p.e2e).or(e2e),
        udp: parts.iter().filter(|p| p.udp).count(),
        delivery_min: round3(s.delivery_min),
        delivery_avg: round3(s.delivery_avg),
        latency_p50_ms: round3(s.latency_p50_ms),
        latency_p99_ms: round3(s.latency_p99_ms),
        sent: s.sent,
        received: s.received,
        lost_markers: s.lost_markers,
    }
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
        ask(&mut sock, 1, ClientMsg::ClaimOwner { code: run.owner_code.clone().unwrap() }).await;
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
            let seen = ask(&mut sock, req, ClientMsg::CreateChannel { category_id: cat.clone(), kind: ChannelKind::Voice, name: name.to_string() }).await;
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
                max_p99_ms: 40.0,
                settle_secs: 3,
                report_every: 0,
            };
            let r = super::run(&a).await;
            eprintln!("{}", serde_json::to_string(&r).unwrap());
            assert_eq!(r.joined, 8, "{r:?}");
            assert_eq!(r.e2e, Some(e2e), "{r:?}");
            assert!(r.received > 0, "{r:?}");
            assert_eq!(r.udp, if no_udp { 0 } else { 8 }, "{r:?}");
            assert_eq!(r.exit_code(&a), 0, "{r:?}");
        }
        run.shutdown().await;
    }

    #[test]
    fn exit_code_needs_every_join_and_both_thresholds() {
        let Parsed::Run(a) = args::parse(
            ["--url", "ws://127.0.0.1:1/ws", "--invite", "i", "--channel", "c", "--count", "2", "--secs", "2"].iter().map(|s| s.to_string()).collect(),
        )
        .unwrap() else {
            panic!()
        };
        let good = Report { delivery_min: 99.5, delivery_avg: 100.0, latency_p99_ms: 40.0, received: 10, ..Report::empty(&a, 2, Some(false)) };
        assert_eq!(good.exit_code(&a), 0);
        assert_eq!(Report { joined: 1, ..good.clone() }.exit_code(&a), 1);
        assert_eq!(Report { delivery_min: 99.4, ..good.clone() }.exit_code(&a), 1);
        assert_eq!(Report { latency_p99_ms: 40.1, ..good.clone() }.exit_code(&a), 1);
        let strict = Args { min_delivery: 101.0, ..a.clone() };
        assert_eq!(Report { delivery_min: 100.0, ..good }.exit_code(&strict), 1);
    }
}
