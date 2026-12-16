//! Optional, bounded detail lookups. Only a verified Home badge baseline
//! or increase can request a visit. No periodic inbox or chat polling.
use super::*;
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
};
use zeroize::Zeroizing;
use zitter_api::inbox::{Kind, Notification, Snapshot as Inbox};

const GROUP: Service = Service::Notifications;
const UNAVAILABLE: &str = "Activity details unavailable. Zitter will use unread counts.";
const MAX_EVENTS: usize = banners::VISIBLE;
const DETAIL_SECONDS: u64 = 300;
const MAX_BACKOFF: u64 = 3600;

#[derive(Default)]
pub(super) struct Details {
    owner: Option<String>,
    history: History,
    request: Option<usize>,
    // Never upgrade a foreground-only request to a system delivery or
    // include an excerpt if macOS grants access during the same visit.
    system_allowed_at_start: bool,
    visit: Option<activity::Visit>,
    routes: VecDeque<(String, Option<String>)>,
    failed: bool,
}

#[derive(Default)]
struct History {
    seen: VecDeque<u64>,
    initialized: bool,
    empty: bool,
}

fn key(row: &Notification) -> u64 {
    let mut hash = DefaultHasher::new();
    (row.kind as u8, &row.target).hash(&mut hash);
    // A timestamped mention/reply keeps its identity across display-name
    // changes, edited body text and relative date reformatting.
    if !matches!(row.kind, Kind::Mention | Kind::Reply | Kind::Post) || row.target.is_none() {
        row.actor.hash(&mut hash);
        if row.actor.is_none() {
            row.title.hash(&mut hash);
        }
        if matches!(row.kind, Kind::Other) {
            row.time.hash(&mut hash);
        }
    }
    hash.finish()
}

impl History {
    fn overlaps(&self, page: &Inbox) -> bool {
        self.initialized && page.rows.iter().any(|row| self.seen.contains(&key(row)))
    }

    // The page is newest first. Read only the prefix before the first
    // familiar event. Scrolling or an older item appearing at the bottom
    // must never send it as a new event. Disjoint pages need a new baseline.
    fn observe<'a>(&mut self, page: &'a Inbox, limit: usize) -> Vec<&'a Notification> {
        let mut fresh = Vec::new();
        let mut prefix = true;
        let mut keys = Vec::new();
        for row in &page.rows {
            let id = key(row);
            if keys.contains(&id) {
                continue;
            }
            keys.push(id);
            if self.seen.contains(&id) {
                prefix = false;
            } else if prefix && fresh.len() < limit.min(MAX_EVENTS) {
                fresh.push(row);
            }
        }
        if !self.initialized || (!self.empty && prefix) {
            fresh.clear();
        }
        self.initialized = true;
        self.empty = keys.is_empty();
        self.seen.retain(|id| !keys.contains(id));
        self.seen.extend(keys.into_iter().rev());
        while self.seen.len() > 128 {
            self.seen.pop_front();
        }
        fresh
    }
}

fn compact(text: &str, limit: usize) -> String {
    let mut out = String::new();
    for c in text
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c,
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{061c}')
        })
        .take(limit + 1)
    {
        out.push(c);
    }
    if out.chars().count() > limit {
        out.pop();
        out.push('…');
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn post_target(row: &Notification) -> Option<&str> {
    let path = row.target.as_deref()?;
    (path.contains("/status/") && zitter_api::account::valid_path(path)).then_some(path)
}

fn destination(row: &Notification) -> Option<&str> {
    if row.kind != Kind::Follow {
        return post_target(row);
    }
    // Follow the actor link only when it describes one verified profile.
    // Grouped actions and mismatches should open the inbox.
    let path = row.target.as_deref()?;
    let name = path.strip_prefix('/')?;
    (!name.contains('/')
        && !name.eq_ignore_ascii_case("home")
        && name.eq_ignore_ascii_case(row.actor.as_deref()?)
        && zitter_api::account::valid_path(path))
    .then_some(path)
}

fn summary(row: &Notification, preview: bool) -> Zeroizing<String> {
    // Keep unclassified descriptions and any post text out by default.
    // Mention bylines come from the verified permalink, never the body.
    let action = match row.kind {
        Kind::Follow => "followed you",
        Kind::Like => "liked your post",
        Kind::Repost => "reposted your post",
        Kind::Reply => "replied",
        Kind::Mention => "mentioned you",
        Kind::Post => "posted",
        Kind::Other => return Zeroizing::new("New activity on X".into()),
    };
    let actor = match row.kind {
        Kind::Reply | Kind::Mention | Kind::Post => post_target(row)
            .and_then(|path| path[1..].split_once("/status/"))
            .filter(|(name, _)| *name != "i")
            .map(|(name, _)| format!("@{name}")),
        _ => row.actor.as_ref().map(|name| format!("@{name}")),
    };
    let Some(actor) = actor else {
        return Zeroizing::new("New activity on X".into());
    };
    let mut body = Zeroizing::new(format!("{actor} {action}"));
    if preview && !row.body.is_empty() && row.kind != Kind::Follow {
        body.push_str(" · ");
        body.push_str(&compact(&row.body, 100));
    }
    body
}

impl Alerts {
    fn inbox_seen(&mut self, page: &Inbox) {
        // A user reading the inbox supersedes an in-flight background visit.
        if self.details.owner.is_some() {
            self.details.history.observe(page, 0);
            self.details.request = None;
            self.details.visit = None;
            self.banners.retain(|card| card.service != GROUP);
            self.details.failed = false;
            self.activity_budget.success(Instant::now(), DETAIL_SECONDS);
        }
    }

    pub(super) fn stop_details(&mut self) {
        self.banners.retain(|card| !card.detailed());
        if self.details.owner.is_some() {
            self.details = Details::default();
            if let Some(center) = &mut self.center {
                center.clear();
            }
        }
    }
}

impl App {
    // A click during a background load takes ownership of the same visit.
    // We do not navigate the foreground from any automatic check.
    pub(crate) fn take_inbox_visit(&mut self) -> Option<activity::Visit> {
        if !self.can_detail() || self.alerts.details.owner.as_deref() != Some(&self.detail_owner())
        {
            return None;
        }
        self.alerts.details.request = None;
        self.alerts.details.visit.take()
    }

    pub(crate) fn remember_open_inbox(&mut self, page: &Inbox) {
        if self.can_detail() && page.handle.eq_ignore_ascii_case(&self.account.handle) {
            self.alerts.details.owner = Some(self.detail_owner());
            self.alerts.inbox_seen(page);
        }
    }
    fn detail_owner(&self) -> String {
        route_id(&self.account, self.x.profile.as_deref(), GROUP)
    }
    pub(super) fn can_detail(&self) -> bool {
        let prefs = self.store.data.notices;
        self.signed_in()
            && self.login.scripting_allowed()
            && self.login.profile() == self.x.profile.as_deref()
            && !self.alerts.suspended()
            && (prefs.window_details() || prefs.system_details(self.alerts.status()))
    }

    // In-app consent alone must never start a background visit. Check
    // again whenever processing a callback, since the window can lose
    // focus while X is loading. The generic count remains available.
    fn detail_ready(&self, focused: bool) -> bool {
        self.can_detail() && (self.system_details_allowed() || self.banner_ready(focused))
    }

    fn system_details_allowed(&self) -> bool {
        let state = &self.alerts.details;
        (state.request.is_none() || state.system_allowed_at_start)
            && self.store.data.notices.system_details(self.alerts.status())
    }

    pub(super) fn request_details(
        &mut self,
        previous: Option<Badge>,
        observed: Option<Badge>,
        increased: bool,
        focused: bool,
    ) -> bool {
        if !self.detail_ready(focused) || observed.is_none() {
            return false;
        }
        let owner = self.detail_owner();
        let inbox_open = self.desk == Desk::Inbox || self.inbox_busy();
        let system = self.system_details_allowed();
        let state = &mut self.alerts.details;
        if state.owner.as_deref() != Some(&owner) {
            *state = Details {
                owner: Some(owner),
                ..Default::default()
            };
        }
        if state.failed {
            self.alerts.problem = Some(UNAVAILABLE.into());
        }
        if inbox_open {
            // The visible inbox shows a refresh hint. The background window
            // may still receive a count, without starting another inbox read.
            return false;
        }
        if !self.alerts.activity_budget.due(Instant::now()) || self.x.pane.is_some() {
            // The native badge remains useful during cooldown. Do not queue
            // stale details or perform a delayed catch-up visit.
            return false;
        }
        let count = if increased {
            number(observed.unwrap())
                .saturating_sub(previous.map(number).unwrap_or(0))
                .max(1) as usize
        } else if !state.history.initialized && !state.failed {
            0
        } else {
            return false;
        };
        state.system_allowed_at_start = system;
        state.request = Some((state.request.unwrap_or(0) + count).min(MAX_EVENTS));
        self.ctx.request_repaint();
        true
    }

    // A foreground navigation can interrupt a richer lookup after an
    // increase was recorded. Deliver the already observed count once.
    fn interrupt_details(&mut self, focused: bool) {
        let limit = self.alerts.details.request.take().unwrap_or(0);
        self.alerts.details.visit = None;
        if limit > 0
            && self.desk != Desk::Inbox
            && self.signed_in()
            && self.login.scripting_allowed()
            && !self.alerts.suspended()
            && self.alerts.details.owner.as_deref() == Some(&self.detail_owner())
            && self
                .alerts
                .value(GROUP)
                .is_some_and(|badge| number(badge) > 0)
            && let Err(error) = self.dispatch_count(GROUP, focused)
        {
            self.alerts.problem = Some(error);
        }
    }

    pub(super) fn poll_details(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if !self.can_detail() {
            self.alerts.stop_details();
            return;
        }
        let Some(limit) = self.alerts.details.request else {
            return;
        };
        let group = self.detail_owner();
        if self.alerts.details.owner.as_deref() != Some(&group) {
            self.alerts.suspend();
            return;
        }
        let focused = ctx.input(|i| i.focused && i.viewport().minimized != Some(true));
        if self.desk == Desk::Inbox
            || self.x.pane.is_some()
            || self.inbox_busy()
            || !self.detail_ready(focused)
        {
            self.interrupt_details(focused);
            return;
        }
        let Some(source) = self.x.surface.as_ref() else {
            return;
        };
        let state = &mut self.alerts.details;
        let result = match &mut state.visit {
            Some(visit) => visit.poll(ctx, &self.account),
            None => {
                if !self.alerts.activity_budget.due(Instant::now()) {
                    state.request = None;
                    return;
                }
                // Reserve the slot before creating any surface. A cancelled
                // request still consumes the budget.
                self.alerts.activity_budget.next =
                    Some(Instant::now() + Duration::from_secs(DETAIL_SECONDS));
                match activity::Visit::start(frame, source) {
                    Ok(visit) => {
                        state.visit = Some(visit);
                        ctx.request_repaint_after(Duration::from_millis(400));
                        return;
                    }
                    Err(e) => Err(e),
                }
            }
        };
        let page = match result {
            Ok(None) => return,
            Ok(Some(data)) if data.handle.eq_ignore_ascii_case(&self.account.handle) => Some(data),
            Err(e)
                if !matches!(
                    e.as_str(),
                    activity::OWNER_CHANGED | activity::SESSION_ENDED
                ) =>
            {
                None
            }
            _ => {
                self.alerts.suspend();
                return;
            }
        };
        self.finish_details(ctx, page, limit, focused);
    }

    fn finish_details(&mut self, ctx: &Context, page: Option<Inbox>, limit: usize, focused: bool) {
        let group = self.detail_owner();
        let prefs = self.store.data.notices;
        let system = self.system_details_allowed();
        let local = prefs.in_app && self.banner_ready(focused);
        if !self.can_detail() || self.alerts.details.owner.as_deref() != Some(&group) {
            self.alerts.stop_details();
            return;
        }
        if !local && !system {
            self.interrupt_details(focused);
            return;
        }
        let preview = system && prefs.post_preview;
        let state = &mut self.alerts.details;
        state.request = None;
        state.visit = None;
        state.failed = page.is_none();
        let mut events = Vec::new();
        if let Some(page) = page {
            self.alerts
                .activity_budget
                .success(Instant::now(), DETAIL_SECONDS);
            let overlap = state.history.overlaps(&page);
            // Muted events still establish overlap and consume their part
            // of the increase. Do not substitute an older event or a count.
            let fresh = state.history.observe(&page, limit);
            let attributed = !fresh.is_empty();
            for row in fresh {
                if self.store.data.muted_activity.hides(row) {
                    continue;
                }
                events.push((
                    format!("{group}.{:016x}", key(row)),
                    summary(row, preview),
                    destination(row).map(str::to_owned),
                    Some(row.kind),
                ));
            }
            self.alerts.problem = None;
            // Suppress duplicates. If the whole page changed there is
            // no safe attribution, so allow only the generic count.
            if events.is_empty() && (attributed || overlap || limit == 0) {
                return;
            }
        } else {
            self.alerts
                .activity_budget
                .failed(Instant::now(), DETAIL_SECONDS, MAX_BACKOFF);
            self.alerts.problem = Some(UNAVAILABLE.into());
        }
        if events.is_empty() && limit > 0 {
            let (_, body) = title_body(GROUP, self.alerts.value(GROUP), prefs.hide_counts);
            events.push((group.clone(), Zeroizing::new(body), None, None));
        }
        if local {
            // Enqueue from oldest to newest so the freshest card is first.
            events.reverse();
        }
        self.alerts.fallback.record(GROUP, None);
        for (n, (id, body, path, kind)) in events.into_iter().enumerate() {
            self.alerts.details.remember(&id, path);
            if local {
                let card = match kind {
                    Some(kind) => banners::Banner::detail(id, kind, body, preview),
                    None => banners::Banner::count(GROUP, id),
                };
                self.alerts.enqueue(card);
                ctx.request_repaint();
                continue;
            }
            if system && let Some(center) = &self.alerts.center {
                match center.send(
                    &id,
                    "Notifications on X",
                    &body,
                    &group,
                    prefs.sound && n == 0,
                ) {
                    Ok(submitted) => self
                        .alerts
                        .fallback
                        .record(GROUP, prefs.in_app.then_some(submitted)),
                    Err(error) => {
                        self.alerts.problem = Some(error);
                        break;
                    }
                }
            }
        }
    }

    pub(super) fn detail_destination(&self, id: &str) -> Option<Option<String>> {
        if !self.can_detail() || id == self.detail_owner() {
            return None;
        }
        self.alerts.details.destination(id, &self.detail_owner())
    }
}

impl Details {
    fn remember(&mut self, id: &str, path: Option<String>) {
        self.routes.retain(|(known, _)| known != id);
        self.routes.push_back((id.into(), path));
        if self.routes.len() > 64 {
            self.routes.pop_front();
        }
    }
    fn destination(&self, id: &str, group: &str) -> Option<Option<String>> {
        if self.owner.as_deref().is_some_and(|owner| owner != group) {
            return None;
        }
        let known = self
            .routes
            .iter()
            .find(|(known, _)| known == id)
            .map(|(_, path)| path.clone());
        // After restart the exact path no longer exists. Recognize only an
        // opaque alert from this same account. The preflight still runs.
        known.or_else(|| {
            let key = id.strip_prefix(group)?.strip_prefix('.')?;
            (key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit())).then_some(None)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_have_a_separate_budget_and_reusing_inbox_resets_failures() {
        let mut alerts = Alerts::default();
        let mut now = Instant::now();
        let prefs = Preferences {
            enabled: true,
            activity_details: true,
            ..Default::default()
        };
        alerts.activity_budget.success(now, DETAIL_SECONDS);
        assert!(!alerts.activity_budget.due(now + Duration::from_secs(299)));
        alerts.preferences_changed(
            prefs,
            Preferences {
                post_preview: true,
                ..prefs
            },
        );
        assert!(!alerts.activity_budget.due(now + Duration::from_secs(299)));
        now += Duration::from_secs(300);
        for seconds in [600, 1200, 2400, 3600, 3600] {
            assert!(alerts.activity_budget.due(now));
            alerts
                .activity_budget
                .failed(now, DETAIL_SECONDS, MAX_BACKOFF);
            assert!(
                !alerts
                    .activity_budget
                    .due(now + Duration::from_secs(seconds - 1))
            );
            now += Duration::from_secs(seconds);
        }
        alerts.details.owner = Some("reader".into());
        alerts.details.failed = true;
        alerts.inbox_seen(&page(&[5, 4]));
        assert_eq!(alerts.activity_budget.failures, 0);
        assert!(!alerts.details.failed && alerts.details.history.initialized);
        assert!(alerts.details.request.is_none() && !alerts.activity_budget.due(Instant::now()));
    }

    fn page(ids: &[u64]) -> Inbox {
        Inbox {
            handle: "reader".into(),
            rows: ids
                .iter()
                .map(|id| Notification {
                    kind: Kind::Mention,
                    title: "A name with private text".into(),
                    actor: Some("writer".into()),
                    unread: None,
                    avatar: None,
                    body: "Sensitive post text".into(),
                    target: Some(format!("/writer/status/{id}")),
                    time: None,
                })
                .collect(),
        }
    }

    #[test]
    fn baseline_deduplicates_reloads_reordering_and_old_rows() {
        let mut h = History::default();
        assert!(h.observe(&page(&[4, 3]), 3).is_empty());
        assert!(h.observe(&page(&[4, 3, 2]), 3).is_empty());
        let next = page(&[6, 6, 5, 4, 3, 2, 1]);
        let events = h.observe(&next, 3);
        assert_eq!(events.len(), 2);
        assert_eq!(post_target(events[0]), Some("/writer/status/6"));
        assert!(h.observe(&next, 3).is_empty());
        assert!(h.overlaps(&next));
        assert!(h.observe(&page(&[5, 6, 4]), 3).is_empty());
        assert!(!h.overlaps(&page(&[81, 80])));
        assert!(h.observe(&page(&[81, 80]), 3).is_empty());
        assert_eq!(h.observe(&page(&[84, 83, 82, 81]), 1).len(), 1);
        assert!(h.observe(&page(&[84, 83, 82, 81]), 3).is_empty());
    }

    #[test]
    fn empty_inbox_can_receive_new_activity_without_flooding() {
        let mut h = History::default();
        h.observe(&page(&[]), 0);
        assert_eq!(h.observe(&page(&[5, 4, 3, 2, 1]), 99).len(), MAX_EVENTS);
        for n in 6..240 {
            assert_eq!(h.observe(&page(&[n, n - 1]), 1).len(), 1);
        }
        assert_eq!(h.seen.len(), 128);
    }

    #[test]
    fn interrupted_details_fall_back_once_unless_read_silent_or_stale() {
        for case in 0..6 {
            let mut app = App::with_stores(
                &Context::default(),
                Store::temporary_account(),
                Store::temporary_account(),
            );
            app.session = Session::SignedIn;
            app.login.grant_for_test(false);
            app.store.data.notices.enabled = true;
            app.alerts.counts.activity = Some(Badge::Count(2));
            app.alerts.details.owner = Some(app.detail_owner());
            app.alerts.details.request = Some(1);
            app.x.pane = Some(Pane::Thread {
                id: "42".into(),
                append: false,
            });
            match case {
                1 => app.alerts.details.request = Some(0),
                2 => app.alerts.counts.activity = Some(Badge::Count(0)),
                3 => app.x.profile = Some("other".into()),
                4 => app.store.data.notices.snooze(60),
                5 => app.desk = Desk::Inbox,
                _ => (),
            }
            app.interrupt_details(true);
            app.interrupt_details(true);
            assert_eq!(app.alerts.banners.len(), usize::from(case == 0));
            assert!(app.alerts.details.request.is_none() && app.alerts.details.visit.is_none());
        }
    }

    #[test]
    fn follow_targets_must_match_a_single_verified_actor() {
        let mut row = page(&[1]).rows.remove(0);
        row.kind = Kind::Follow;
        assert!(destination(&row).is_none());
        row.target = Some("/Writer".into());
        assert_eq!(destination(&row), Some("/Writer"));
        for other in [
            "/other",
            "/home",
            "/settings",
            "//foreign.invalid",
            "/i/bookmarks",
        ] {
            row.target = Some(other.into());
            assert!(destination(&row).is_none());
        }
        row.target = Some("/writer".into());
        row.actor = None;
        assert!(destination(&row).is_none());
    }

    #[test]
    fn after_restart_only_a_valid_detail_id_for_the_same_owner_routes_to_inbox() {
        let mut details = Details::default();
        let id = "activity-a.3fedcb432109abf8";
        assert_eq!(details.destination(id, "activity-a"), Some(None));
        assert_eq!(details.destination(id, "activity-b"), None);
        for other in [
            "activity-a",
            "activity-a.",
            "activity-a./writer/status/2",
            "activity-a.3fedcb432109abf8.",
            "activity-a.3fedcb432109abfg",
        ] {
            assert_eq!(details.destination(other, "activity-a"), None);
        }
        details.owner = Some("activity-b".into());
        assert_eq!(details.destination(id, "activity-a"), None);
    }

    #[test]
    fn details_do_not_copy_arbitrary_text_and_previews_are_separate() {
        let mut row = page(&[42]).rows.remove(0);
        assert_eq!(summary(&row, false).as_str(), "@writer mentioned you");
        assert!(summary(&row, true).contains("Sensitive post text"));
        row.kind = Kind::Like;
        row.actor = Some("sam".into());
        assert_eq!(summary(&row, false).as_str(), "@sam liked your post");
        row.actor = None;
        assert_eq!(summary(&row, true).as_str(), "New activity on X");
        row.target = Some("//external.invalid/status/123".into());
        assert_eq!(post_target(&row), None);
        assert_eq!(compact("A\u{202e}B\u{2067}C", 5), "ABC");
        assert_eq!(compact("ABCD", 3), "ABC…");
    }

    #[test]
    fn permission_and_account_changes_cancel_details_and_exact_routes() {
        let mut alerts = Alerts::default();
        let mut prefs: Preferences = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert!(!prefs.detailed() && !prefs.post_preview);
        prefs.activity_details = true;
        assert!(prefs.detailed());
        let id = "activity.route";
        alerts.details.owner = Some("account".into());
        alerts
            .details
            .remember(id, Some("/writer/status/42".into()));
        assert_eq!(alerts.details.destination(id, "other"), None);
        assert_eq!(alerts.details.destination("other", "account"), None);
        assert_eq!(
            alerts
                .details
                .destination(id, "account")
                .flatten()
                .as_deref(),
            Some("/writer/status/42")
        );
        alerts.details.request = Some(1);
        alerts.stop_details();
        assert!(alerts.details.request.is_none() && alerts.details.routes.is_empty());
        alerts.details.owner = Some("account".into());
        alerts.details.request = Some(2);
        alerts.inbox_seen(&page(&[8, 7]));
        assert!(alerts.details.request.is_none());
        assert!(alerts.details.history.observe(&page(&[8, 7]), 2).is_empty());
        let private = Preferences {
            hide_counts: true,
            ..prefs
        };
        alerts.preferences_changed(prefs, private);
        assert!(!private.detailed() && alerts.details.owner.is_none());
    }

    #[test]
    fn no_system_permission_or_changed_id_cannot_start_a_detail_read() {
        let mut app = local_window(false);
        assert!(!app.request_details(Some(Badge::Count(0)), Some(Badge::Count(1)), true, true));
        assert!(app.alerts.details.request.is_none());
        let other = Snapshot {
            handle: "reader".into(),
            owner_id: Some("43".into()),
            notifications: Some(Badge::Count(1)),
            chat: None,
        };
        assert!(app.receive_badges(other, true).is_err());
        assert!(app.alerts.suspended() && app.alerts.details.owner.is_none());
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    fn local_window(names: bool) -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account.handle = "reader".into();
        app.account.id = "42".into();
        app.store.data.notices = Preferences {
            enabled: true,
            window_names: names,
            // A previously granted Mac preview must not leak post text after
            // permission disappears, even if its own switch is still set.
            activity_details: true,
            post_preview: true,
            ..Default::default()
        };
        app
    }

    #[test]
    fn muted_details_are_observed_without_a_replacement_alert_or_route() {
        let mut app = local_window(true);
        let ctx = app.ctx.clone();
        let zero = Some(Badge::Count(0));
        let one = Some(Badge::Count(1));
        let three = Some(Badge::Count(3));
        app.mute_activity("WRITER");
        assert!(app.request_details(None, zero, false, true));
        app.finish_details(&ctx, Some(page(&[])), 0, true);
        app.alerts.activity_budget.next = None;
        assert!(app.request_details(zero, one, true, true));
        app.finish_details(&ctx, Some(page(&[41])), 1, true);
        assert!(app.alerts.banners.is_empty());
        assert!(app.alerts.details.routes.is_empty());
        assert!(app.alerts.details.history.overlaps(&page(&[41])));
        app.alerts.activity_budget.next = None;
        assert!(app.request_details(one, three, true, true));
        let mut mixed = page(&[43, 42, 41]);
        mixed.rows[1].actor = Some("Kai".into());
        mixed.rows[1].target = Some("/Kai/status/42".into());
        app.finish_details(&ctx, Some(mixed), 2, true);
        assert_eq!(app.alerts.banners.len(), 1);
        assert_eq!(app.alerts.details.routes.len(), 1);
        assert_eq!(
            app.alerts.details.routes[0].1.as_deref(),
            Some("/Kai/status/42")
        );
        assert!(app.browser_requests.is_empty() && app.x.surface.is_none());
    }

    #[test]
    fn foreground_only_names_use_one_baseline_and_never_include_post_text() {
        let mut app = local_window(true);
        let ctx = app.ctx.clone();
        let one = Some(Badge::Count(1));
        let two = Some(Badge::Count(2));
        assert!(!app.request_details(None, one, false, false));
        assert!(app.alerts.details.request.is_none());
        assert!(app.request_details(None, one, false, true));
        assert_eq!(app.alerts.details.request, Some(0));
        assert!(!app.alerts.details.system_allowed_at_start);
        app.finish_details(&ctx, Some(page(&[41])), 0, true);
        assert!(app.alerts.banners.is_empty());
        assert!(!app.request_details(one, two, true, true));
        app.alerts.activity_budget.next = None;
        assert!(app.request_details(one, two, true, true));
        app.finish_details(&ctx, Some(page(&[42, 41])), 1, true);
        let mut draw = || {
            ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., 700., 600.)),
                    focused: true,
                    ..Default::default()
                },
                |ctx| app.banners(ctx),
            )
        };
        let _ = draw();
        let output = draw();
        assert!(output.platform_output.commands.is_empty());
        let text: Vec<_> = output
            .shapes
            .into_iter()
            .filter_map(|shape| match shape.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        assert!(text.iter().any(|s| s == "@writer mentioned you"));
        assert!(!text.iter().any(|s| s.contains("Sensitive")));
        assert_eq!(app.alerts.details.routes.len(), 1);
        let id = app.alerts.details.routes[0].0.clone();
        app.alerts.opened = Some(id);
        app.handle_opened();
        assert!(app.alerts.opened.is_none());
        assert_eq!(app.x.pane, Some(Pane::CheckAccount));
        assert!(app.browser_requests.is_empty() && app.alerts.center.is_none());
    }

    #[test]
    fn names_never_leave_a_busy_or_background_window_and_revocation_purges_them() {
        let mut app = local_window(true);
        app.store.data.notices.system = false;
        let ctx = app.ctx.clone();
        let one = Some(Badge::Count(1));
        app.alerts.counts.activity = one;
        app.dialog = Dialog::Alerts;
        assert!(!app.request_details(None, one, true, true));
        app.dialog = Dialog::None;
        assert!(app.request_details(None, one, true, true));
        app.finish_details(&ctx, Some(page(&[41])), 1, false);
        assert!(app.alerts.details.request.is_none());
        assert!(app.alerts.details.routes.is_empty());
        assert_eq!(app.alerts.banners.len(), 1);
        assert!(!app.alerts.banners[0].detailed());
        assert!(app.request_details(None, one, false, true));
        app.finish_details(&ctx, Some(page(&[41])), 0, true);
        app.alerts.activity_budget.next = None;
        assert!(app.request_details(None, one, true, true));
        app.finish_details(&ctx, Some(page(&[42, 41])), 1, true);
        assert!(app.alerts.banners[0].detailed());
        let before = app.store.data.notices;
        app.store.data.notices.window_names = false;
        app.alerts
            .preferences_changed(before, app.store.data.notices);
        assert!(!app.can_detail());
        assert!(app.alerts.banners.is_empty() && app.alerts.details.routes.is_empty());
        assert!(!app.alerts.activity_budget.due(Instant::now()));
        assert!(app.alerts.center.is_none());
    }
}
