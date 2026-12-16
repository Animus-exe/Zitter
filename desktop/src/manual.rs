//! AppKit keeps the session. A native user activation can forward exactly
//! one press. A completed or uncertain press must never be replayed.
use super::*;
pub(crate) mod editor;
mod publication;
mod target;
use target::Purpose;
use webkit::Surface;
use zitter_api::manual::like_script;

#[derive(Default)]
pub(super) struct Manual {
    pub editor: Option<editor::Editor>,
    receipt: Option<publication::Receipt>,
    reply_ready_at: Option<Instant>,
    // An inline comment is independent of the full editor, quick draft
    // and inline reply. Only an explicit press can create its transaction.
    pub quote: Option<Draft>,
    pub quote_error: Option<String>,
    pub quote_focus: bool,
    pub quote_sent: Option<Instant>,
    pub quote_ready_at: Option<Instant>,
    quote_owner: Option<Id>,
    quote_context: Option<Id>,
    checked_sharing: std::cell::Cell<bool>,

    like: Option<PendingLike>,
    target: Option<target::Target>,
}

impl Manual {
    pub(super) fn cancel_likes(&mut self) {
        self.like = None;
        self.target = None;
    }
}

struct PendingLike {
    owner: Id,
    // A resolved row has its own document. Transfer that surface here for
    // the lifetime of the press instead of keeping the resolver alive.
    resolved: Option<Surface>,
    post: Post,
    liked: bool,
    receiver: Option<ResultRx<String>>,
    deadline: Instant,
    check_at: Instant,
    phase: Phase,
    path: String,
}

#[derive(PartialEq, Eq)]
enum Phase {
    Press,
    Check,
    Confirm,
}

pub(super) fn observe(web: &Surface, script: &str, ctx: &Context) -> ResultRx<String> {
    let (tx, rx) = mpsc::sync_channel(1);
    let repaint = ctx.clone();
    web.evaluate(script, move |value| {
        let _ = tx.send(value);
        repaint.request_repaint();
    });
    rx
}

const UNCONFIRMED: &str = "X didn’t confirm the change. Refresh the post before trying again.";
const MISSING: &str = "X didn’t provide a matching Like button. Nothing was sent.";

const REPLY_DISABLED: &str = "Verified post has a disabled Reply button";

// The page can only select a fixed label. Never print arbitrary page data.
fn reply_gap(state: &str) -> Option<&'static str> {
    Some(match state {
        "column" => "No reply column yet",
        "parent" => "Reply parent not verified",
        "field" => "Reply field unavailable",
        "field-pending" => "Reply area still loading",
        "field-hidden" => "Reply field hidden",
        "reply-disabled" => REPLY_DISABLED,
        "label" => "Reply field label not recognized",
        "role" => "Reply field role not recognized",
        "collapsed" => "Reply editor collapsed",
        "outside" => "Reply field outside the allowed area",
        "button" => "Reply button unavailable",
        "actions" => "Reply action bar unavailable",
        _ => return None,
    })
}

fn reply_status(state: &str) -> &'static str {
    match state {
        "ready" => "Verified empty reply composer on open post",
        "expandable" => "Verified collapsed reply field",
        "mismatch" => "Reply route or target mismatch",
        "account" => "Reply owner not verified",
        "ambiguous" => "Reply controls not empty or ambiguous",
        _ => reply_gap(state).unwrap_or("Reply control check unavailable"),
    }
}

impl App {
    fn like_owner(&self) -> Id {
        Id::new((&self.account.handle, &self.account.id, &self.x.profile))
    }

    pub(super) fn can_interact(&self) -> bool {
        self.signed_in()
            && self.login.scripting_allowed()
            && self.x.surface.is_some()
            && self.x.pane.is_none()
            && !self.alerts.suspended()
    }

    fn like_source<'a>(
        &'a self,
        path: Option<&str>,
        resolved: Option<&'a Surface>,
    ) -> Option<&'a Surface> {
        let home = path == Some("/home") || path.is_none() && self.view == View::Timeline;
        let web = if let Some(web) = resolved {
            web
        } else if home {
            self.x.pages.home.as_ref().or(self.x.surface.as_ref())?
        } else {
            self.x.surface.as_ref()?
        };
        if web.loading() || path.is_some_and(|p| web.path().as_deref() != Some(p)) {
            return None;
        }
        Some(web)
    }

    fn like_request(&self, post: &Post, liked: bool, press: bool) -> Result<String, String> {
        like_script(
            &self.account.handle,
            &self.account.id,
            &post.id,
            &post.author.handle,
            liked,
            press,
        )
    }

    pub(super) fn request_like(&mut self, post: &Post) {
        if self.like_blocked() {
            return;
        }
        if !self.can_interact() || !reader::real(post) {
            self.notify("Reconnect your account to like this post.");
            return;
        }
        if self.heart_in_flight() {
            self.notify("Still checking your last like.");
            return;
        }
        if !self.allow_likes() {
            return;
        }
        let value = !self.liked.contains(&post.id);
        self.press_like(post.clone(), value, None);
    }

    // A foreground activation owns one request. Resolving a recycled
    // row may delay the handoff, so recheck view, account and consent.
    fn press_like(&mut self, post: Post, liked: bool, resolved: Option<Surface>) {
        if self.like_blocked() {
            return;
        }
        if !self.allow_likes()
            || !self.can_interact()
            || !self.thread_session()
            || self.heart_in_flight()
            || !self
                .ctx
                .input(|i| i.focused && i.viewport().minimized != Some(true))
            || self.liked.contains(&post.id) == liked
        {
            self.notify("Check the current post and try again.");
            return;
        }
        let Ok(script) = self.like_request(&post, liked, true) else {
            self.notify("Couldn’t verify this post.");
            return;
        };
        let Some((web, path)) = self
            .like_source(None, resolved.as_ref())
            .and_then(|w| Some((w, w.path()?)))
        else {
            if resolved.is_some() {
                self.notify(MISSING);
            } else {
                self.locate_like(post, liked, Purpose::Resolve);
            }
            return;
        };
        // Profile sub-tabs are read-only. Use the same exact permalink
        // resolution as a recycled row before any press is attempted.
        if resolved.is_some()
            && !path.eq_ignore_ascii_case(&format!("/{}/status/{}", post.author.handle, post.id))
        {
            self.notify(MISSING);
            return;
        }
        if zitter_api::account::profile_tab(&path).is_some() {
            self.locate_like(post, liked, Purpose::Resolve);
            return;
        }
        web.stage();
        let receiver = Some(observe(web, &script, &self.ctx));
        let now = Instant::now();
        self.manual.like = Some(PendingLike {
            owner: self.like_owner(),
            resolved,
            post,
            liked,
            receiver,
            path,
            deadline: now + Duration::from_secs(7),
            check_at: now,
            phase: Phase::Press,
        });
        self.error = None;
        self.ctx.request_repaint_after(Duration::from_millis(120));
    }

    pub(super) fn heart_in_flight(&self) -> bool {
        self.manual.like.is_some() || self.manual.target.is_some()
    }

    fn like_blocked(&self) -> bool {
        self.sharing_in_flight()
            || self.follow_in_flight()
            || self.inline_quote_busy()
            || self.inline_reply_busy()
    }

    pub(super) fn heart_pending(&self, post: &Post) -> bool {
        self.manual
            .like
            .as_ref()
            .is_some_and(|p| p.post.id == post.id)
            || self
                .manual
                .target
                .as_ref()
                .is_some_and(|p| p.post.id == post.id)
    }

    fn confirm_like(&mut self, post: &Post, liked: bool) {
        self.manual.target = None;
        if self.liked.contains(&post.id) != liked {
            self.apply(Update::Reacted(post.id.clone(), Reaction::Like, liked));
        }
        self.checkpoint("X reported the selected reaction state");
    }

    pub(super) fn poll_like(&mut self, ctx: &Context) {
        let Some(mut job) = self.manual.like.take() else {
            return;
        };
        let now = Instant::now();
        if self.like_blocked()
            || !self.thread_session()
            || !self.allow_likes()
            || job.owner != self.like_owner()
        {
            return;
        }
        if now >= job.deadline {
            self.verify_like(job, ctx);
            return;
        }
        if let Some(rx) = &job.receiver {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => (),
                Ok(Ok(value)) => {
                    job.receiver = None;
                    job.check_at = now + Duration::from_millis(350);
                    match (job.phase == Phase::Press, value.as_str()) {
                        (_, "matched") if job.phase != Phase::Check => {
                            self.confirm_like(&job.post, job.liked);
                            return;
                        }
                        (true, "pressed") => {
                            self.checkpoint("Reaction control received a user press");
                            job.phase = Phase::Check;
                        }
                        (false, "matched") => {
                            job.phase = Phase::Confirm;
                            job.check_at = now + Duration::from_millis(1000);
                        }
                        (false, "ready" | "ambiguous" | "missing") => {
                            if job.phase == Phase::Confirm {
                                self.checkpoint("Reaction changed again before confirmation");
                            } else if job.deadline.saturating_duration_since(now)
                                > Duration::from_secs(6)
                            {
                                self.checkpoint(match value.as_str() {
                                    "ready" => "Reaction control still has the previous state",
                                    "missing" => "Reaction control changed or left the feed",
                                    _ => "Reaction controls conflict",
                                });
                            }
                            job.phase = Phase::Check;
                            job.check_at = now + Duration::from_millis(500);
                        }
                        (true, "missing") => {
                            if job.resolved.is_some() {
                                self.notify(MISSING);
                            } else {
                                self.checkpoint("Looking for a fresh Like target");
                                self.locate_like(job.post, job.liked, Purpose::Resolve);
                            }
                            return;
                        }
                        (_, "account") => {
                            self.alerts.suspend();
                            self.notify("Couldn’t confirm your account. Reconnect to continue.");
                            return;
                        }
                        (true, "ambiguous") => {
                            self.notify(
                                "Couldn’t identify a single Like button. Refresh this post.",
                            );
                            return;
                        }
                        _ => {
                            self.notify(UNCONFIRMED);
                            return;
                        }
                    }
                }
                _ => {
                    // An interrupted evaluation may already have sent the
                    // press. Never send another, even if the row vanished.
                    self.verify_like(job, ctx);
                    return;
                }
            }
        }
        if job.receiver.is_none() && now >= job.check_at {
            let Some(web) = self.like_source(Some(&job.path), job.resolved.as_ref()) else {
                self.verify_like(job, ctx);
                return;
            };
            let Ok(script) = self.like_request(&job.post, job.liked, false) else {
                self.notify(UNCONFIRMED);
                return;
            };
            job.receiver = Some(observe(web, &script, ctx));
        }
        self.manual.like = Some(job);
        ctx.request_repaint_after(Duration::from_millis(150));
    }

    /// Reuse the verified conversation for read-only checks.
    /// Never print page-controlled strings or pass any local draft text.
    pub(super) fn inspect_reply_control(&self) {
        use zitter_api::manual::{ComposeStep, RepostStep, quote_script, repost_script};
        if !self.check_session || !self.thread_session() {
            return;
        }
        let (Some(post), Some(web)) = (self.posts.first(), self.x.surface.as_ref()) else {
            return;
        };
        if self.allow_replies()
            && let Ok(script) = zitter_api::manual::inspect_reply(
                &self.account.handle,
                &self.account.id,
                (&post.id, &post.author.handle),
            )
        {
            web.evaluate(&script, |value| {
                let status = reply_status(value.as_deref().unwrap_or_default());
                eprintln!("Zitter check | {status}");
            });
        }
        if !std::env::args_os().any(|arg| arg == "--check-post")
            || self.manual.checked_sharing.replace(true)
        {
            return;
        }
        if self.allow_quotes()
            && let Ok(script) = quote_script(
                &self.account.handle,
                &self.account.id,
                "",
                (&post.id, &post.author.handle),
                ComposeStep::Inspect,
            )
        {
            web.evaluate(&script, |result| {
                let status = match result.as_deref() {
                    Ok("verified") => "Verified quote source without preparing a comment",
                    Ok("missing") => "Quote source not visible",
                    Ok("ambiguous") => "Quote source ambiguous",
                    _ => "Quote source unavailable",
                };
                eprintln!("Zitter check | {status}");
            });
        }
        if self.allow_reposts()
            && let Ok(script) = repost_script(
                &self.account.handle,
                &self.account.id,
                &post.id,
                &post.author.handle,
                !self.reposted.contains(&post.id),
                RepostStep::Inspect,
            )
        {
            web.evaluate(&script, |result| {
                let status = match result.as_deref() {
                    Ok("original" | "reposted") => "Verified repost control without pressing",
                    Ok("missing") => "Repost control not visible",
                    Ok("ambiguous") => "Repost control ambiguous",
                    _ => "Repost control unavailable",
                };
                eprintln!("Zitter check | {status}");
            });
        }
    }

    pub(super) fn inspect_home_switcher(&self, web: &Surface) {
        if !self.check_session {
            return;
        }
        if let Ok(script) = zitter_api::home::inspect_tabs(&self.account.handle, &self.account.id) {
            if !web.window_visible() {
                self.checkpoint("Home window is occluded during the tab check");
            }
            web.evaluate(&script, |result| {
                let status = match result.as_deref() {
                    Ok("paired") => "Both Home tabs verified",
                    Ok("single") => "Only active Home tab mounted",
                    Ok("conflict") => "Ambiguous Home switcher",
                    Ok("no-rows") => "No Home rows available to locate the switcher",
                    Ok("hidden") => "Home tabs not visible yet",
                    Ok("mounted") => "Home tabs mounted outside the timeline",
                    Ok("visibility") => "Home switcher pair not visible",
                    Ok("selection") => "Home switcher has no unique selection",
                    Ok("pair-no-state") => "Home header pair lacks an explicit selection",
                    Ok("link-pair") => "Home header uses links with a selected destination",
                    Ok("button-pair") => "Home header uses buttons with a selected destination",
                    Ok("mixed-pair") => "Home header has a mixed control pair",
                    Ok("one-menu") => "Home shows a timeline menu",
                    Ok("one-label") => "Home shows one named control",
                    Ok("nested-labels") => "Home labels are nested in larger controls",
                    Ok("nested-label") => "Home header has one embedded label",
                    Ok("different-labels") => "Home has tabs with unrecognized names",
                    Ok("header-menu") => "Home header has an unnamed menu",
                    Ok("header-controls") => "Home header lacks timeline labels",
                    Ok("covered-header") => "Home header missing in a covered document",
                    Ok("no-header") => "No Home header controls rendered",
                    Ok("empty") => "Home tab labels have not appeared yet",
                    Ok("outside") => "Home tabs outside eligible areas",
                    Ok("ungrouped") => "Separate Home tabs lack a switcher",
                    Ok("faded") => "Home header faded",
                    Ok("disabled") => "Home switcher hidden from interaction",
                    Ok("inactive" | "pending") => "Home selection not mounted yet",
                    Ok("unknown") => "Home switcher labels unavailable",
                    _ => "Home switcher unavailable",
                };
                eprintln!("Zitter check | {status}");
            });
        }
        if let Some(tab) = self
            .x
            .home_tab
            .as_deref()
            .and_then(zitter_api::home::Tab::from_label)
            && let Ok(script) = tab.updates_since(
                &self.account.handle,
                &self.account.id,
                self.posts
                    .first()
                    .map(|p| (p.id.as_str(), p.author.handle.as_str())),
            )
        {
            web.evaluate(&script, |reply| {
                let status = match reply.as_deref() {
                    Ok("none") => "Checked Home for a new-posts button, none visible",
                    Ok("unchanged") => "Verified unchanged Home from the mounted byline",
                    Ok(state) if zitter_api::home::available(state).is_some() => {
                        "Verified new-posts button without pressing"
                    }
                    Ok("waiting") => "Home switcher not fully mounted yet",
                    _ => "Home updates could not be verified",
                };
                eprintln!("Zitter check | {status}");
            });
        }
    }

    // Run once on --check-home. The read-only probe cannot press a button.
    pub(super) fn inspect_controls(&self) {
        if !self.check_session {
            return;
        }
        if let Some(web) = self.x.surface.as_ref() {
            eprintln!(
                "Zitter check | App page loads through sign-in {}",
                web.navigation_count()
            );
            self.inspect_home_switcher(web);
            if let Some(p) = self.posts.iter().find(|post| post.video.is_some())
                && let Ok(js) = zitter_api::playback::source_script(
                    &self.account.handle,
                    &self.account.id,
                    &p.id,
                    &p.author.handle,
                )
            {
                // Do not log a URL, extract a frame or play media during startup.
                web.evaluate(&js, |value| {
                    eprintln!(
                        "Zitter check | {}",
                        match value.as_deref() {
                            Ok("blob") => "Home has a session video source",
                            Ok(url) if zitter_api::playback::trusted_url(url) =>
                                "Home has a direct video source",
                            Ok("pending") => "Home video needs a play gesture",
                            _ => "Home video has no source ready yet",
                        }
                    );
                });
            }
            if self.allow_posts()
                && let Ok(inspect) = zitter_api::manual::compose_script(
                    &self.account.handle,
                    &self.account.id,
                    "",
                    None,
                    zitter_api::manual::ComposeStep::Inspect,
                )
            {
                web.evaluate(&inspect, |state| {
                    eprintln!(
                        "Zitter check | {}",
                        match state.as_deref() {
                            Ok("ready") => "Verified empty native composer target",
                            Ok("missing") => "Composer missing",
                            Ok("ambiguous") => "Composer not empty or ambiguous",
                            _ => "Composer inspection unavailable",
                        }
                    );
                });
            }
            if self.allow_posts()
                && self.allow_photos()
                && let Ok(photos) =
                    zitter_api::manual::inspect_photos(&self.account.handle, &self.account.id)
            {
                // The preflight has only a count. No file selection, media
                // payload, draft or UI activation is part of this check.
                web.evaluate(&photos, |state| {
                    eprintln!(
                        "Zitter check | {}",
                        match state.as_deref() {
                            Ok("ready") => "Verified empty photo composer without selecting files",
                            Ok("ambiguous") => "No unambiguous empty photo composer",
                            _ => "Photo composer inspection unavailable",
                        }
                    );
                });
            }
            if self.allow_likes()
                && let Some(post) = self.posts.first()
                && let Ok(probe) = self.like_request(post, !self.liked.contains(&post.id), false)
            {
                web.evaluate(&probe, |state| {
                    eprintln!(
                        "Zitter check | {}",
                        match state.as_deref() {
                            Ok("ready") | Ok("matched") =>
                                "Verified native Like target without pressing",
                            Ok("ambiguous") => "Reaction state is ambiguous",
                            Ok("account") => "Reaction account unavailable",
                            Ok(_) => "Reaction control missing",
                            Err(_) => "Reaction inspection unavailable",
                        }
                    );
                });
            }
        }
    }
}

#[cfg(test)]
mod tests;
