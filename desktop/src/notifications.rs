//! Badge monitoring is separate from the optional activity detail reader.
//! Chat alerts always use Home badges and never open a conversation.
use super::*;
use desktop_notifications::{Center, Event as Notice, Status};
use serde::{Deserialize, Serialize};
#[cfg(target_os = "macos")]
use zitter_api::alerts;
#[cfg(any(test, target_os = "macos"))]
use zitter_api::alerts::Snapshot;
use zitter_api::{actions::Service, alerts::Badge};

mod banners;
mod muted;
pub(crate) use muted::MutedActivity;
#[cfg(any(test, target_os = "macos"))]
mod delivery;
#[cfg(target_os = "macos")]
mod details;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preferences {
    pub enabled: bool,
    pub in_app: bool,
    pub system: bool,
    pub snoozed_until: u64,
    pub activity: bool,
    pub chat: bool,
    pub sound: bool,
    pub dock: bool,
    pub hide_counts: bool,
    // This opt-in is independent of Notification Center. It permits names
    // and actions in the foreground, never excerpts or lock-screen text.
    pub window_names: bool,
    pub activity_details: bool,
    pub post_preview: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: false,
            in_app: true,
            system: true,
            snoozed_until: 0,
            activity: true,
            chat: true,
            sound: true,
            dock: true,
            hide_counts: false,
            window_names: false,
            activity_details: false,
            post_preview: false,
        }
    }
}

impl Preferences {
    // Unlike polling cooldowns, a user-selected pause survives an app restart.
    fn now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }
    pub(crate) fn snoozed(self) -> bool {
        self.snoozed_until > Self::now()
    }
    pub(crate) fn snooze(&mut self, minutes: u64) {
        self.snoozed_until = if minutes == 0 {
            0
        } else {
            Self::now().saturating_add(minutes.saturating_mul(60))
        };
    }
    pub(crate) fn detailed(self) -> bool {
        self.enabled
            && self.activity
            && ((self.system && self.activity_details) || (self.in_app && self.window_names))
            && !self.hide_counts
            && !self.snoozed()
    }

    pub(crate) fn system_details(self, status: Status) -> bool {
        self.detailed() && self.system && self.activity_details && status == Status::Authorized
    }

    fn window_details(self) -> bool {
        self.detailed() && self.in_app && self.window_names
    }

    pub(crate) fn example_activity(self, status: Status) -> &'static str {
        if self.system_details(status) && self.post_preview {
            "@sam replied · See you there!"
        } else if self.system_details(status) || self.window_details() {
            "@sam replied"
        } else if self.hide_counts {
            "You have new activity on X"
        } else {
            "2 unread notifications"
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Counts {
    activity: Option<Badge>,
    chat: Option<Badge>,
}

#[cfg(target_os = "macos")]
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ChatBadgeStatus {
    Disabled,
    Waiting,
    Hidden,
    Clear,
    Unread(String),
}

fn number(b: Badge) -> u32 {
    match b {
        Badge::Count(n) | Badge::AtLeast(n) => n,
        Badge::Unread => 1,
    }
}
fn label(b: Badge) -> Option<String> {
    match b {
        Badge::Count(0) => None,
        Badge::Count(n) if n > 99 => Some("99+".into()),
        Badge::Count(n) => Some(n.to_string()),
        Badge::AtLeast(n) => Some(format!("{}+", n.min(99))),
        Badge::Unread => Some("•".into()),
    }
}
#[cfg(any(test, target_os = "macos"))]
fn observe(slot: &mut Option<Badge>, new: Option<Badge>) -> bool {
    let Some(new) = new else { return false };
    match slot.replace(new) {
        Some(Badge::Count(n)) => number(new) > n || matches!(new,Badge::AtLeast(m) if m==n),
        // A newly visible number may describe the very same capped or unread badge.
        _ => false,
    }
}

impl Counts {
    fn value(&self, service: Service) -> Option<Badge> {
        match service {
            Service::Notifications => self.activity,
            Service::Chat => self.chat,
            _ => None,
        }
    }
    #[cfg(any(test, target_os = "macos"))]
    fn apply(&mut self, snapshot: Snapshot) -> Result<Vec<Service>, String> {
        if snapshot.notifications.is_none() && snapshot.chat.is_none() {
            return Err("Waiting for the X navigation badges.".into());
        }
        let mut events = Vec::new();
        if observe(&mut self.activity, snapshot.notifications) {
            events.push(Service::Notifications);
        }
        if observe(&mut self.chat, snapshot.chat) {
            events.push(Service::Chat);
        }
        Ok(events)
    }
    fn total(&self, prefs: Preferences) -> usize {
        if !prefs.enabled || !prefs.dock {
            return 0;
        }
        let activity = self.activity.filter(|_| prefs.activity).map_or(0, number);
        let chat = self.chat.filter(|_| prefs.chat).map_or(0, number);
        activity.saturating_add(chat) as usize
    }
}

// Local notification IDs are opaque. Ignore notifications opened for another
// account or a profile that has since been forgotten.
fn route_id(owner: &Author, profile: Option<&str>, service: Service) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (owner.handle.to_ascii_lowercase(), &owner.id, profile).hash(&mut hasher);
    let kind = if service == Service::Chat {
        "chat"
    } else {
        "activity"
    };
    format!("{kind}-{:016x}", hasher.finish())
}
fn title_body(service: Service, badge: Option<Badge>, hide: bool) -> (&'static str, String) {
    let chat = service == Service::Chat;
    let title = if chat {
        "Chat on X"
    } else {
        "Notifications on X"
    };
    let body = if hide || matches!(badge, None | Some(Badge::Unread | Badge::Count(0))) {
        "You have new activity on X".to_owned()
    } else {
        let unit = if chat { "chat" } else { "notification" };
        let plural = if badge == Some(Badge::Count(1)) {
            ""
        } else {
            "s"
        };
        format!(
            "{} unread {unit}{plural}",
            badge.and_then(label).unwrap_or_default()
        )
    };
    (title, body)
}

#[derive(Default)]
pub struct Alerts {
    pub center: Option<Center>,
    pub problem: Option<String>,
    pub last_check: Option<Instant>,
    #[cfg(target_os = "macos")]
    activity_checked: Option<Instant>,
    #[cfg(target_os = "macos")]
    chat_checked: Option<Instant>,
    pub preview_status: Option<&'static str>,
    counts: Counts,
    suspended: bool,
    opened: Option<String>,
    permission_check: Option<Instant>,
    banners: std::collections::VecDeque<banners::Banner>,
    #[cfg(any(test, target_os = "macos"))]
    fallback: delivery::Fallback,
    examples: std::collections::VecDeque<(Service, Instant)>,
    #[cfg(target_os = "macos")]
    watcher: Watcher,
    #[cfg(target_os = "macos")]
    details: details::Details,
    #[cfg(target_os = "macos")]
    activity_budget: Pace,
}

impl Alerts {
    pub fn install(&mut self, ctx: &Context) {
        self.center = Some(Center::new(ctx));
    }
    fn clear_state(&mut self, suspended: bool) {
        let mut center = self.center.take();
        if let Some(c) = &mut center {
            c.clear();
        }
        *self = Self {
            center,
            suspended,
            problem: suspended.then(|| {
                "X changed accounts. Open X Home with your original account to resume alerts."
                    .into()
            }),
            ..Default::default()
        };
    }
    /// End the account session, including any outstanding identity check.
    pub fn reset(&mut self) {
        self.clear_state(false);
    }
    pub fn preferences_changed(&mut self, previous: Preferences, current: Preferences) {
        if previous.enabled != current.enabled
            || previous.activity != current.activity
            || previous.chat != current.chat
            || previous.window_names != current.window_names
            || previous.activity_details != current.activity_details
            || previous.post_preview != current.post_preview
            || previous.hide_counts != current.hide_counts
        {
            // New channels need a fresh baseline. A preference change cannot
            // verify the account, even when all alerts were switched off.
            #[cfg(target_os = "macos")]
            let cooldowns = (self.activity_budget, self.watcher.pace);
            self.clear_state(self.suspended);
            #[cfg(target_os = "macos")]
            {
                (self.activity_budget, self.watcher.pace) = cooldowns;
            }
        } else if previous.in_app != current.in_app
            || previous.system != current.system
            || previous.snoozed_until != current.snoozed_until
        {
            // Keep unread counts and the poll schedule. Invalidate pending
            // deliveries before any callback can re-display a silenced alert.
            self.banners.clear();
            #[cfg(any(test, target_os = "macos"))]
            {
                self.fallback = Default::default();
            }
            self.opened = None;
            if previous.system != current.system || current.snoozed() {
                #[cfg(target_os = "macos")]
                {
                    self.details = details::Details::default();
                }
                if let Some(center) = &mut self.center {
                    center.clear();
                }
            }
        }
        self.update_dock(current);
    }
    pub fn suspended(&self) -> bool {
        self.suspended
    }
    #[cfg(target_os = "macos")]
    pub(super) fn recent_home(&self, now: Instant) -> bool {
        !self.suspended
            && self.watcher.pace.failures == 0
            && self
                .last_check
                .is_some_and(|last| now.saturating_duration_since(last) < BADGE_LIFETIME)
    }
    /// The existing watcher's cooldown. Displaying it never schedules a read.
    pub(crate) fn retry_in(&self) -> Option<Duration> {
        #[cfg(target_os = "macos")]
        if !self.suspended && self.watcher.pace.failures > 0 {
            return self
                .watcher
                .pace
                .next?
                .checked_duration_since(Instant::now());
        }
        None
    }
    pub fn suspend(&mut self) {
        if !self.suspended {
            self.clear_state(true);
        }
    }
    pub fn verified(&mut self) {
        if self.suspended {
            self.problem = None;
            self.suspended = false;
        }
    }
    pub fn status(&self) -> Status {
        self.center
            .as_ref()
            .map_or(Status::Unsupported, Center::status)
    }
    #[cfg(any(test, target_os = "macos"))]
    fn value(&self, service: Service) -> Option<Badge> {
        self.counts.value(service)
    }
    /// A verified zero is different from a missing or stale observation.
    pub(crate) fn current_badge(&self, service: Service) -> Option<Badge> {
        self.display_counts().value(service)
    }
    pub fn badge(&self, service: Service) -> Option<String> {
        self.current_badge(service).and_then(label)
    }
    /// Retain both baselines for deduplication. A successful observation
    /// of one channel cannot make the other channel's old badge current.
    fn display_counts(&self) -> Counts {
        #[cfg(target_os = "macos")]
        {
            let now = Instant::now();
            if !self.recent_home(now) {
                return Counts::default();
            }
            let current = |checked: Option<Instant>| {
                checked.is_some_and(|last| now.saturating_duration_since(last) < BADGE_LIFETIME)
            };
            Counts {
                activity: self
                    .counts
                    .activity
                    .filter(|_| current(self.activity_checked)),
                chat: self.counts.chat.filter(|_| current(self.chat_checked)),
            }
        }
        #[cfg(not(target_os = "macos"))]
        self.counts
    }
    /// The Dock is not repainted by egui. Remove expired contributions even
    /// while the Home document is parked, absent or awaiting a response.
    #[cfg(target_os = "macos")]
    fn expire_badges(&mut self, ctx: &Context, prefs: Preferences, now: Instant) {
        let mut changed = false;
        for channel in [&mut self.activity_checked, &mut self.chat_checked] {
            if let Some(checked) = *channel {
                let expires = checked + BADGE_LIFETIME;
                if now >= expires {
                    *channel = None;
                    changed = true;
                } else {
                    ctx.request_repaint_after(expires - now);
                }
            }
        }
        if changed {
            self.update_dock(prefs);
        }
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn chat_badge_status(&self, prefs: Preferences) -> ChatBadgeStatus {
        if !prefs.enabled || !prefs.chat {
            return ChatBadgeStatus::Disabled;
        }
        if prefs.hide_counts {
            return ChatBadgeStatus::Hidden;
        }
        match self.current_badge(Service::Chat) {
            None => ChatBadgeStatus::Waiting,
            Some(badge) => label(badge).map_or(ChatBadgeStatus::Clear, ChatBadgeStatus::Unread),
        }
    }
    pub fn refresh(&mut self) {
        if let Some(center) = &mut self.center {
            center.refresh();
        }
        self.permission_check = Some(Instant::now() + Duration::from_secs(60));
    }
    pub fn test(&self, sound: bool) -> Result<(), String> {
        self.center
            .as_ref()
            .ok_or("Open Zitter.app to use desktop notifications.")?
            .send(
                "preview",
                "Zitter",
                "Your desktop notifications are working.",
                "preview",
                sound,
            )
            .map(|_| ())
    }
    pub fn update_dock(&self, prefs: Preferences) {
        if let Some(c) = &self.center {
            c.badge(self.display_counts().total(prefs));
        }
    }
}

/// Cooldowns are based on monotonic time. No catch-up loops after sleep.
#[cfg(any(test, target_os = "macos"))]
#[derive(Default, Clone, Copy)]
struct Pace {
    next: Option<Instant>,
    failures: u8,
}

#[cfg(any(test, target_os = "macos"))]
impl Pace {
    fn due(self, now: Instant) -> bool {
        self.next.is_none_or(|next| now >= next)
    }
    fn success(&mut self, now: Instant, seconds: u64) {
        self.failures = 0;
        self.next = Some(now + Duration::from_secs(seconds));
    }
    fn failed(&mut self, now: Instant, base: u64, cap: u64) {
        self.failures = self.failures.saturating_add(1).min(8);
        self.next = Some(now + Duration::from_secs((base << self.failures).min(cap)));
    }
}

#[cfg(target_os = "macos")]
const BADGE_SECONDS: u64 = 60;
#[cfg(target_os = "macos")]
const BADGE_LIFETIME: Duration = Duration::from_secs(2 * BADGE_SECONDS);

#[cfg(target_os = "macos")]
#[derive(Default)]
struct Watcher {
    pending: Option<(ResultRx<String>, Instant)>,
    pace: Pace,
}

#[cfg(target_os = "macos")]
impl Watcher {
    fn read_pending(&mut self, ctx: &Context, now: Instant) -> Result<Option<Snapshot>, String> {
        let Some((rx, deadline)) = self.pending.take() else {
            return Ok(None);
        };
        // A callback queued before sleep may describe a much older session.
        if now >= deadline {
            return Err("Home stopped responding.".into());
        }
        match rx.try_recv() {
            Ok(data) => alerts::parse_snapshot(&data?).map(Some),
            Err(mpsc::TryRecvError::Empty) => {
                self.pending = Some((rx, deadline));
                ctx.request_repaint_after(deadline - now);
                Ok(None)
            }
            Err(_) => Err("Home stopped responding.".into()),
        }
    }

    // Never instantiate, load, reload, move or scroll a WebKit page for
    // badges. Use the Home view preserved by the native timeline pager.
    fn poll(
        &mut self,
        ctx: &Context,
        primary: &webkit::Surface,
        parked: Option<&webkit::Surface>,
    ) -> Result<Option<Snapshot>, String> {
        let now = Instant::now();
        if self.pending.is_some() {
            return self.read_pending(ctx, now);
        }
        if !self.pace.due(now) {
            return Ok(None);
        }
        let web = parked
            .into_iter()
            .chain(std::iter::once(primary))
            .find(|web| !web.loading() && web.path().as_deref() == Some("/home"))
            .ok_or("Open Home to resume unread badge checks.")?;
        let (tx, rx) = mpsc::sync_channel(1);
        let wake = ctx.clone();
        web.evaluate_badge(alerts::SNAPSHOT, move |result| {
            let _ = tx.send(result);
            wake.request_repaint();
        });
        let timeout = Duration::from_secs(12);
        self.pending = Some((rx, now + timeout));
        ctx.request_repaint_after(timeout);
        Ok(None)
    }

    fn finish(&mut self, ctx: &Context, success: bool) {
        let now = Instant::now();
        if success {
            self.pace.success(now, BADGE_SECONDS);
        } else {
            self.pace.failed(now, BADGE_SECONDS, 900);
        }
        if let Some(next) = self.pace.next {
            ctx.request_repaint_after(next - now);
        }
    }
}

// System Settings replaced System Preferences in Ventura. Use only fixed
// destinations, never an account identifier or a URL supplied by a page.
#[cfg(target_os = "macos")]
fn notification_settings_url(modern: bool) -> &'static str {
    if modern {
        "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=dev.zitter.Zitter"
    } else {
        "x-apple.systempreferences:com.apple.preference.notifications?id=dev.zitter.Zitter"
    }
}

impl App {
    /// Called only by the explicit settings button. Opening the pane cannot
    /// grant permission, enable account monitoring or send a test.
    #[cfg(target_os = "macos")]
    pub(super) fn open_notification_settings(&mut self) {
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::{NSString, NSURL};
        let target = notification_settings_url(objc2::available!(macos = 13.0));
        let opened = NSURL::URLWithString(&NSString::from_str(target))
            .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url));
        if !opened {
            self.notify("Open System Settings → Notifications → Zitter to allow notifications.");
        }
    }

    /// Explicit local restart test. Never log a URL, identity, count or
    /// page content. No permissions or activity preferences are changed.
    pub(super) fn checkpoint(&self, line: &'static str) {
        if self.check_session {
            eprintln!("Zitter check | {line}");
        }
    }

    fn session_check(&mut self) {
        let status = self.alerts.status();
        if self.last_permission != Some(status) {
            self.last_permission = Some(status);
            self.checkpoint(match status {
                Status::NotDetermined => "Waiting for notification permission",
                Status::Checking => "Reading notification permission",
                Status::Authorized => "Notification permission granted",
                Status::Unsupported => "Native notifications unavailable",
                Status::Denied => "Notification permission denied",
            });
        }
        if self.dialog != Dialog::Alerts || matches!(status, Status::Denied | Status::Unsupported) {
            self.preview_pending = false;
        }
        if self.preview_pending && status == Status::Authorized {
            self.preview_pending = false;
            self.test_notification(false);
        }
    }

    pub(super) fn test_notification(&mut self, sound: bool) {
        self.alerts.preview_status = None;
        if let Err(e) = self.alerts.test(sound) {
            self.error = Some(e);
            self.checkpoint("Unable to request test notification");
        }
    }

    pub(crate) fn show_alert_settings(&mut self) {
        self.alerts.refresh();
        self.dialog = Dialog::Alerts;
    }

    /// The local examples never enter the system notification or routing paths.
    pub(crate) fn preview_banner(&mut self) {
        if self.dialog != Dialog::Alerts {
            return;
        }
        self.preview_pending = false;
        self.close_dialog();
        let expires = Instant::now() + banners::LIFETIME;
        self.alerts.examples = [(Service::Notifications, expires), (Service::Chat, expires)].into();
        self.ctx.request_repaint();
    }
    fn alert_destination(&self, id: &str) -> Option<(Service, Option<String>)> {
        let prefs = self.store.data.notices;
        if !self.signed_in() || !prefs.enabled || self.alerts.suspended {
            return None;
        }
        #[cfg(target_os = "macos")]
        if let Some(target) = self.detail_destination(id) {
            return Some((Service::Notifications, target));
        }
        for (service, enabled) in [
            (Service::Notifications, prefs.activity),
            (Service::Chat, prefs.chat),
        ] {
            if enabled && route_id(&self.account, self.x.profile.as_deref(), service) == id {
                return Some((service, None));
            }
        }
        None
    }

    fn handle_opened(&mut self) {
        let Some(id) = self.alerts.opened.as_deref() else {
            return;
        };
        let busy = self.dialog != Dialog::None || self.x.pane.is_some();
        if id == "preview" {
            if !busy {
                self.alerts.opened = None;
                self.show_alert_settings();
            }
            return;
        }
        // Account preflight replaces the chat reader. Consume this click
        // even behind a dialog so it cannot navigate later, after a send.
        #[cfg(target_os = "macos")]
        if self.chat.protects_draft() {
            let known = self.alert_destination(id).is_some();
            self.alerts.opened = None;
            if known {
                self.notify("Kept your chat open. Check alerts when you’re ready.");
                self.ctx.request_repaint();
            }
            return;
        }
        if busy {
            return;
        }
        let destination = self.alert_destination(id);
        self.alerts.opened = None;
        if let Some((service, target)) = destination {
            if target.is_some() {
                self.open_alert_target(service, target);
            } else {
                self.open_alert(service);
            }
        }
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn click_alert_for_test(&mut self, service: Service) {
        self.alerts.opened = Some(route_id(&self.account, self.x.profile.as_deref(), service));
        self.handle_opened();
        assert!(self.alerts.opened.is_none());
    }
    pub(crate) fn poll_notifications(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let prefs = self.store.data.notices;
        #[cfg(target_os = "macos")]
        let mut last_status = self.alerts.status();
        while let Some(event) = self.alerts.center.as_mut().and_then(Center::poll) {
            match event {
                Notice::PreviewAccepted => {
                    self.alerts
                        .preview_status
                        .get_or_insert("macOS accepted the test notification.");
                    self.checkpoint("Test notification accepted by macOS");
                }
                Notice::PreviewPresented => {
                    self.alerts.preview_status =
                        Some("Notification Center received the test banner.");
                    self.checkpoint("Notification Center received the foreground test");
                }
                Notice::Opened(id) if id == "preview" && self.dialog == Dialog::Alerts => {}
                Notice::Opened(id) => self.alerts.opened = Some(id),
                #[cfg(target_os = "macos")]
                Notice::Undelivered(group, submitted) => {
                    self.recover_banner(&group, submitted);
                }
                Notice::Error(err) => {
                    self.alerts.preview_status = None;
                    self.alerts.problem = Some(err);
                    self.checkpoint("Notification request failed");
                }
                Notice::Status(status) => {
                    if status != Status::Authorized {
                        self.alerts.preview_status = None;
                        #[cfg(target_os = "macos")]
                        if last_status == Status::Authorized || !prefs.window_details() {
                            self.alerts.stop_details();
                        }
                    }
                    #[cfg(target_os = "macos")]
                    {
                        last_status = status;
                    }
                    if status == Status::Authorized && self.signed_in() {
                        self.alerts.update_dock(prefs);
                    }
                }
            }
        }
        self.handle_opened();
        if self.check_session && self.signed_in() {
            self.session_check();
        }
        if !self.signed_in()
            || self.alerts.suspended
            || !prefs.enabled
            || !(prefs.activity || prefs.chat)
        {
            return;
        }
        if self
            .alerts
            .permission_check
            .is_none_or(|t| Instant::now() >= t)
        {
            self.alerts.refresh();
        }
        ctx.request_repaint_after(Duration::from_secs(60));
        #[cfg(target_os = "macos")]
        self.alerts.expire_badges(ctx, prefs, Instant::now());
        #[cfg(target_os = "macos")]
        if self.x.surface.is_some() && self.login.scripting_allowed() {
            self.poll_details(ctx, _frame);
            if self.alerts.suspended {
                return;
            }
            let Some(source) = self.x.surface.as_ref() else {
                return;
            };
            let snapshot = match self
                .alerts
                .watcher
                .poll(ctx, source, self.x.pages.home.as_ref())
            {
                Ok(None) => return,
                Ok(Some(data)) => data,
                Err(_) => {
                    self.alerts.problem = Some(
                        "Waiting for the existing Home view. Open Home to resume checks.".into(),
                    );
                    self.alerts.watcher.finish(ctx, false);
                    self.alerts.update_dock(prefs);
                    return;
                }
            };
            let foreground = ctx.input(|i| i.focused && i.viewport().minimized != Some(true));
            if let Err(error) = self.receive_badges(snapshot, foreground) {
                if self.alerts.suspended {
                    self.notify(error);
                    return;
                }
                self.alerts.problem = Some(error);
                self.alerts.watcher.finish(ctx, false);
            } else {
                self.alerts.watcher.finish(ctx, true);
            }
            // finish() updates the success/failure state used by recent_home.
            self.alerts.update_dock(prefs);
        }
    }
    #[cfg(any(test, target_os = "macos"))]
    pub(super) fn receive_badges(
        &mut self,
        mut data: Snapshot,
        focused: bool,
    ) -> Result<(), String> {
        let prefs = self.store.data.notices;
        if !prefs.enabled || !self.signed_in() || self.alerts.suspended {
            return Ok(());
        }
        if !self.account.handle.eq_ignore_ascii_case(&data.handle)
            || (!self.account.id.is_empty() && data.owner_id.as_deref() != Some(&self.account.id))
        {
            self.alerts.suspend();
            return Err("X changed accounts. Desktop notifications paused.".into());
        }
        if !prefs.activity {
            data.notifications = None;
        }
        if !prefs.chat {
            data.chat = None;
        }
        let now = Instant::now();
        #[cfg(target_os = "macos")]
        {
            self.alerts.activity_checked = data.notifications.map(|_| now);
            self.alerts.chat_checked = data.chat.map(|_| now);
        }
        #[cfg(target_os = "macos")]
        let observed = data.notifications;
        #[cfg(target_os = "macos")]
        let previous = self.alerts.counts.activity;
        let changes = self.alerts.counts.apply(data);
        for service in [Service::Notifications, Service::Chat] {
            if self.alerts.value(service) == Some(Badge::Count(0)) {
                self.alerts.acknowledge(service);
            }
        }
        let changes = changes?;
        if self.alerts.last_check.is_none() {
            self.checkpoint("X Home badge baseline verified");
        }
        self.alerts.last_check = Some(now);
        self.alerts.problem = None;
        #[cfg(target_os = "macos")]
        let inbox_hint = changes.contains(&Service::Notifications) && self.inbox_activity_hint();
        #[cfg(target_os = "macos")]
        let reading = self.request_details(
            previous,
            observed,
            changes.contains(&Service::Notifications),
            focused,
        );
        for service in changes {
            #[cfg(target_os = "macos")]
            if service == Service::Notifications && (reading || (focused && inbox_hint)) {
                continue;
            }
            #[cfg(target_os = "macos")]
            if focused
                && self.x.pane.is_some()
                && self
                    .x
                    .surface
                    .as_ref()
                    .and_then(|web| web.path())
                    .is_some_and(|path| match service {
                        Service::Notifications => {
                            path == "/notifications" || path.starts_with("/notifications/")
                        }
                        Service::Chat => matches!(path.as_str(), "/i/chat" | "/messages"),
                        _ => false,
                    })
            {
                continue;
            }
            self.dispatch_count(service, focused)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Badge::*;
    #[test]
    fn badge_checks_back_off_and_never_catch_up_after_sleep() {
        let mut clock = Instant::now();
        let mut pace = Pace::default();
        assert!(pace.due(clock));
        pace.success(clock, 60);
        assert!(!pace.due(clock + Duration::from_secs(59)));
        clock += Duration::from_secs(60);
        for seconds in [120, 240, 480, 900, 900] {
            assert!(pace.due(clock));
            pace.failed(clock, 60, 900);
            assert!(!pace.due(clock + Duration::from_secs(seconds - 1)));
            clock += Duration::from_secs(seconds);
        }
        clock += Duration::from_secs(7200);
        assert!(pace.due(clock));
        pace.success(clock, 60);
        assert!(!pace.due(clock) && pace.failures == 0);
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn badge_observations_queued_across_sleep_are_discarded() {
        let ctx = Context::default();
        let now = Instant::now();
        for stale in [true, false] {
            let (tx, rx) = mpsc::sync_channel(1);
            let mut watcher = Watcher {
                pending: Some((rx, now + Duration::from_secs(12))),
                ..Default::default()
            };
            assert!(watcher.read_pending(&ctx, now).unwrap().is_none());
            tx.send(Ok(
                r#"{"path":"/home","handle":"reader","chat":{"Count":2}}"#.into(),
            ))
            .unwrap();
            let result =
                watcher.read_pending(&ctx, now + Duration::from_secs(if stale { 12 } else { 11 }));
            if stale {
                assert!(result.is_err());
            } else {
                assert_eq!(result.unwrap().unwrap().chat, Some(Count(2)));
            }
            assert!(watcher.pending.is_none());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn click_reuse_expires_and_disallows_uncertain_identity() {
        let mut alerts = Alerts::default();
        let now = Instant::now();
        assert!(!alerts.recent_home(now));
        alerts.last_check = Some(now);
        assert!(alerts.recent_home(now + Duration::from_secs(59)));
        assert!(!alerts.recent_home(now + Duration::from_secs(120)));
        alerts.watcher.pace.failed(now, BADGE_SECONDS, 900);
        assert!(!alerts.recent_home(now));
        alerts.watcher.pace.success(now, BADGE_SECONDS);
        alerts.suspend();
        assert!(!alerts.recent_home(now));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn settings_links_only_target_zitter_notifications() {
        for modern in [false, true] {
            let url = reqwest::Url::parse(notification_settings_url(modern)).unwrap();
            assert_eq!(url.scheme(), "x-apple.systempreferences");
            assert_eq!(
                url.path(),
                if modern {
                    "com.apple.Notifications-Settings.extension"
                } else {
                    "com.apple.preference.notifications"
                }
            );
            assert_eq!(url.query(), Some("id=dev.zitter.Zitter"));
            assert!(url.host().is_none() && url.fragment().is_none());
        }
    }

    fn sample(activity: Option<Badge>, chat: Option<Badge>) -> Snapshot {
        Snapshot {
            handle: "Reader".into(),
            owner_id: None,
            notifications: activity,
            chat,
        }
    }
    fn window() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.account.handle = "reader".into();
        app.account.id.clear();
        app.store.data.notices.enabled = true;
        app
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn chat_status_never_turns_a_missing_or_stale_sample_into_a_live_count() {
        use ChatBadgeStatus as Status;
        let mut app = window();
        let prefs = app.store.data.notices;
        let status = |app: &App| app.alerts.chat_badge_status(prefs);
        assert_eq!(status(&app), Status::Waiting);
        app.receive_badges(sample(None, Some(Count(0))), true)
            .unwrap();
        assert_eq!(status(&app), Status::Clear);
        for (badge, expected) in [(Count(3), "3"), (AtLeast(9), "9+"), (Unread, "•")] {
            app.receive_badges(sample(None, Some(badge)), true).unwrap();
            assert_eq!(status(&app), Status::Unread(expected.into()));
        }
        app.receive_badges(sample(Some(Count(1)), None), true)
            .unwrap();
        assert_eq!(status(&app), Status::Waiting);
        assert_eq!(app.alerts.counts.chat, Some(Unread));
        assert_eq!(app.alerts.badge(Service::Chat), None);
        assert_eq!(app.alerts.display_counts().total(prefs), 1);
        app.receive_badges(sample(None, Some(Count(3))), true)
            .unwrap();
        assert_eq!(app.alerts.badge(Service::Chat).as_deref(), Some("3"));
        assert_eq!(app.alerts.display_counts().total(prefs), 3);
        app.alerts.chat_checked = Some(Instant::now() - Duration::from_secs(2 * BADGE_SECONDS));
        assert_eq!(status(&app), Status::Waiting);
        assert_eq!(app.alerts.badge(Service::Chat), None);
        assert_eq!(app.alerts.display_counts().total(prefs), 0);
        app.receive_badges(sample(None, Some(Count(0))), true)
            .unwrap();
        assert_eq!(status(&app), Status::Clear);
        app.alerts.watcher.pace.failures = 1;
        assert_eq!(status(&app), Status::Waiting);
        app.alerts.suspend();
        assert!(app.alerts.chat_checked.is_none());
        assert_eq!(status(&app), Status::Waiting);
        assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_observed_channels_contribute_to_the_dock_and_sidebar() {
        use Service::{Chat, Notifications};
        let mut app = window();
        let prefs = app.store.data.notices;
        let activity = Some(Count(4));
        let chat = Some(Count(3));
        app.receive_badges(sample(activity, chat), false).unwrap();
        assert_eq!(app.alerts.display_counts().total(prefs), 7);
        for (a, c, total) in [
            (None, chat, 3),
            (activity, None, 4),
            (None, None, 0),
            (activity, chat, 7),
        ] {
            let result = app.receive_badges(sample(a, c), false);
            assert_eq!(result.is_err(), a.is_none() && c.is_none());
            assert_eq!(app.alerts.current_badge(Notifications), a);
            assert_eq!(app.alerts.current_badge(Chat), c);
            assert_eq!(app.alerts.display_counts().total(prefs), total);
            assert_eq!(app.alerts.counts.total(prefs), 7);
            assert!(app.alerts.banners.is_empty());
        }
        app.receive_badges(sample(Some(Count(0)), None), false)
            .unwrap();
        assert_eq!(app.alerts.current_badge(Notifications), Some(Count(0)));
        assert_eq!(app.alerts.badge(Notifications), None);
        assert_eq!(app.alerts.current_badge(Chat), None);
        assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn stale_badges_expire_without_a_surface_or_clearing_the_baseline() {
        use Service::{Chat, Notifications};
        let mut app = window();
        let prefs = app.store.data.notices;
        let input = || sample(Some(Count(4)), Some(Count(2)));
        app.receive_badges(input(), false).unwrap();
        let now = Instant::now();
        app.alerts.activity_checked = Some(now - BADGE_LIFETIME);
        assert_eq!(app.alerts.current_badge(Notifications), None);
        assert_eq!(app.alerts.display_counts().total(prefs), 2);
        app.alerts.expire_badges(&app.ctx, prefs, now);
        assert!(app.alerts.activity_checked.is_none());
        assert_eq!(app.alerts.current_badge(Chat), Some(Count(2)));
        app.alerts
            .expire_badges(&app.ctx, prefs, now + BADGE_LIFETIME);
        assert_eq!(app.alerts.current_badge(Chat), None);
        assert_eq!(app.alerts.display_counts().total(prefs), 0);
        assert_eq!(app.alerts.counts.total(prefs), 6);
        app.receive_badges(input(), true).unwrap();
        assert!(app.alerts.banners.is_empty());
        assert_eq!(app.alerts.display_counts().total(prefs), 6);
        assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn failed_watch_hides_both_badges_until_a_verified_read_recovers() {
        use Service::{Chat, Notifications};
        let mut app = window();
        let input = || sample(Some(Count(2)), Some(Count(3)));
        app.receive_badges(input(), false).unwrap();
        app.alerts.watcher.finish(&app.ctx, true);
        assert!(app.alerts.retry_in().is_none());
        app.alerts.watcher.finish(&app.ctx, false);
        let next = app.alerts.watcher.pace.next;
        let remaining = app.alerts.retry_in().unwrap();
        assert!(remaining > Duration::ZERO && remaining <= BADGE_LIFETIME);
        assert_eq!(app.alerts.watcher.pace.next, next);
        assert_eq!(app.alerts.current_badge(Notifications), None);
        assert_eq!(app.alerts.current_badge(Chat), None);
        assert_eq!(app.alerts.display_counts().total(app.store.data.notices), 0);
        app.alerts.watcher.pace.next = Some(Instant::now() - Duration::from_secs(1));
        assert!(app.alerts.retry_in().is_none());
        app.receive_badges(input(), false).unwrap();
        app.alerts.watcher.finish(&app.ctx, true);
        assert_eq!(app.alerts.current_badge(Notifications), Some(Count(2)));
        assert_eq!(app.alerts.current_badge(Chat), Some(Count(3)));
        assert!(app.alerts.retry_in().is_none() && app.alerts.banners.is_empty());
        assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn chat_status_respects_hidden_counts_and_monitoring_preferences() {
        use ChatBadgeStatus as Status;
        let mut app = window();
        let mut prefs = app.store.data.notices;
        prefs.hide_counts = true;
        for badge in [None, Some(Count(2)), Some(Count(0))] {
            app.receive_badges(sample(Some(Count(0)), badge), true)
                .unwrap();
            assert_eq!(app.alerts.chat_badge_status(prefs), Status::Hidden);
        }
        prefs.chat = false;
        assert_eq!(app.alerts.chat_badge_status(prefs), Status::Disabled);
        prefs.chat = true;
        prefs.enabled = false;
        assert_eq!(app.alerts.chat_badge_status(prefs), Status::Disabled);
        assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn baseline_unknown_and_capped_badges_do_not_flood() {
        let mut counts = Counts::default();
        for (activity, chat, expected) in [
            (Some(Count(4)), None, vec![]),
            (None, Some(Count(0)), vec![]),
            (Some(Count(4)), Some(Unread), vec![Service::Chat]),
            (
                Some(Count(5)),
                Some(AtLeast(9)),
                vec![Service::Notifications],
            ),
            (Some(Count(1)), Some(AtLeast(9)), vec![]),
            (Some(Count(0)), Some(Count(0)), vec![]),
            (
                Some(Count(1)),
                Some(Count(1)),
                vec![Service::Notifications, Service::Chat],
            ),
        ] {
            assert_eq!(counts.apply(sample(activity, chat)).unwrap(), expected);
        }
        assert!(counts.apply(sample(None, None)).is_err());
        assert_eq!(counts.activity, Some(Count(1)));
        assert_eq!(counts.chat, Some(Count(1)));
    }
    #[test]
    fn opt_in_and_channel_preferences_apply_to_banners_and_dock() {
        let mut app = window();
        let prefs: Preferences = serde_json::from_str("{}").unwrap();
        assert!(!prefs.enabled);
        app.store.data.notices = prefs;
        app.receive_badges(sample(Some(Count(3)), None), true)
            .unwrap();
        assert!(app.alerts.last_check.is_none());
        app.store.data.notices.enabled = true;
        app.store.data.notices.chat = false;
        app.receive_badges(sample(Some(Count(4)), Some(Count(3))), true)
            .unwrap();
        assert!(app.alerts.banners.is_empty());
        app.receive_badges(sample(Some(Count(5)), Some(Count(8))), true)
            .unwrap();
        assert_eq!(app.alerts.banners.len(), 1);
        assert_eq!(
            app.alerts.banners.front().unwrap().service,
            Service::Notifications
        );
        assert_eq!(
            app.alerts.badge(Service::Notifications).as_deref(),
            Some("5")
        );
        assert_eq!(app.alerts.badge(Service::Chat), None);
        assert_eq!(app.alerts.counts.total(app.store.data.notices), 5);
        app.store.data.notices.dock = false;
        assert_eq!(app.alerts.counts.total(app.store.data.notices), 0);
        app.receive_badges(sample(Some(Count(0)), None), true)
            .unwrap();
        assert!(app.alerts.banners.is_empty());
    }
    #[test]
    fn wrong_account_cancels_clicks_and_requires_fresh_verification() {
        let mut app = window();
        app.receive_badges(sample(Some(Count(1)), None), true)
            .unwrap();
        app.alerts.opened = Some(route_id(&app.account, None, Service::Chat));
        let mut other = sample(None, Some(Count(2)));
        other.handle = "another".into();
        assert!(app.receive_badges(other, true).is_err());
        assert!(
            app.alerts.suspended
                && app.alerts.opened.is_none()
                && app.alerts.counts.activity.is_none()
        );
        app.alerts.verified();
        app.receive_badges(sample(Some(Count(4)), None), true)
            .unwrap();
        assert!(!app.alerts.suspended && app.alerts.banners.is_empty());
    }
    #[test]
    fn changing_channels_or_reenabling_alerts_cannot_verify_an_account() {
        let mut app = window();
        app.alerts.suspend();
        for (enabled, activity, chat) in [
            (false, true, true),
            (true, true, true),
            (true, false, true),
            (true, false, false),
            (true, true, true),
        ] {
            let previous = app.store.data.notices;
            let current = Preferences {
                enabled,
                activity,
                chat,
                ..previous
            };
            app.store.data.notices = current;
            app.alerts.preferences_changed(previous, current);
            app.receive_badges(sample(Some(Count(1)), Some(Count(2))), true)
                .unwrap();
            assert!(app.alerts.suspended() && app.alerts.problem.is_some());
            assert!(app.alerts.last_check.is_none());
        }
        app.alerts.verified();
        app.receive_badges(sample(Some(Count(3)), None), true)
            .unwrap();
        assert!(app.alerts.last_check.is_some() && app.alerts.banners.is_empty());
    }
    #[test]
    fn sign_out_reset_drops_the_previous_accounts_suspension_and_pending_clicks() {
        let mut app = window();
        app.alerts.suspend();
        app.alerts.opened = Some(route_id(&app.account, None, Service::Chat));
        app.alerts.reset();
        assert!(!app.alerts.suspended() && app.alerts.problem.is_none());
        assert!(app.alerts.opened.is_none());
        app.account.handle = "another".into();
        let mut first = sample(None, Some(Count(3)));
        first.handle = app.account.handle.clone();
        app.receive_badges(first, true).unwrap();
        assert_eq!(app.alerts.badge(Service::Chat).as_deref(), Some("3"));
        assert!(app.alerts.banners.is_empty());
    }
    #[test]
    fn clicks_check_channel_profile_and_wait_for_editor() {
        let mut app = window();
        app.alerts.opened = Some(route_id(&app.account, Some("old"), Service::Chat));
        app.handle_opened();
        assert!(app.x.pane.is_none());
        app.alerts.opened = Some(route_id(&app.account, None, Service::Chat));
        app.store.data.notices.chat = false;
        app.handle_opened();
        assert!(app.x.pane.is_none());
        app.store.data.notices.chat = true;
        app.alerts.opened = Some(route_id(&app.account, None, Service::Chat));
        app.edit(app.new_draft());
        app.handle_opened();
        assert!(app.dialog == Dialog::Editor && app.alerts.opened.is_some());
        app.close_dialog();
        app.handle_opened();
        assert_eq!(app.x.pane, Some(Pane::CheckAccount));
        assert!(app.alerts.opened.is_none());
    }
    #[test]
    fn lock_screen_preview_and_capped_labels() {
        assert_eq!(label(Count(170)), Some("99+".into()));
        assert_eq!(label(AtLeast(9)), Some("9+".into()));
        assert_eq!(
            title_body(Service::Chat, Some(Count(1)), false).1,
            "1 unread chat"
        );
        assert_eq!(
            title_body(Service::Notifications, Some(Count(2)), false).1,
            "2 unread notifications"
        );
        assert_eq!(
            title_body(Service::Chat, Some(Count(24)), true).1,
            "You have new activity on X"
        );
    }
}
