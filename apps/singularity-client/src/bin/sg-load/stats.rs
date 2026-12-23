//! The load tool's payload and statistics: pure, no IO. Memory is constant
//! in the number of frames: per (receiver, sender) a 256-sequence dedupe
//! window, per receiver a fixed-bucket latency histogram.

use serde::Serialize;

/// Marks a load-tool frame (inside the opaque Opus payload).
pub const MAGIC: [u8; 4] = *b"SGLD";
/// The size of one fake Opus frame: about a 32 kbit/s 20 ms frame.
pub const FRAME_BYTES: usize = 80;
/// Frames per second per sender (one every 20 ms).
pub const FRAMES_PER_SEC: u64 = 50;
/// `magic(4) ‖ sender(u32) ‖ seq(u32) ‖ sent_us(u64)`, all big-endian.
const HEADER_BYTES: usize = 20;

/// One fake Opus frame: the header, then pseudo-random filler (so the
/// payload looks like compressed audio, not like a run of zeros).
pub fn frame(sender: u32, seq: u32, sent_us: u64, rng: &mut u64) -> Vec<u8> {
    let mut f = Vec::with_capacity(FRAME_BYTES);
    f.extend_from_slice(&MAGIC);
    f.extend_from_slice(&sender.to_be_bytes());
    f.extend_from_slice(&seq.to_be_bytes());
    f.extend_from_slice(&sent_us.to_be_bytes());
    while f.len() < FRAME_BYTES {
        // xorshift64
        *rng ^= *rng << 13;
        *rng ^= *rng >> 7;
        *rng ^= *rng << 17;
        let n = (FRAME_BYTES - f.len()).min(8);
        f.extend_from_slice(&rng.to_le_bytes()[..n]);
    }
    f
}

/// `(sender, seq, sent_us)` of a load-tool frame; `None` for anything else.
pub fn parse_frame(b: &[u8]) -> Option<(u32, u32, u64)> {
    if b.len() < HEADER_BYTES || b[..4] != MAGIC {
        return None;
    }
    let sender = u32::from_be_bytes(b[4..8].try_into().ok()?);
    let seq = u32::from_be_bytes(b[8..12].try_into().ok()?);
    let sent_us = u64::from_be_bytes(b[12..20].try_into().ok()?);
    Some((sender, seq, sent_us))
}

/// The measuring window in µs since the run's epoch: `from <= t < to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub from_us: u64,
    pub to_us: u64,
}

impl Window {
    pub fn contains(&self, t_us: u64) -> bool {
        self.from_us <= t_us && t_us < self.to_us
    }

    /// Frames one sender should stamp inside the window at 50 frames/s.
    pub fn expected_frames(&self) -> u64 {
        self.to_us.saturating_sub(self.from_us) * FRAMES_PER_SEC / 1_000_000
    }
}

/// Sequences a [`SeqWindow`] remembers behind the highest one.
pub const SEQ_WINDOW: u32 = 256;

/// What [`SeqWindow::check`] decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    Fresh,
    /// Already marked inside the window.
    Duplicate,
    /// Older than the window: cannot be told apart from a duplicate, so it
    /// is not credited.
    Stale,
}

/// Dedupe state of one sender at one receiver: the highest sequence and a
/// bitmap of the 256 sequences up to it (bit `i` = `highest - i`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SeqWindow {
    highest: Option<u32>,
    bits: [u64; 4],
}

impl SeqWindow {
    /// Moves every mark `n` sequences further back.
    fn shift(&mut self, n: u32) {
        if n >= SEQ_WINDOW {
            self.bits = [0; 4];
            return;
        }
        let (w, b) = ((n / 64) as usize, n % 64);
        for i in (0..4).rev() {
            let mut v = 0;
            if i >= w {
                v = self.bits[i - w] << b;
                if b > 0 && i > w {
                    v |= self.bits[i - w - 1] >> (64 - b);
                }
            }
            self.bits[i] = v;
        }
    }

    pub fn check(&mut self, seq: u32) -> Seen {
        let Some(h) = self.highest else {
            self.highest = Some(seq);
            self.bits = [1, 0, 0, 0];
            return Seen::Fresh;
        };
        if seq > h {
            self.shift(seq - h);
            self.bits[0] |= 1;
            self.highest = Some(seq);
            return Seen::Fresh;
        }
        let d = h - seq;
        if d >= SEQ_WINDOW {
            return Seen::Stale;
        }
        let (w, bit) = ((d / 64) as usize, 1u64 << (d % 64));
        if self.bits[w] & bit != 0 {
            return Seen::Duplicate;
        }
        self.bits[w] |= bit;
        Seen::Fresh
    }
}

/// 0.1 ms buckets below 100 ms, 1 ms buckets below 2000 ms, one overflow.
const FINE_BUCKETS: usize = 1000;
const FINE_US: u64 = 100;
const COARSE_BUCKETS: usize = 1900;
const COARSE_US: u64 = 1000;
pub const HIST_BUCKETS: usize = FINE_BUCKETS + COARSE_BUCKETS + 1;
const FINE_END_US: u64 = FINE_BUCKETS as u64 * FINE_US;
const COARSE_END_US: u64 = FINE_END_US + COARSE_BUCKETS as u64 * COARSE_US;

/// Latency histogram of fixed size; percentiles are the upper edge of the
/// bucket (capped at the exact maximum).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hist {
    counts: Vec<u64>,
    n: u64,
    max_us: u64,
}

impl Default for Hist {
    fn default() -> Hist {
        Hist { counts: vec![0; HIST_BUCKETS], n: 0, max_us: 0 }
    }
}

impl Hist {
    fn bucket(us: u64) -> usize {
        if us < FINE_END_US {
            (us / FINE_US) as usize
        } else if us < COARSE_END_US {
            FINE_BUCKETS + ((us - FINE_END_US) / COARSE_US) as usize
        } else {
            HIST_BUCKETS - 1
        }
    }

    fn upper_edge_us(&self, i: usize) -> u64 {
        let edge = if i < FINE_BUCKETS {
            (i as u64 + 1) * FINE_US
        } else if i < HIST_BUCKETS - 1 {
            FINE_END_US + (i - FINE_BUCKETS) as u64 * COARSE_US + COARSE_US
        } else {
            self.max_us
        };
        edge.min(self.max_us)
    }

    pub fn add(&mut self, us: u64) {
        self.counts[Self::bucket(us)] += 1;
        self.n += 1;
        self.max_us = self.max_us.max(us);
    }

    pub fn merge(&mut self, o: &Hist) {
        for (a, b) in self.counts.iter_mut().zip(&o.counts) {
            *a += b;
        }
        self.n += o.n;
        self.max_us = self.max_us.max(o.max_us);
    }

    pub fn len(&self) -> u64 {
        self.n
    }

    #[cfg(test)]
    pub fn buckets(&self) -> usize {
        self.counts.len()
    }

    pub fn max_us(&self) -> u64 {
        self.max_us
    }

    /// Nearest-rank percentile, as the upper edge of its bucket; 0 for none.
    pub fn percentile_us(&self, p: f64) -> u64 {
        if self.n == 0 {
            return 0;
        }
        let rank = (((p / 100.0) * self.n as f64).ceil() as u64).clamp(1, self.n);
        let mut acc = 0;
        for (i, c) in self.counts.iter().enumerate() {
            acc += c;
            if acc >= rank {
                return self.upper_edge_us(i);
            }
        }
        self.max_us
    }
}

/// What one participant saw. Only frames SENT inside the window count,
/// on both sides. Sizes are fixed by the participant count.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Part {
    /// This participant's number (1-based).
    pub number: u32,
    /// Frames this participant sent inside the window.
    pub sent: u64,
    /// Distinct frames received inside the window, by sender number.
    pub got: Vec<u64>,
    /// Dedupe state by sender number.
    seqs: Vec<SeqWindow>,
    /// Latency of every frame counted in `got`.
    pub lat: Hist,
    /// Window frames received again, or too late to tell (older than the
    /// dedupe window): never credited.
    pub duplicates: u64,
    /// Frames whose reported speaker is not the user id behind the
    /// payload's sender number (never credited).
    pub misattributed: u64,
    /// Lost-frame markers the driver played (all of them, window or not).
    pub lost_markers: u64,
    /// UDP → WebSocket switches after the settle time.
    pub fallbacks: u64,
    /// The last transport reported.
    last_udp: Option<bool>,
    /// Every frame the driver played here, whoever sent it and whenever
    /// (lost-frame markers excluded). In a whisper run nobody talks into a
    /// channel, so at a participant outside the target this must stay 0.
    pub heard: u64,
    /// Whisper run, sender only: who its own client last released its keys
    /// to on the whisper slot (user ids, sorted).
    pub target: Option<Vec<String>>,
    /// On UDP when the run ended.
    pub udp: bool,
    /// The run reached its end with the voice session still live.
    pub finished: bool,
    /// The channel mode this participant's session saw last.
    pub e2e: Option<bool>,
}

impl Part {
    /// Participant `number` of `count` (sender numbers are 1..=count).
    pub fn new(number: u32, count: usize) -> Part {
        Part { number, got: vec![0; count + 1], seqs: vec![SeqWindow::default(); count + 1], ..Part::default() }
    }

    /// The per-sender state's length (fixed by the participant count).
    #[cfg(test)]
    pub fn slots(&self) -> usize {
        self.seqs.len()
    }

    /// This participant sent a frame stamped `sent_us`.
    pub fn on_sent(&mut self, w: &Window, sent_us: u64) {
        if w.contains(sent_us) {
            self.sent += 1;
        }
    }

    /// The driver reported a transport; `measuring`: the settle time is
    /// over. A switch from UDP to the WebSocket then counts as a fallback.
    pub fn on_transport(&mut self, udp: bool, measuring: bool) {
        if !udp && self.last_udp == Some(true) && measuring {
            self.fallbacks += 1;
        }
        self.last_udp = Some(udp);
    }

    /// A played frame from `speaker` arrived at `recv_us` (stamped when the
    /// participant's loop takes it from the driver's play channel). An
    /// empty one is a loss marker; foreign or own frames are ignored; a
    /// frame is credited only if `speaker` is `ids[sender]` for the
    /// payload's sender number, and only once per `(sender, seq)`.
    /// Returns true if it was counted.
    pub fn on_played(&mut self, w: &Window, ids: &[String], speaker: &str, opus: &[u8], recv_us: u64) -> bool {
        if opus.is_empty() {
            self.lost_markers += 1;
            return false;
        }
        let Some((sender, seq, sent_us)) = parse_frame(opus) else { return false };
        if sender == self.number {
            return false;
        }
        let i = sender as usize;
        if sender == 0 || i >= self.seqs.len() || ids.get(i).map(String::as_str) != Some(speaker) {
            self.misattributed += 1;
            return false;
        }
        if !w.contains(sent_us) {
            return false;
        }
        if self.seqs[i].check(seq) != Seen::Fresh {
            self.duplicates += 1;
            return false;
        }
        self.got[i] += 1;
        self.lat.add(recv_us.saturating_sub(sent_us));
        true
    }
}

/// The channel mode over all participants: `true`/`false`, or `"mixed"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Mode {
    Same(bool),
    /// Participants ended in different modes (or one never saw any).
    Mixed(&'static str),
}

pub const MIXED: Mode = Mode::Mixed("mixed");

/// `Same` only if every participant reported the same mode at the end.
pub fn mode_of(parts: &[Part]) -> Option<Mode> {
    match parts.first()?.e2e {
        Some(m) if parts.iter().all(|p| p.e2e == Some(m)) => Some(Mode::Same(m)),
        _ => Some(MIXED),
    }
}

/// The aggregate over all participants.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    /// Percent, worst (receiver, sender) pair.
    pub delivery_min: f64,
    /// Percent, mean over all pairs.
    pub delivery_avg: f64,
    pub latency_p50_ms: f64,
    pub latency_p99_ms: f64,
    pub latency_max_ms: f64,
    pub sent: u64,
    /// Distinct frames counted.
    pub received: u64,
    pub duplicates: u64,
    pub misattributed: u64,
    pub lost_markers: u64,
    pub fallbacks: u64,
}

/// Delivery per (receiver, sender) pair, for every participant as a
/// receiver and each of `senders` other than itself. A sender that sent
/// nothing inside the window delivers 0 %: an empty window is a failure,
/// not a pass.
pub fn summarize(parts: &[Part], senders: &[u32]) -> Summary {
    let sent_by = |s: u32| parts.iter().find(|p| p.number == s).map_or(0, |p| p.sent);
    let mut pairs = Vec::new();
    for r in parts {
        for &s in senders.iter().filter(|&&s| s != r.number) {
            let sent = sent_by(s);
            let got = r.got.get(s as usize).copied().unwrap_or(0).min(sent);
            pairs.push(if sent == 0 { 0.0 } else { 100.0 * got as f64 / sent as f64 });
        }
    }
    let mut lat = Hist::default();
    for p in parts {
        lat.merge(&p.lat);
    }
    let ms = |us: u64| us as f64 / 1000.0;
    let sum = |f: fn(&Part) -> u64| parts.iter().map(f).sum::<u64>();
    Summary {
        delivery_min: pairs.iter().copied().fold(None, |m: Option<f64>, d| Some(m.map_or(d, |m| m.min(d)))).unwrap_or(0.0),
        delivery_avg: if pairs.is_empty() { 0.0 } else { pairs.iter().sum::<f64>() / pairs.len() as f64 },
        latency_p50_ms: ms(lat.percentile_us(50.0)),
        latency_p99_ms: ms(lat.percentile_us(99.0)),
        latency_max_ms: ms(lat.max_us()),
        sent: sum(|p| p.sent),
        received: lat.len(),
        duplicates: sum(|p| p.duplicates),
        misattributed: sum(|p| p.misattributed),
        lost_markers: sum(|p| p.lost_markers),
        fallbacks: sum(|p| p.fallbacks),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(n: u32) -> Vec<String> {
        (0..=n).map(|i| format!("u{i}")).collect()
    }

    /// Exact nearest-rank percentile of sorted values.
    fn exact(sorted: &[u64], p: f64) -> u64 {
        let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
        sorted[rank.clamp(1, sorted.len()) - 1]
    }

    #[test]
    fn frames_round_trip_and_have_the_fixed_size() {
        let mut rng = 0x1234_5678_9abc_def0;
        let f = frame(7, 42, 1_234_567, &mut rng);
        assert_eq!(f.len(), FRAME_BYTES);
        assert_eq!(parse_frame(&f), Some((7, 42, 1_234_567)));
        let g = frame(7, 43, 1_234_587, &mut rng);
        assert_ne!(f[HEADER_BYTES..], g[HEADER_BYTES..], "the filler changes from frame to frame");
        assert_eq!(parse_frame(&[0x55; 80]), None);
        assert_eq!(parse_frame(&f[..19]), None);
    }

    #[test]
    fn percentile_of_known_values() {
        // 1..=100 ms: exact on the bucket edges.
        let mut h = Hist::default();
        for ms in 1..=100u64 {
            h.add(ms * 1000);
        }
        // Upper bucket edges (50 ms falls in 50.0..50.1), capped at the max.
        assert_eq!(h.percentile_us(50.0), 50_100);
        assert_eq!(h.percentile_us(99.0), 99_100);
        assert_eq!(h.percentile_us(100.0), 100_000);
        assert_eq!(h.max_us(), 100_000);
        let mut one = Hist::default();
        one.add(17_000);
        assert_eq!(one.percentile_us(99.0), 17_000);
        assert_eq!(Hist::default().percentile_us(50.0), 0);
    }

    #[test]
    fn histogram_percentiles_are_within_one_bucket_of_the_exact_value() {
        let mut rng: u64 = 0xdead_beef;
        // Mostly 0..60 ms, a tail to 1.5 s, a few beyond 2 s.
        let mut v = Vec::new();
        for i in 0..50_000u64 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let us = match i % 100 {
                0 => 2_000_000 + rng % 3_000_000,
                1..=4 => 100_000 + rng % 1_400_000,
                _ => rng % 60_000,
            };
            v.push(us);
        }
        let mut h = Hist::default();
        for &us in &v {
            h.add(us);
        }
        v.sort_unstable();
        for p in [1.0, 25.0, 50.0, 90.0, 95.0, 97.0, 99.0, 99.5, 100.0] {
            let (got, want) = (h.percentile_us(p), exact(&v, p));
            let width = if want < FINE_END_US { FINE_US } else if want < COARSE_END_US { COARSE_US } else { u64::MAX };
            assert!(got >= want && got - want <= width, "p{p}: {got} vs {want}");
        }
        assert_eq!(h.max_us(), *v.last().unwrap());
        assert_eq!(h.percentile_us(100.0), *v.last().unwrap(), "the overflow reports the exact max");
    }

    #[test]
    fn merged_histograms_equal_one_fed_with_everything() {
        let (mut a, mut b, mut all) = (Hist::default(), Hist::default(), Hist::default());
        for i in 0..1000u64 {
            let us = i * 37 % 150_000;
            if i % 3 == 0 { a.add(us) } else { b.add(us) }
            all.add(us);
        }
        a.add(3_000_000);
        all.add(3_000_000);
        a.merge(&b);
        assert_eq!(a, all);
        assert_eq!(a.len(), 1001);
        assert_eq!(a.max_us(), 3_000_000);
    }

    #[test]
    fn sequence_window_dedupes() {
        let mut w = SeqWindow::default();
        assert_eq!(w.check(10), Seen::Fresh);
        assert_eq!(w.check(10), Seen::Duplicate);
        // Out of order inside the window: credited once.
        assert_eq!(w.check(14), Seen::Fresh);
        assert_eq!(w.check(12), Seen::Fresh);
        assert_eq!(w.check(12), Seen::Duplicate);
        assert_eq!(w.check(11), Seen::Fresh);
        assert_eq!(w.check(13), Seen::Fresh);
        assert_eq!(w.check(13), Seen::Duplicate);
        // Across word boundaries of the bitmap.
        assert_eq!(w.check(14 + 100), Seen::Fresh);
        assert_eq!(w.check(14), Seen::Duplicate, "still inside 256");
        assert_eq!(w.check(15), Seen::Fresh, "an old gap inside the window fills once");
        assert_eq!(w.check(15), Seen::Duplicate);
        // Older than the window: stale.
        assert_eq!(w.check(14 + 100 + 300), Seen::Fresh);
        assert_eq!(w.check(14 + 100), Seen::Stale);
        assert_eq!(w.check(14 + 100 + 300 - 255), Seen::Fresh, "the window's oldest slot");
        assert_eq!(w.check(14 + 100 + 300 - 256), Seen::Stale);
        // Large sequences, no wrap below u32::MAX / 2.
        let top = u32::MAX / 2;
        let mut w = SeqWindow::default();
        assert_eq!(w.check(top - 300), Seen::Fresh);
        assert_eq!(w.check(top), Seen::Fresh);
        assert_eq!(w.check(top - 300), Seen::Stale);
        assert_eq!(w.check(top - 1), Seen::Fresh);
        assert_eq!(w.check(top), Seen::Duplicate);
    }

    #[test]
    fn sequence_window_shifts_every_distance_correctly() {
        // Every shift distance 1..=300 keeps exactly the marks inside 256.
        for gap in 1..=300u32 {
            let mut w = SeqWindow::default();
            for s in 1000..1010 {
                w.check(s);
            }
            w.check(1009 + gap);
            for s in 1000..1010 {
                let d = 1009 + gap - s;
                let want = if d >= SEQ_WINDOW { Seen::Stale } else { Seen::Duplicate };
                assert_eq!(w.check(s), want, "gap {gap}, seq {s}");
            }
        }
    }

    #[test]
    fn delivery_ignores_warmup_and_tail() {
        let w = Window { from_us: 1_000_000, to_us: 2_000_000 };
        let ids = ids(3);
        let mut rng = 1;
        let mut s = Part::new(1, 3);
        // Warm-up, two inside, tail.
        let stamps = [500_000, 1_000_000, 1_500_000, 2_000_000, 2_500_000];
        for t in stamps {
            s.on_sent(&w, t);
        }
        assert_eq!(s.sent, 2);
        let f = |seq: u32, t: u64, rng: &mut u64| frame(1, seq, t, rng);
        // Receiver 2 misses one of the two counted frames but gets every
        // warm-up and tail frame: those must not lift it.
        let mut r2 = Part::new(2, 3);
        for (i, t) in stamps.iter().enumerate() {
            if *t != 1_000_000 {
                r2.on_played(&w, &ids, "u1", &f(i as u32, *t, &mut rng), t + 15_000);
            }
        }
        // Receiver 3 gets both counted frames and a loss marker.
        let mut r3 = Part::new(3, 3);
        assert!(r3.on_played(&w, &ids, "u1", &f(1, 1_000_000, &mut rng), 1_030_000));
        assert!(r3.on_played(&w, &ids, "u1", &f(2, 1_500_000, &mut rng), 1_520_000));
        assert!(!r3.on_played(&w, &ids, "u1", &[], 1_600_000));
        // Its own frames echoed back would not count either.
        let mut r1 = s.clone();
        assert!(!r1.on_played(&w, &ids, "u1", &f(9, 1_500_000, &mut rng), 1_510_000));
        let sum = summarize(&[r1, r2, r3], &[1]);
        assert_eq!(sum.delivery_min, 50.0);
        assert_eq!(sum.delivery_avg, 75.0);
        assert_eq!(sum.sent, 2);
        assert_eq!(sum.received, 3);
        assert_eq!(sum.lost_markers, 1);
        // Latencies 15, 30, 20 ms: upper bucket edges, capped at the max.
        assert_eq!(sum.latency_p50_ms, 20.1);
        assert_eq!(sum.latency_p99_ms, 30.0);
        assert_eq!(sum.latency_max_ms, 30.0);
    }

    #[test]
    fn a_sender_that_sent_nothing_in_the_window_is_a_failure() {
        let parts = [Part::new(1, 2), Part::new(2, 2)];
        let sum = summarize(&parts, &[1, 2]);
        assert_eq!(sum.delivery_min, 0.0);
        assert_eq!(sum.delivery_avg, 0.0);
        assert_eq!(sum.received, 0);
    }

    #[test]
    fn duplicates_cannot_mask_a_loss() {
        let w = Window { from_us: 0, to_us: 1_000 };
        let ids = ids(2);
        let mut s = Part::new(1, 2);
        s.on_sent(&w, 1);
        s.on_sent(&w, 2);
        let mut r = Part::new(2, 2);
        let mut rng = 3;
        // Frame 0 three times, frame 1 never.
        for _ in 0..3 {
            r.on_played(&w, &ids, "u1", &frame(1, 0, 1, &mut rng), 5);
        }
        let sum = summarize(&[s, r], &[1]);
        assert_eq!(sum.delivery_min, 50.0);
        assert_eq!(sum.received, 1);
        assert_eq!(sum.duplicates, 2);
    }

    #[test]
    fn misattributed_frames_are_not_delivered() {
        let w = Window { from_us: 0, to_us: 1_000 };
        let ids = ids(3);
        let mut s = Part::new(1, 3);
        s.on_sent(&w, 1);
        let mut r = Part::new(2, 3);
        let mut rng = 5;
        // Sender 1's payload reported as spoken by user 3, or by an unknown id.
        assert!(!r.on_played(&w, &ids, "u3", &frame(1, 0, 1, &mut rng), 5));
        assert!(!r.on_played(&w, &ids, "stranger", &frame(1, 0, 1, &mut rng), 5));
        // Sender numbers nobody has.
        assert!(!r.on_played(&w, &ids, "u1", &frame(9, 0, 1, &mut rng), 5));
        assert!(!r.on_played(&w, &ids, "u0", &frame(0, 0, 1, &mut rng), 5));
        let sum = summarize(&[s, r], &[1]);
        assert_eq!(sum.misattributed, 4);
        assert_eq!(sum.delivery_min, 0.0);
        assert_eq!(sum.received, 0);
    }

    #[test]
    fn memory_stays_constant_over_a_million_frames() {
        let w = Window { from_us: 0, to_us: u64::MAX };
        let ids = ids(4);
        let mut r = Part::new(4, 4);
        let (slots, buckets) = (r.slots(), r.lat.buckets());
        let mut rng = 9;
        let mut f = frame(1, 0, 0, &mut rng);
        let t = std::time::Instant::now();
        for i in 0..1_000_000u32 {
            let sender = 1 + i % 3;
            let seq = i / 3 + 1;
            let sent = u64::from(i) * 7;
            f[4..8].copy_from_slice(&sender.to_be_bytes());
            f[8..12].copy_from_slice(&seq.to_be_bytes());
            f[12..20].copy_from_slice(&sent.to_be_bytes());
            let speaker = &ids[sender as usize];
            r.on_played(&w, &ids, speaker, &f, sent + u64::from(i % 50_000));
        }
        eprintln!("1 M frames in {:?}", t.elapsed());
        assert_eq!(r.lat.len(), 1_000_000);
        assert_eq!((r.slots(), r.lat.buckets()), (slots, buckets), "no growth");
        assert_eq!((r.slots(), buckets), (5, HIST_BUCKETS));
        assert_eq!(r.got[1..].iter().sum::<u64>(), 1_000_000);
    }

    #[test]
    fn only_a_udp_to_websocket_switch_while_measuring_is_a_fallback() {
        let mut p = Part::new(1, 2);
        // Neither the initial decision nor a switch during the settle time.
        p.on_transport(false, false);
        p.on_transport(true, false);
        p.on_transport(false, false);
        assert_eq!(p.fallbacks, 0);
        // Mid-run: back to UDP, then a fallback.
        p.on_transport(true, true);
        p.on_transport(false, true);
        p.on_transport(false, true);
        assert_eq!(p.fallbacks, 1);
        // A participant that starts on the fallback never counts one.
        let mut q = Part::new(2, 2);
        q.on_transport(false, true);
        assert_eq!(q.fallbacks, 0);
        assert_eq!(summarize(&[p, q], &[1]).fallbacks, 1);
    }

    #[test]
    fn mode_is_mixed_unless_everybody_agrees() {
        let with = |e2e: Option<bool>| Part { e2e, ..Part::new(1, 1) };
        assert_eq!(mode_of(&[]), None);
        assert_eq!(mode_of(&[with(Some(true)), with(Some(true))]), Some(Mode::Same(true)));
        assert_eq!(mode_of(&[with(Some(false))]), Some(Mode::Same(false)));
        assert_eq!(mode_of(&[with(Some(true)), with(Some(false))]), Some(MIXED));
        assert_eq!(mode_of(&[with(Some(true)), with(None)]), Some(MIXED));
        assert_eq!(serde_json::to_string(&MIXED).unwrap(), "\"mixed\"");
        assert_eq!(serde_json::to_string(&Mode::Same(true)).unwrap(), "true");
    }

    #[test]
    fn expected_frames_follow_the_window() {
        assert_eq!(Window { from_us: 3_000_000, to_us: 8_000_000 }.expected_frames(), 250);
        assert_eq!(Window { from_us: 0, to_us: 1_000_000 }.expected_frames(), 50);
    }
}

/// Whisper run: the frames played at participants that are no recipient.
pub fn stray_frames(parts: &[Part], recipients: &[u32], sender: u32) -> u64 {
    parts.iter().filter(|p| p.number != sender && !recipients.contains(&p.number)).map(|p| p.heard).sum()
}

#[cfg(test)]
mod whisper_tests {
    use super::*;

    fn part(number: u32, heard: u64, got_from_1: u64) -> Part {
        let mut p = Part::new(number, 4);
        p.heard = heard;
        p.got[1] = got_from_1;
        p
    }

    #[test]
    fn a_frame_at_a_non_recipient_fails_the_run() {
        let parts = vec![part(1, 0, 0), part(2, 100, 100), part(3, 0, 0), part(4, 1, 0)];
        assert_eq!(stray_frames(&parts, &[2], 1), 1);
        assert_eq!(stray_frames(&parts, &[2, 4], 1), 0);
        // What the sender itself played does not count.
        let parts = vec![part(1, 7, 0), part(2, 100, 100)];
        assert_eq!(stray_frames(&parts, &[2], 1), 0);
    }

    #[test]
    fn every_recipient_is_measured() {
        let mut sender = part(1, 0, 0);
        sender.sent = 100;
        // Recipient 3 got nothing: the worst pair decides, not the average.
        let parts = [sender, part(2, 100, 100), part(3, 0, 0)];
        let recipients: Vec<Part> = parts.iter().filter(|p| [2, 3].contains(&p.number)).cloned().collect();
        let mut measured = vec![parts[0].clone()];
        measured.extend(recipients);
        let s = summarize(&measured, &[1]);
        assert_eq!(s.delivery_min, 0.0);
        assert_eq!(s.delivery_avg, 50.0);
    }
}
