//! One user request for more replies in an already mounted conversation.
//! The caller checks foreground, route and account before each operation.
//! Dropping this state cancels the request. Nothing schedules another one.
use std::time::{Duration, Instant};

// Give an unfinished first view time to settle before moving it. The
// post-scroll budget is independent, but shares the original deadline.
const BEFORE: &[u64] = &[400, 850];
const MOVED: &[u64] = &[480, 750, 1_100, 1_650];
const EDGE: &[u64] = &[450, 1_050];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sample {
    /// A verified, not-yet-loaded reply takes precedence over a spinner.
    /// Only a confirmed boundary without a spinner can set ended.
    Fresh {
        ended: bool,
    },
    /// A settled, nonempty view containing only known posts.
    Duplicate,
    /// The same verified rows are still present alongside a spinner.
    Pending,
    /// A verified view temporarily has no usable rows.
    Empty,
    /// An explicit thread boundary, never just a stationary viewport.
    End,
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Append {
        ended: bool,
    },
    Scroll,
    ReadAt(Instant),
    End,
    /// Stop. Offer a new manual check, never retry automatically.
    Retry,
}

#[derive(Debug, PartialEq, Eq)]
enum Phase {
    Probe,
    AwaitScroll,
    AfterScroll,
    Done,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Continuation {
    phase: Phase,
    deadline: Instant,
    due: Instant,
    delays_ms: &'static [u64],
}

impl Continuation {
    /// Start with one immediate read. A previous page may have arrived
    /// since the last gesture, in which case no scroll is needed.
    pub(super) fn new(now: Instant) -> Self {
        Self {
            phase: Phase::Probe,
            deadline: now + Duration::from_secs(6),
            due: now,
            delays_ms: BEFORE,
        }
    }

    pub(super) fn deadline(&self) -> Instant {
        self.deadline
    }

    pub(super) fn observe(&mut self, now: Instant, sample: Sample) -> Step {
        if now >= self.deadline || !matches!(self.phase, Phase::Probe | Phase::AfterScroll) {
            return self.stop(Step::Retry);
        }
        match sample {
            Sample::Invalid => self.stop(Step::Retry),
            _ if now < self.due => Step::ReadAt(self.due),
            Sample::Fresh { ended } => self.stop(Step::Append { ended }),
            Sample::End => self.stop(Step::End),
            // Some reply lists leave a spinner in place until scrolled.
            // A user gesture can move a verified list once after the two
            // local probes. An empty or invalid sample never qualifies.
            Sample::Duplicate | Sample::Pending
                if self.phase == Phase::Probe
                    && (sample == Sample::Duplicate || self.delays_ms.is_empty()) =>
            {
                // Don't move a list if there isn't even time to read it.
                if now + Duration::from_millis(MOVED[0]) >= self.deadline {
                    return self.stop(Step::Retry);
                }
                self.phase = Phase::AwaitScroll;
                Step::Scroll
            }
            Sample::Duplicate | Sample::Pending | Sample::Empty => self.resample(now),
        }
    }

    /// A verified viewport edge can precede delayed results. A failed
    /// scroll evaluation is invalid, not evidence of a viewport edge.
    pub(super) fn scrolled(&mut self, now: Instant, moved: bool) -> Step {
        if self.phase != Phase::AwaitScroll || now >= self.deadline {
            return self.stop(Step::Retry);
        }
        self.phase = Phase::AfterScroll;
        self.delays_ms = if moved { MOVED } else { EDGE };
        self.resample(now)
    }

    fn resample(&mut self, now: Instant) -> Step {
        let Some((&delay, remaining)) = self.delays_ms.split_first() else {
            return self.stop(Step::Retry);
        };
        self.delays_ms = remaining;
        self.due = now + Duration::from_millis(delay);
        if self.due >= self.deadline {
            return self.stop(Step::Retry);
        }
        Step::ReadAt(self.due)
    }

    fn stop(&mut self, step: Step) -> Step {
        self.phase = Phase::Done;
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scheduled(step: Step) -> Instant {
        let Step::ReadAt(due) = step else {
            panic!("Expected a local sample, got {step:?}");
        };
        due
    }

    #[test]
    fn initial_read_can_finish_without_scrolling() {
        let now = Instant::now();
        for (sample, expected) in [
            (
                Sample::Fresh { ended: false },
                Step::Append { ended: false },
            ),
            (Sample::Fresh { ended: true }, Step::Append { ended: true }),
            (Sample::End, Step::End),
            (Sample::Invalid, Step::Retry),
        ] {
            let mut job = Continuation::new(now);
            assert_eq!(job.observe(now, sample), expected);
            assert_eq!(job.observe(now, Sample::Duplicate), Step::Retry);
            assert_eq!(job.scrolled(now, true), Step::Retry);
        }
    }

    #[test]
    fn stalled_known_rows_can_move_once_but_an_empty_list_cannot() {
        for sample in [Sample::Pending, Sample::Empty, Sample::Invalid] {
            let mut now = Instant::now();
            let mut job = Continuation::new(now);
            for _ in 0..2 {
                let due = scheduled(job.observe(now, Sample::Pending));
                assert!(due > now);
                // An early stale result cannot advance the schedule.
                assert_eq!(job.observe(now, Sample::Duplicate), Step::ReadAt(due));
                now = due;
            }
            if sample == Sample::Pending {
                assert_eq!(job.observe(now, sample), Step::Scroll);
                let due = scheduled(job.scrolled(now, false));
                let last = scheduled(job.observe(due, sample));
                assert_eq!(job.observe(last, sample), Step::Retry);
            } else {
                assert_eq!(job.observe(now, sample), Step::Retry);
            }
            assert_eq!(job.observe(now, Sample::Duplicate), Step::Retry);
        }
    }

    #[test]
    fn a_late_first_page_replaces_the_spinner_without_a_scroll() {
        let mut now = Instant::now();
        let mut job = Continuation::new(now);
        for _ in 0..2 {
            now = scheduled(job.observe(now, Sample::Pending));
        }
        assert_eq!(
            job.observe(now, Sample::Fresh { ended: false }),
            Step::Append { ended: false }
        );
    }

    #[test]
    fn one_gesture_has_one_scroll_and_a_fixed_read_budget() {
        for (moved, reads) in [(true, 4), (false, 2)] {
            let mut now = Instant::now();
            let mut job = Continuation::new(now);
            now = scheduled(job.observe(now, Sample::Pending));
            now = scheduled(job.observe(now, Sample::Empty));
            assert_eq!(job.observe(now, Sample::Duplicate), Step::Scroll);
            let mut next = job.scrolled(now, moved);
            for _ in 0..reads {
                let due = scheduled(next);
                assert!(due > now && due < job.deadline());
                now = due;
                next = job.observe(now, Sample::Duplicate);
            }
            assert_eq!(next, Step::Retry);
            assert_eq!(job.observe(now, Sample::Pending), Step::Retry);
            assert_eq!(job.observe(now, Sample::Fresh { ended: true }), Step::Retry);
            // A new user action always checks the existing viewport first.
            let mut retry = Continuation::new(now);
            assert_eq!(
                retry.observe(now, Sample::Fresh { ended: false }),
                Step::Append { ended: false }
            );
        }
    }

    #[test]
    fn a_late_reply_or_confirmed_boundary_can_follow_a_stationary_viewport() {
        for moved in [true, false] {
            for (sample, expected) in [
                (
                    Sample::Fresh { ended: false },
                    Step::Append { ended: false },
                ),
                (Sample::Fresh { ended: true }, Step::Append { ended: true }),
                (Sample::End, Step::End),
                (Sample::Invalid, Step::Retry),
            ] {
                let now = Instant::now();
                let mut job = Continuation::new(now);
                assert_eq!(job.observe(now, Sample::Duplicate), Step::Scroll);
                let first = scheduled(job.scrolled(now, moved));
                let second = scheduled(job.observe(first, Sample::Pending));
                assert_eq!(job.observe(second, sample), expected);
            }
        }
    }

    #[test]
    fn late_or_out_of_order_callbacks_cannot_restart_or_extend_the_request() {
        let now = Instant::now();
        let mut job = Continuation::new(now);
        let deadline = job.deadline();
        assert_eq!(
            job.observe(deadline - Duration::from_millis(100), Sample::Duplicate),
            Step::Retry
        );
        let mut job = Continuation::new(now);
        assert_eq!(job.observe(now, Sample::Duplicate), Step::Scroll);
        assert_eq!(
            job.scrolled(deadline - Duration::from_millis(100), true),
            Step::Retry
        );
        let mut job = Continuation::new(now);
        assert_eq!(job.observe(now, Sample::Duplicate), Step::Scroll);
        let due = scheduled(job.scrolled(now, true));
        assert_eq!(
            job.observe(deadline, Sample::Fresh { ended: true }),
            Step::Retry
        );
        assert_eq!(job.observe(due, Sample::Duplicate), Step::Retry);
        let mut job = Continuation::new(now);
        assert_eq!(job.scrolled(now, true), Step::Retry);
        assert_eq!(job.observe(now, Sample::Duplicate), Step::Retry);
    }
}
