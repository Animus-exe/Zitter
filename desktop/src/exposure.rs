use std::time::{Duration, Instant};

// A covered window may stop receiving frames or updating the backing page.
// Count only visible time for the foreground read. Navigation has an
// additional hard limit. A deferred read of an already mounted post has
// no outstanding request or authority to navigate.
pub(super) struct Exposure {
    expires: Option<Instant>,
    paused: Option<Instant>,
}

impl Exposure {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            expires: Some(now + Duration::from_secs(120)),
            paused: None,
        }
    }

    pub(super) fn mounted_post() -> Self {
        Self {
            expires: None,
            paused: None,
        }
    }

    pub(super) fn paused(&self) -> bool {
        self.paused.is_some()
    }

    pub(super) fn expired(&self, now: Instant) -> bool {
        self.expires.is_some_and(|expires| now >= expires)
    }

    pub(super) fn defer(&mut self, now: Instant, visible: bool, deadline: &mut Instant) -> bool {
        if !visible {
            self.paused.get_or_insert(now);
            return true;
        }
        if let Some(since) = self.paused.take() {
            *deadline += now.saturating_duration_since(since);
            if let Some(expires) = self.expires {
                *deadline = (*deadline).min(expires);
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covered_time_is_excluded_once_and_bounded_by_two_minutes() {
        let now = Instant::now();
        let at = |s| now + Duration::from_secs(s);
        let mut exposure = Exposure::new(now);
        let mut deadline = at(15);
        assert!(!exposure.defer(at(1), true, &mut deadline));
        assert!(exposure.defer(at(2), false, &mut deadline));
        assert!(exposure.defer(at(26), false, &mut deadline));
        assert!(!exposure.defer(at(30), true, &mut deadline));
        assert!(!exposure.defer(at(31), true, &mut deadline));
        assert_eq!(deadline, at(43));
        assert!(exposure.defer(at(32), false, &mut deadline));
        assert!(!exposure.defer(at(118), true, &mut deadline));
        assert_eq!(deadline, at(120));
        assert!(!exposure.expired(at(119)) && exposure.expired(at(120)));
    }
}
