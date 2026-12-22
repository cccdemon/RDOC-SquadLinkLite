//! The load tool's payload and statistics: pure, no IO.

use std::collections::HashMap;

/// Marks a load-tool frame (inside the opaque Opus payload).
pub const MAGIC: [u8; 4] = *b"SGLD";
/// The size of one fake Opus frame: about a 32 kbit/s 20 ms frame.
pub const FRAME_BYTES: usize = 80;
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
}

/// What one participant saw. Only frames SENT inside the window count,
/// on both sides.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Part {
    /// This participant's number (1-based).
    pub number: u32,
    /// Frames this participant sent inside the window.
    pub sent: u64,
    /// Frames received inside the window, by sender number.
    pub got: HashMap<u32, u64>,
    /// Latency of every frame counted in `got`, µs.
    pub lat_us: Vec<u64>,
    /// Lost-frame markers the driver played (all of them, window or not).
    pub lost_markers: u64,
    /// On UDP when the run ended.
    pub udp: bool,
    /// The channel mode this participant's session saw last.
    pub e2e: Option<bool>,
}

impl Part {
    pub fn new(number: u32) -> Part {
        Part { number, ..Part::default() }
    }

    /// This participant sent a frame stamped `sent_us`.
    pub fn on_sent(&mut self, w: &Window, sent_us: u64) {
        if w.contains(sent_us) {
            self.sent += 1;
        }
    }

    /// A played frame arrived at `recv_us`. An empty one is a loss marker;
    /// foreign or own frames are ignored. Returns true if it was counted.
    pub fn on_played(&mut self, w: &Window, opus: &[u8], recv_us: u64) -> bool {
        if opus.is_empty() {
            self.lost_markers += 1;
            return false;
        }
        let Some((sender, _seq, sent_us)) = parse_frame(opus) else { return false };
        if sender == self.number || !w.contains(sent_us) {
            return false;
        }
        *self.got.entry(sender).or_default() += 1;
        self.lat_us.push(recv_us.saturating_sub(sent_us));
        true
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
    pub sent: u64,
    pub received: u64,
    pub lost_markers: u64,
}

/// Nearest-rank percentile of sorted values; 0 for none.
pub fn percentile(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

/// Delivery per (receiver, sender) pair, for every participant as a
/// receiver and each of `senders` other than itself. A sender that sent
/// nothing inside the window delivers 0 %: an empty window is a failure,
/// not a pass.
pub fn summarize(parts: &[Part], senders: &[u32]) -> Summary {
    let sent_by: HashMap<u32, u64> = parts.iter().map(|p| (p.number, p.sent)).collect();
    let mut pairs = Vec::new();
    for r in parts {
        for &s in senders.iter().filter(|&&s| s != r.number) {
            let sent = sent_by.get(&s).copied().unwrap_or(0);
            let got = r.got.get(&s).copied().unwrap_or(0).min(sent);
            pairs.push(if sent == 0 { 0.0 } else { 100.0 * got as f64 / sent as f64 });
        }
    }
    let mut lat: Vec<u64> = parts.iter().flat_map(|p| p.lat_us.iter().copied()).collect();
    lat.sort_unstable();
    let ms = |us: u64| us as f64 / 1000.0;
    Summary {
        delivery_min: pairs.iter().copied().fold(None, |m: Option<f64>, d| Some(m.map_or(d, |m| m.min(d)))).unwrap_or(0.0),
        delivery_avg: if pairs.is_empty() { 0.0 } else { pairs.iter().sum::<f64>() / pairs.len() as f64 },
        latency_p50_ms: ms(percentile(&lat, 50.0)),
        latency_p99_ms: ms(percentile(&lat, 99.0)),
        sent: parts.iter().map(|p| p.sent).sum(),
        received: lat.len() as u64,
        lost_markers: parts.iter().map(|p| p.lost_markers).sum(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let v: Vec<u64> = (1..=100).collect();
        assert_eq!(percentile(&v, 50.0), 50);
        assert_eq!(percentile(&v, 99.0), 99);
        assert_eq!(percentile(&v, 100.0), 100);
        assert_eq!(percentile(&v, 0.0), 1);
        assert_eq!(percentile(&[5, 9, 11], 50.0), 9);
        assert_eq!(percentile(&[5, 9, 11], 99.0), 11);
        assert_eq!(percentile(&[17], 99.0), 17);
        assert_eq!(percentile(&[], 50.0), 0);
    }

    #[test]
    fn delivery_ignores_warmup_and_tail() {
        let w = Window { from_us: 1_000_000, to_us: 2_000_000 };
        let mut rng = 1;
        let mut s = Part::new(1);
        // Warm-up, two inside, tail.
        let stamps = [500_000, 1_000_000, 1_500_000, 2_000_000, 2_500_000];
        for t in stamps {
            s.on_sent(&w, t);
        }
        assert_eq!(s.sent, 2);
        let f = |seq: u32, t: u64, rng: &mut u64| frame(1, seq, t, rng);
        // Receiver 2 misses one of the two counted frames but gets every
        // warm-up and tail frame: those must not lift it.
        let mut r2 = Part::new(2);
        for (i, t) in stamps.iter().enumerate() {
            if *t != 1_000_000 {
                r2.on_played(&w, &f(i as u32, *t, &mut rng), t + 15_000);
            }
        }
        // Receiver 3 gets both counted frames and a loss marker.
        let mut r3 = Part::new(3);
        assert!(r3.on_played(&w, &f(1, 1_000_000, &mut rng), 1_030_000));
        assert!(r3.on_played(&w, &f(2, 1_500_000, &mut rng), 1_520_000));
        assert!(!r3.on_played(&w, &[], 1_600_000));
        // Its own frames echoed back would not count either.
        let mut r1 = s.clone();
        assert!(!r1.on_played(&w, &f(9, 1_500_000, &mut rng), 1_510_000));
        let sum = summarize(&[r1, r2, r3], &[1]);
        assert_eq!(sum.delivery_min, 50.0);
        assert_eq!(sum.delivery_avg, 75.0);
        assert_eq!(sum.sent, 2);
        assert_eq!(sum.received, 3);
        assert_eq!(sum.lost_markers, 1);
        // Latencies 15, 30, 20 ms.
        assert_eq!(sum.latency_p50_ms, 20.0);
        assert_eq!(sum.latency_p99_ms, 30.0);
    }

    #[test]
    fn a_sender_that_sent_nothing_in_the_window_is_a_failure() {
        let parts = [Part::new(1), Part::new(2)];
        let sum = summarize(&parts, &[1, 2]);
        assert_eq!(sum.delivery_min, 0.0);
        assert_eq!(sum.delivery_avg, 0.0);
        assert_eq!(sum.received, 0);
    }

    #[test]
    fn more_frames_than_sent_never_exceed_full_delivery() {
        let w = Window { from_us: 0, to_us: 10 };
        let mut s = Part::new(1);
        s.on_sent(&w, 1);
        let mut r = Part::new(2);
        let mut rng = 3;
        for _ in 0..3 {
            r.on_played(&w, &frame(1, 0, 1, &mut rng), 2);
        }
        assert_eq!(summarize(&[s, r], &[1]).delivery_min, 100.0);
    }
}
