//! Notification tools for wide windows. Use only the current list and the
//! portrait cache. Opening this column never asks for another X surface.
use super::*;
use zitter_api::inbox::Kind;

fn action(kind: Kind) -> &'static str {
    match kind {
        Kind::Follow => "Followed you",
        Kind::Like => "Liked your post",
        Kind::Repost => "Reposted your post",
        Kind::Reply => "Replied",
        Kind::Mention => "Mentioned you",
        Kind::Post => "Posted",
        Kind::Other => "View profile",
    }
}

impl App {
    pub(crate) fn activity_sidebar(&mut self, ui: &mut Ui, rail: Rect) {
        let bounds = rail.shrink2(vec2(22., 0.));
        let left = bounds.left();
        let w = bounds.width();
        let heading = left + 17.;
        let prefs = self.store.data.notices;
        let mac = prefs.system && self.alerts.status() == desktop_notifications::Status::Authorized;
        let active = prefs.enabled && !self.alerts.suspended() && (prefs.activity || prefs.chat);
        let label = if !prefs.enabled {
            "Monitoring off"
        } else if !active {
            "Monitoring paused"
        } else if prefs.snoozed() {
            "Banners muted"
        } else {
            match (prefs.in_app, mac) {
                (true, true) => "Zitter and macOS banners",
                (true, false) => "In-app banners only",
                (false, true) => "macOS banners only",
                (false, false) => "Badges only",
            }
        };
        let panel = rect(left, 38., w, 137.);
        border(ui, panel, 16, LINE);
        text(ui, heading, 65., "Desktop alerts", 19., true, INK);
        glyph(
            ui,
            pos2(heading + 8., 94.),
            if prefs.snoozed() { I::BellOff } else { I::Bell },
            16.,
            GREY,
        );
        text(ui, heading + 24., 94., label, 14., false, GREY);
        let can_mute = active && (prefs.in_app || mac || prefs.snoozed());
        let half = (w - 42.) / 2.;
        let settings = rect(heading, 122., if can_mute { half } else { w - 34. }, 35.);
        if pill(
            ui,
            settings,
            if can_mute {
                "Settings"
            } else {
                "Notification settings"
            },
            false,
        ) {
            self.show_alert_settings();
            return;
        }
        if can_mute {
            let button = rect(settings.right() + 8., 122., half, 35.);
            let muted = prefs.snoozed();
            if pill(ui, button, if muted { "Resume" } else { "Mute 1h" }, true) {
                let current = &mut self.store.data.notices;
                current.snooze(if muted { 0 } else { 60 });
                self.alerts.preferences_changed(prefs, *current);
                self.store.save();
                ui.ctx().request_repaint();
            }
        }
        if !self.valid_inbox() {
            return;
        }
        let top = panel.bottom() + 18.;
        let limit = ((rail.height() - top - 76.) / 62.).clamp(0., 6.) as usize;
        let people = self
            .activity
            .list
            .recent_people(limit, &self.store.data.muted_activity);
        if people.is_empty() {
            return;
        }
        border(
            ui,
            rect(left, top, w, 63. + 62. * people.len() as f32),
            16,
            LINE,
        );
        text(ui, heading, top + 28., "Recent people", 19., true, INK);
        let mut target = None;
        for (i, (name, notification)) in people.into_iter().enumerate() {
            let row = rect(left + 1., top + 51. + 62. * i as f32, w - 2., 62.);
            let response = ui
                .interact(
                    row,
                    ui.make_persistent_id(("inbox-person", name)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            let title = format!("@{name}");
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &title));
            if response.hovered() || response.has_focus() {
                box_fill(ui, row, 0, SIDE);
            }
            let cy = row.center().y;
            let picture = rect(heading, cy - 19., 38., 38.);
            if let Some(tex) = notification
                .avatar
                .as_ref()
                .and_then(|url| self.media.cached(ui.ctx(), url))
            {
                image_at(ui, &tex, picture, 19, true);
            } else {
                box_fill(ui, picture, 19, LIGHT);
                centered(
                    ui,
                    picture.center(),
                    name.chars()
                        .next()
                        .unwrap_or('?')
                        .to_ascii_uppercase()
                        .to_string(),
                    16.,
                    true,
                    INK,
                );
            }
            let x = picture.right() + 11.;
            text(
                ui,
                x,
                cy - 10.,
                elide(ui, &title, 14.5, true, w - 106.),
                14.5,
                true,
                INK,
            );
            text(ui, x, cy + 11., action(notification.kind), 13., false, GREY);
            glyph(ui, pos2(row.right() - 21., cy), I::ChevronRight, 15., DIM);
            if response.on_hover_text(format!("View {title}")).clicked() {
                target = Some(format!("/{name}"));
            }
        }
        if let Some(path) = target {
            self.discover_target(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.desk = Desk::Inbox;
        app.activity.owner = Some(app.inbox_owner());
        let raw = r#"{"path":"/notifications","handle":"reader","empty":false,"rows":[
            {"title":"Self","actor":"READER","post":true,"reply":false,"body":"Self post"},
            {"title":"Ada followed you","actor":"Ada","post":false,"reply":false,"body":""},
            {"title":"Ada liked your post","actor":"aDA","post":false,"reply":false,"body":""},
            {"title":"@fake followed you","post":false,"reply":false,"body":""},
            {"title":"Kai","actor":"Kai","post":true,"reply":true,"body":"Hi","target":"/kai/status/98"}
        ]}"#;
        let page = parse_snapshot(raw, "reader").unwrap().unwrap();
        app.activity.list.loaded(page);
        app.store.data.notices.enabled = true;
        app.store.data.notices.system = false;
        app
    }

    fn frame(app: &mut App, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let rail = rect(782., 0., 298., 600.);
        let input = RawInput {
            screen_rect: Some(rect(0., 0., 1080., 600.)),
            events,
            ..Default::default()
        };
        let output = app.ctx.clone().run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                app.activity_sidebar(ui, rail);
            });
        });
        assert!(app.browser_requests.is_empty() && app.x.surface.is_none());
        assert!(app.activity.visit.is_none() && !app.activity.requested);
        output
            .shapes
            .into_iter()
            .filter_map(|shape| match shape.shape {
                Shape::Text(t) => {
                    let center = t.pos + t.galley.size() / 2.;
                    assert!(rail.contains(center));
                    Some((t.galley.text().to_owned(), center))
                }
                _ => None,
            })
            .collect()
    }

    fn locate(app: &mut App, label: &str) -> Pos2 {
        frame(app, vec![])
            .into_iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("Missing {label}"))
            .1
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn click(app: &mut App, label: &str) {
        let pos = locate(app, label);
        frame(app, vec![Event::PointerMoved(pos)]);
        frame(app, vec![button(pos, true)]);
        frame(app, vec![button(pos, false)]);
    }

    #[test]
    fn recent_people_use_each_verified_actor_once_and_open_their_profile() {
        let mut app = fixture();
        let labels = frame(&mut app, vec![]);
        let names: Vec<_> = labels
            .iter()
            .filter(|(name, _)| name.starts_with('@'))
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(names, ["@Ada", "@Kai"]);
        assert!(labels.iter().any(|(text, _)| text == "Followed you"));
        assert!(!labels.iter().any(|(text, _)| text == "Liked your post"));
        assert!(
            app.activity
                .list
                .recent_people(0, &app.store.data.muted_activity)
                .is_empty()
        );
        assert_eq!(
            app.activity
                .list
                .recent_people(1, &app.store.data.muted_activity)
                .len(),
            1
        );
        click(&mut app, "@Kai");
        assert!(matches!(
            &app.x.pane,
            Some(Pane::Author { handle, append: false }) if handle == "Kai"
        ));
    }

    #[test]
    fn mute_requires_a_current_actor_and_keeps_other_alerts_enabled() {
        let mut app = fixture();
        let prefs = app.store.data.notices;
        for actor in ["fake", "READER", "not_on_the_page"] {
            app.inbox_action(inbox::Action::Mute(actor.into()));
        }
        assert!(app.store.data.muted_activity.is_empty());
        app.inbox_action(inbox::Action::Mute("Ada".into()));
        let labels = frame(&mut app, vec![]);
        assert!(
            !labels
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("@ada"))
        );
        assert!(labels.iter().any(|(name, _)| name == "@Kai"));
        assert!(app.store.data.notices == prefs);
        app.account.id = "8".into();
        app.inbox_action(inbox::Action::Mute("Kai".into()));
        app.account.id = "7".into();
        assert!(
            frame(&mut app, vec![])
                .iter()
                .any(|(name, _)| name == "@Kai")
        );
    }

    #[test]
    fn changing_account_or_permission_cancels_a_held_profile_click() {
        for change in 0..4 {
            let mut app = fixture();
            let pos = locate(&mut app, "@Ada");
            frame(&mut app, vec![Event::PointerMoved(pos)]);
            frame(&mut app, vec![button(pos, true)]);
            match change {
                0 => app.account.id = "8".into(),
                1 => app.x.profile = Some("other".into()),
                2 => app.login = Default::default(),
                _ => app.alerts.suspend(),
            }
            let labels = frame(&mut app, vec![button(pos, false)]);
            assert!(
                !labels
                    .iter()
                    .any(|(text, _)| text.starts_with('@') || text == "Recent people")
            );
            assert!(app.x.pane.is_none());
        }
    }

    #[test]
    fn mute_resume_and_settings_only_change_local_notification_controls() {
        let mut app = fixture();
        let original = app.store.data.notices;
        let start = Utc::now().timestamp() as u64;
        click(&mut app, "Mute 1h");
        let end = Utc::now().timestamp() as u64;
        let muted = app.store.data.notices;
        assert!((start + 3600..=end + 3600).contains(&muted.snoozed_until));
        assert!(muted.snoozed() && muted.enabled && muted.activity && muted.chat);
        assert!(
            frame(&mut app, vec![])
                .iter()
                .any(|(s, _)| s == "Banners muted")
        );
        click(&mut app, "Resume");
        assert!(app.store.data.notices == original);
        click(&mut app, "Settings");
        assert!(app.dialog == Dialog::Alerts && app.x.pane.is_none());
        app.close_dialog();
        app.store.data.notices.enabled = false;
        click(&mut app, "Notification settings");
        assert!(app.dialog == Dialog::Alerts && !app.store.data.notices.enabled);
    }
}
