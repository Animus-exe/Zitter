//! A visible inbox and optional background alerts can share the initial read.
//! Only the native inbox can retain a cursor for user-requested older pages.
//! Visiting the notifications column can mark items as read on X.
use super::*;
use actions::Service;
use zeroize::Zeroizing;
use zitter_api::inbox::{Snapshot as ActivitySnapshot, parse_snapshot, probe_owner};

use column::{Cursor, observe_page};
use inbox::Earlier;

mod sidebar;

#[derive(Default)]
pub(super) struct Activity {
    owner: Option<Id>,
    covered: bool,
    // Keep the covered post behind the list until the user leaves it.
    // Restoring an evicted feed can involve a new account page load.
    pub(super) unwind: bool,
    cursor: Option<Cursor>,
    list: inbox::Inbox,
    requested: bool,
    visit: Option<Visit>,
}

pub(super) struct Visit {
    web: webkit::Surface,
    deadline: Instant,
    next: Instant,
    read: Option<ResultRx<Zeroizing<String>>>,
}

impl Visit {
    pub(super) fn start(frame: &eframe::Frame, source: &webkit::Surface) -> Result<Self, String> {
        let web = source.companion(frame)?;
        web.stage();
        web.load(&Service::Notifications.url(None)?)?;
        let now = Instant::now();
        Ok(Self {
            web,
            deadline: now + Duration::from_secs(20),
            next: now + Duration::from_millis(400),
            read: None,
        })
    }

    pub(super) fn poll(
        &mut self,
        ctx: &Context,
        owner: &Author,
    ) -> Result<Option<ActivitySnapshot>, String> {
        let now = Instant::now();
        let path = self.web.path();
        let on_page = !self.web.loading() && path.as_deref() == Some("/notifications");
        if !self.web.loading() && path.as_deref().is_some_and(webkit::login_path) {
            return Err(SESSION_ENDED.into());
        }
        if now >= self.deadline {
            return Err("Notifications took too long to load. Try refreshing.".into());
        }
        if let Some(rx) = self.read.as_ref() {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(self.deadline - now);
                    return Ok(None);
                }
                Ok(Ok(raw)) if on_page => {
                    if let Some(list) = parse_snapshot(&raw, &owner.handle)? {
                        return Ok(Some(list));
                    }
                }
                _ => (),
            }
            self.read = None;
            self.next = now + Duration::from_millis(600);
        }
        if on_page && now >= self.next {
            self.read = Some(observe_page(
                &self.web,
                &probe_owner(&owner.handle, &owner.id),
                ctx,
            ));
        }
        ctx.request_repaint_after(Duration::from_millis(250));
        Ok(None)
    }
}

pub(super) use zitter_api::inbox::OWNER_CHANGED;
pub(super) const SESSION_ENDED: &str = "Sign in again to check notifications.";

impl App {
    fn inbox_owner(&self) -> Id {
        Id::new((
            "notification-visit",
            &self.account.handle,
            &self.account.id,
            &self.x.profile,
        ))
    }

    // A thread/profile opened from here covers the inbox. Its Back button
    // restores the native rows without marking more X notifications read.
    pub(super) fn inbox_navigation(&mut self, next: Desk) {
        if self.activity.owner.is_none() {
            return;
        }
        if next == Desk::Prompt || self.desk == Desk::Prompt && next == self.grok_back {
            return;
        }
        if self.desk == Desk::Inbox && next == Desk::Inbox {
            return;
        }
        if self.desk != Desk::Inbox && self.desk != Desk::Prompt && !self.activity.covered {
            return;
        }
        if next == Desk::Feed
            && self.activity.list.has_rows()
            && matches!(self.x.pane, Some(Pane::Thread { .. } | Pane::Author { .. }))
        {
            self.activity.covered = true;
        } else {
            self.activity = Activity::default();
        }
    }

    pub(super) fn park_covered_inbox(&mut self) -> Option<Box<Activity>> {
        if !self.activity.covered || !self.valid_inbox() {
            return None;
        }
        let mut activity = std::mem::take(&mut self.activity);
        activity.visit = None;
        if activity.cursor.take().is_some() {
            activity.list.earlier = Earlier::Expired;
        }
        Some(Box::new(activity))
    }

    pub(super) fn uncover_inbox(&mut self) -> bool {
        if !self.activity.covered || !self.valid_inbox() {
            return false;
        }
        self.activity.covered = false;
        self.activity.unwind = true;
        self.workspace(Desk::Inbox);
        true
    }

    fn valid_inbox(&self) -> bool {
        self.signed_in()
            && self.login.scripting_allowed()
            && !self.alerts.suspended()
            && self.activity.owner == Some(self.inbox_owner())
    }

    /// An observed increase is a hint. Keep the reader's place and leave
    /// the decision to visit Notifications (and possibly mark it read) to them.
    pub(super) fn inbox_activity_hint(&mut self) -> bool {
        if !self.valid_inbox() {
            return false;
        }
        self.activity.list.new_activity();
        self.ctx.request_repaint();
        self.desk == Desk::Inbox
    }

    pub(super) fn inbox_busy(&self) -> bool {
        self.activity.requested || self.activity.visit.is_some()
    }

    pub(super) fn find_notification(&mut self) {
        if self.valid_inbox() && self.activity.list.has_rows() {
            self.activity.list.search();
        }
    }

    pub(super) fn inbox_shortcut(&mut self, ctx: &Context) -> bool {
        if self.desk != Desk::Inbox {
            return false;
        }
        let list = &mut self.activity.list;
        if ctx.input(|i| i.key_pressed(Key::Escape) && i.modifiers.is_none()) && list.close_search()
        {
            ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            return true;
        }
        if list.has_rows()
            && (ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F))
                || !ctx.wants_keyboard_input()
                    && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Slash)))
        {
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e, Event::Text(t) if t == "/"))
            });
            list.search();
            return true;
        }
        if !ctx.wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::R))
        {
            self.open_inbox();
            return true;
        }
        self.valid_inbox()
            && self.x.pane.is_none()
            && ctx.input(|input| input.focused && input.viewport().minimized != Some(true))
            && self
                .activity
                .list
                .shortcut(ctx, &self.store.data.muted_activity)
    }

    pub(super) fn open_inbox(&mut self) {
        if !self.signed_in() {
            return;
        }
        if self.desk == Desk::Inbox && self.valid_inbox() && self.inbox_busy() {
            return;
        }
        self.close_dialog();
        self.job = None;
        self.error = None;
        self.focus = false;
        self.workspace(Desk::Inbox);
        let owner = self.inbox_owner();
        if self.activity.owner != Some(owner) {
            self.activity = Activity {
                owner: Some(owner),
                ..Default::default()
            };
        }
        self.activity.cursor = None;
        self.activity.list.loading();
        if self.activity.visit.is_none() {
            self.activity.visit = self.take_inbox_visit();
        }
        self.activity.requested = self.activity.visit.is_none();
    }

    pub(super) fn poll_activity(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if self.activity.owner.is_none() {
            return;
        }
        if !self.valid_inbox() {
            self.activity = Activity::default();
            self.activity
                .list
                .failed("Open Home to verify your X account before checking notifications.".into());
            return;
        }
        if self.activity.cursor.as_ref().is_some_and(|c| c.idle(ctx)) {
            self.activity.cursor = None;
            self.activity.list.earlier = Earlier::Expired;
        }
        if self.desk != Desk::Inbox {
            return;
        }
        if self.x.pane.is_some() {
            // Never transfer a pending result across a session change.
            if self.activity.visit.take().is_some() {
                self.activity.requested = true;
            }
            return;
        }
        if std::mem::take(&mut self.activity.requested) {
            let visit = self
                .x
                .surface
                .as_ref()
                .ok_or_else(|| SESSION_ENDED.to_owned())
                .and_then(|main| Visit::start(frame, main));
            match visit {
                Ok(visit) => self.activity.visit = Some(visit),
                Err(error) => self.inbox_failed(error),
            }
        }
        if let Some(cursor) = &mut self.activity.cursor {
            if self.activity.list.earlier != Earlier::Loading
                || self.dialog != Dialog::None
                || !ctx.input(|i| i.focused && i.viewport().minimized != Some(true))
            {
                return;
            }
            match cursor.poll(ctx, &self.account, &mut self.activity.list) {
                Ok(outcome) => {
                    if matches!(outcome, Earlier::End | Earlier::Limit | Earlier::Expired) {
                        self.activity.cursor = None;
                    }
                    self.activity.list.earlier = outcome;
                }
                Err(column::AccountChanged) => {
                    self.alerts.suspend();
                    self.activity = Activity::default();
                    self.activity.list.failed(OWNER_CHANGED.into());
                }
            }
            return;
        }
        let Some(mut visit) = self.activity.visit.take() else {
            return;
        };
        match visit.poll(ctx, &self.account) {
            Ok(None) => self.activity.visit = Some(visit),
            Ok(Some(snapshot)) => {
                self.alerts.acknowledge(Service::Notifications);
                self.remember_open_inbox(&snapshot);
                if !snapshot.rows.is_empty() {
                    self.activity.cursor = Some(Cursor::new(visit.web));
                }
                self.activity.list.loaded(snapshot);
                self.checkpoint("Native notifications loaded");
            }
            Err(error) => self.inbox_failed(error),
        }
    }

    fn inbox_failed(&mut self, error: String) {
        if matches!(error.as_str(), OWNER_CHANGED | SESSION_ENDED) {
            self.alerts.suspend();
            self.activity = Activity::default();
        }
        self.activity.list.failed(error);
    }

    pub(super) fn inbox_page(&mut self, ui: &mut Ui, area: Rect) {
        if let Some(action) =
            self.activity
                .list
                .show(ui, area, &mut self.media, &self.store.data.muted_activity)
        {
            self.inbox_action(action);
        }
    }

    fn inbox_action(&mut self, action: inbox::Action) {
        if !self.signed_in() {
            return;
        }
        match action {
            inbox::Action::Earlier => {
                if self.valid_inbox()
                    && self.x.pane.is_none()
                    && self.dialog == Dialog::None
                    && matches!(
                        self.activity.list.earlier,
                        Earlier::Ready | Earlier::Retry | Earlier::Resample
                    )
                    && let Some(cursor) = &mut self.activity.cursor
                    && cursor.start(&self.ctx, self.activity.list.earlier)
                {
                    self.activity.list.earlier = Earlier::Loading;
                }
            }
            inbox::Action::Back => self.leave_workspace(),
            inbox::Action::Refresh => self.open_inbox(),
            inbox::Action::Settings => self.show_alert_settings(),
            inbox::Action::Open(path) => self.discover_target(&path),
            inbox::Action::Mute(actor) => {
                if self.desk == Desk::Inbox
                    && self.valid_inbox()
                    && self.dialog == Dialog::None
                    && self.x.pane.is_none()
                    && self.x.profile.as_deref() == self.login.profile()
                    && self.activity.list.can_mute(&actor, &self.account.handle)
                {
                    self.activity.list.clear_selection();
                    self.mute_activity(&actor);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inbox_with_post() -> App {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.posts = examples();
        app.open_inbox();
        app.activity.requested = false;
        let data = r#"{"path":"/notifications","handle":"reader","empty":false,"rows":[
              {"post":true,"reply":true,"title":"Writer","body":"Test","target":"/writer/status/42"}
            ]}"#;
        app.activity
            .list
            .loaded(parse_snapshot(data, "reader").unwrap().unwrap());
        app
    }

    #[test]
    fn failed_refresh_keeps_rows_only_while_the_same_session_is_active() {
        for error in [SESSION_ENDED, OWNER_CHANGED] {
            let mut app = inbox_with_post();
            app.open_inbox();
            app.activity.requested = false;
            assert!(app.activity.list.has_rows());
            app.inbox_failed("Slow response".into());
            assert!(app.activity.list.has_rows() && !app.alerts.suspended());
            app.inbox_failed(error.into());
            assert!(!app.activity.list.has_rows() && app.alerts.suspended());
            assert!(app.activity.owner.is_none() && !app.inbox_activity_hint());
            assert!(!app.activity.requested && app.activity.visit.is_none());
        }
    }

    #[test]
    fn new_badge_preserves_rows_until_the_reader_asks_for_one_refresh() {
        let mut app = inbox_with_post();
        app.store.data.notices.enabled = true;
        let ctx = app.ctx.clone();
        let paint = |app: &mut App| {
            ctx.run(
                RawInput {
                    focused: true,
                    screen_rect: Some(rect(0., 0., 700., 600.)),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        app.inbox_page(ui, ui.max_rect());
                    });
                    app.banners(ctx);
                },
            )
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
        };
        for n in [2, 3, 4] {
            app.receive_badges(
                zitter_api::alerts::Snapshot {
                    handle: "reader".into(),
                    owner_id: Some("7".into()),
                    notifications: Some(zitter_api::alerts::Badge::Count(n)),
                    chat: None,
                },
                true,
            )
            .unwrap();
            let labels = paint(&mut app);
            assert_eq!(
                labels.iter().filter(|l| *l == "New activity").count(),
                usize::from(n > 2)
            );
            assert!(labels.iter().any(|l| l == "Writer"));
            assert!(!labels.iter().any(|l| l.contains("unread notifications")));
            assert!(!app.activity.requested && app.activity.visit.is_none());
        }
        app.inbox_action(inbox::Action::Refresh);
        assert!(app.activity.requested && app.activity.list.has_rows());
        let labels = paint(&mut app);
        assert!(labels.iter().any(|l| l == "Refreshing notifications…"));
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn cancelling_a_tag_search_keeps_the_notification_and_its_post() {
        let mut app = inbox_with_post();
        app.activity.list.search();
        app.inbox_action(inbox::Action::Open("/writer/status/42".into()));
        let pane = app.x.pane.clone().unwrap();
        let snapshot = zitter_api::account::parse_snapshot(
            r#"{"path":"/writer/status/42","account":{"id":"7","handle":"reader","name":"Reader"},
                "posts":[{"id":"42","text":"Read #rust","author":{"id":"21","name":"Writer","handle":"writer"},
                "created_at":"2026-06-14T11:00:00Z","likes":3,"reposts":1}]}"#,
        ).unwrap();
        app.import_page(pane, snapshot, false).unwrap();
        app.palette_action(palette::Command::Search);
        assert!(app.search_active && app.activity.covered);
        app.search_active = false;
        app.palette_action(palette::Command::Focus);
        assert!(app.focus && app.activity.covered);
        app.open_inline_target(app.posts[0].links[0].target.clone());
        assert_eq!(app.desk, Desk::Discover);
        assert!(app.activity.owner.is_none());
        app.leave_workspace();
        assert_eq!(app.desk, Desk::Feed);
        assert_eq!(app.view, View::Thread);
        assert_eq!(app.posts[0].id, "42");
        assert!(app.focus);
        app.back();
        assert_eq!(app.desk, Desk::Inbox);
        assert!(app.activity.list.has_rows() && app.activity.list.close_search());
        assert!(app.activity.visit.is_none() && !app.activity.requested);
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn a_thread_or_profile_returns_to_the_same_inbox_without_another_visit() {
        for path in ["/writer/status/42", "/writer", "/reader"] {
            let mut app = inbox_with_post();
            app.activity.list.search();
            let home_count = app.posts.len();
            app.inbox_action(inbox::Action::Open(path.into()));
            let pane = app.x.pane.clone().unwrap();
            let snapshot = zitter_api::account::parse_snapshot(&serde_json::json!({
                "path":path,"account":{"id":"7","handle":"reader","name":"Reader"},
                "posts":[{"id":"42","text":"A post","author":{"id":"21","name":"Writer","handle":"writer"},
                  "created_at":"2026-06-14T11:00:00Z","likes":3,"reposts":1}]
            }).to_string()).unwrap();
            app.import_page(pane, snapshot, false).unwrap();
            assert!(app.desk == Desk::Feed && app.activity.covered);
            assert!(matches!(app.view, View::Thread | View::Results));
            app.back();
            assert_eq!(app.desk, Desk::Inbox);
            assert!(app.activity.list.has_rows() && app.activity.list.close_search());
            assert!(app.x.pane.is_none() && !app.activity.requested && !app.activity.covered);
            assert!(app.browser_requests.is_empty());
            app.inbox_action(inbox::Action::Back);
            assert_eq!(app.desk, Desk::Feed);
            assert_eq!(app.view, View::Timeline);
            assert_eq!(app.posts.len(), home_count);
            assert!(app.activity.owner.is_none());
        }
    }

    #[test]
    fn back_from_inbox_post_defers_an_evicted_profile_reload_until_exit() {
        let mut app = inbox_with_post();
        app.view = View::Thread;
        app.previous = Some((View::Profile, Sort::Following, String::new()));
        app.source = Source::Profile;
        app.activity.covered = true;
        app.desk = Desk::Feed;
        app.cache.clear();
        app.back();
        assert_eq!(app.desk, Desk::Inbox);
        assert!(app.x.pane.is_none() && app.activity.list.has_rows());
        app.leave_workspace();
        assert_eq!(app.desk, Desk::Feed);
        assert!(matches!(
            app.x.pane,
            Some(Pane::Feed {
                source: Source::Profile,
                ..
            })
        ));
    }

    #[test]
    fn grok_cannot_start_another_inbox_visit_while_one_is_in_progress() {
        let mut app = inbox_with_post();
        app.open_inbox();
        assert!(app.inbox_busy());
        app.workspace(Desk::Prompt);
        assert!(app.inbox_busy());
        app.workspace(Desk::Analytics);
        assert!(!app.inbox_busy());
    }

    #[test]
    fn grok_preserves_the_open_list_but_other_destinations_release_it() {
        let mut app = inbox_with_post();
        app.workspace(Desk::Prompt);
        assert_eq!(app.desk, Desk::Inbox);
        assert!(app.activity.list.has_rows() && !app.activity.requested);
        app.workspace(Desk::Prompt);
        app.workspace(Desk::Analytics);
        assert!(app.activity.owner.is_none() && !app.activity.list.has_rows());
    }

    #[test]
    fn return_requires_same_account_profile_and_permission() {
        for changed in 0..4 {
            let mut app = inbox_with_post();
            app.activity.covered = true;
            match changed {
                0 => app.account.id = "8".into(),
                1 => app.x.profile = Some("other".into()),
                2 => app.alerts.suspend(),
                _ => app.login = Default::default(),
            }
            assert!(!app.uncover_inbox());
        }
    }

    #[test]
    fn notification_links_stay_in_app_and_account_changes_cancel_the_read() {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.open_inbox();
        assert_eq!(app.desk, Desk::Feed);
        app.session = Session::SignedIn;
        app.service(Service::Notifications, None);
        assert!(app.activity.requested && app.x.pane.is_none());
        assert_eq!(app.desk, Desk::Inbox);
        app.inbox_action(inbox::Action::Settings);
        assert!(app.dialog == Dialog::Alerts);
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        app.close_dialog();
        app.inbox_action(inbox::Action::Open("//evil.test".to_owned()));
        assert!(app.x.pane.is_none());
        app.inbox_action(inbox::Action::Open("/reader/status/123".to_owned()));
        assert!(matches!(app.x.pane, Some(Pane::Thread { ref id, append: false }) if id == "123"));
        app.end_pane();
        app.inbox_action(inbox::Action::Open("/anna".to_owned()));
        assert!(
            matches!(app.x.pane, Some(Pane::Author { ref handle, append: false }) if handle == "anna")
        );
        app.end_pane();
        app.inbox_action(inbox::Action::Refresh);
        assert!(app.activity.requested && app.x.pane.is_none());
        app.enter(
            Session::SignedIn,
            demo_user(),
            Some(Store::temporary_account()),
            vec![],
        );
        assert!(!app.activity.requested);
        assert!(app.browser_requests.is_empty());
        assert_eq!(app.desk, Desk::Feed);
    }
}
