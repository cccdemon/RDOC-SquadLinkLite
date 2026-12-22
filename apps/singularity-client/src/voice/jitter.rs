//! Per-speaker reorder buffer: voice frames arrive over UDP out of order or
//! not at all; this puts them back in order and reports gaps as lost frames.
//! Pure state machine, the caller supplies the clock.

use std::time::{Duration, Instant};

/// How long a gap may stay open before it is reported as lost.
const REORDER_WINDOW: Duration = Duration::from_millis(60);
/// Held out-of-order frames that force a gap to be released.
const MAX_HELD: usize = 3;
/// A seq further than this ahead of the expected one resyncs instead of reporting losses.
const RESYNC_DISTANCE: u64 = 50;
/// Upper bound of `Lost` entries reported for a single gap.
const MAX_LOST_PER_GAP: u64 = 3;

#[derive(Debug, PartialEq, Eq)]
pub enum Popped {
    Frame(Vec<u8>),
    Lost,
}

#[derive(Debug, Default)]
pub struct Jitter {
    next: Option<u64>,
    /// Out-of-order frames, sorted by seq, all greater than `next`.
    held: Vec<(u64, Vec<u8>)>,
    /// Arrival time of the oldest held frame (start of the gap).
    since: Option<Instant>,
    ready: Vec<Popped>,
    /// Seq `u64::MAX` was played: nothing can follow it.
    closed: bool,
}

impl Jitter {
    pub fn new() -> Self {
        Self::default()
    }

    /// A frame below the expected seq (late or repeated) is always dropped:
    /// a stream's counter never restarts (the caller opens a new `Jitter`
    /// per key).
    pub fn push(&mut self, seq: u64, opus: Vec<u8>, now: Instant) {
        if self.closed {
            return;
        }
        let Some(next) = self.next else {
            self.play(seq, opus);
            return;
        };
        if seq < next {
            return; // late or duplicate
        }
        if seq - next > RESYNC_DISTANCE {
            self.flush_held();
            let lost = (seq - next).min(MAX_LOST_PER_GAP);
            self.ready.extend((0..lost).map(|_| Popped::Lost));
            self.play(seq, opus);
            return;
        }
        if seq == next {
            self.play(seq, opus);
            self.drain_contiguous();
            if self.held.is_empty() {
                self.since = None;
            }
            return;
        }
        match self.held.binary_search_by_key(&seq, |(s, _)| *s) {
            Ok(_) => return, // duplicate of a held frame
            Err(i) => self.held.insert(i, (seq, opus)),
        }
        self.since.get_or_insert(now);
        if self.held.len() >= MAX_HELD {
            self.release_gap(now);
        }
    }

    /// Frames ready to play, in order. A gap is reported as `Lost` once it is
    /// 60 ms old (measured from when the first frame after the gap arrived)
    /// or once 3 later frames arrived.
    pub fn pop(&mut self, now: Instant) -> Vec<Popped> {
        if let Some(since) = self.since {
            if now.saturating_duration_since(since) >= REORDER_WINDOW {
                self.release_gap(now);
            }
        }
        std::mem::take(&mut self.ready)
    }

    /// Plays `seq` and expects the one after it; after `u64::MAX` the
    /// stream is closed.
    fn play(&mut self, seq: u64, opus: Vec<u8>) {
        self.ready.push(Popped::Frame(opus));
        match seq.checked_add(1) {
            Some(n) => self.next = Some(n),
            None => {
                self.closed = true;
                self.held.clear();
                self.since = None;
            }
        }
    }

    /// Plays the contiguous run of held frames starting at `next`.
    fn drain_contiguous(&mut self) {
        while let (Some(next), Some((s, _))) = (self.next, self.held.first()) {
            if *s != next || self.closed {
                break;
            }
            let (s, f) = self.held.remove(0);
            self.play(s, f);
        }
    }

    /// Gives up on the missing frames before the oldest held frame.
    fn release_gap(&mut self, now: Instant) {
        self.release_gap_inner();
        self.since = if self.held.is_empty() { None } else { Some(now) };
    }

    fn release_gap_inner(&mut self) {
        let (Some(next), Some((first, _))) = (self.next, self.held.first()) else {
            return;
        };
        let lost = (first - next).min(MAX_LOST_PER_GAP);
        self.ready.extend((0..lost).map(|_| Popped::Lost));
        self.next = Some(*first);
        self.drain_contiguous();
    }

    /// Plays all held frames in order, with bounded `Lost` markers for gaps.
    fn flush_held(&mut self) {
        while !self.held.is_empty() {
            self.release_gap_inner();
        }
        self.since = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(n: u8) -> Vec<u8> {
        vec![n]
    }
    fn fr(n: u8) -> Popped {
        Popped::Frame(vec![n])
    }

    #[test]
    fn in_order_frames_pass_straight_through() {
        let t = Instant::now();
        let mut j = Jitter::new();
        for s in 10..13u64 {
            j.push(s, f(s as u8), t);
        }
        assert_eq!(j.pop(t), vec![fr(10), fr(11), fr(12)]);
        assert!(j.pop(t).is_empty());
    }

    #[test]
    fn swapped_frames_are_reordered() {
        let t = Instant::now();
        let mut j = Jitter::new();
        j.push(0, f(0), t);
        j.push(2, f(2), t);
        j.push(1, f(1), t);
        assert_eq!(j.pop(t), vec![fr(0), fr(1), fr(2)]);
    }

    #[test]
    fn a_gap_becomes_lost_after_60_ms() {
        let t = Instant::now();
        let mut j = Jitter::new();
        j.push(0, f(0), t);
        j.push(2, f(2), t);
        assert_eq!(j.pop(t + Duration::from_millis(10)), vec![fr(0)]);
        assert_eq!(
            j.pop(t + Duration::from_millis(70)),
            vec![Popped::Lost, fr(2)]
        );
    }

    #[test]
    fn a_gap_becomes_lost_after_three_later_frames() {
        let t = Instant::now();
        let mut j = Jitter::new();
        j.push(0, f(0), t);
        j.push(2, f(2), t);
        j.push(3, f(3), t);
        assert_eq!(j.pop(t), vec![fr(0)]);
        j.push(4, f(4), t);
        assert_eq!(j.pop(t), vec![Popped::Lost, fr(2), fr(3), fr(4)]);
    }

    #[test]
    fn late_duplicates_are_ignored() {
        let t = Instant::now();
        let mut j = Jitter::new();
        j.push(0, f(0), t);
        j.push(1, f(1), t);
        j.push(0, f(0), t);
        j.push(1, f(1), t);
        j.push(3, f(3), t);
        j.push(3, f(3), t);
        assert_eq!(j.pop(t), vec![fr(0), fr(1)]);
        j.push(2, f(2), t);
        assert_eq!(j.pop(t), vec![fr(2), fr(3)]);
    }

    #[test]
    fn a_long_pause_resyncs_instead_of_reporting_thousands_lost() {
        let t = Instant::now();
        let mut j = Jitter::new();
        j.push(0, f(0), t);
        j.push(5000, f(9), t);
        j.push(5001, f(10), t);
        let out = j.pop(t);
        assert_eq!(out.iter().filter(|p| **p == Popped::Lost).count(), 3);
        assert_eq!(out[0], fr(0));
        assert_eq!(&out[out.len() - 2..], &[fr(9), fr(10)]);
    }

    #[test]
    fn a_far_backwards_frame_is_dropped_and_the_stream_continues() {
        let t = Instant::now();
        let mut j = Jitter::new();
        j.push(1000, f(1), t);
        j.push(1001, f(2), t);
        j.push(0, f(7), t);
        j.push(1, f(8), t);
        j.push(1002, f(3), t);
        assert_eq!(j.pop(t), vec![fr(1), fr(2), fr(3)]);
    }

    #[test]
    fn no_overflow_near_the_end_of_the_range() {
        let t = Instant::now();
        let later = t + Duration::from_secs(1);
        let mut j = Jitter::new();
        j.push(u64::MAX - 2, f(1), t);
        j.push(u64::MAX, f(3), t);
        j.push(u64::MAX - 1, f(2), t);
        assert_eq!(j.pop(t), vec![fr(1), fr(2), fr(3)]);
        // Nothing follows u64::MAX: neither a repeat nor a wrapped seq.
        j.push(u64::MAX, f(3), t);
        j.push(0, f(4), t);
        assert!(j.pop(later).is_empty());
        let mut k = Jitter::new();
        k.push(0, f(0), t);
        k.push(u64::MAX, f(1), t);
        assert_eq!(k.pop(t), vec![fr(0), Popped::Lost, Popped::Lost, Popped::Lost, fr(1)]);
        k.push(u64::MAX, f(1), t);
        assert!(k.pop(later).is_empty());
        // Held up to the end: the gap before u64::MAX is released in time.
        let mut h = Jitter::new();
        h.push(u64::MAX - 3, f(0), t);
        h.push(u64::MAX, f(3), t);
        assert_eq!(h.pop(t), vec![fr(0)]);
        assert_eq!(h.pop(later), vec![Popped::Lost, Popped::Lost, fr(3)]);
        h.push(u64::MAX, f(3), later);
        assert!(h.pop(later).is_empty());
    }
}
