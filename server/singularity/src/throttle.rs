//! Per-IP failure counter for the guessable secrets (invite, server password,
//! owner code). A fixed window per IP: the first failure opens it, and once
//! `max_failures` have been counted inside it the IP is blocked until it ends.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const IP_MAX_FAILURES: u32 = 10;
pub const IP_WINDOW: Duration = Duration::from_secs(600);
/// Failures one connection may make; the last one closes it.
pub const CONN_MAX_FAILURES: u32 = 3;

/// Entries above this count trigger a sweep of expired windows on `fail`.
const SWEEP_ABOVE: usize = 4096;

pub struct Throttle {
    max_failures: u32,
    window: Duration,
    /// ip -> (window start, failures in it)
    ips: Mutex<HashMap<String, (Instant, u32)>>,
}

impl Throttle {
    pub fn new(max_failures: u32, window: Duration) -> Self {
        Throttle { max_failures, window, ips: Mutex::new(HashMap::new()) }
    }

    fn live(&self, start: Instant, now: Instant) -> bool {
        now.saturating_duration_since(start) < self.window
    }

    pub fn blocked(&self, ip: &str, now: Instant) -> bool {
        let ips = self.ips.lock().unwrap();
        ips.get(ip).is_some_and(|&(start, n)| self.live(start, now) && n >= self.max_failures)
    }

    pub fn fail(&self, ip: &str, now: Instant) {
        let mut ips = self.ips.lock().unwrap();
        if ips.len() > SWEEP_ABOVE {
            ips.retain(|_, (start, _)| now.saturating_duration_since(*start) < self.window);
        }
        let e = ips.entry(ip.to_string()).or_insert((now, 0));
        if !self.live(e.0, now) {
            *e = (now, 0);
        }
        e.1 = e.1.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocked_after_max_failures_within_the_window() {
        let t = Throttle::new(3, Duration::from_secs(60));
        let now = Instant::now();
        assert!(!t.blocked("1.2.3.4", now));
        t.fail("1.2.3.4", now);
        t.fail("1.2.3.4", now + Duration::from_secs(1));
        assert!(!t.blocked("1.2.3.4", now + Duration::from_secs(2)));
        t.fail("1.2.3.4", now + Duration::from_secs(2));
        assert!(t.blocked("1.2.3.4", now + Duration::from_secs(3)));
    }

    #[test]
    fn unblocked_once_the_window_has_passed() {
        let t = Throttle::new(2, Duration::from_secs(60));
        let now = Instant::now();
        t.fail("ip", now);
        t.fail("ip", now);
        assert!(t.blocked("ip", now + Duration::from_secs(59)));
        assert!(!t.blocked("ip", now + Duration::from_secs(60)));
        // A failure after the window starts a new one at count 1.
        t.fail("ip", now + Duration::from_secs(61));
        assert!(!t.blocked("ip", now + Duration::from_secs(62)));
    }

    #[test]
    fn ips_are_independent() {
        let t = Throttle::new(1, Duration::from_secs(60));
        let now = Instant::now();
        t.fail("a", now);
        assert!(t.blocked("a", now));
        assert!(!t.blocked("b", now));
    }

    #[test]
    fn production_limits() {
        assert_eq!(IP_MAX_FAILURES, 10);
        assert_eq!(IP_WINDOW, Duration::from_secs(600));
        assert_eq!(CONN_MAX_FAILURES, 3);
    }
}
