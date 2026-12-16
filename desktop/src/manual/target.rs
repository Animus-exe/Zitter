//! Resolve a recycled source row or verify the outcome of one press.
//! Each lookup owns one companion document. Verification cannot dispatch.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    Resolve,
    Verify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Decision {
    Wait,
    Press,
    Confirmed,
    Unchanged,
}

pub(super) struct Target {
    pub(super) post: Post,
    probe: String,
    liked: bool,
    owner: Id,
    view: Id,
    purpose: Purpose,
    web: Option<Surface>,
    deadline: Instant,
    next: Instant,
    observed: Option<bool>,
    pending: Option<ResultRx<String>>,
}

impl Target {
    fn new(
        app: &App,
        post: Post,
        liked: bool,
        purpose: Purpose,
        now: Instant,
    ) -> Result<Self, String> {
        // Validate both route components before a companion can be loaded.
        let probe = app.like_request(&post, liked, false)?;
        Ok(Self {
            probe,
            owner: app.like_owner(),
            view: app.like_view(),
            post,
            liked,
            purpose,
            web: None,
            pending: None,
            observed: None,
            deadline: now + Duration::from_secs(10),
            next: now + Duration::from_millis(420),
        })
    }

    fn current(&self, app: &App, ctx: &Context) -> bool {
        if !app.thread_session()
            || !app.allow_likes()
            || app.like_owner() != self.owner
            || !ctx.input(|i| i.focused && i.viewport().minimized != Some(true))
        {
            return false;
        }
        self.purpose == Purpose::Verify
            || (app.dialog == Dialog::None
                && app.desk == Desk::Feed
                && self.view == app.like_view()
                && app
                    .store
                    .data
                    .list(
                        &app.posts,
                        app.remote_bookmarks().then_some(&app.x_bookmarks.posts),
                        app.view,
                        app.list_sort(),
                        &app.query,
                    )
                    .iter()
                    .any(|p| {
                        p.id == self.post.id
                            && p.author
                                .handle
                                .eq_ignore_ascii_case(&self.post.author.handle)
                    }))
    }

    // A fresh permalink can briefly show a placeholder state before hydration.
    // Never use that first observation for a press or a successful result.
    fn observe(&mut self, result: &str, now: Instant) -> Decision {
        let matched = match result {
            "matched" => Some(true),
            "ready" => Some(false),
            _ => None,
        };
        let stable = self.observed == matched && now >= self.next;
        self.observed = matched;
        self.next = now
            + Duration::from_millis(
                if self.purpose == Purpose::Verify || matched == Some(true) {
                    850
                } else {
                    480
                },
            );
        match (stable, matched, self.purpose) {
            (true, Some(true), _) => Decision::Confirmed,
            (true, Some(false), Purpose::Resolve) => Decision::Press,
            (true, Some(false), Purpose::Verify) => Decision::Unchanged,
            _ => Decision::Wait,
        }
    }
}

impl App {
    fn like_view(&self) -> Id {
        Id::new((
            self.view,
            self.source,
            &self.lookup,
            &self.x.home_tab,
            self.profile_tab(),
        ))
    }

    pub(super) fn verify_like(&mut self, job: PendingLike, ctx: &Context) {
        if !ctx.input(|i| i.focused && i.viewport().minimized != Some(true)) {
            self.notify(UNCONFIRMED);
            return;
        }
        self.locate_like(job.post, job.liked, Purpose::Verify);
    }

    pub(super) fn locate_like(&mut self, post: Post, liked: bool, purpose: Purpose) {
        if self.heart_in_flight()
            || !self.can_interact()
            || !self.thread_session()
            || !self.allow_likes()
        {
            self.notify(if purpose == Purpose::Resolve {
                MISSING
            } else {
                UNCONFIRMED
            });
            return;
        }
        let Ok(target) = Target::new(self, post, liked, purpose, Instant::now()) else {
            self.notify("Couldn’t verify this post.");
            return;
        };
        self.manual.target = Some(target);
        self.ctx.request_repaint();
    }

    pub(crate) fn poll_target(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let Some(mut target) = self.manual.target.take() else {
            return;
        };
        if !self.can_interact() || !target.current(self, ctx) {
            self.notify(if target.purpose == Purpose::Resolve {
                "The view changed before Zitter could submit this reaction."
            } else {
                UNCONFIRMED
            });
            return;
        }
        let now = Instant::now();
        if now >= target.deadline {
            self.checkpoint("Fresh Like target unavailable");
            self.notify(if target.purpose == Purpose::Resolve {
                MISSING
            } else {
                UNCONFIRMED
            });
            return;
        }
        let path = format!("/{}/status/{}", target.post.author.handle, target.post.id);
        if target.web.is_none() {
            let Some(source) = &self.x.surface else {
                return;
            };
            match source.companion(frame).and_then(|web| {
                web.stage();
                // load() enforces the shared per-session navigation budget.
                web.load(&format!("https://x.com{path}"))?;
                Ok(web)
            }) {
                Ok(web) => {
                    if target.purpose == Purpose::Verify {
                        self.checkpoint("Checking the reaction on a fresh read-only page");
                    }
                    target.web = Some(web);
                }
                Err(e) => {
                    self.error = Some(e);
                    if target.purpose == Purpose::Verify {
                        self.notify(UNCONFIRMED);
                    }
                    return;
                }
            }
        }
        let web = target.web.as_ref().unwrap();
        let correct = !web.loading()
            && web
                .path()
                .is_some_and(|url| url.eq_ignore_ascii_case(&path));
        if !correct {
            target.pending = None;
            target.observed = None;
        } else if let Some(rx) = target.pending.take() {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => target.pending = Some(rx),
                result => {
                    let value = result.ok().and_then(Result::ok);
                    match target.observe(value.as_deref().unwrap_or(""), now) {
                        Decision::Wait => (),
                        Decision::Confirmed => {
                            self.confirm_like(&target.post, target.liked);
                            return;
                        }
                        Decision::Press => {
                            self.checkpoint("Fresh Like target verified");
                            self.press_like(target.post, target.liked, target.web);
                            return;
                        }
                        Decision::Unchanged => {
                            self.checkpoint("Fresh page still shows the previous reaction state");
                            self.notify(if target.liked {
                                "X still shows this post without your like."
                            } else {
                                "X still shows this post as liked."
                            });
                            return;
                        }
                    }
                }
            }
        } else if target.next <= now {
            target.pending = Some(observe(web, &target.probe, ctx));
        }
        self.manual.target = Some(target);
        ctx.request_repaint_after(Duration::from_millis(150));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;

    #[test]
    fn a_fresh_target_needs_a_stable_control_and_only_reads_while_settling() {
        let (app, post) = fixture();
        let now = Instant::now();
        let mut target = Target::new(&app, post.clone(), true, Purpose::Resolve, now).unwrap();
        assert_eq!(target.probe, app.like_request(&post, true, false).unwrap());
        let first = target.next;
        assert_eq!(target.observe("ready", first), Decision::Wait);
        assert_eq!(target.observe("ready", first), Decision::Wait);
        assert_eq!(target.observe("missing", target.next), Decision::Wait);
        assert_eq!(target.observe("ready", target.next), Decision::Wait);
        assert_eq!(target.observe("matched", target.next), Decision::Wait);
        assert_eq!(target.observe("matched", target.next), Decision::Confirmed);

        let mut target = Target::new(&app, post, true, Purpose::Resolve, now).unwrap();
        assert_eq!(target.observe("ready", target.next), Decision::Wait);
        assert_eq!(target.observe("ready", target.next), Decision::Press);
        assert!(target.web.is_none());
    }

    #[test]
    fn fresh_readback_cannot_press_even_when_x_keeps_the_previous_state() {
        let (app, post) = fixture();
        for desired in [false, true] {
            for (status, expected) in [
                ("ready", Decision::Unchanged),
                ("matched", Decision::Confirmed),
            ] {
                let mut target =
                    Target::new(&app, post.clone(), desired, Purpose::Verify, Instant::now())
                        .unwrap();
                assert_eq!(
                    target.probe,
                    app.like_request(&post, desired, false).unwrap()
                );
                for result in [
                    "ready",
                    "ambiguous",
                    "matched",
                    "account",
                    "matched",
                    "missing",
                    status,
                ] {
                    assert_eq!(target.observe(result, target.next), Decision::Wait);
                }
                assert_eq!(target.observe(status, target.next), expected);
                assert!(target.web.is_none() && !app.heart_in_flight());
            }
        }
    }

    #[test]
    fn delayed_targets_require_continuous_consent_identity_and_focus() {
        let (mut app, post) = fixture();
        let ctx = app.ctx.clone();
        let frame = |focused| {
            let _ = ctx.run(
                RawInput {
                    focused,
                    ..Default::default()
                },
                |_| {},
            );
        };
        for purpose in [Purpose::Resolve, Purpose::Verify] {
            let target = Target::new(&app, post.clone(), true, purpose, Instant::now()).unwrap();
            frame(true);
            assert!(target.current(&app, &ctx));
            frame(false);
            assert!(!target.current(&app, &ctx));
            frame(true);
            app.account.id.push('1');
            assert!(!target.current(&app, &ctx));
            app.account.id.pop();
            app.login.grant_for_test(false);
            assert!(!target.current(&app, &ctx));
            app.login.grant_for_test(true);
            app.view = View::Saved;
            assert_eq!(target.current(&app, &ctx), purpose == Purpose::Verify);
            app.view = View::Timeline;
        }
        let mut invalid = post;
        invalid.id = "../profile".into();
        assert!(Target::new(&app, invalid, true, Purpose::Verify, Instant::now()).is_err());
    }
}
