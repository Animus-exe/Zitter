//! One bounded read of the authenticated Home timeline. A signal check
//! never navigates. Only an explicit foreground command can reveal a batch.
use super::*;
use webkit::Surface;

pub(super) enum Step {
    Select(Tab, String),
    AwaitTab(Tab),
    Probe(Tab, String),
    ProbeButton(Tab, String),
    Idle,
    RevealSent,
    AwaitPosts(Option<webkit::HomeBatchFrame>),
    Read,
}
pub(super) enum Observed {
    Posts(Box<PageSnapshot>),
    Signal(Tab, usize),
    Skipped,
}

impl Step {
    // A new source is only useful before the initial click. Ignore
    // transitional reads and never replace an already fresh document.
    fn needs_home(
        &self,
        previous: &mut bool,
        raw: &str,
        already_fresh: bool,
        visible: bool,
    ) -> bool {
        let missing =
            matches!(self, Self::Select(..)) && !already_fresh && visible && raw == "unmounted";
        std::mem::replace(previous, missing) && missing
    }

    fn timeout(&self) -> String {
        match self {
            Self::Select(tab, _) | Self::AwaitTab(tab) => format!(
                "X didn’t confirm {}. Your previous timeline is still here.",
                tab.title()
            ),
            Self::RevealSent | Self::AwaitPosts(_) => {
                "X hasn’t shown new posts yet. Refresh Home to check again.".into()
            }
            _ => "X Home took too long. Check your connection and refresh again.".into(),
        }
    }

    // An idle probe can fall through to at most one snapshot. Manual
    // requests may wait for hydration within the existing deadline.
    fn observe(
        &mut self,
        raw: &str,
        posts: &[Post],
        owner: &Author,
    ) -> Result<Option<Observed>, String> {
        match self {
            Self::Probe(tab, _) | Self::ProbeButton(tab, _) => {
                if let Some(count) = zitter_api::home::available(raw) {
                    return Ok(Some(Observed::Signal(*tab, count)));
                }
                // Below the first page, unseen rows can be older. Only a
                // verified X button can advertise an update in that case.
                if raw == "unchanged" || matches!(self, Self::ProbeButton(..)) {
                    return Ok(Some(Observed::Skipped));
                }
                *self = Self::Idle;
            }
            Self::Select(tab, _) => match raw {
                // Discard the executable command as soon as X confirms
                // that it ran or the intended tab was already selected.
                "selected" | "changed" => *self = Self::AwaitTab(*tab),
                "waiting" | "unmounted" | "account" => (),
                _ => return Err("Couldn’t verify the Home tabs. Your feed is unchanged.".into()),
            },
            Self::RevealSent => {
                if raw != "revealed" {
                    return Err("The new-posts button changed. Refresh Home to check again.".into());
                }
                *self = Self::AwaitPosts(None);
            }
            Self::AwaitTab(_) | Self::AwaitPosts(_) | Self::Idle | Self::Read => {
                if let Ok(snapshot) = zitter_api::account::parse_snapshot(raw)
                    && snapshot.path == "/home"
                {
                    // Do not mistake old rows beneath a remounting header
                    // for the new selection. Never defer an owner mismatch.
                    let matches = match self {
                        Self::AwaitTab(tab) => {
                            snapshot.home_tab.as_deref().and_then(Tab::from_label) == Some(*tab)
                        }
                        Self::AwaitPosts(_) => new_prefix(&snapshot.posts, posts) > 0,
                        _ => true,
                    };
                    if !same_owner(owner, &snapshot.account)
                        || matches && !snapshot.posts.is_empty()
                    {
                        return Ok(Some(Observed::Posts(Box::new(snapshot))));
                    }
                }
                if matches!(self, Self::Idle) {
                    return Ok(Some(Observed::Skipped));
                }
            }
        }
        Ok(None)
    }
}

pub(super) struct Check {
    pub(super) fresh: Option<Surface>,
    deadline: Instant,
    sample_at: Instant,
    reading: Option<ResultRx<String>>,
    step: Step,
    interrupted: bool,
    missing_header: bool,
}

impl Check {
    pub(super) fn revealed(&self) -> bool {
        matches!(self.step, Step::AwaitPosts(_))
    }

    fn load_home(parent: &eframe::Frame, source: &Surface) -> Result<Surface, String> {
        let web = source.companion(parent)?;
        web.stage();
        web.load(actions::HOME)?;
        Ok(web)
    }

    pub(super) fn start(
        parent: &eframe::Frame,
        source: &Surface,
        step: Step,
        load: bool,
    ) -> Result<Self, String> {
        let fresh = load.then(|| Self::load_home(parent, source)).transpose()?;
        let now = Instant::now();
        Ok(Self {
            fresh,
            step,
            deadline: now + Duration::from_secs(18),
            sample_at: now + Duration::from_millis(if load { 650 } else { 0 }),
            reading: None,
            interrupted: false,
            missing_header: false,
        })
    }

    pub(super) fn published(web: Surface) -> Self {
        let now = Instant::now();
        Self {
            fresh: Some(web),
            deadline: now + Duration::from_secs(8),
            sample_at: now + Duration::from_millis(400),
            reading: None,
            step: Step::Read,
            interrupted: false,
            missing_header: false,
        }
    }

    // Submit exactly once from the gesture handler. No polling path
    // retains, creates, or replays a reveal script.
    pub(super) fn reveal(web: &Surface, script: &str, ctx: &Context) -> Self {
        let now = Instant::now();
        Self {
            fresh: None,
            deadline: now + Duration::from_secs(9),
            sample_at: now,
            reading: Some(manual::observe(web, script, ctx)),
            step: Step::RevealSent,
            interrupted: false,
            missing_header: false,
        }
    }

    // Once the mounted tab may have changed, reconcile it on return.
    // Only a read may resume. An undelivered command must be discarded.
    pub(super) fn pause(&mut self) -> bool {
        if let Step::AwaitPosts(batch) = &mut self.step {
            *batch = None;
        }
        if let Step::Select(tab, _) = &self.step {
            if self.reading.is_none() {
                return false;
            }
            // An in-flight command might already have selected the tab.
            // Never act on its delayed callback after the window returns.
            self.step = Step::AwaitTab(*tab);
            self.reading = None;
        }
        self.interrupted = true;
        true
    }

    pub(super) fn poll(
        &mut self,
        ctx: &Context,
        frame: &eframe::Frame,
        current: Option<&Surface>,
        posts: &[Post],
        owner: &Author,
    ) -> Result<Option<Observed>, String> {
        let web = self
            .fresh
            .as_ref()
            .or(current)
            .ok_or("Home changed while updating.")?;
        let now = Instant::now();
        if self.interrupted {
            self.interrupted = false;
            self.deadline = now + Duration::from_secs(6);
            if !matches!(self.step, Step::RevealSent) {
                self.reading = None;
            }
        }
        if now >= self.deadline {
            return Err(self.step.timeout());
        }
        let home = !web.loading() && web.path().as_deref() == Some("/home");
        if let Some(rx) = &self.reading {
            let raw = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(self.deadline - now);
                    return Ok(None);
                }
                Ok(Ok(value)) if home => value,
                _ => {
                    return Err(
                        "The Home timeline changed while loading. Refresh to continue.".into(),
                    );
                }
            };
            self.reading = None;
            self.sample_at = now
                + Duration::from_millis(match self.step {
                    Step::Probe(..) => 0,
                    _ => 650,
                });
            // Allow one paint interval for a late header. On a second
            // confirmed absence, keep the original deadline and feed while
            // replacing the source once. Never reload on an idle check.
            if self.step.needs_home(
                &mut self.missing_header,
                &raw,
                self.fresh.is_some(),
                matches!(self.step, Step::Select(..)) && web.window_visible(),
            ) {
                self.fresh = Some(Self::load_home(frame, web)?);
                ctx.request_repaint_after(self.sample_at.saturating_duration_since(now));
                return Ok(None);
            }
            if let Some(outcome) = self.step.observe(&raw, posts, owner)? {
                return Ok(Some(outcome));
            }
        }
        // Only a confirmed, one-shot Show posts activation reaches this
        // state. Let the virtualized list paint before accepting a batch.
        // Dropping the step restores the compact frame on every exit.
        if home
            && let Step::AwaitPosts(batch @ None) = &mut self.step
            && let Some(frame) = web.expand_home_batch()
        {
            *batch = Some(frame);
            self.sample_at = now + Duration::from_millis(650);
        }
        if home && self.sample_at <= now {
            let script = match &self.step {
                Step::Select(_, script) | Step::Probe(_, script) | Step::ProbeButton(_, script) => {
                    script
                }
                Step::Read | Step::AwaitPosts(_) | Step::AwaitTab(_) | Step::Idle => {
                    zitter_api::account::SNAPSHOT
                }
                Step::RevealSent => return Err("Refresh Home to check for new posts.".into()),
            };
            self.reading = Some(manual::observe(web, script, ctx));
            ctx.request_repaint_after(self.deadline - now);
        } else {
            if !web.loading() && web.path().as_deref().is_some_and(webkit::login_path) {
                return Err("Open X Home to sign in again.".into());
            }
            ctx.request_repaint_after(if home {
                self.sample_at.saturating_duration_since(now)
            } else {
                Duration::from_millis(350)
            });
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(handle: &str, tab: Option<&str>) -> String {
        serde_json::json!({
            "path": "/home",
            "home_tab": tab,
            "account": {"handle": handle},
            "posts": [{"id":"72","author":{"handle":"writer"},"text":"Post",
                       "created_at":"2026-03-02T12:00:00Z"}]
        })
        .to_string()
    }

    fn owner() -> Author {
        zitter_api::account::parse_snapshot(&home("reader", None))
            .unwrap()
            .account
    }

    #[test]
    fn only_two_consecutive_visible_absences_can_reload_home_once() {
        let step = Step::Select(Tab::Following, "command".into());
        let mut previous = false;
        for (raw, visible) in [("waiting", true), ("account", true), ("unmounted", false)] {
            assert!(!step.needs_home(&mut previous, "unmounted", false, true));
            assert!(!step.needs_home(&mut previous, raw, false, visible));
        }
        assert!(!step.needs_home(&mut previous, "unmounted", false, true));
        assert!(step.needs_home(&mut previous, "unmounted", false, true));
        for _ in 0..3 {
            assert!(!step.needs_home(&mut previous, "unmounted", true, true));
        }
    }

    #[test]
    fn neither_background_checks_nor_an_acknowledged_switch_can_reload() {
        for step in [
            Step::AwaitTab(Tab::Following),
            Step::Probe(Tab::ForYou, "probe".into()),
            Step::Read,
            Step::Idle,
            Step::RevealSent,
            Step::AwaitPosts(None),
        ] {
            let mut previous = true;
            assert!(!step.needs_home(&mut previous, "unmounted", false, true));
            assert!(!previous);
        }
    }

    #[test]
    fn a_selection_waits_for_its_own_header_without_replaying_the_control() {
        for outcome in ["selected", "changed"] {
            let mut step = Step::Select(Tab::Following, "command".into());
            let owner = owner();
            assert!(step.observe(outcome, &[], &owner).unwrap().is_none());
            for tab in [None, Some("For you"), Some("Custom list")] {
                assert!(
                    step.observe(&home("reader", tab), &[], &owner)
                        .unwrap()
                        .is_none()
                );
                assert!(matches!(step, Step::AwaitTab(Tab::Following)));
            }
            assert!(step.timeout().contains("Following"));
            assert!(matches!(
                step.observe(&home("reader", Some("Following")), &[], &owner)
                    .unwrap(),
                Some(Observed::Posts(_))
            ));
            assert!(matches!(
                step.observe(&home("other", None), &[], &owner).unwrap(),
                Some(Observed::Posts(page)) if page.account.handle == "other"
            ));
        }
    }

    #[test]
    fn a_reveal_needs_an_unseen_head_even_after_the_button_disappears() {
        let original = home("reader", Some("For you"));
        let known = zitter_api::account::parse_snapshot(&original).unwrap();
        let read = |step: &mut Step, raw: &str| step.observe(raw, &known.posts, &known.account);
        assert!(read(&mut Step::RevealSent, "mismatch").is_err());
        let mut step = Step::RevealSent;
        assert!(read(&mut step, "revealed").unwrap().is_none());
        let mut page: serde_json::Value = serde_json::from_str(&original).unwrap();
        let mut next = page["posts"][0].clone();
        next["id"] = "73".into();
        page["posts"].as_array_mut().unwrap().push(next);
        // A late row below the previous first post is not a refresh.
        for raw in ["null", &original, &page.to_string()] {
            assert!(read(&mut step, raw).unwrap().is_none());
            assert!(matches!(step, Step::AwaitPosts(_)));
        }
        page["posts"].as_array_mut().unwrap().reverse();
        assert!(matches!(
            read(&mut step, &page.to_string()).unwrap(),
            Some(Observed::Posts(batch)) if batch.posts[0].id == "73" && batch.posts[1].id == "72"
        ));
    }

    #[test]
    fn an_interrupted_switch_can_only_resume_a_read() {
        let now = Instant::now();
        let mut check = Check {
            fresh: None,
            step: Step::Select(Tab::ForYou, "command".into()),
            sample_at: now,
            deadline: now + Duration::from_secs(9),
            reading: None,
            interrupted: false,
            missing_header: false,
        };
        assert!(!check.pause());
        let (tx, rx) = mpsc::channel();
        check.reading = Some(rx);
        assert!(check.pause());
        assert!(tx.send(Ok("waiting".to_owned())).is_err());
        assert!(check.pause());
        assert!(matches!(check.step, Step::AwaitTab(Tab::ForYou)));
    }

    #[test]
    fn paged_home_only_accepts_an_explicit_offer_and_never_reads_an_older_prefix() {
        let probe = || Step::ProbeButton(Tab::ForYou, "probe".into());
        for raw in [
            "none",
            "mismatch",
            "waiting",
            &home("reader", Some("For you")),
        ] {
            assert!(matches!(
                probe().observe(raw, &[], &owner()).unwrap(),
                Some(Observed::Skipped)
            ));
        }
        assert!(matches!(
            probe().observe("available:35", &[], &owner()).unwrap(),
            Some(Observed::Signal(Tab::ForYou, 35))
        ));
    }

    #[test]
    fn idle_probe_either_finishes_or_takes_one_snapshot_without_retry() {
        let owner = owner();
        let probe = || Step::Probe(Tab::ForYou, "probe".into());
        assert!(matches!(
            probe().observe("unchanged", &[], &owner).unwrap(),
            Some(Observed::Skipped)
        ));
        assert!(matches!(
            probe().observe("available:2", &[], &owner).unwrap(),
            Some(Observed::Signal(Tab::ForYou, 2))
        ));
        for response in [
            "null",
            "",
            "{}",
            r#"{"account":{"handle":"reader"},"path":"/home","posts":[]}"#,
        ] {
            let mut step = probe();
            assert!(step.observe("none", &[], &owner).unwrap().is_none());
            assert!(matches!(step, Step::Idle));
            assert!(matches!(
                step.observe(response, &[], &owner).unwrap(),
                Some(Observed::Skipped)
            ));
            assert!(Step::Read.observe(response, &[], &owner).unwrap().is_none());
        }
        assert!(matches!(
            Step::Idle
                .observe(&home("reader", Some("For you")), &[], &owner)
                .unwrap(),
            Some(Observed::Posts(_))
        ));
    }
}
