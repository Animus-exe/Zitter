//! Choose one surface per event. If neither can show a card right now,
//! retain just the channel and opaque account route until the window is ready.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Delivery {
    Quiet,
    Window,
    Mac,
}

// Remember at most one attempt per channel. A permission change or macOS
// error can arrive after the user opened the inbox or another alert won.
#[derive(Default)]
pub(super) struct Fallback {
    activity: Option<Instant>,
    chat: Option<Instant>,
}

impl Fallback {
    pub(super) fn record(&mut self, service: Service, submitted: Option<Instant>) {
        match service {
            Service::Notifications => self.activity = submitted,
            Service::Chat => self.chat = submitted,
            _ => {}
        }
    }

    #[cfg(target_os = "macos")]
    fn take(&mut self, service: Service, submitted: Instant) -> bool {
        let slot = match service {
            Service::Notifications => &mut self.activity,
            Service::Chat => &mut self.chat,
            _ => return false,
        };
        slot.take_if(|old| *old == submitted).is_some()
    }
}

impl Preferences {
    fn monitors(self, service: Service) -> bool {
        self.enabled
            && match service {
                Service::Notifications => self.activity,
                Service::Chat => self.chat,
                _ => false,
            }
    }

    pub(super) fn delivery(self, service: Service, ready: bool, status: Status) -> Delivery {
        if !self.monitors(service) || self.snoozed() {
            Delivery::Quiet
        } else if ready && self.in_app {
            Delivery::Window
        } else if self.system && status == Status::Authorized {
            Delivery::Mac
        } else if self.in_app {
            Delivery::Window
        } else {
            Delivery::Quiet
        }
    }
}

impl Alerts {
    // Viewing the destination dismisses its local reminders. Only a new
    // observation from Home can change the actual X unread counts.
    pub(crate) fn acknowledge(&mut self, service: Service) {
        self.fallback.record(service, None);
        self.banners.retain(|card| card.service != service);
    }
}

impl App {
    /// Never retry an OS delivery or reload X. A failure may recover one
    /// generic unread reminder if the user still wants in-app banners.
    #[cfg(target_os = "macos")]
    pub(super) fn recover_banner(&mut self, group: &str, submitted: Instant) {
        let prefs = self.store.data.notices;
        let Some(service) = [Service::Notifications, Service::Chat]
            .into_iter()
            .find(|s| route_id(&self.account, self.x.profile.as_deref(), *s) == group)
        else {
            return;
        };
        if !self.alerts.fallback.take(service, submitted)
            || submitted.elapsed() >= BADGE_LIFETIME
            || !self.thread_session()
            || !prefs.monitors(service)
            || !prefs.in_app
            || !prefs.system
            || prefs.snoozed()
            || matches!(
                self.alerts.current_badge(service),
                None | Some(Badge::Count(0))
            )
            || self
                .alerts
                .banners
                .iter()
                .any(|item| item.service == service)
        {
            return;
        }
        self.alerts
            .enqueue(banners::Banner::count(service, group.into()));
        self.ctx.request_repaint();
    }

    pub(super) fn banner_ready(&self, focused: bool) -> bool {
        #[cfg(target_os = "macos")]
        if !self.chat.can_leave() {
            return false;
        }
        focused
            && self.x.pane.is_none()
            && self.dialog == Dialog::None
            && !Popup::is_any_open(&self.ctx)
    }

    pub(super) fn dispatch_count(&mut self, service: Service, focused: bool) -> Result<(), String> {
        let prefs = self.store.data.notices;
        let id = route_id(&self.account, self.x.profile.as_deref(), service);
        let delivery = prefs.delivery(service, self.banner_ready(focused), self.alerts.status());
        self.alerts.fallback.record(service, None);
        match delivery {
            Delivery::Quiet => (),
            Delivery::Window => {
                self.alerts.enqueue(banners::Banner::count(service, id));
                self.ctx.request_repaint();
            }
            Delivery::Mac => {
                self.alerts.acknowledge(service);
                let (title, body) =
                    title_body(service, self.alerts.value(service), prefs.hide_counts);
                if let Some(c) = &self.alerts.center {
                    let submitted = c.send(&id, title, &body, &id, prefs.sound)?;
                    self.alerts
                        .fallback
                        .record(service, prefs.in_app.then_some(submitted));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Delivery::*;
    use Service::{Chat, Notifications};

    fn window() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.account.handle = "reader".into();
        app.account.id = "8".into();
        #[cfg(target_os = "macos")]
        app.login.grant_for_test(false);
        app.store.data.notices.enabled = true;
        app
    }

    fn observe(app: &mut App, n: u32, chat: u32, focused: bool) {
        app.receive_badges(
            Snapshot {
                handle: "Reader".into(),
                owner_id: Some("8".into()),
                notifications: Some(Badge::Count(n)),
                chat: Some(Badge::Count(chat)),
            },
            focused,
        )
        .unwrap();
    }

    fn frame(app: &mut App, focused: bool) -> Vec<String> {
        let ctx = app.ctx.clone();
        ctx.run(
            RawInput {
                focused,
                screen_rect: Some(rect(0., 0., 700., 600.)),
                ..Default::default()
            },
            |ctx| app.banners(ctx),
        )
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            Shape::Text(text) => Some(text.galley.text().to_string()),
            _ => None,
        })
        .collect()
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn failed_mac_delivery_recovers_only_the_latest_live_reminder_once() {
        for service in [Chat, Notifications] {
            let mut app = window();
            observe(&mut app, 3, 4, false);
            let group = route_id(&app.account, app.x.profile.as_deref(), service);
            let sent = Instant::now();
            app.alerts.fallback.record(service, Some(sent));
            app.recover_banner(&group, sent - Duration::from_secs(1));
            app.recover_banner("unrelated", sent);
            assert!(app.alerts.banners.is_empty());
            app.recover_banner(&group, sent);
            assert_eq!(app.alerts.banners.len(), 1);
            assert_eq!(app.alerts.banners[0].service, service);
            assert!(!app.alerts.banners[0].detailed());
            app.alerts.banners.clear();
            app.recover_banner(&group, sent);
            assert!(app.alerts.banners.is_empty());
            assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn failed_mac_delivery_cannot_revive_an_old_or_unwanted_banner() {
        for case in 0..8 {
            let mut app = window();
            observe(&mut app, 2, 0, false);
            let group = route_id(&app.account, app.x.profile.as_deref(), Notifications);
            let mut sent = Instant::now();
            if case == 0 {
                sent -= BADGE_LIFETIME;
            }
            app.alerts.fallback.record(Notifications, Some(sent));
            match case {
                0 => (),
                1 => app.alerts.acknowledge(Notifications),
                2 => app.account.handle = "another".into(),
                3 => app.store.data.notices.in_app = false,
                4 => app.store.data.notices.snooze(60),
                5 => observe(&mut app, 0, 0, true),
                6 => app.alerts.suspend(),
                _ => app.alerts.watcher.finish(&app.ctx, false),
            }
            app.recover_banner(&group, sent);
            assert!(app.alerts.banners.is_empty(), "case {case}");
        }
    }

    #[test]
    fn one_destination_per_delivery_and_no_system_fallback_without_permission() {
        let mut prefs: Preferences = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert!(prefs.in_app && prefs.system && !prefs.snoozed());
        for status in [
            Status::Authorized,
            Status::Checking,
            Status::NotDetermined,
            Status::Denied,
            Status::Unsupported,
        ] {
            assert_eq!(prefs.delivery(Chat, true, status), Window);
            assert_eq!(
                prefs.delivery(Chat, false, status),
                if status == Status::Authorized {
                    Mac
                } else {
                    Window
                }
            );
        }
        prefs.in_app = false;
        assert_eq!(prefs.delivery(Notifications, true, Status::Authorized), Mac);
        assert_eq!(prefs.delivery(Chat, true, Status::Denied), Quiet);
        prefs.system = false;
        assert_eq!(prefs.delivery(Chat, true, Status::Authorized), Quiet);
        prefs.in_app = true;
        assert_eq!(
            prefs.delivery(Notifications, false, Status::Authorized),
            Window
        );
        prefs.chat = false;
        assert_eq!(prefs.delivery(Chat, true, Status::Authorized), Quiet);
        prefs.enabled = false;
        assert_eq!(
            prefs.delivery(Notifications, true, Status::Authorized),
            Quiet
        );
    }

    #[test]
    fn returning_to_a_busy_window_shows_only_current_counts_once() {
        let mut app = window();
        observe(&mut app, 1, 2, false);
        assert!(app.alerts.banners.is_empty());
        for n in 3..=14 {
            observe(&mut app, n, n + 1, false);
        }
        assert_eq!(app.alerts.banners.len(), 2);
        assert!(frame(&mut app, false).is_empty());
        app.dialog = Dialog::Editor;
        assert!(frame(&mut app, true).is_empty());
        assert!(app.alerts.banners.iter().all(|b| !b.shown));
        app.dialog = Dialog::None;
        frame(&mut app, true);
        let body = frame(&mut app, true);
        assert!(body.iter().any(|s| s == "14 unread notifications"));
        assert!(body.iter().any(|s| s == "15 unread chats"));
        assert!(app.alerts.banners.iter().all(|b| b.shown));
        assert_eq!(app.alerts.banners.len(), 2);
        app.alerts.banners.clear();
        observe(&mut app, 14, 15, true);
        assert!(frame(&mut app, true).is_empty());
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        #[cfg(target_os = "macos")]
        assert!(app.x.surface.is_none() && app.alerts.activity_budget.next.is_none());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_deferred_count_waits_for_current_evidence_and_is_not_reissued_on_recovery() {
        for service in [Notifications, Chat] {
            let mut app = window();
            let (activity, chat) = match service {
                Notifications => (3, 0),
                _ => (0, 3),
            };
            // No system delivery is available. Store one local reminder.
            observe(&mut app, 0, 0, false);
            observe(&mut app, activity, chat, false);
            let deadline = app.alerts.banners[0].expires;
            assert!(frame(&mut app, false).is_empty());
            app.receive_badges(
                Snapshot {
                    handle: "reader".into(),
                    owner_id: Some("8".into()),
                    notifications: (service != Notifications).then_some(Badge::Count(0)),
                    chat: (service != Chat).then_some(Badge::Count(0)),
                },
                true,
            )
            .unwrap();
            assert!(frame(&mut app, true).is_empty());
            assert_eq!(app.alerts.current_badge(service), None);
            assert!(!app.alerts.banners[0].shown);
            assert_eq!(app.alerts.banners[0].expires, deadline);
            // A failed read followed by a successful one with the same
            // value must neither restart the wait nor duplicate delivery.
            app.alerts.watcher.finish(&app.ctx, false);
            assert!(frame(&mut app, true).is_empty());
            observe(&mut app, activity, chat, true);
            app.alerts.watcher.finish(&app.ctx, true);
            assert_eq!(app.alerts.banners.len(), 1);
            assert_eq!(app.alerts.banners[0].expires, deadline);
            frame(&mut app, true);
            let rendered = frame(&mut app, true);
            let text = if service == Notifications {
                "3 unread notifications"
            } else {
                "3 unread chats"
            };
            assert_eq!(rendered.iter().filter(|s| s.as_str() == text).count(), 1);
            assert!(app.alerts.banners[0].shown);
            assert!(app.alerts.banners[0].expires < deadline);
            app.alerts.acknowledge(service);
            observe(&mut app, activity, chat, true);
            assert!(app.alerts.banners.is_empty());
            assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
        }
    }

    #[test]
    fn stale_read_disabled_and_cross_account_reminders_never_reappear() {
        for case in 0..8 {
            let mut app = window();
            observe(&mut app, 0, 0, false);
            observe(&mut app, 3, 0, false);
            assert_eq!(app.alerts.banners.len(), 1);
            match case {
                0 => observe(&mut app, 0, 0, false),
                1 => app.alerts.banners[0].expires = Instant::now(),
                2 => app.account.id = "10".into(),
                3 => app.x.profile = Some("new".into()),
                4 => app.store.data.notices.in_app = false,
                5 => app.alerts.acknowledge(Notifications),
                6 => app.alerts.suspend(),
                _ => app.store.data.notices.activity = false,
            }
            assert!(frame(&mut app, true).is_empty());
            assert!(app.alerts.banners.is_empty());
        }
    }

    #[test]
    fn mute_survives_restart_without_losing_badges_or_replaying_missed_events() {
        let mut app = window();
        observe(&mut app, 0, 1, true);
        observe(&mut app, 1, 1, true);
        observe(&mut app, 1, 2, false);
        assert_eq!(app.alerts.banners.len(), 2);
        let before = app.store.data.notices;
        let mut prefs = before;
        prefs.snooze(480);
        prefs.activity_details = true;
        let loaded: Preferences =
            serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
        assert!(loaded.snoozed() && !loaded.detailed());
        assert_eq!(loaded.delivery(Chat, false, Status::Authorized), Quiet);
        prefs.activity_details = false;
        app.store.data.notices = prefs;
        app.alerts.preferences_changed(before, prefs);
        assert_eq!(app.alerts.counts.total(prefs), 3);
        observe(&mut app, 5, 4, false);
        observe(&mut app, 6, 5, true);
        assert!(app.alerts.banners.is_empty());
        assert_eq!(app.alerts.counts.total(prefs), 11);
        app.store.data.notices.snooze(0);
        app.alerts
            .preferences_changed(prefs, app.store.data.notices);
        assert!(!app.store.data.notices.snoozed());
        observe(&mut app, 6, 5, true);
        assert!(frame(&mut app, true).is_empty());
        observe(&mut app, 6, 6, true);
        assert_eq!(app.alerts.banners.len(), 1);
        assert_eq!(app.alerts.banners.front().unwrap().service, Chat);
    }
}
