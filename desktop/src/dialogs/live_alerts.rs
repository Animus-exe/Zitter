//! The signed-in panel reads only the same observations as the sidebar.
//! Drawing it never polls X or opens either inbox.
use super::*;
use desktop_notifications::Status;
use zitter_api::alerts::Badge;

fn value(badge: Badge) -> String {
    match badge {
        Badge::Count(0) => "All clear".into(),
        Badge::Count(n) if n <= 99 => format!("{n} unread"),
        Badge::Count(_) => "99+ unread".into(),
        Badge::AtLeast(n) => format!("{}+ unread", n.min(99)),
        Badge::Unread => "Unread".into(),
    }
}

impl App {
    fn channel_label(&self, service: Service, enabled: bool) -> String {
        let prefs = self.store.data.notices;
        if !prefs.enabled || !enabled {
            "Off".into()
        } else if self.alerts.suspended() {
            "Paused".into()
        } else if prefs.hide_counts {
            "Counts hidden".into()
        } else if let Some(badge) = self.alerts.current_badge(service) {
            value(badge)
        } else if self.alerts.last_check.is_none() && self.alerts.problem.is_none() {
            "Checking…".into()
        } else {
            "Unavailable".into()
        }
    }

    fn monitor_label(&self) -> String {
        let prefs = self.store.data.notices;
        if self.alerts.suspended() {
            return "Account check needed".into();
        }
        if !prefs.enabled || !(prefs.activity || prefs.chat) {
            return "Monitoring off".into();
        }
        if let Some(wait) = self.alerts.retry_in() {
            return if wait.as_secs() < 60 {
                "Retry in under a minute".into()
            } else {
                format!("Retry in {} min", wait.as_secs().div_ceil(60))
            };
        }
        match self.alerts.last_check.map(|last| last.elapsed().as_secs()) {
            None => "Waiting for Home".into(),
            Some(0..60) => "Checked just now".into(),
            Some(s @ 60..3600) => format!("Checked {} min ago", s / 60),
            Some(_) => "Last check over an hour ago".into(),
        }
    }

    fn delivery_label(&self, status: Status) -> &'static str {
        let prefs = self.store.data.notices;
        if prefs.snoozed() && prefs.enabled {
            return "Banners muted";
        }
        if prefs.system && status == Status::Denied {
            return "Mac alerts blocked";
        }
        if !prefs.enabled || !(prefs.activity || prefs.chat) {
            return match status {
                Status::Authorized => "Mac access allowed",
                Status::NotDetermined => "Mac access not requested",
                _ => "",
            };
        }
        match (prefs.in_app, prefs.system && status == Status::Authorized) {
            (true, true) => "In-app and Mac alerts",
            (true, false) => "In-app alerts",
            (false, true) => "Mac alerts",
            (false, false) => "Badges only",
        }
    }

    pub(super) fn live_alerts(&mut self, ui: &mut Ui, status: Status) -> bool {
        let prefs = self.store.data.notices;
        let r = row(ui, 60.);
        let w = (r.width() - 10.) / 2.;
        #[cfg(target_os = "macos")]
        let can_open = self.thread_session()
            && self.x.pane.is_none()
            && !self.chat.protects_draft()
            && !self.sharing_in_flight()
            && !self.heart_in_flight()
            && self.manual.editor.is_none();
        #[cfg(not(target_os = "macos"))]
        let can_open = false;
        for (x, service, enabled, icon, name) in [
            (
                r.left(),
                Service::Notifications,
                prefs.activity,
                I::Bell,
                "Notifications",
            ),
            (
                r.right() - w,
                Service::Chat,
                prefs.chat,
                I::MessageCircle,
                "Chat inbox",
            ),
        ] {
            let area = rect(x, r.top(), w, r.height());
            let label = self.channel_label(service, enabled);
            let response = ui.interact(
                area,
                ui.make_persistent_id(("live-alerts", name)),
                if can_open {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            response.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Button, can_open, format!("{name}, {label}"))
            });
            let hover = can_open && (response.hovered() || response.has_focus());
            box_fill(ui, area, 15, if hover { LIGHT } else { WHITE });
            border(ui, area, 15, if response.has_focus() { INK } else { LINE });
            glyph(ui, pos2(x + 24., area.center().y), icon, 19., INK);
            let width = w - 71.;
            text(
                ui,
                x + 44.,
                area.top() + 20.,
                elide(ui, name, 15., true, width),
                15.,
                true,
                INK,
            );
            text(
                ui,
                x + 44.,
                area.top() + 40.,
                elide(ui, &label, 14., false, width),
                14.,
                false,
                GREY,
            );
            if can_open {
                glyph(
                    ui,
                    pos2(area.right() - 16., area.center().y),
                    I::ChevronRight,
                    14.,
                    GREY,
                );
                let response = response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(if service == Service::Notifications {
                        "Open Notifications. X may mark activity as read."
                    } else {
                        "Open Chat inbox"
                    });
                if response.clicked() {
                    self.close_dialog();
                    #[cfg(target_os = "macos")]
                    if matches!(
                        (self.desk, service),
                        (Desk::Inbox, Service::Notifications) | (Desk::Chat, Service::Chat)
                    ) {
                        return true;
                    }
                    self.service(service, None);
                    return true;
                }
            }
        }
        let status_row = row(ui, 21.);
        let right = self.delivery_label(status);
        let width = status_row.width() / 2. - 4.;
        let right = elide(ui, right, 13.5, false, width);
        let right_width = ui
            .painter()
            .layout_no_wrap(right.clone(), font(13.5, false), tone(ui, GREY))
            .size()
            .x;
        text(
            ui,
            status_row.left() + 2.,
            status_row.center().y,
            elide(ui, &self.monitor_label(), 13.5, false, width),
            13.5,
            false,
            GREY,
        );
        text(
            ui,
            status_row.right() - 2. - right_width,
            status_row.center().y,
            right,
            13.5,
            false,
            GREY,
        );
        // Keep relative time accurate on an idle dialog. This repaints the
        // panel and has no effect on the watcher's schedule.
        if prefs.enabled && (prefs.activity || prefs.chat) && !self.alerts.suspended() {
            ui.ctx().request_repaint_after(Duration::from_secs(15));
            if self.check_session
                && ui.is_rect_visible(r)
                && ((prefs.activity && self.alerts.current_badge(Service::Notifications).is_some())
                    || (prefs.chat && self.alerts.current_badge(Service::Chat).is_some()))
                && ui.ctx().data_mut(|d| {
                    let seen =
                        d.get_temp_mut_or_default::<bool>(Id::new("reported-account-alert-panel"));
                    !std::mem::replace(seen, true)
                })
            {
                self.checkpoint("Native alert settings rendered with current Home badge data");
            }
        }
        false
    }
}
