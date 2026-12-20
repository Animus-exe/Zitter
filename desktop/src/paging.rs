//! Advance the backing viewport on a user's scroll near the end of a native
//! feed. A confirmed Home overlap gets one recovery step, never a loop.
//! The main reading position
//! survives visits to a post, search, a profile, and the notification list.
use super::*;
use reply_paging::{Continuation, Sample, Step};
use webkit::Surface;
use zitter_api::account::{SNAPSHOT, parse_snapshot};

#[path = "open_thread.rs"]
mod open_thread;
use exposure::Exposure;
use open_thread::Opening;

#[derive(Default)]
pub(super) struct Pager {
    pub(super) home: Option<Surface>,
    active: Option<Read>,
    home_paged: bool,
    pub(super) retry: bool,
    pub(super) parked: Option<parked_thread::ParkedThread>,
    scroll: ScrollGesture,
}

// Wheel input and egui's scroll offset can arrive on different frames.
// Let the same short gesture reach the footer, then consume it exactly once.
#[derive(Default)]
struct ScrollGesture {
    last: Option<Instant>,
    used: bool,
    added: bool,
}

impl ScrollGesture {
    // A continuous trackpad gesture may cross several screens. Only
    // rearm it when a successful append moved the footer out of reach.
    fn home_appended(&mut self) {
        self.added = true;
    }

    fn reaches_end(&mut self, now: Instant, delta: f32, near: bool, enabled: bool) -> bool {
        if delta > 0.
            || self
                .last
                .is_some_and(|last| now.duration_since(last) >= Duration::from_millis(300))
        {
            *self = Self::default();
        }
        if self.added && !near && enabled {
            *self = Self::default();
        }
        if delta < 0. {
            self.last = Some(now);
        }
        if !enabled || self.last.is_none() || self.used {
            self.used |= !enabled && self.last.is_some();
            return false;
        }
        self.used = near;
        near
    }
}

fn feed_scroll(ui: &Ui, page_keys: bool) -> (f32, bool) {
    let clip = ui.clip_rect();
    if page_keys {
        for (key, sign) in [(Key::PageDown, -1.), (Key::PageUp, 1.)] {
            if App::fresh_feed_key(ui.ctx(), key) {
                let dy = sign * clip.height().max(0.) * 0.85;
                ui.scroll_with_delta(vec2(0., dy));
                return (dy, true);
            }
        }
    }
    ui.input(|i| {
        let over = i.focused
            && i.viewport().minimized != Some(true)
            && i.pointer.hover_pos().is_some_and(|p| clip.contains(p));
        (if over { i.raw_scroll_delta.y } else { 0. }, over)
    })
}

fn in_load_range(home: bool, retry: bool, remaining: f32, height: f32) -> bool {
    if retry && !home {
        return false;
    }
    // Start while the last screen is still readable. After a timeout
    // require a fresh gesture close to the footer, with no timer retries.
    let lead = if home && !retry {
        height.clamp(240., 960.)
    } else {
        140.
    };
    remaining <= lead
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Opening(Opening),
    // An initial post was received without replies. Only observe the
    // existing document. Never translate these checks into page gestures.
    CheckEmpty,
    Replies(u8),
    // A slow previous load may have filled the current viewport already.
    Probe,
    Scrolled,
    HomeOverlap,
    HomeRecovery,
    // Only the callback for an explicit, verified thread scroll.
    Advancing,
}

impl Stage {
    // Called only after rejecting new rows. A recently refreshed Home can
    // contain several screens of previously imported posts. Require two
    // settled reads on the same verified timeline before advancing again.
    fn should_advance(&mut self, saw_rows: bool, known_home: bool) -> bool {
        match *self {
            Self::Probe if saw_rows => *self = Self::Scrolled,
            Self::Scrolled if known_home => {
                *self = Self::HomeOverlap;
                return false;
            }
            Self::HomeOverlap if known_home => *self = Self::HomeRecovery,
            Self::HomeOverlap => {
                *self = Self::Scrolled;
                return false;
            }
            _ => return false,
        }
        true
    }
}

enum AfterPage {
    Stay,
    Advance(String),
    Report,
}

struct Read {
    // Hold the larger viewport only until this read completes or is cancelled.
    batch: Option<webkit::HomeBatchFrame>,
    waited_for_portraits: bool,
    target: Pane,
    position: View,
    // Only an explicit J press on the last visible Home row can move
    // selection to an incoming row. This expires with the page request.
    after: AfterPage,
    stage: Stage,
    sample: Instant,
    deadline: Instant,
    response: Option<ResultRx<String>>,
    continuation: Option<Continuation>,
    exposure: Option<Exposure>,
}

fn reply_sample(posts: &[Post], parents: &[Post], page: &zitter_api::account::Snapshot) -> Sample {
    let mut fresh = false;
    for row in &page.posts {
        let Some(known) = posts.iter().chain(parents).find(|p| p.id == row.id) else {
            fresh = true;
            continue;
        };
        if !conversation::same_post(row, known) {
            return Sample::Invalid;
        }
    }
    if fresh {
        Sample::Fresh {
            ended: page.thread_ended,
        }
    } else if page.thread_ended {
        Sample::End
    } else if page.posts.is_empty() {
        Sample::Empty
    } else if page.thread_pending {
        Sample::Pending
    } else {
        Sample::Duplicate
    }
}

impl Read {
    fn replies(id: String, expected: bool, now: Instant) -> Self {
        Self {
            batch: None,
            waited_for_portraits: false,
            target: Pane::Thread { id, append: true },
            position: View::Thread,
            after: AfterPage::Stay,
            stage: if expected {
                Stage::Replies(4)
            } else {
                Stage::CheckEmpty
            },
            sample: now + Duration::from_millis(650),
            deadline: now + Duration::from_secs(9),
            response: None,
            continuation: None,
            exposure: Some(Exposure::mounted_post()),
        }
    }

    // A Home article can be mounted before its portrait. Give a new
    // byline one paint in the expanded viewport, without scrolling again,
    // renewing the timeout, or polling indefinitely for a missing picture.
    fn wait_for_portraits(&mut self, now: Instant, loaded: &[Post], rows: &[Post]) -> bool {
        if self.waited_for_portraits
            || now + Duration::from_secs(1) >= self.deadline
            || !rows
                .iter()
                .any(|p| p.author.avatar.is_none() && !loaded.iter().any(|old| old.id == p.id))
        {
            return false;
        }
        self.waited_for_portraits = true;
        // A sliver of the final article can be visible before its byline
        // enters the frame. Give it room during the same paint wait.
        if rows.last().is_some_and(|row| {
            row.author.avatar.is_none() && !loaded.iter().any(|old| old.id == row.id)
        }) && let Some(batch) = self.batch.as_mut()
        {
            batch.widen_sample();
        }
        self.sample = now + Duration::from_millis(350);
        true
    }

    fn waiting(&self) -> bool {
        matches!(
            self.stage,
            Stage::Opening(_) | Stage::Replies(_) | Stage::CheckEmpty
        )
    }

    // Pause only a local read. Discard a pending callback before sleep
    // and let the document paint again before using a remaining sample.
    fn defer(&mut self, now: Instant, visible: bool) -> bool {
        let Some(exposure) = &mut self.exposure else {
            return false;
        };
        let returning = exposure.paused();
        if exposure.defer(now, visible, &mut self.deadline) {
            // Count even an interrupted read toward the per-post limit.
            if self.response.take().is_some() {
                match self.stage {
                    Stage::Replies(left) if left > 1 => self.stage = Stage::Replies(left - 1),
                    Stage::Replies(_) | Stage::CheckEmpty => self.deadline = now,
                    _ => (),
                }
            }
            return true;
        }
        if returning && !matches!(self.stage, Stage::Opening(_)) {
            self.sample = self.sample.max(now + Duration::from_millis(500));
        }
        false
    }

    // A deliberate jump to replies can use the snapshot already in
    // flight. Never replace an opening, a scroll or a previous gesture.
    fn request_replies(&mut self, target: &Pane, now: Instant) -> bool {
        if !matches!(self.stage, Stage::CheckEmpty | Stage::Replies(_))
            || self.position != View::Thread
            || self.target != *target
            || self.continuation.is_some()
        {
            return false;
        }
        let continuation = Continuation::new(now);
        self.stage = Stage::Probe;
        self.sample = now;
        self.deadline = continuation.deadline();
        self.continuation = Some(continuation);
        self.exposure = None;
        true
    }

    fn confirmed_empty(&mut self, root: &mut Post, page: &zitter_api::account::Snapshot) -> bool {
        let [focal] = page.posts.as_slice() else {
            return false;
        };
        if !self.waiting() || !conversation::same_post(root, focal) {
            return false;
        }
        if focal.replies > 0 {
            root.replies = focal.replies;
        }
        if page.thread_ended {
            return true;
        }
        if self.stage == Stage::CheckEmpty {
            if root.replies == 0 && !page.thread_pending {
                return true;
            }
            // The initial blank counter was provisional. This sample counts
            // towards the same four-check budget as an advertised reply.
            self.stage = Stage::Replies(4);
        }
        false
    }

    fn resample(&mut self, now: Instant) -> bool {
        let Stage::Replies(left) = self.stage else {
            return false;
        };
        // Widen the interval each time, for a maximum of four local checks.
        if left <= 1 {
            return false;
        }
        self.stage = Stage::Replies(left - 1);
        self.sample = now
            + Duration::from_millis(match left {
                4 => 950,
                3 => 1650,
                _ => 2800,
            });
        self.sample < self.deadline
    }
}

impl Pager {
    pub(super) fn cancel(&mut self) {
        self.scroll = ScrollGesture::default();
        self.active = None;
        self.retry = false;
    }

    pub(super) fn waiting_for_replies(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|job| matches!(job.target, Pane::Thread { .. }))
    }

    pub(super) fn home_at_top(&self) -> bool {
        !self.home_paged
    }

    pub(super) fn can_replace_home(&self) -> bool {
        self.active.is_none() && self.home_at_top()
    }

    pub(super) fn replace_timeline(
        &mut self,
        primary: &mut Option<Surface>,
        fresh: Option<Surface>,
    ) {
        self.active = None;
        self.scroll = ScrollGesture::default();
        self.home_paged = false;
        self.retry = false;
        if let Some(web) = fresh {
            self.accept_home(primary, web);
        }
    }

    pub(super) fn accept_home(&mut self, primary: &mut Option<Surface>, fresh: Surface) {
        // Swapping a paged view for the top of Home would break “Load older”.
        if !self.can_replace_home() || fresh.loading() || fresh.path().as_deref() != Some("/home") {
            return;
        }
        if self.home.is_some()
            || primary
                .as_ref()
                .is_some_and(|w| w.path().as_deref() != Some("/home"))
        {
            self.home = Some(fresh);
        } else {
            *primary = Some(fresh);
        }
        self.retry = false;
    }

    pub(super) fn preserve_home(
        &mut self,
        primary: &mut Option<Surface>,
        frame: &eframe::Frame,
        url: &str,
    ) -> Result<(), String> {
        self.active = None;
        self.retry = false;
        if url != actions::HOME && self.home.is_none() {
            if let Some(surface) = primary
                && surface.path().as_deref() == Some("/home")
            {
                let next = surface.companion(frame)?;
                self.home = primary.replace(next);
            }
        } else if url == actions::HOME
            && let Some(old) = self.home.take()
        {
            *primary = Some(old);
        }
        Ok(())
    }
}

impl App {
    fn settled_on_home(&self) -> bool {
        // A smart feed filters the same Home document locally.
        matches!(self.view, View::Timeline | View::Feed(_))
            && self.source == Source::Home
            && self.desk == Desk::Feed
            && self.x.pane.is_none()
            && self.dialog == Dialog::None
            && self.thread_session()
            && self.x.pages.active.is_none()
            && self.x.pages.parked.is_none()
            && !self.x.updates.refreshing()
            && self.inline_video.is_none()
            && self.manual.editor.is_none()
            && !self.heart_in_flight()
            && !self.sharing_in_flight()
            && !self.follow_in_flight()
    }

    fn cached_feed_uses(&self, path: &str) -> bool {
        // A cached Profile or Mentions page may still need its current
        // viewport for pagination, including a previously selected tab.
        let owner = &self.account.handle;
        match path {
            "/notifications/mentions" => self.cache.contains_key(&Source::Mentions),
            _ => {
                self.cache.contains_key(&Source::Profile)
                    && (profile_tabs::Tab::Posts.accepts(path, owner, owner)
                        || zitter_api::account::profile_tab(path)
                            .is_some_and(|(handle, _)| handle.eq_ignore_ascii_case(owner)))
            }
        }
    }

    // Back restores the native feed without navigating WebKit. Reuse its
    // exact document and release the abandoned thread or author reader.
    // No reload, scroll, or pager reset: Home may be several pages down.
    fn resume_preserved_home(&mut self) {
        let (Some(home), Some(primary)) = (&self.x.pages.home, &self.x.surface) else {
            return;
        };
        if self.settled_on_home() && !home.loading() && home.path().as_deref() == Some("/home") {
            if primary
                .path()
                .is_some_and(|path| self.cached_feed_uses(&path))
            {
                primary.park_reader();
                return;
            }
            self.x.surface = self.x.pages.home.take();
            // Opening a thread immediately can interrupt the delayed
            // first paint check. Give the restored document one chance to
            // finish its header and first batch, without reloading it.
            if self.view == View::Timeline
                && !self.x.pages.home_paged
                && (self.x.home_tab.is_none() || self.posts.len() <= 3)
            {
                self.schedule_pictures("/home".into(), true);
            }
        }
    }

    pub(super) fn home_paging(&self) -> bool {
        self.x.pages.active.is_some()
    }

    pub(super) fn home_retry(&self) -> bool {
        self.x.pages.retry
    }

    pub(super) fn load_older_from_header(&mut self) {
        if self.can_switch_home()
            && self.next.is_some()
            && self.job.is_none()
            && !self.home_paging()
            && self.x.updates.new_count().is_none()
            && !Popup::is_any_open(&self.ctx)
        {
            self.next_posts();
            if let Some(job) = self.x.pages.active.as_mut() {
                job.after = AfterPage::Report;
                self.checkpoint("Z button requested older Home posts");
            }
        }
    }

    fn page_target(&self) -> Option<Pane> {
        if !self.signed_in() || self.x.pane.is_some() || self.desk != Desk::Feed {
            return None;
        }
        let tab = self.profile_tab();
        if tab != profile_tabs::Tab::Posts {
            return Some(Pane::ProfileTab {
                handle: self.profile_handle()?.into(),
                tab,
                append: true,
            });
        }
        Some(match self.view {
            View::Saved | View::Drafts => return None,
            View::Thread => Pane::Thread {
                id: reader::id_from_link(&self.lookup)?,
                append: true,
            },
            View::Results => Pane::Author {
                handle: self.lookup.strip_prefix('@')?.to_owned(),
                append: true,
            },
            _ => Pane::Feed {
                source: self.source,
                append: true,
            },
        })
    }

    fn page_source(&self, pane: &Pane) -> Option<&Surface> {
        self.x
            .pages
            .home
            .iter()
            .chain(self.x.surface.iter())
            .find(|web| {
                web.path()
                    .is_some_and(|p| pane.accepts(&p, &self.account.handle))
            })
    }

    pub(super) fn observe_replies(&mut self, expected: bool) {
        if !self.can_interact() || self.dialog != Dialog::None {
            return;
        }
        let Some(target) = self.page_target() else {
            return;
        };
        if self.page_source(&target).is_none() {
            return;
        }
        let Pane::Thread { id, .. } = target else {
            return;
        };
        if self.posts.len() != 1 || self.posts[0].id != id {
            return;
        }
        self.x.pages.active = Some(Read::replies(id, expected, Instant::now()));
        // A provisional zero can precede the initial reply count.
        self.next = Some("visible".into());
        self.ctx.request_repaint();
    }

    pub(super) fn jump_to_replies(&mut self) {
        if self.view != View::Thread
            || self.posts.len() != 1
            || self.next.is_none()
            || !self.thread_session()
            || !self.can_interact()
            || self.dialog != Dialog::None
            || !self.query.is_empty()
            || self.x.updates.refreshing()
            || self.heart_in_flight()
            || self.sharing_in_flight()
            || self.manual.editor.is_some()
            || !self
                .ctx
                .input(|i| i.focused && i.viewport().minimized != Some(true))
        {
            return;
        }
        let Some(target @ Pane::Thread { .. }) = self.page_target() else {
            return;
        };
        if !self
            .page_source(&target)
            .is_some_and(|web| !web.loading() && web.window_visible())
        {
            return;
        }
        if let Some(active) = self.x.pages.active.as_mut() {
            if active.request_replies(&target, Instant::now()) {
                self.x.pages.retry = false;
                self.ctx.request_repaint();
            }
        } else {
            self.next_posts();
        }
    }

    pub(super) fn advance_home_selection(&mut self, anchor: String) {
        if self.view != View::Timeline
            || self.source != Source::Home
            || self.sort != Sort::Following
            || self.next.is_none()
            || self.job.is_some()
            || self.x.pages.active.is_some()
            || self.heart_in_flight()
            || self.sharing_in_flight()
            || self.follow_in_flight()
            || self.manual.editor.is_some()
            || !self.thread_session()
            || self.search_active
            || !self.query.is_empty()
        {
            return;
        }
        self.next_posts();
        if let Some(job) = self.x.pages.active.as_mut() {
            job.after = AfterPage::Advance(anchor);
            self.checkpoint("Keyboard requested older Home posts");
        }
    }

    fn finish_home_selection(&mut self, anchor: &str) {
        if self.view != View::Timeline
            || self.source != Source::Home
            || self.sort != Sort::Following
            || !self.query.is_empty()
            || self.search_active
            || self.ctx.wants_keyboard_input()
            || Popup::is_any_open(&self.ctx)
        {
            return;
        }
        let posts = self.keyboard_posts();
        if let Some(index) = self.selection_index(&posts)
            && posts[index].id == anchor
            && index + 1 < posts.len()
        {
            self.selected = Some(index + 1);
            self.scroll_to = true;
            self.checkpoint("Keyboard selected the next Home post");
        }
    }

    pub(super) fn next_posts(&mut self) {
        if self.x.pages.active.is_some()
            || self.x.updates.refreshing()
            || !self.can_interact()
            || self.dialog != Dialog::None
            || !self
                .ctx
                .input(|i| i.focused && i.viewport().minimized != Some(true))
            || self.view == View::Thread && self.next.is_none()
        {
            return;
        }
        let Some(target) = self.page_target() else {
            return;
        };
        let Some(web) = self.page_source(&target) else {
            // A cached profile can outlive its WebKit page. Scrolling the
            // native list must never navigate back to its first page.
            self.x.pages.retry = true;
            return;
        };
        let waking = web.home_parked();
        web.stage();
        // Match the size used by Show posts. In the resting viewport the
        // entire first page-down can fall inside the already loaded batch.
        let batch = if matches!(
            target,
            Pane::Feed {
                source: Source::Home,
                ..
            }
        ) {
            if self.x.pages.home_paged && !self.x.pages.retry {
                web.expand_home_page()
            } else {
                web.expand_home_batch()
            }
        } else {
            None
        };
        let now = Instant::now();
        let continuation = (self.view == View::Thread).then(|| Continuation::new(now));
        self.x.pages.retry = false;
        self.x.pages.active = Some(Read {
            target,
            position: self.view,
            after: AfterPage::Stay,
            stage: Stage::Probe,
            // Give a hidden virtualized list one paint before the probe.
            sample: if batch.is_some() {
                now + Duration::from_millis(360)
            } else if waking {
                now + Duration::from_millis(150)
            } else {
                now
            },
            deadline: continuation
                .as_ref()
                .map_or(now + Duration::from_secs(6), Continuation::deadline),
            response: None,
            batch,
            waited_for_portraits: false,
            continuation,
            exposure: (self.view == View::Timeline && self.source == Source::Home)
                .then(|| Exposure::new(now)),
        });
        self.ctx.request_repaint();
    }
    pub(super) fn poll_pages(&mut self, ctx: &Context) {
        self.expire_thread();
        self.resume_preserved_home();
        let Some(mut job) = self.x.pages.active.take() else {
            return;
        };
        let now = Instant::now();
        if self.page_target().as_ref() != Some(&job.target)
            || self.view != job.position
            || !self.can_interact()
            || self.x.updates.refreshing()
        {
            return;
        }
        let foreground = self.dialog == Dialog::None
            && ctx.input(|i| i.focused && i.viewport().minimized != Some(true));
        if let Some(exposure) = &job.exposure {
            // Home may live in the retained reader. Never sample or page
            // it while the window is covered. X can keep text mounted
            // while dropping the painted photos and profile pictures.
            let home = job.position == View::Timeline;
            let Some(web) = (if home {
                self.page_source(&job.target)
            } else {
                self.x.surface.as_ref()
            }) else {
                return;
            };
            let visible = foreground
                && (web.window_visible()
                    || matches!(job.stage, Stage::Opening(open) if open.initial_read(job.response.is_some())))
                && !self.heart_in_flight()
                && !self.sharing_in_flight()
                && self.manual.editor.is_none();
            if exposure.expired(now) {
                return;
            }
            if job.defer(now, visible) {
                // A window can be uncovered without a focus event.
                if home || matches!(job.stage, Stage::Opening(_)) {
                    ctx.request_repaint_after(Duration::from_secs(1));
                }
                self.x.pages.active = Some(job);
                return;
            }
        } else if !foreground {
            return;
        }
        if let Stage::Opening(opening) = job.stage {
            self.poll_open_thread(ctx, job, opening, now);
            return;
        }
        if now >= job.deadline {
            if self.check_session && job.batch.is_some() {
                eprintln!("Zitter check | Home paging timed out at {:?}", job.stage);
            }
            self.x.pages.retry = !job.waiting();
            self.checkpoint(if job.waiting() {
                "Native conversation stopped waiting for replies"
            } else {
                "No further visible page"
            });
            return;
        }
        let Some(web) = self.page_source(&job.target) else {
            self.x.pages.retry = true;
            return;
        };
        if let Some(rx) = &job.response {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => (),
                value => {
                    job.response = None;
                    if job.continuation.is_some() {
                        let raw = value.ok().and_then(Result::ok);
                        if self.continue_replies(&mut job, now, raw.as_deref()) {
                            self.schedule_page(ctx, job, now);
                        }
                        return;
                    }
                    job.sample = now + Duration::from_millis(440);
                    let parsed = value
                        .ok()
                        .and_then(Result::ok)
                        .and_then(|raw| parse_snapshot(&raw).ok());
                    if self.check_session && job.batch.is_some() {
                        match &parsed {
                            None => self.checkpoint("Home sample unavailable"),
                            Some(s) if s.home_tab.is_none() => {
                                self.checkpoint("Home tab not mounted")
                            }
                            Some(s) if s.posts.is_empty() => {
                                self.checkpoint("Home sample has no readable rows")
                            }
                            _ => (),
                        }
                    }
                    if let Some(mut snapshot) = parsed
                        && web.path().as_deref() == Some(snapshot.path.as_str())
                        && !web.loading()
                    {
                        if !self
                            .account
                            .handle
                            .eq_ignore_ascii_case(&snapshot.account.handle)
                            || !self.account.id.is_empty() && self.account.id != snapshot.account.id
                        {
                            self.alerts.suspend();
                            self.error = Some(
                                "The X account changed. Reconnect before loading more.".into(),
                            );
                            return;
                        }
                        let saw_rows = !snapshot.posts.is_empty();
                        if snapshot.path == "/home" {
                            if self.x.home_tab.is_none() && matches!(job.stage, Stage::Probe) {
                                self.reconcile_home_tab(&snapshot);
                            }
                            if self.x.home_tab.is_some() && snapshot.home_tab.is_none() {
                                // A remount can hide the switcher for a frame.
                                // Wait within this gesture's original deadline.
                                self.schedule_page(ctx, job, now);
                                return;
                            }
                            if !self.x.matches_home_tab(snapshot.home_tab.as_deref()) {
                                self.error = Some(
                                    "Choose For you or Following before loading older posts."
                                        .into(),
                                );
                                self.x.pages.retry = true;
                                return;
                            }
                            // A new batch at the top is not an older page.
                            // Ignore its control states here, but still allow
                            // one page-down if it fills the entire viewport.
                            let queued: HashSet<_> = self.x.updates.queued_ids().collect();
                            if !queued.is_empty() {
                                snapshot.retain_home_posts(|row| !queued.contains(row.id.as_str()));
                            }
                            // The next scroll can move the byline offscreen
                            // before the delayed picture check gets to run.
                            for row in &snapshot.posts {
                                if let Some(old) = self.posts.iter_mut().find(|p| p.id == row.id) {
                                    account::fill_portraits(old, row);
                                }
                            }
                            if job.wait_for_portraits(now, &self.posts, &snapshot.posts) {
                                self.schedule_page(ctx, job, now);
                                return;
                            }
                        }
                        if snapshot
                            .posts
                            .iter()
                            .any(|p| !self.posts.iter().any(|old| old.id == p.id))
                        {
                            let waiting = job.waiting();
                            let home = snapshot.path == "/home";
                            let before = self.posts.len();
                            match self.import_page(job.target, snapshot, false) {
                                Ok(()) if waiting => {
                                    self.checkpoint("Native post received late replies");
                                    self.inspect_reply_control();
                                }
                                Ok(()) => {
                                    if home {
                                        self.x.pages.scroll.home_appended();
                                        if self.check_session {
                                            self.report_home_avatars();
                                            eprintln!(
                                                "Zitter check | Home paging {:?} added {} rows, total {}",
                                                job.stage,
                                                self.posts.len().saturating_sub(before),
                                                self.posts.len()
                                            );
                                        }
                                    }
                                    self.checkpoint("Older posts added to native timeline");
                                    match job.after {
                                        AfterPage::Advance(anchor) => {
                                            self.finish_home_selection(&anchor)
                                        }
                                        AfterPage::Report => self.notify("Older posts added below"),
                                        AfterPage::Stay => (),
                                    }
                                }
                                Err(error) => self.error = Some(error),
                            }
                            return;
                        }
                        let known_home = snapshot.path == "/home"
                            && snapshot.home_tab.is_some()
                            && !snapshot.posts.is_empty()
                            && snapshot.posts.iter().all(|row| {
                                self.posts
                                    .iter()
                                    .any(|post| conversation::same_post(post, row))
                            });
                        // A gap in a virtualized feed may have no readable
                        // card. Only the user's initial gesture can cross
                        // it, after a full reflow and positive owner + tab
                        // checks. Never treat an empty page as an overlap.
                        let gap = job.stage == Stage::Probe
                            && !saw_rows
                            && snapshot.path == "/home"
                            && self.x.pages.home_paged
                            && job
                                .batch
                                .as_ref()
                                .is_some_and(webkit::HomeBatchFrame::restored)
                            && self.x.matches_home_tab(snapshot.home_tab.as_deref());
                        if job.stage.should_advance(saw_rows || gap, known_home) {
                            if !self
                                .page_source(&job.target)
                                .is_some_and(Surface::page_down)
                            {
                                self.x.pages.retry = true;
                                return;
                            }
                            job.sample = now
                                + Duration::from_millis(if snapshot.path == "/home" {
                                    600
                                } else {
                                    480
                                });
                            if job.stage == Stage::Scrolled {
                                job.deadline = now + Duration::from_secs(6);
                            } else {
                                self.checkpoint("Home paging crossed a verified overlap");
                            }
                            if snapshot.path == "/home" {
                                self.x.updates.reader_scrolled();
                                self.x.pages.home_paged = true;
                            }
                        }
                        if job.waiting()
                            && let Some(root) = self.posts.first_mut()
                        {
                            if let Some(focal) = snapshot.posts.first() {
                                account::fill_descriptions(root, focal);
                            }
                            self.details
                                .thread
                                .hydrate(root, &snapshot.posts, &snapshot.ancestors);
                        }
                        if let Some(root) = self.posts.first_mut()
                            && job.confirmed_empty(root, &snapshot)
                        {
                            self.next = None;
                            self.inspect_reply_control();
                            return;
                        }
                        if job.stage == Stage::Replies(1)
                            && let Some((root, focal)) =
                                self.posts.first().zip(snapshot.posts.first())
                            && conversation::same_post(root, focal)
                        {
                            self.inspect_reply_control();
                        }
                    }
                    if job.waiting() && !job.resample(now) {
                        return;
                    }
                }
            }
        } else if job.sample <= now && !web.loading() {
            // Retry the layout once on a stalled read. No navigation,
            // extra scroll, or extension of the existing deadline.
            let remaining = job.deadline.saturating_duration_since(now);
            if remaining <= Duration::from_secs(2)
                && job
                    .batch
                    .as_mut()
                    .is_some_and(webkit::HomeBatchFrame::restore_sample)
            {
                self.checkpoint("Home restored its normal size for a stalled read");
                job.sample = now + Duration::from_millis(360);
                self.schedule_page(ctx, job, now);
                return;
            }
            if remaining <= Duration::from_secs(4)
                && job
                    .batch
                    .as_mut()
                    .is_some_and(webkit::HomeBatchFrame::widen_sample)
            {
                self.checkpoint("Home expanded a stalled page in place");
                job.sample = now + Duration::from_millis(360);
                self.schedule_page(ctx, job, now);
                return;
            }
            let (tx, rx) = mpsc::sync_channel(1);
            job.response = Some(rx);
            let repaint = ctx.clone();
            web.evaluate(SNAPSHOT, move |value| {
                let _ = tx.send(value);
                repaint.request_repaint();
            });
        }
        self.schedule_page(ctx, job, now);
    }

    fn schedule_page(&mut self, ctx: &Context, job: Read, now: Instant) {
        let delay = if job.response.is_none() && job.sample > now {
            job.sample.saturating_duration_since(now)
        } else {
            Duration::from_millis(190)
        };
        self.x.pages.active = Some(job);
        ctx.request_repaint_after(delay);
    }
    // A continuation can issue one gesture, never a navigation. Its scroll
    // callback and snapshot callbacks are different protocols. Do not accept
    // a late JSON response as confirmation that a viewport moved.
    fn continue_replies(&mut self, job: &mut Read, now: Instant, raw: Option<&str>) -> bool {
        let Some(web) = self.page_source(&job.target).filter(|web| !web.loading()) else {
            self.x.pages.retry = true;
            return false;
        };
        let Some(state) = &mut job.continuation else {
            return false;
        };
        let scrolling = job.stage == Stage::Advancing;
        let snapshot = raw
            .filter(|_| !scrolling)
            .and_then(|s| parse_snapshot(s).ok());
        if scrolling && raw == Some("mismatch")
            || snapshot.as_ref().is_some_and(|s| {
                !self.account.handle.eq_ignore_ascii_case(&s.account.handle)
                    || !self.account.id.is_empty() && s.account.id != self.account.id
            })
        {
            self.alerts.suspend();
            self.error = Some("The X account changed. Verify your account on Home.".into());
            return false;
        }
        let step = if scrolling {
            job.stage = Stage::Scrolled;
            match raw {
                Some("moved") => state.scrolled(now, true),
                Some("edge") => state.scrolled(now, false),
                _ => Step::Retry,
            }
        } else {
            let sample = if let Some(page) = &snapshot
                && web.path().as_deref() == Some(&page.path)
                && job.target.accepts(&page.path, &self.account.handle)
            {
                reply_sample(&self.posts, &self.details.thread.parents, page)
            } else if raw == Some("null") {
                // A virtualized list can be empty for a frame. Reading
                // again is safe. Advancing an unidentified list is not.
                Sample::Empty
            } else {
                Sample::Invalid
            };
            state.observe(now, sample)
        };
        match step {
            Step::Scroll => {
                let Some(script) = snapshot
                    .as_ref()
                    .filter(|_| web.paging_available())
                    .and_then(|page| {
                        zitter_api::thread_paging::advance(
                            &self.account.handle,
                            &self.account.id,
                            &page.path,
                        )
                    })
                else {
                    self.x.pages.retry = true;
                    return false;
                };
                job.stage = Stage::Advancing;
                job.response = Some(manual::observe(web, &script, &self.ctx));
                self.checkpoint("Requested one conversation scroll");
                true
            }
            Step::ReadAt(at) => {
                job.sample = at;
                true
            }
            Step::Append { ended } => {
                let page = snapshot.expect("fresh replies require a matching snapshot");
                debug_assert_eq!(page.thread_ended, ended);
                if let Err(error) = self.import_page(job.target.clone(), page, false) {
                    self.error = Some(error);
                    self.x.pages.retry = true;
                } else {
                    self.checkpoint("More native replies loaded");
                }
                false
            }
            Step::End => {
                self.next = None;
                self.checkpoint("Reached end of visible replies");
                false
            }
            Step::Retry => {
                self.x.pages.retry = true;
                self.checkpoint("No new replies confirmed");
                false
            }
        }
    }

    pub(super) fn paging_footer(&mut self, ui: &mut Ui, area: Rect, older_visible: bool) {
        let home = self.view == View::Timeline && self.source == Source::Home;
        let page_keys = home
            && self.dialog == Dialog::None
            && !ui.ctx().wants_keyboard_input()
            && !Popup::is_any_open(ui.ctx())
            && !self.search_active;
        let (delta, over) = feed_scroll(ui, page_keys);
        let at_end = in_load_range(
            home,
            self.x.pages.retry,
            area.top() - ui.clip_rect().bottom()
                + if home {
                    delta.clamp(-ui.clip_rect().height().max(0.), 0.)
                } else {
                    0.
                },
            ui.clip_rect().height(),
        );
        let busy = self.x.pages.active.is_some() || self.x.updates.refreshing();
        let enabled = over
            && !busy
            && self.dialog == Dialog::None
            && self.query.is_empty()
            && self.can_interact()
            && !self.heart_in_flight()
            && !self.sharing_in_flight()
            && !self.follow_in_flight()
            && !Popup::is_any_open(ui.ctx());
        let fresh_scroll = self
            .x
            .pages
            .scroll
            .reaches_end(Instant::now(), delta, at_end, enabled);
        // A short Home batch can show both ends at once. Keep wheel paging
        // active, but let the composer own the button and the spinner.
        if older_visible && busy {
            return;
        }
        if busy && self.view == View::Thread {
            if self
                .x
                .pages
                .active
                .as_ref()
                .is_some_and(|job| job.exposure.as_ref().is_some_and(Exposure::paused))
            {
                centered(
                    ui,
                    area.center(),
                    "Replies will resume when you return",
                    14.,
                    false,
                    GREY,
                );
                return;
            }
            let mut center = area.center();
            if !self.loading_replies() {
                center.x -= 18.;
            }
            Spinner::new().paint_at(
                ui,
                Rect::from_center_size(center - vec2(68., 0.), Vec2::splat(19.)),
            );
            text(
                ui,
                center.x - 49.,
                center.y,
                if self.loading_replies() {
                    "Loading replies…"
                } else {
                    "Loading more replies…"
                },
                15.,
                false,
                GREY,
            );
            return;
        }
        if busy {
            Spinner::new().paint_at(ui, Rect::from_center_size(area.center(), Vec2::splat(22.)));
            return;
        }
        let mut button = Rect::from_center_size(area.center(), vec2(182., 38.));
        if !at_end && !ui.is_rect_visible(area) {
            return;
        }
        let Some(target) = self.page_target() else {
            return;
        };
        // An X loader can remain stalled with only the original post.
        // After an unsuccessful explicit check, let the reader choose a
        // fresh visit. Never navigate on a wheel event or discard replies.
        let initial_retry =
            self.view == View::Thread && self.posts.len() == 1 && self.x.pages.retry;
        if initial_retry && self.page_source(&target).is_some() {
            let half = ((area.width() - 12.) * 0.5).min(146.);
            let offset = vec2(half * 0.5 + 5., 0.);
            let size = vec2(half, 38.);
            if pill(
                ui,
                Rect::from_center_size(area.center() - offset, size),
                "Check replies",
                true,
            ) {
                self.jump_to_replies();
            } else if pill(
                ui,
                Rect::from_center_size(area.center() + offset, size),
                "Reload post",
                false,
            ) {
                self.refresh(false);
            }
            return;
        }
        if self.page_source(&target).is_none() {
            let caption = if initial_retry {
                "Reload post"
            } else {
                "Reload this view"
            };
            if pill(ui, button, caption, false) {
                self.refresh(false);
            }
            return;
        }
        let retry = self.x.pages.retry;
        let caption = if retry {
            if self.view == View::Thread {
                centered(
                    ui,
                    area.center() - vec2(0., 21.),
                    "No new replies loaded",
                    14.,
                    false,
                    GREY,
                );
                button = button.translate(vec2(0., 12.));
            }
            "Check again"
        } else if self.view == View::Thread && self.posts.len() == 1 {
            "Load replies"
        } else if self.view == View::Thread {
            "Load more replies"
        } else {
            "Load older posts"
        };
        if fresh_scroll || (!older_visible && pill(ui, button, caption, false)) {
            self.next_posts();
            if home && fresh_scroll && self.home_paging() {
                self.checkpoint(
                    if page_keys && Self::fresh_feed_key(ui.ctx(), Key::PageDown) {
                        "Page Down requested older Home posts"
                    } else {
                        "Scroll requested older Home posts"
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post_sample(id: &str, replies: u64, pending: bool) -> zitter_api::account::Snapshot {
        parse_snapshot(&serde_json::json!({
            "path":"/artist/status/42","account":{"handle":"reader","id":"7"},
            "thread_pending":pending,
            "posts":[{"id":id,"text":"Visible body","author":{"handle":"artist","name":"Artist"},
            "created_at":"2026-02-19T11:00:00Z","replies":replies}]
        }).to_string()).unwrap()
    }

    #[test]
    fn one_portrait_wait_never_extends_or_advances_the_page() {
        let now = Instant::now();
        let mut job = Read::replies("42".into(), true, now);
        job.stage = Stage::Scrolled;
        let rows = post_sample("42", 0, false).posts;
        let deadline = job.deadline;
        assert!(!job.wait_for_portraits(now, &rows, &rows));
        assert!(!job.wait_for_portraits(deadline, &[], &rows));
        assert!(job.wait_for_portraits(now, &[], &rows));
        assert!(!job.wait_for_portraits(job.sample, &[], &rows));
        assert_eq!(job.stage, Stage::Scrolled);
        assert_eq!(job.deadline, deadline);
    }

    #[test]
    fn probing_does_not_invalidate_the_home_update_signal() {
        let mut pages = Pager::default();
        let mut read = Read::replies("88".into(), false, Instant::now());
        read.stage = Stage::Probe;
        read.target = Pane::Feed {
            source: Source::Home,
            append: true,
        };
        read.position = View::Timeline;
        pages.active = Some(read);
        assert!(pages.home_at_top() && !pages.can_replace_home());
        pages.cancel();
        assert!(pages.home_at_top() && pages.can_replace_home());
        pages.home_paged = true;
        assert!(!pages.home_at_top() && !pages.can_replace_home());
    }

    #[test]
    fn backing_out_of_a_thread_releases_the_reader_only_on_settled_home() {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account = post_sample("42", 0, false).account;
        app.posts = post_sample("42", 0, false).posts;
        app.next = Some("visible".into());
        app.x.pages.home_paged = true;
        app.show_lookup(
            "https://x.com/artist/status/88".into(),
            Page {
                posts: post_sample("88", 2, false).posts,
                next: Some("visible".into()),
            },
            false,
        );
        assert!(!app.settled_on_home());
        app.x.pages.active = Some(Read::replies("88".into(), true, Instant::now()));
        app.back();
        assert!(app.settled_on_home());
        assert_eq!(app.posts[0].id, "42");
        assert_eq!(app.next.as_deref(), Some("visible"));
        assert!(app.x.pages.home_paged && !app.to_top);
        assert!(!app.cached_feed_uses("/artist/status/88"));
        assert!(app.browser_requests.is_empty());

        app.view = View::Feed(0);
        assert!(app.settled_on_home());
        app.source = Source::Profile;
        assert!(!app.settled_on_home());
        app.source = Source::Home;
        app.x.pane = Some(Pane::CheckAccount);
        assert!(!app.settled_on_home());
        app.x.pane = None;
        app.inline_video = Some(app.video_selection("42".into(), "artist".into(), false));
        assert!(!app.settled_on_home());
        app.inline_video = None;
        app.alerts.suspend();
        assert!(!app.settled_on_home());
    }

    #[test]
    fn returning_home_preserves_cached_profile_tabs_and_mentions_only() {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.account.handle = "reader".into();
        assert!(!app.cached_feed_uses("/reader"));
        assert!(!app.cached_feed_uses("/notifications/mentions"));
        for source in [Source::Profile, Source::Mentions] {
            app.cache.insert(
                source,
                Page {
                    posts: post_sample("42", 0, false).posts,
                    next: Some("visible".into()),
                },
            );
        }
        for path in [
            "/READER",
            "/reader/media",
            "/reader/with_replies",
            "/reader/likes",
            "/notifications/mentions",
        ] {
            assert!(app.cached_feed_uses(path), "{path}");
        }
        for path in ["/home", "/artist", "/artist/media", "/reader/status/42"] {
            assert!(!app.cached_feed_uses(path), "{path}");
        }
    }

    #[test]
    fn paging_key_requires_a_fresh_unmodified_press() {
        let ctx = Context::default();
        let press = |key: Key, modifiers: Modifiers, pressed: bool| {
            let mut fresh = false;
            let input = RawInput {
                focused: true,
                modifiers,
                events: vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| fresh = App::fresh_feed_key(ctx, Key::J));
            fresh
        };
        assert!(press(Key::J, Modifiers::NONE, true));
        assert!(!press(Key::J, Modifiers::NONE, true));
        assert!(!press(Key::J, Modifiers::NONE, false));
        assert!(!press(Key::J, Modifiers::CTRL, true));
        assert!(!press(Key::V, Modifiers::NONE, true));
    }

    #[test]
    fn paging_keyboard_follows_the_selected_row_without_stealing_a_new_selection() {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account = post_sample("42", 0, false).account;
        app.posts = post_sample("42", 0, false).posts;
        app.posts.extend(post_sample("43", 0, false).posts);
        app.selected = Some(0);
        app.scroll_to = false;
        app.finish_home_selection("43");
        assert!(!app.scroll_to && app.selected == Some(0));
        app.selected = Some(1);
        app.finish_home_selection("43");
        assert!(!app.scroll_to && app.selected == Some(1));
        app.posts.extend(post_sample("44", 0, false).posts);
        app.search_active = true;
        app.finish_home_selection("43");
        assert!(!app.scroll_to && app.selected == Some(1));
        app.search_active = false;
        app.finish_home_selection("43");
        assert!(app.scroll_to && app.selected == Some(2));
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn overlap_recovery_is_bounded_to_one_step_on_confirmed_home_rows() {
        let mut stage = Stage::Probe;
        assert!(!stage.should_advance(false, false));
        assert!(stage.should_advance(true, true));
        assert!(!stage.should_advance(true, true));
        assert!(!stage.should_advance(false, false));
        assert!(!stage.should_advance(true, true));
        assert!(stage.should_advance(true, true));
        assert_eq!(stage, Stage::HomeRecovery);
        for _ in 0..12 {
            assert!(!stage.should_advance(true, true));
        }
        let mut other = Stage::Probe;
        assert!(other.should_advance(true, false));
        for _ in 0..12 {
            assert!(!other.should_advance(true, false));
        }
    }

    #[test]
    fn wheel_input_only_pages_inside_the_focused_feed() {
        let area = rect(0., 0., 600., 700.);
        let feed = rect(180., 70., 300., 600.);
        let sample = |pos, focused, dy| {
            let ctx = Context::default();
            let raw = RawInput {
                screen_rect: Some(area),
                focused,
                events: vec![
                    Event::PointerMoved(pos),
                    Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta: vec2(0., dy),
                        modifiers: Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let mut out = None;
            let _ = ctx.run(raw, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    ui.set_clip_rect(feed);
                    out = Some(feed_scroll(ui, true));
                });
            });
            out.unwrap()
        };
        assert_eq!(sample(feed.center(), true, -64.), (-64., true));
        assert_eq!(sample(feed.center(), true, 36.), (36., true));
        assert_eq!(sample(pos2(75., 250.), true, -64.), (0., false));
        assert_eq!(sample(feed.center(), false, -64.), (0., false));
    }

    #[test]
    fn home_prefetch_starts_a_screen_early_and_retries_only_near_the_end() {
        assert!(in_load_range(true, false, 650., 700.));
        assert!(!in_load_range(true, false, 710., 700.));
        assert!(!in_load_range(true, false, 1000., 1800.));
        assert!(!in_load_range(true, true, 650., 700.));
        assert!(in_load_range(true, true, 30., 700.));
        assert!(!in_load_range(false, false, 650., 700.));
        assert!(in_load_range(false, false, 30., 700.));
        assert!(!in_load_range(false, true, -10., 700.));
    }

    #[test]
    fn continuous_scrolling_can_cross_a_new_page_without_triggering_an_idle_load() {
        let mut gesture = ScrollGesture::default();
        let start = Instant::now();
        assert!(gesture.reaches_end(start, -80., true, true));
        gesture.home_appended();
        // A tiny append still on screen cannot cause a cascade.
        assert!(!gesture.reaches_end(start, -8., true, true));
        assert!(!gesture.reaches_end(start, 0., false, true));
        assert!(!gesture.reaches_end(start, 0., true, true));
        assert!(!gesture.reaches_end(start, -40., false, true));
        assert!(gesture.reaches_end(start, -60., true, true));
        assert!(!gesture.reaches_end(start, -40., true, true));
    }

    #[test]
    fn a_timeout_needs_another_scroll_and_never_retries_on_its_own() {
        let mut gesture = ScrollGesture::default();
        let start = Instant::now();
        assert!(gesture.reaches_end(start, -40., true, true));
        let after = start + Duration::from_secs(7);
        assert!(!gesture.reaches_end(after, 0., true, true));
        assert!(!gesture.reaches_end(after, 10., true, true));
        assert!(gesture.reaches_end(after, -20., true, true));
        assert!(!gesture.reaches_end(after, -20., true, true));
    }

    #[test]
    fn a_trackpad_fling_can_reach_the_footer_a_frame_late_but_cannot_chain_requests() {
        let mut gesture = ScrollGesture::default();
        let start = Instant::now();
        let mut wheel = |ms, dy, near, enabled| {
            gesture.reaches_end(start + Duration::from_millis(ms), dy, near, enabled)
        };
        assert!(!wheel(0, 0., true, true));
        assert!(!wheel(10, -100., false, true));
        assert!(wheel(20, 0., true, true));
        for ms in (30..1200).step_by(30) {
            assert!(!wheel(ms, -3., true, true));
        }
        assert!(!wheel(1600, -10., true, false));
        assert!(!wheel(1640, -1., true, true));
        assert!(!wheel(2000, -100., false, true));
        assert!(!wheel(2050, 5., true, true));
        assert!(!wheel(2060, 0., true, true));
        assert!(wheel(2400, -40., true, true));
    }

    #[test]
    fn page_classifier_distinguishes_conflicts_late_results_and_true_end() {
        let initial = post_sample("42", 6, false).posts;
        let parents = post_sample("21", 2, false).posts;
        let mut page = post_sample("42", 6, false);
        assert_eq!(reply_sample(&initial, &parents, &page), Sample::Duplicate);
        page.posts.extend(parents.clone());
        page.thread_pending = true;
        assert_eq!(reply_sample(&initial, &parents, &page), Sample::Pending);
        page.posts.extend(post_sample("88", 0, false).posts);
        assert_eq!(
            reply_sample(&initial, &parents, &page),
            Sample::Fresh { ended: false }
        );
        page.thread_pending = false;
        page.thread_ended = true;
        assert_eq!(
            reply_sample(&initial, &parents, &page),
            Sample::Fresh { ended: true }
        );
        page.posts[0].author.handle = "stranger".into();
        assert_eq!(reply_sample(&initial, &parents, &page), Sample::Invalid);
        page.posts.clear();
        assert_eq!(reply_sample(&initial, &parents, &page), Sample::End);
        page.thread_ended = false;
        assert_eq!(reply_sample(&initial, &parents, &page), Sample::Empty);
        page.thread_pending = true;
        assert_eq!(reply_sample(&initial, &parents, &page), Sample::Empty);
    }

    #[test]
    fn covered_home_discards_unpainted_rows_and_resumes_the_same_step() {
        let start = Instant::now();
        let mut job = Read::replies("42".into(), true, start);
        job.position = View::Timeline;
        job.stage = Stage::Scrolled;
        job.exposure = Some(Exposure::new(start));
        let (tx, rx) = mpsc::channel();
        job.response = Some(rx);
        let wake = start + Duration::from_secs(35);
        assert!(job.defer(start, false));
        assert!(tx.send(Ok("unpainted".into())).is_err());
        assert!(!job.defer(wake, true));
        assert_eq!(job.stage, Stage::Scrolled);
        assert_eq!(job.sample, wake + Duration::from_millis(500));
        assert_eq!(job.deadline, wake + Duration::from_secs(9));
        assert!(
            job.exposure
                .unwrap()
                .expired(start + Duration::from_secs(121))
        );
    }

    #[test]
    fn sleeping_mac_resumes_with_only_the_remaining_reply_reads_after_layout() {
        let start = Instant::now();
        let wake = start + Duration::from_secs(8 * 3600);
        let mut job = Read::replies("42".into(), true, start);
        let (tx, rx) = mpsc::channel();
        job.response = Some(rx);
        assert!(job.defer(start + Duration::from_secs(1), false));
        assert!(tx.send(Ok("late".into())).is_err());
        assert!(job.defer(wake, false));
        assert!(!job.exposure.as_ref().unwrap().expired(wake));
        assert!(!job.defer(wake, true));
        assert_eq!(job.sample, wake + Duration::from_millis(500));
        assert_eq!(job.stage, Stage::Replies(3));
        assert_eq!(job.deadline, wake + Duration::from_secs(8));
        assert!(job.continuation.is_none() && job.response.is_none());
        assert!(!job.defer(wake + Duration::from_millis(100), true));
        assert_eq!(job.sample, wake + Duration::from_millis(500));
    }

    #[test]
    fn interrupted_final_probe_cannot_restart_a_reply_read() {
        let start = Instant::now();
        for stage in [Stage::CheckEmpty, Stage::Replies(1)] {
            let mut job = Read::replies("42".into(), true, start);
            job.stage = stage;
            job.response = Some(mpsc::channel().1);
            assert!(job.defer(start, false));
            let wake = start + Duration::from_secs(1000);
            assert!(!job.defer(wake, true));
            assert!(job.deadline <= wake);
        }
    }

    #[test]
    fn a_replies_jump_reuses_a_pending_observation_and_cannot_replay_a_scroll() {
        let start = Instant::now();
        let mut job = Read::replies("42".into(), true, start);
        let target = job.target.clone();
        let (tx, rx) = mpsc::channel();
        job.response = Some(rx);
        let other = Pane::Thread {
            id: "43".into(),
            append: true,
        };
        assert!(!job.request_replies(&other, start));
        assert!(job.request_replies(&target, start));
        assert!(job.exposure.is_none());
        assert_eq!(job.stage, Stage::Probe);
        assert!(!job.request_replies(&target, start));
        tx.send(Ok("response".into())).unwrap();
        assert_eq!(
            job.response.take().unwrap().try_recv().unwrap().unwrap(),
            "response"
        );
        assert_eq!(
            job.continuation
                .as_mut()
                .unwrap()
                .observe(start, Sample::Duplicate),
            Step::Scroll
        );
        job.stage = Stage::Advancing;
        assert!(!job.request_replies(&target, start));
        assert_eq!(job.deadline, start + Duration::from_secs(6));
    }

    #[test]
    fn delayed_replies_only_sample_the_same_document_and_stop_after_four_checks() {
        let now = Instant::now();
        let mut job = Read::replies("42".into(), true, now);
        let mut root = post_sample("42", 3, false).posts.remove(0);
        assert_eq!(job.sample - now, Duration::from_millis(650));
        let pending = post_sample("42", 3, true);
        for left in (1..=4).rev() {
            assert_eq!(job.stage, Stage::Replies(left));
            let at = job.sample;
            assert!(!job.confirmed_empty(&mut root, &pending));
            assert_eq!(job.resample(at), left > 1);
            if left > 1 {
                assert!(job.sample > at && job.sample < job.deadline);
            }
            assert!(job.waiting() && job.response.is_none());
        }
        let mut stale = Read::replies("42".into(), true, now);
        assert!(!stale.resample(stale.deadline));
    }

    #[test]
    fn a_different_author_cannot_close_the_thread_or_change_the_reply_count() {
        let mut job = Read::replies("42".into(), false, Instant::now());
        let mut root = post_sample("42", 0, false).posts.remove(0);
        let mut incoming = post_sample("42", 14, false);
        incoming.thread_ended = true;
        incoming.posts[0].author.handle = "another".into();
        assert!(!job.confirmed_empty(&mut root, &incoming));
        assert_eq!(root.replies, 0);
        assert_eq!(job.stage, Stage::CheckEmpty);
    }

    #[test]
    fn provisional_empty_thread_checks_once_unless_x_reports_delayed_replies() {
        let mut job = Read::replies("42".into(), false, Instant::now());
        let mut root = post_sample("42", 0, false).posts.remove(0);
        assert!(!job.confirmed_empty(&mut root, &post_sample("89", 8, false)));
        assert_eq!(root.replies, 0);
        assert!(job.confirmed_empty(&mut root, &post_sample("42", 0, false)));
        assert!(!job.resample(job.sample));
        let mut job = Read::replies("42".into(), false, Instant::now());
        assert!(!job.confirmed_empty(&mut root, &post_sample("42", 9, true)));
        assert_eq!(root.replies, 9);
        assert!(job.resample(job.sample));
        assert_eq!(job.stage, Stage::Replies(3));
        assert!(!job.confirmed_empty(&mut root, &post_sample("42", 0, false)));
        assert_eq!(root.replies, 9);
    }

    #[test]
    fn late_replies_cannot_replace_a_newer_thread_or_clear_an_active_editor() {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.view = View::Thread;
        app.lookup = "https://x.com/artist/status/42".into();
        app.posts = post_sample("42", 1, false).posts;
        app.to_top = false;
        app.search_active = true;
        let id = Id::new("active-reply");
        ctx.memory_mut(|m| m.request_focus(id));
        let target = app.page_target().unwrap();
        app.import_page(target, post_sample("88", 0, false), false)
            .unwrap();
        assert_eq!(app.posts.len(), 2);
        assert_eq!(app.posts[0].id, "42");
        assert_eq!(app.posts[1].id, "88");
        assert!(app.search_active && !app.to_top && ctx.memory(|m| m.has_focus(id)));

        let mut stale = Read::replies("42".into(), true, Instant::now());
        let (tx, rx) = mpsc::sync_channel(1);
        stale.response = Some(rx);
        app.x.pages.active = Some(stale);
        app.lookup = "https://x.com/artist/status/99".into();
        app.poll_pages(&ctx);
        assert!(app.x.pages.active.is_none());
        assert!(tx.send(Ok("late".into())).is_err());
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn a_stalled_first_page_can_only_reload_the_post_on_an_explicit_click() {
        let ctx = Context::default();
        configure(&ctx);
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.view = View::Thread;
        app.lookup = "https://x.com/artist/status/42".into();
        app.posts = post_sample("42", 4, true).posts;
        app.next = Some("visible".into());
        app.x.pages.retry = true;
        click_explicit_reload(&mut app, &ctx);
        assert_eq!(
            app.x.pane,
            Some(Pane::Thread {
                id: "42".into(),
                append: false,
            })
        );
        assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn scrolling_a_cached_profile_cannot_navigate_until_an_explicit_reload() {
        let ctx = Context::default();
        configure(&ctx);
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.view = View::Profile;
        app.source = Source::Profile;
        click_explicit_reload(&mut app, &ctx);
        assert_eq!(
            app.x.pane,
            Some(Pane::Feed {
                source: Source::Profile,
                append: false
            })
        );
        assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
    }

    fn click_explicit_reload(app: &mut App, ctx: &Context) {
        let area = rect(0., 0., 480., 80.);
        let pos = area.center();
        let draw = |app: &mut App, event: Event| {
            let raw = RawInput {
                screen_rect: Some(area),
                focused: true,
                events: vec![Event::PointerMoved(pos), event],
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    app.paging_footer(ui, area, false);
                });
            });
        };
        for _ in 0..3 {
            draw(
                app,
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0., -42.),
                    modifiers: Modifiers::NONE,
                },
            );
            assert!(app.x.pages.active.is_none() && app.x.pane.is_none());
        }
        for pressed in [true, false] {
            draw(
                app,
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            );
        }
        assert!(app.x.pane.is_some() && app.browser_requests.is_empty());
    }
}
