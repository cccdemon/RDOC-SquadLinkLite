//! The load tool's payload and statistics: pure, no IO.

use std::collections::{HashMap, HashSet};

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

/// What one participant saw. Only frames SENT inside the window count,
/// on both sides.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Part {
    /// This participant's number (1-based).
    pub number: u32,
    /// Frames this participant sent inside the window.
    pub sent: u64,
    /// Distinct frames received inside the window, by sender number.
    pub got: HashMap<u32, u64>,
    /// `(sender, seq)` of every frame counted in `got`.
    seen: HashSet<(u32, u32)>,
    /// Latency of every frame counted in `got`, µs.
    pub lat_us: Vec<u64>,
    /// Window frames received again after they were counted.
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
    /// On UDP when the run ended.
    pub udp: bool,
    /// The run reached its end with the voice session still live.
    pub finished: bool,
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
    /// frame is credited only if `speaker` is the user id `ids` gives for
    /// the payload's sender number, and only once per `(sender, seq)`.
    /// Returns true if it was counted.
    pub fn on_played(&mut self, w: &Window, ids: &HashMap<u32, String>, speaker: &str, opus: &[u8], recv_us: u64) -> bool {
        if opus.is_empty() {
            self.lost_markers += 1;
            return false;
        }
        let Some((sender, seq, sent_us)) = parse_frame(opus) else { return false };
        if sender == self.number {
            return false;
        }
        if ids.get(&sender).map(String::as_str) != Some(speaker) {
            self.misattributed += 1;
            return false;
        }
        if !w.contains(sent_us) {
            return false;
        }
        if !self.seen.insert((sender, seq)) {
            self.duplicates += 1;
            return false;
        }
        *self.got.entry(sender).or_default() += 1;
        self.lat_us.push(recv_us.saturating_sub(sent_us));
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
    pub sent: u64,
    /// Distinct frames counted.
    pub received: u64,
    pub duplicates: u64,
    pub misattributed: u64,
    pub lost_markers: u64,
    pub fallbacks: u64,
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
    let sum = |f: fn(&Part) -> u64| parts.iter().map(f).sum::<u64>();
    Summary {
        delivery_min: pairs.iter().copied().fold(None, |m: Option<f64>, d| Some(m.map_or(d, |m| m.min(d)))).unwrap_or(0.0),
        delivery_avg: if pairs.is_empty() { 0.0 } else { pairs.iter().sum::<f64>() / pairs.len() as f64 },
        latency_p50_ms: ms(percentile(&lat, 50.0)),
        latency_p99_ms: ms(percentile(&lat, 99.0)),
        sent: sum(|p| p.sent),
        received: lat.len() as u64,
        duplicates: sum(|p| p.duplicates),
        misattributed: sum(|p| p.misattributed),
        lost_markers: sum(|p| p.lost_markers),
        fallbacks: sum(|p| p.fallbacks),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(n: u32) -> HashMap<u32, String> {
        (1..=n).map(|i| (i, format!("u{i}"))).collect()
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
        let ids = ids(3);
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
                r2.on_played(&w, &ids, "u1", &f(i as u32, *t, &mut rng), t + 15_000);
            }
        }
        // Receiver 3 gets both counted frames and a loss marker.
        let mut r3 = Part::new(3);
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
    fn duplicates_cannot_mask_a_loss() {
        let w = Window { from_us: 0, to_us: 1_000 };
        let ids = ids(2);
        let mut s = Part::new(1);
        s.on_sent(&w, 1);
        s.on_sent(&w, 2);
        let mut r = Part::new(2);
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
        let mut s = Part::new(1);
        s.on_sent(&w, 1);
        let mut r = Part::new(2);
        let mut rng = 5;
        // Sender 1's payload reported as spoken by user 3, or by an unknown id.
        assert!(!r.on_played(&w, &ids, "u3", &frame(1, 0, 1, &mut rng), 5));
        assert!(!r.on_played(&w, &ids, "stranger", &frame(1, 0, 1, &mut rng), 5));
        // A sender number nobody has.
        assert!(!r.on_played(&w, &ids, "u1", &frame(9, 0, 1, &mut rng), 5));
        let sum = summarize(&[s, r], &[1]);
        assert_eq!(sum.misattributed, 3);
        assert_eq!(sum.delivery_min, 0.0);
        assert_eq!(sum.received, 0);
    }

    #[test]
    fn only_a_udp_to_websocket_switch_while_measuring_is_a_fallback() {
        let mut p = Part::new(1);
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
        let mut q = Part::new(2);
        q.on_transport(false, true);
        assert_eq!(q.fallbacks, 0);
        assert_eq!(summarize(&[p, q], &[1]).fallbacks, 1);
    }

    #[test]
    fn mode_is_mixed_unless_everybody_agrees() {
        let with = |e2e: Option<bool>| Part { e2e, ..Part::new(1) };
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
