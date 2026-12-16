//! A single budget for app-initiated top-level X page loads in a session.
//! Numeric counters and monotonic timestamps only. Never retain destinations.
//! WebKit manages the page's own subrequests. This is not an HTTP request count.
use chrono::{DateTime, Utc};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const WINDOW: Duration = Duration::from_secs(60);
const BURST: Duration = Duration::from_secs(5);
const MAX_PER_MINUTE: usize = 30;
const MAX_BURST: usize = 6;

#[derive(Default)]
pub(super) struct Budget {
    starts: VecDeque<Instant>,
    paused: Option<Instant>,
    failures: u8,
    pub(super) total: u64,
}

impl Budget {
    pub(super) fn available(&self, now: Instant) -> bool {
        self.paused.is_none_or(|deadline| now >= deadline)
    }

    pub(super) fn reserve(&mut self, now: Instant) -> Result<(), String> {
        if let Some(until) = self.paused.filter(|t| *t > now) {
            return Err(wait_message(until - now));
        }
        while self
            .starts
            .front()
            .is_some_and(|t| now.duration_since(*t) >= WINDOW)
        {
            self.starts.pop_front();
        }
        for (limit, period) in [(MAX_PER_MINUTE, WINDOW), (MAX_BURST, BURST)] {
            if self.starts.len() >= limit {
                let oldest = self.starts[self.starts.len() - limit];
                let elapsed = now.duration_since(oldest);
                if elapsed < period {
                    return Err(wait_message(period - elapsed));
                }
            }
        }
        self.starts.push_back(now);
        self.total = self.total.saturating_add(1);
        Ok(())
    }

    // Only a top-level X HTTP response can set a server cooldown.
    pub(super) fn observe(&mut self, code: isize, retry: Option<&str>, now: Instant) {
        let base = match code {
            429 => 60,
            502..=504 => 15,
            200..=299 if self.available(now) => {
                self.failures = 0;
                return;
            }
            _ => return,
        };
        let floor = Duration::from_secs((base << self.failures.min(6)).min(900));
        self.failures = self.failures.saturating_add(1);
        let wait = retry.and_then(retry_delay).unwrap_or_default().max(floor);
        let until = now
            .checked_add(wait)
            .unwrap_or_else(|| now + Duration::from_secs(86_400));
        self.paused = Some(self.paused.map_or(until, |old| old.max(until)));
    }
}

fn retry_delay(value: &str) -> Option<Duration> {
    let s = value.trim();
    if let Ok(delta) = s.parse::<u64>() {
        return Some(Duration::from_secs(delta));
    }
    let deadline = DateTime::parse_from_rfc2822(s).ok()?;
    (deadline.with_timezone(&Utc) - Utc::now()).to_std().ok()
}

fn wait_message(wait: Duration) -> String {
    format!(
        "X page loads are paused. Try again in {} seconds.",
        wait.as_secs().saturating_add(1)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bursts_are_bounded_and_never_deferred_for_replay() {
        let now = Instant::now();
        let mut b = Budget::default();
        for second in 0..60 {
            for _ in 0..100 {
                let _ = b.reserve(now + Duration::from_secs(second));
            }
            if second < 5 {
                assert_eq!(b.total, 6);
            }
        }
        assert_eq!(b.total, 30);
        assert_eq!(b.starts.len(), 30);
        b.reserve(now + WINDOW).unwrap();
        assert_eq!(b.total, 31);
        assert_eq!(b.starts.len(), 25);
    }
    #[test]
    fn later_success_does_not_cancel_a_concurrent_backoff() {
        let mut b = Budget::default();
        let now = Instant::now();
        b.observe(429, Some("180"), now);
        b.observe(200, None, now + Duration::from_secs(5));
        b.observe(503, Some("0"), now + Duration::from_secs(10));
        assert!(b.reserve(now + Duration::from_secs(179)).is_err());
        b.reserve(now + Duration::from_secs(180)).unwrap();
        b.observe(429, Some("invalid"), now + Duration::from_secs(180));
        assert!(!b.available(now + Duration::from_secs(419)));
        assert!(b.available(now + Duration::from_secs(420)));
        assert!(retry_delay("Fri, 01 Jan 2100 00:00:00 GMT").is_some());
    }
}
