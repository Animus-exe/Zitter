//! Each Repost press fixes the post, owner and direction before resolving its
//! permalink. The response may open one matching menu on the isolated page.
//! Bookmark changes still require the separate native review.
use super::*;
use crate::dialogs::{divider, identity, note, row};
use zitter_api::manual::{RepostStep, bookmark_script, repost_script};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Repost,
    Bookmark,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Inspect,
    Ready,
    Opening,
    Menu,
    Sending,
    Failed,
}

pub(crate) struct Review {
    post: Post,
    kind: Kind,
    account: Author,
    origin: Option<Id>,
    observed: Option<bool>,
    path: String,
    wanted: bool,
    web: Option<webkit::Surface>,
    phase: Phase,
    pending: Option<(RepostStep, ResultRx<String>)>,
    next: Instant,
    deadline: Instant,
    matches: u8,
    problem: Option<&'static str>,
}

const UNKNOWN: &str = "X hasn’t confirmed the change. Check its current state before trying again.";
const MISSING: &str = "X didn’t show an available action for this post. Nothing was sent.";
const CHANGED: &str = "The account or post changed. Check the post again.";
const REPOSTS_OFF: &str = "Turn on “Repost & undo” in Settings → Access to X.";
const FAILURE_TIME: Duration = Duration::from_secs(10);

impl Review {
    fn new(post: Post, kind: Kind, account: Author) -> Result<Self, String> {
        let now = Instant::now();
        let path = format!("/{}/status/{}", post.author.handle, post.id);
        let review = Self {
            post,
            account,
            origin: None,
            observed: None,
            kind,
            path,
            wanted: true,
            web: None,
            phase: Phase::Inspect,
            pending: None,
            next: now + Duration::from_millis(420),
            deadline: now + Duration::from_secs(15),
            matches: 0,
            problem: None,
        };
        review.script(RepostStep::Inspect)?;
        Ok(review)
    }
    fn repost(app: &App, post: &Post) -> Result<Self, String> {
        let mut action = Self::new(post.clone(), Kind::Repost, app.account.clone())?;
        action.wanted = !app.reposted.contains(&post.id);
        action.origin = Some(app.repost_view());
        Ok(action)
    }
    fn same_target(&self, app: &App) -> bool {
        if self.kind == Kind::Bookmark {
            return app.dialog == Dialog::Repost
                && app
                    .target
                    .as_ref()
                    .is_some_and(|p| conversation::same_post(p, &self.post));
        }
        app.dialog == Dialog::None
            && app.desk == Desk::Feed
            && app.welcome.is_none()
            && app.view != View::Drafts
            && !app.x.updates.refreshing()
            && !app.heart_in_flight()
            && !app.follow_in_flight()
            && app.manual.editor.is_none()
            && !app.browser_feed.pasted.contains(&self.post.id)
            && self.origin == Some(app.repost_view())
            && app.reposted.contains(&self.post.id) != self.wanted
            && app
                .keyboard_posts()
                .iter()
                .any(|p| conversation::same_post(p, &self.post))
    }
    fn current(&self, app: &App) -> bool {
        if !app.can_interact()
            || !app.thread_session()
            || !app.share_enabled(self.kind)
            || !self
                .account
                .handle
                .eq_ignore_ascii_case(&app.account.handle)
            || self.account.id != app.account.id
        {
            return false;
        }
        // Once submitted, a result check cannot change X. Allow the reader
        // to move on to another post without losing the confirmed state.
        if self.kind == Kind::Repost && self.phase == Phase::Sending {
            return true;
        }
        self.same_target(app)
            && (self.kind == Kind::Bookmark
                || app.ctx.input(|i| {
                    i.focused
                        && i.viewport().focused != Some(false)
                        && i.viewport().minimized != Some(true)
                        && !i.viewport().close_requested()
                }))
    }
    fn script(&self, step: RepostStep) -> Result<String, String> {
        let account = &self.account.handle;
        let owner = &self.account.id;
        let id = &self.post.id;
        let handle = &self.post.author.handle;
        match self.kind {
            Kind::Repost => repost_script(account, owner, id, handle, self.wanted, step),
            Kind::Bookmark => bookmark_script(
                account,
                owner,
                id,
                handle,
                self.wanted,
                step == RepostStep::Activate,
            ),
        }
    }
    fn loaded(&self) -> Option<&webkit::Surface> {
        self.web.as_ref().filter(|web| {
            !web.loading()
                && web
                    .path()
                    .is_some_and(|p| p.eq_ignore_ascii_case(&self.path))
        })
    }
    fn in_flight(&self) -> bool {
        match self.kind {
            Kind::Repost => self.phase != Phase::Failed,
            Kind::Bookmark => self.phase == Phase::Sending,
        }
    }
    fn interrupted(&self) -> &'static str {
        if matches!(self.phase, Phase::Sending | Phase::Opening) {
            UNKNOWN
        } else {
            CHANGED
        }
    }
    fn fail(&mut self, message: &'static str) {
        self.problem = Some(message);
        self.phase = Phase::Failed;
        self.pending = None;
        self.web = None;
        self.deadline = Instant::now() + FAILURE_TIME;
    }
    // Taking the step changes the phase before dispatch. Neither a redraw
    // nor a missing callback can reissue it.
    fn take_press(&mut self, now: Instant) -> Option<RepostStep> {
        if self.pending.is_some() || now >= self.deadline {
            return None;
        }
        let (phase, step) = match (self.kind, self.phase) {
            (Kind::Repost, Phase::Ready) => (Phase::Opening, RepostStep::Activate),
            (Kind::Repost, Phase::Menu) => (Phase::Sending, RepostStep::Confirm),
            (Kind::Bookmark, Phase::Ready) => (Phase::Sending, RepostStep::Activate),
            _ => return None,
        };
        self.phase = phase;
        self.deadline = now + Duration::from_secs(if phase == Phase::Opening { 5 } else { 12 });
        Some(step)
    }
    fn dispatch(&mut self, app: &App, now: Instant) {
        if app.ctx.input(|i| i.focused)
            && self.current(app)
            && let Some(step) = self.take_press(now)
            && let Some(web) = self.loaded()
            && let Ok(script) = self.script(step)
        {
            self.pending = Some((step, manual::observe(web, &script, &app.ctx)));
        } else {
            self.fail(CHANGED);
        }
    }
    fn read_step(&self) -> Option<RepostStep> {
        if self.pending.is_some() {
            return None;
        }
        match self.phase {
            Phase::Inspect => Some(RepostStep::Inspect),
            Phase::Opening | Phase::Sending => Some(RepostStep::Check),
            _ => None,
        }
    }
    fn accept(&mut self, step: RepostStep, result: &str, now: Instant) -> bool {
        use Phase::*;
        use RepostStep::*;
        let inspect = self.phase == Phase::Inspect && step == RepostStep::Inspect;
        if inspect {
            match (self.kind, result) {
                (Kind::Repost, "original" | "reposted") => {
                    // The first paint can have a placeholder toggle. Require
                    // two consistent reads and never reverse the pressed intent.
                    let on = result == "reposted";
                    if self.observed != Some(on) || now < self.next {
                        self.observed = Some(on);
                        self.next = now + Duration::from_millis(420);
                        return false;
                    }
                    if on == self.wanted {
                        return true;
                    }
                }
                (Kind::Bookmark, "ready") => self.wanted = true,
                (Kind::Bookmark, "matched") => self.wanted = false,
                (Kind::Repost, "account") if self.observed.is_some() => {
                    self.fail(CHANGED);
                    return false;
                }
                (_, "account" | "missing") => {
                    self.observed = None;
                    self.next = now + Duration::from_millis(500);
                    return false;
                }
                _ => {
                    self.fail(MISSING);
                    return false;
                }
            }
            self.phase = Ready;
            if self.kind == Kind::Bookmark {
                self.deadline = now + Duration::from_secs(90);
            }
            return false;
        }
        match (self.phase, step, result) {
            (Opening, Activate, "activated") if self.kind == Kind::Repost => (),
            (Opening, Check, "menu") if self.kind == Kind::Repost => {
                self.matches = 0;
                self.phase = Menu;
            }
            (Sending, Confirm, "pressed") if self.kind == Kind::Repost => (),
            (Sending, Activate, "pressed") if self.kind == Kind::Bookmark => (),
            (Opening, Activate, "matched") | (Sending, Confirm, "matched")
                if self.kind == Kind::Repost =>
            {
                self.phase = Sending;
                self.matches = 1;
            }
            (Sending, Activate, "matched") if self.kind == Kind::Bookmark => return true,
            (Opening | Sending, Check, "matched") => {
                self.phase = Sending;
                self.matches += 1;
                if self.matches >= 2 {
                    return true;
                }
            }
            (Opening | Sending, Check, "pending" | "missing" | "ready" | "unavailable") => {
                self.matches = 0
            }
            (_, _, "account" | "mismatch") => self.fail(CHANGED),
            (Opening, Check, "ambiguous") => {
                self.fail("X didn’t show a single matching repost option.")
            }
            (_, Check, _) => self.fail(UNKNOWN),
            _ => self.fail(MISSING),
        }
        self.next = now + Duration::from_millis(if self.matches == 0 { 270 } else { 750 });
        false
    }
}
impl App {
    fn repost_view(&self) -> Id {
        Id::new((
            &self.x.profile,
            self.view,
            self.source,
            &self.lookup,
            &self.x.home_tab,
            self.profile_tab(),
            self.remote_bookmarks(),
        ))
    }
    pub(crate) fn direct_repost(&mut self, post: &Post) {
        if self.sharing_in_flight() || self.dialog != Dialog::None || !self.signed_in() {
            return;
        }
        let Ok(mut action) = Review::repost(self, post) else {
            return;
        };
        if !self.allow_reposts() {
            action.fail(REPOSTS_OFF);
        } else if !action.current(self) {
            action.fail(CHANGED);
        } else {
            self.checkpoint("Repost control received a user press");
        }
        self.share_action = Some(action);
        self.ctx.request_repaint();
    }
    pub(crate) fn repost_busy(&self, id: &str) -> bool {
        self.share_action
            .as_ref()
            .is_some_and(|s| s.kind == Kind::Repost && s.post.id == id && s.in_flight())
    }
    pub(crate) fn repost_status(&self, id: &str) -> Option<&str> {
        self.share_action
            .as_ref()
            .filter(|s| s.kind == Kind::Repost && s.post.id == id && Instant::now() < s.deadline)?
            .problem
    }
    fn share_enabled(&self, kind: Kind) -> bool {
        match kind {
            Kind::Repost => self.allow_reposts(),
            Kind::Bookmark => self.allow_x_bookmarks(),
        }
    }
    pub(crate) fn open_share_action(&mut self, post: Post, kind: Kind) {
        if kind == Kind::Repost {
            self.direct_repost(&post);
            return;
        }
        if self.sharing_in_flight() {
            return;
        }
        if !self.can_interact() {
            self.notify("Reconnect your account to update this post.");
            return;
        }
        self.close_dialog();
        self.error = None;
        let Ok(review) = Review::new(post.clone(), kind, self.account.clone()) else {
            self.notify("Select an available X post.");
            return;
        };
        self.target = Some(post);
        self.share_action = Some(review);
        self.dialog = Dialog::Repost;
        self.ctx.request_repaint();
    }
    pub(crate) fn sharing_in_flight(&self) -> bool {
        self.share_action.as_ref().is_some_and(Review::in_flight)
    }
    pub(crate) fn share_title(&self) -> &'static str {
        "X bookmarks"
    }
    pub(crate) fn share_dialog(&mut self, ui: &mut Ui) {
        let Some(action) = self
            .share_action
            .as_ref()
            .filter(|a| a.kind == Kind::Bookmark)
        else {
            self.close_dialog();
            return;
        };
        let allowed = self.share_enabled(action.kind);
        identity(ui, &mut self.media, &self.account);
        Frame::NONE
            .stroke(Stroke::new(1., tone(ui, LINE)))
            .corner_radius(16)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new(format!("@{}", action.post.author.handle)).font(font(15., true)),
                );
                note(ui, clip(action.post.preview_text(), 220));
            });
        if !allowed {
            note(ui, "Turn on “Use X bookmarks” in Settings to save on X.");
            let r = row(ui, 42.);
            if pill(ui, r, "Open settings", true) {
                self.close_dialog();
                self.dialog = Dialog::Filters;
            }
            return;
        }
        if let Some(message) = action.problem {
            note(ui, message);
            let r = row(ui, 40.);
            if pill(ui, r, "Close", false) {
                self.close_dialog();
            }
            return;
        }
        let text = match (action.phase, action.wanted) {
            (Phase::Inspect, _) => "Checking this post…",
            (Phase::Sending, _) => "Checking the result with X…",
            (_, true) => "Save this post in your X bookmarks?",
            (_, false) => "Remove this post from your X bookmarks? Local copies stay on this Mac.",
        };
        note(ui, text);
        divider(ui);
        let r = row(ui, 42.);
        if action.phase == Phase::Inspect || action.in_flight() {
            Spinner::new().paint_at(ui, Rect::from_center_size(r.center(), Vec2::splat(22.)));
            return;
        }
        if pill(ui, rect(r.left(), r.top(), 108., 42.), "Cancel", false) {
            self.close_dialog();
        } else if pill(
            ui,
            rect(r.right() - 187., r.top(), 187., 42.),
            if action.wanted {
                "Bookmark on X"
            } else {
                "Remove from X"
            },
            true,
        ) {
            self.activate_share();
        }
    }
    fn activate_share(&mut self) {
        let Some(mut action) = self.share_action.take() else {
            return;
        };
        if action.kind == Kind::Bookmark && action.phase == Phase::Ready {
            action.dispatch(self, Instant::now());
        }
        self.share_action = Some(action);
        self.ctx.request_repaint();
    }
    pub(crate) fn poll_shared_actions(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let Some(mut action) = self.share_action.take() else {
            return;
        };
        let direct = action.kind == Kind::Repost;
        let now = Instant::now();
        if !direct && self.dialog != Dialog::Repost {
            return;
        }
        if action.phase == Phase::Failed {
            if direct {
                if now >= action.deadline {
                    return;
                }
                ctx.request_repaint_after(action.deadline - now);
            }
            self.share_action = Some(action);
            return;
        }
        if !action.current(self) {
            action.fail(action.interrupted());
        } else if now >= action.deadline {
            action.fail(if action.phase == Phase::Inspect {
                MISSING
            } else {
                action.interrupted()
            });
        }
        if action.phase == Phase::Failed || (!direct && action.phase == Phase::Ready) {
            ctx.request_repaint_after(action.deadline.saturating_duration_since(now));
            self.share_action = Some(action);
            return;
        }
        if action.web.is_none() && action.phase == Phase::Inspect {
            let web = self
                .x
                .surface
                .as_ref()
                .expect("verified session")
                .companion(frame)
                .and_then(|web| {
                    web.stage();
                    web.load(&format!("https://x.com{}", action.path))?;
                    Ok(web)
                });
            match web {
                Ok(web) => action.web = Some(web),
                Err(_) => action.fail(MISSING),
            }
        }
        if let Some((step, rx)) = action.pending.take() {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => action.pending = Some((step, rx)),
                Ok(Ok(value)) if action.loaded().is_some() => {
                    if action.accept(step, &value, now) {
                        self.finish_share(action);
                        return;
                    }
                    if step == RepostStep::Inspect && action.phase == Phase::Ready {
                        self.checkpoint("Verified native action for selected post");
                    }
                    if direct && matches!(action.phase, Phase::Ready | Phase::Menu) {
                        action.dispatch(self, now);
                    }
                    if action.phase == Phase::Failed {
                        self.checkpoint("Selected action could not be verified");
                    }
                }
                _ => action.fail(action.interrupted()),
            }
        }
        if let Some(step) = action.read_step()
            && now >= action.next
            && let Some(web) = action.loaded()
            && let Ok(script) = action.script(step)
        {
            action.pending = Some((step, manual::observe(web, &script, ctx)));
        }
        self.share_action = Some(action);
        ctx.request_repaint_after(Duration::from_millis(165));
    }
    fn finish_share(&mut self, action: Review) {
        match action.kind {
            Kind::Repost => {
                if self.reposted.contains(&action.post.id) != action.wanted {
                    self.apply(Update::Reacted(
                        action.post.id,
                        Reaction::Repost,
                        action.wanted,
                    ));
                }
                self.cache.remove(&Source::Profile);
                self.x.own_tabs = Default::default();
                self.checkpoint("X reported the selected repost state");
            }
            Kind::Bookmark => {
                self.close_dialog();
                self.x_bookmarks.confirmed(action.post, action.wanted);
                self.notify(if action.wanted {
                    "Bookmarked on X"
                } else {
                    "Removed from X bookmarks"
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RepostStep::{Activate, Check, Confirm, Inspect};

    fn fixture(kind: Kind) -> Review {
        let mut owner = demo_user();
        owner.handle = "reader".into();
        owner.id = "42".into();
        let mut post = examples().remove(0);
        post.id = "2006696907371447506".into();
        post.author.handle = "writer".into();
        Review::new(post, kind, owner).unwrap()
    }

    #[test]
    fn one_direction_one_activation_and_one_bound_choice_per_press() {
        for (initial, wanted) in [("original", true), ("reposted", false)] {
            let mut action = fixture(Kind::Repost);
            action.wanted = wanted;
            let now = Instant::now();
            assert_eq!(action.read_step(), Some(Inspect));
            assert!(!action.accept(Inspect, "missing", now));
            assert_eq!(action.read_step(), Some(Inspect));
            assert!(!action.accept(Inspect, initial, action.next));
            assert_eq!(action.take_press(now), None);
            let now = action.next;
            assert!(!action.accept(Inspect, initial, now));
            assert_eq!(action.wanted, wanted);
            assert_eq!(action.read_step(), None);
            assert_eq!(action.take_press(now), Some(Activate));
            assert_eq!(action.take_press(now), None);
            assert!(!action.accept(Activate, "activated", now));
            assert_eq!(action.read_step(), Some(Check));
            assert_eq!(action.take_press(now), None);
            assert!(!action.accept(Check, "menu", now));
            assert_eq!(action.phase, Phase::Menu);
            assert_eq!(action.read_step(), None);
            assert_eq!(action.take_press(now), Some(Confirm));
            assert_eq!(action.take_press(now), None);
            assert!(!action.accept(Confirm, "pressed", now));
            for status in ["pending", "matched", "pending", "matched"] {
                assert_eq!(action.read_step(), Some(Check));
                assert!(!action.accept(Check, status, now));
                assert_eq!(action.take_press(now), None);
            }
            assert!(action.accept(Check, "matched", now));
        }
    }

    #[test]
    fn stale_initial_toggle_cannot_invert_a_press_or_replay_a_menu() {
        for (initial, already, wanted) in [
            ("original", "reposted", true),
            ("reposted", "original", false),
        ] {
            let mut action = fixture(Kind::Repost);
            action.wanted = wanted;
            assert!(!action.accept(Inspect, initial, action.next));
            assert!(!action.accept(Inspect, already, action.next));
            assert_eq!(action.take_press(action.next), None);
            assert!(action.accept(Inspect, already, action.next));
            assert_eq!(action.wanted, wanted);
            assert_eq!(action.take_press(action.next), None);
        }
        let mut action = fixture(Kind::Repost);
        action.phase = Phase::Opening;
        assert!(!action.accept(Activate, "matched", action.next));
        assert_eq!(action.phase, Phase::Sending);
        assert!(!action.accept(Check, "menu", action.next));
        assert_eq!(action.take_press(action.next), None);
        assert_eq!(action.phase, Phase::Failed);
    }

    #[test]
    fn while_pending_or_expired_no_control_can_be_activated() {
        for phase in [Phase::Ready, Phase::Menu] {
            let mut action = fixture(Kind::Repost);
            action.phase = phase;
            action.pending = Some((Check, mpsc::channel().1));
            assert_eq!(action.take_press(Instant::now()), None);
            action.pending = None;
            assert_eq!(action.take_press(action.deadline), None);
        }
        let mut action = fixture(Kind::Repost);
        assert!(!action.accept(Inspect, "original", action.next));
        assert!(!action.accept(Inspect, "account", action.next));
        assert_eq!(action.problem, Some(CHANGED));
        assert_eq!(action.read_step(), None);
        assert_eq!(action.take_press(action.next), None);
    }

    #[test]
    fn disabled_repost_is_inline_and_an_in_flight_press_excludes_bookmarks() {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        let entry = fixture(Kind::Repost);
        app.account = entry.account;
        let post = entry.post;
        app.posts = vec![post.clone()];
        app.direct_repost(&post);
        assert_eq!(app.repost_status(&post.id), Some(REPOSTS_OFF));
        assert_eq!(app.repost_status("42"), None);
        assert!(!app.repost_busy(&post.id));
        assert!(app.dialog == Dialog::None && app.target.is_none());
        assert!(app.toast.is_none() && app.browser_requests.is_empty());
        app.share_action.as_mut().unwrap().deadline = Instant::now();
        assert!(app.repost_status(&post.id).is_none());
        let action = Review::repost(&app, &post).unwrap();
        assert!(action.same_target(&app));
        app.x.home_tab = Some("Following".into());
        assert!(!action.same_target(&app));
        app.x.home_tab = None;
        app.posts[0].author.handle = "other".into();
        assert!(!action.same_target(&app));
        app.posts[0].author.handle = "writer".into();
        app.reposted.insert(post.id.clone());
        assert!(!action.same_target(&app));
        app.share_action = Some(action);
        app.direct_repost(&post);
        app.open_share_action(post.clone(), Kind::Bookmark);
        assert!(app.repost_busy(&post.id) && !app.repost_busy("42"));
        assert!(app.share_action.as_ref().unwrap().wanted);
        assert!(app.dialog == Dialog::None && app.target.is_none());
        assert!(app.toast.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn no_retry_after_a_changed_or_ambiguous_target() {
        for (step, status) in [
            (Activate, "account"),
            (Check, "ambiguous"),
            (Confirm, "mismatch"),
        ] {
            let mut action = fixture(Kind::Repost);
            action.phase = if step == Confirm {
                Phase::Sending
            } else {
                Phase::Opening
            };
            assert!(!action.accept(step, status, Instant::now()));
            assert_eq!(action.phase, Phase::Failed);
            assert_eq!(action.read_step(), None);
            assert!(!action.in_flight());
        }
    }

    #[test]
    fn confirmed_counts_update_once_on_every_copy_and_gate_is_independent() {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.login.grant_for_test(true);
        assert!(!app.share_enabled(Kind::Repost));
        app.login.extras.reposts = true;
        assert!(app.share_enabled(Kind::Repost) && !app.share_enabled(Kind::Bookmark));
        let post = fixture(Kind::Repost).post;
        app.posts = vec![post.clone()];
        app.store.data.saved = app.posts.clone();
        app.x_bookmarks.posts = app.posts.clone();
        for want in [true, true, false, false] {
            let mut action = fixture(Kind::Repost);
            action.wanted = want;
            app.finish_share(action);
            assert_eq!(app.reposted.contains(&post.id), want);
            assert!(app.toast.is_none());
            for rows in [&app.posts, &app.store.data.saved, &app.x_bookmarks.posts] {
                assert_eq!(rows[0].reposts, post.reposts + u64::from(want));
                assert_eq!(rows[0].likes, post.likes);
            }
        }
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn x_bookmarks_are_explicit_and_preserve_local_saves() {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        let now = Instant::now();
        for (state, want) in [("ready", true), ("matched", false)] {
            let mut action = fixture(Kind::Bookmark);
            app.store.data.saved = vec![action.post.clone()];
            assert!(!action.accept(Inspect, state, now));
            assert_eq!(action.wanted, want);
            assert_eq!(action.read_step(), None);
            action.phase = Phase::Sending;
            assert!(!action.accept(Activate, "pressed", now));
            assert!(!action.accept(Check, "matched", now));
            assert!(action.accept(Check, "matched", now));
            app.finish_share(action);
            assert_eq!(app.x_bookmarks.posts.len(), usize::from(want));
            assert_eq!(app.store.data.saved.len(), 1);
        }
    }
}
