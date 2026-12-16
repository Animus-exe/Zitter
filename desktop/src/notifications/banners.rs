//! In-app alerts share one short-lived queue. Only an explicit click may
//! enter the same account and destination checks as a system notification.
use super::*;
use zeroize::Zeroizing;
use zitter_api::inbox::Kind;

pub(super) const VISIBLE: usize = 3;
pub(super) const LIFETIME: Duration = Duration::from_secs(8);
const HEIGHT: f32 = 74.;
const GAP: f32 = 8.;

pub(super) struct Banner {
    pub(super) service: Service,
    route: String,
    pub(super) expires: Instant,
    pub(super) shown: bool,
    detail: Option<Detail>,
}

struct Detail {
    kind: Kind,
    text: Zeroizing<String>,
    preview: bool,
}

impl Banner {
    #[cfg(any(test, target_os = "macos"))]
    pub(super) fn count(service: Service, route: String) -> Self {
        Self {
            service,
            route,
            // A count can wait while the app is hidden or a video covers
            // every slot. Its eight seconds start on the first visible frame.
            expires: Instant::now() + Duration::from_secs(300),
            shown: false,
            detail: None,
        }
    }

    #[cfg(any(test, target_os = "macos"))]
    pub(super) fn detail(
        route: String,
        kind: Kind,
        text: Zeroizing<String>,
        preview: bool,
    ) -> Self {
        Self {
            // Keep optional names/text in memory only briefly, even if a
            // native player or another foreground layer takes over the window.
            expires: Instant::now() + Duration::from_secs(30),
            detail: Some(Detail {
                kind,
                text,
                preview,
            }),
            ..Self::count(Service::Notifications, route)
        }
    }

    #[cfg(any(test, target_os = "macos"))]
    pub(super) fn detailed(&self) -> bool {
        self.detail.is_some()
    }

    fn permitted(&self, prefs: Preferences, owner: &str, details: bool) -> bool {
        let channel = match self.service {
            Service::Notifications => prefs.activity,
            Service::Chat => prefs.chat,
            _ => false,
        };
        if !prefs.enabled || !prefs.in_app || prefs.snoozed() || !channel {
            return false;
        }
        match &self.detail {
            None => self.route == owner,
            Some(data) => {
                self.service == Service::Notifications
                    && details
                    && prefs.detailed()
                    && (!data.preview || prefs.post_preview)
                    && self
                        .route
                        .strip_prefix(owner)
                        .is_some_and(|id| id.starts_with('.'))
            }
        }
    }
}

impl Alerts {
    #[cfg(any(test, target_os = "macos"))]
    pub(super) fn enqueue(&mut self, card: Banner) {
        // A count replaces its earlier count. Specific events supersede
        // a generic activity card, but never displace a pending chat.
        let now = Instant::now();
        self.banners.retain(|old| {
            old.expires > now
                && old.route != card.route
                && (old.service != card.service || old.detailed())
        });
        self.banners.push_front(card);
        let mut details = 0;
        self.banners.retain(|item| {
            if !item.detailed() {
                return true;
            }
            details += 1;
            details <= VISIBLE
        });
    }
}

fn icon(kind: Kind) -> I {
    match kind {
        Kind::Follow => I::UserPlus,
        Kind::Like => I::Heart,
        Kind::Repost => I::Repeat2,
        Kind::Reply => I::Reply,
        Kind::Mention => I::AtSign,
        _ => I::Bell,
    }
}

// Keep the title bar, search, fixed chat composer and bottom notices clear.
// If AVKit covers part of the window it sits above egui, so skip that space.
fn slots(bounds: Rect, video: Option<Rect>, count: usize) -> Vec<Rect> {
    let width = (bounds.width() - 32.).min(338.);
    if width < 248. {
        return Vec::new();
    }
    let mut bottom = bounds.bottom() - 136.;
    let mut slots = Vec::with_capacity(VISIBLE);
    while slots.len() < count.min(VISIBLE) && bottom - HEIGHT >= bounds.top() + 214. {
        let slot = rect(bounds.right() - width - 16., bottom - HEIGHT, width, HEIGHT);
        if let Some(tile) = video
            && slot.intersects(tile)
        {
            bottom = tile.top() - GAP;
        } else {
            slots.push(slot);
            bottom -= HEIGHT + GAP;
        }
    }
    slots.reverse();
    slots
}

#[derive(Clone, Copy)]
enum Press {
    Dismiss,
    Open,
}

fn card(
    ctx: &Context,
    index: usize,
    id: Id,
    area: Rect,
    symbol: I,
    title: &str,
    body: &str,
) -> Option<Press> {
    // egui remembers each Area. Reuse only three layers, but give each
    // delivery distinct hit targets so a replacement cannot inherit a press.
    Area::new(Id::new(("alert-slot", index)))
        .order(Order::Foreground)
        .fixed_pos(area.min)
        .default_size(area.size())
        .movable(false)
        // Only the two actionable controls should participate in Tab order.
        .sense(Sense::hover())
        .show(ctx, |ui| {
            let r = ui.allocate_exact_size(area.size(), Sense::hover()).0;
            let id = id.with(index);
            let response = ui
                .interact(r, id.with("open"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, title));
            let shadow = epaint::Shadow {
                offset: [0, 3],
                blur: 14,
                spread: 0,
                color: Color32::from_black_alpha(32),
            };
            ui.painter().add(shadow.as_shape(r, 16));
            box_fill(ui, r, 16, if response.hovered() { SIDE } else { WHITE });
            border(ui, r, 16, if response.has_focus() { INK } else { STROKE });
            let mark = r.left_center() + vec2(29., 0.);
            ui.painter().circle_filled(mark, 17., tone(ui, INK));
            glyph(ui, mark, symbol, 17., WHITE);
            let left = r.left() + 57.;
            let width = r.width() - 96.;
            let lines = timeline::wrapped(ui, body, 13.5, 17., width, 2, GREY);
            let y = r.center().y - (lines.size().y + 21.) / 2.;
            text(
                ui,
                left,
                y + 8.,
                elide(ui, title, 14.5, true, width),
                14.5,
                true,
                INK,
            );
            ui.painter()
                .galley(pos2(left, y + 21.), lines, tone(ui, GREY));
            let close = r.right_top() + vec2(-21., 21.);
            let target = Rect::from_center_size(close, Vec2::splat(32.));
            let dismiss = ui
                .interact(target, id.with("dismiss"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Dismiss");
            dismiss.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Button, true, format!("Dismiss {title}"))
            });
            if dismiss.has_focus() || dismiss.hovered() {
                box_fill(ui, target, 16, LIGHT);
            }
            if dismiss.has_focus() {
                border(ui, target, 16, INK);
            }
            glyph(
                ui,
                close,
                I::X,
                18.,
                if dismiss.hovered() || dismiss.has_focus() {
                    INK
                } else {
                    GREY
                },
            );
            if dismiss.clicked() {
                Some(Press::Dismiss)
            } else if response.clicked() {
                Some(Press::Open)
            } else {
                None
            }
        })
        .inner
}

impl App {
    pub(crate) fn banners(&mut self, ctx: &Context) {
        let now = Instant::now();
        self.alerts.examples.retain(|(_, expires)| *expires > now);
        self.alerts.banners.retain(|card| card.expires > now);
        #[cfg(target_os = "macos")]
        if !self.alerts.banners.is_empty() && !self.thread_session() {
            self.alerts.banners.clear();
        }
        let example = !self.alerts.examples.is_empty();
        if !example && self.alerts.banners.is_empty() {
            return;
        }
        let expires = self
            .alerts
            .banners
            .iter()
            .map(|card| card.expires)
            .chain(self.alerts.examples.iter().map(|(_, expires)| *expires))
            .min();
        if let Some(next) = expires {
            ctx.request_repaint_after(next - now);
        }
        if self.dialog != Dialog::None
            || self.x.pane.is_some()
            || Popup::is_any_open(ctx)
            || !ctx.input(|i| i.focused && i.viewport().minimized != Some(true))
        {
            return;
        }
        #[cfg(target_os = "macos")]
        let video = self
            .inline_video
            .as_ref()
            .and_then(|v| v.tile)
            .map(|(_, tile)| tile);
        #[cfg(not(target_os = "macos"))]
        let video = None;
        if example {
            let positions = slots(ctx.content_rect(), video, self.alerts.examples.len());
            let prefs = self.store.data.notices;
            for (index, (area, &(service, expires))) in
                positions.into_iter().zip(&self.alerts.examples).enumerate()
            {
                let (symbol, title, body) = if service == Service::Chat {
                    let chat = if prefs.hide_counts {
                        "You have new activity on X"
                    } else {
                        "2 unread chats"
                    };
                    (I::MessageCircle, "Example · Chat", chat)
                } else {
                    let body = prefs.example_activity(self.alerts.status());
                    let icon = if body.starts_with('@') {
                        I::Reply
                    } else {
                        I::Bell
                    };
                    (icon, "Example · Activity", body)
                };
                let id = Id::new(("alert-example", service == Service::Chat, expires));
                if let Some(press) = card(ctx, index, id, area, symbol, title, body) {
                    match press {
                        Press::Dismiss => {
                            self.alerts.examples.remove(index);
                        }
                        Press::Open => {
                            self.alerts.examples.clear();
                            self.dialog = Dialog::Alerts;
                        }
                    }
                    ctx.request_repaint();
                    break;
                }
            }
            return;
        }

        if !self.signed_in() || self.alerts.suspended {
            self.alerts.banners.clear();
            return;
        }
        let prefs = self.store.data.notices;
        #[cfg(target_os = "macos")]
        let details = self.can_detail();
        let allow_text = prefs.system_details(self.alerts.status());
        #[cfg(not(target_os = "macos"))]
        let details = false;
        let activity = route_id(
            &self.account,
            self.x.profile.as_deref(),
            Service::Notifications,
        );
        let chat = route_id(&self.account, self.x.profile.as_deref(), Service::Chat);
        self.alerts.banners.retain(|item| {
            #[cfg(target_os = "macos")]
            if self.desk == Desk::Inbox && item.service == Service::Notifications {
                return false;
            }
            let owner = if item.service == Service::Chat {
                &chat
            } else {
                &activity
            };
            item.permitted(prefs, owner, details)
                && item
                    .detail
                    .as_ref()
                    .is_none_or(|d| !d.preview || allow_text)
        });
        #[cfg(target_os = "macos")]
        if !self.chat.can_leave() {
            return;
        }
        // A missing or stale count cannot start a timer, consume a slot,
        // or become a clickable reminder. Keep its original queue deadline.
        // A verified inbox event has its own evidence and shorter lifetime.
        let ready = self
            .alerts
            .banners
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let badge = self.alerts.current_badge(item.service);
                (item.detail.is_some() || badge.is_some_and(|b| number(b) > 0))
                    .then_some((index, badge))
            })
            .take(VISIBLE)
            .collect::<Vec<_>>();
        let positions = slots(ctx.content_rect(), video, ready.len());
        for (slot, (area, (index, badge))) in positions.into_iter().zip(ready).enumerate() {
            let item = &mut self.alerts.banners[index];
            if !item.shown {
                item.shown = true;
                item.expires = now + LIFETIME;
                ctx.request_repaint_after(LIFETIME);
            }
            let (title, count) = title_body(item.service, badge, prefs.hide_counts);
            let (symbol, body) = if let Some(data) = &item.detail {
                (icon(data.kind), data.text.as_str())
            } else {
                (
                    if item.service == Service::Chat {
                        I::MessageCircle
                    } else {
                        I::Bell
                    },
                    count.as_str(),
                )
            };
            let id = Id::new(("alert-card", &item.route, item.expires));
            if let Some(press) = card(ctx, slot, id, area, symbol, title, body) {
                if let Some(selected) = self.alerts.banners.remove(index)
                    && matches!(press, Press::Open)
                {
                    self.alerts.opened = Some(selected.route);
                    self.handle_opened();
                }
                ctx.request_repaint();
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Rect {
        rect(0., 0., 700., 600.)
    }

    fn window() -> App {
        App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        )
    }

    fn frame(app: &mut App, events: Vec<Event>, focused: bool) -> Vec<String> {
        let ctx = app.ctx.clone();
        let input = RawInput {
            screen_rect: Some(screen()),
            events,
            focused,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.banners(ctx))
            .shapes
            .into_iter()
            .filter_map(|shape| match shape.shape {
                Shape::Text(text) => {
                    assert!(screen().contains_rect(text.visual_bounding_rect()));
                    Some(text.galley.text().to_owned())
                }
                _ => None,
            })
            .collect()
    }

    fn click(app: &mut App, pos: Pos2) {
        frame(app, vec![Event::PointerMoved(pos)], true);
        for pressed in [true, false] {
            frame(
                app,
                vec![Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                }],
                true,
            );
        }
    }

    #[test]
    fn demo_examples_are_local_and_do_not_grant_request_or_route_anything() {
        let mut app = window();
        let before = serde_json::to_value(app.store.data.notices).unwrap();
        app.dialog = Dialog::Alerts;
        app.check_session = true;
        app.preview_pending = true;
        app.preview_banner();
        assert!(app.dialog == Dialog::None && !app.preview_pending);
        frame(&mut app, vec![], true);
        let text = frame(&mut app, vec![], true);
        assert!(text.iter().any(|t| t == "Example · Chat"));
        assert!(text.iter().any(|t| t == "Example · Activity"));
        let cards = slots(screen(), None, 2);
        click(&mut app, cards[0].right_top() + vec2(-21., 21.));
        assert!(app.dialog == Dialog::None && app.alerts.examples.len() == 1);
        assert_eq!(app.alerts.examples[0].0, Service::Chat);
        click(&mut app, cards[1].center());
        assert!(app.dialog == Dialog::Alerts && app.alerts.examples.is_empty());
        assert_eq!(
            before,
            serde_json::to_value(app.store.data.notices).unwrap()
        );
        assert!(app.alerts.center.is_none() && app.alerts.permission_check.is_none());
        assert!(app.alerts.opened.is_none() && app.alerts.banners.is_empty());
        assert!(app.browser_requests.is_empty() && app.x.pane.is_none());
        #[cfg(target_os = "macos")]
        assert!(app.x.surface.is_none() && app.alerts.activity_budget.next.is_none());
    }

    #[test]
    fn private_previews_show_neither_actor_nor_count_and_never_read_home() {
        let mut app = window();
        app.dialog = Dialog::Alerts;
        app.store.data.notices.hide_counts = true;
        app.preview_banner();
        frame(&mut app, vec![], true);
        let lines = frame(&mut app, vec![], true);
        assert_eq!(
            lines
                .iter()
                .filter(|s| *s == "You have new activity on X")
                .count(),
            2
        );
        assert!(
            !lines
                .iter()
                .any(|line| line.contains('@') || line.contains("unread"))
        );
        assert!(app.alerts.center.is_none() && app.x.pane.is_none());
        assert!(app.alerts.last_check.is_none() && app.browser_requests.is_empty());
    }

    fn real_cards() -> App {
        let mut app = window();
        app.session = Session::SignedIn;
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.store.data.notices.enabled = true;
        #[cfg(target_os = "macos")]
        app.login.grant_for_test(false);
        for n in [0, 2, 3] {
            app.receive_badges(
                Snapshot {
                    handle: "reader".into(),
                    owner_id: Some("7".into()),
                    notifications: Some(Badge::Count(n)),
                    chat: Some(Badge::Count(n)),
                },
                true,
            )
            .unwrap();
        }
        assert_eq!(app.alerts.banners.len(), 2);
        app
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn stale_chat_leaves_the_slot_and_dismiss_target_to_fresh_activity() {
        let mut app = real_cards();
        let deadline = app.alerts.banners[0].expires;
        assert_eq!(app.alerts.banners[0].service, Service::Chat);
        app.receive_badges(
            Snapshot {
                handle: "reader".into(),
                owner_id: Some("7".into()),
                notifications: Some(Badge::Count(2)),
                chat: None,
            },
            false,
        )
        .unwrap();
        frame(&mut app, vec![], true);
        let text = frame(&mut app, vec![], true);
        assert!(text.iter().any(|t| t == "2 unread notifications"));
        assert!(
            text.iter()
                .all(|t| !t.contains("Chat") && !t.contains("chats"))
        );
        click(
            &mut app,
            slots(screen(), None, 1)[0].right_top() + vec2(-21., 21.),
        );
        assert!(app.x.pane.is_none() && app.alerts.opened.is_none());
        assert_eq!(app.alerts.banners.len(), 1);
        let waiting = &app.alerts.banners[0];
        assert_eq!(waiting.service, Service::Chat);
        assert!(!waiting.shown && waiting.expires == deadline);
        app.store.data.notices.hide_counts = true;
        assert!(frame(&mut app, vec![], true).is_empty());
        app.receive_badges(
            Snapshot {
                handle: "reader".into(),
                owner_id: Some("7".into()),
                notifications: None,
                chat: Some(Badge::Count(3)),
            },
            false,
        )
        .unwrap();
        let text = frame(&mut app, vec![], true);
        assert!(text.iter().any(|t| t == "You have new activity on X"));
        assert!(!text.iter().any(|t| t.contains("unread")));
        assert!(app.alerts.banners[0].shown && app.browser_requests.is_empty());
        click(&mut app, slots(screen(), None, 1)[0].center());
        assert_eq!(app.x.pane, Some(Pane::CheckAccount));
        assert!(app.alerts.banners.is_empty());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn replacing_a_stale_card_under_a_held_pointer_never_routes_the_release() {
        let mut app = real_cards();
        app.alerts.chat_checked = None;
        let pos = slots(screen(), None, 1)[0].center();
        let button = |pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        frame(&mut app, vec![], true);
        frame(&mut app, vec![Event::PointerMoved(pos)], true);
        frame(&mut app, vec![button(true)], true);
        app.receive_badges(
            Snapshot {
                handle: "reader".into(),
                owner_id: Some("7".into()),
                notifications: None,
                chat: Some(Badge::Count(3)),
            },
            false,
        )
        .unwrap();
        let text = frame(&mut app, vec![button(false)], true);
        assert!(text.iter().any(|t| t == "3 unread chats"));
        assert!(app.x.pane.is_none() && app.alerts.opened.is_none());
        assert_eq!(app.alerts.banners.len(), 2);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn in_app_names_cannot_reauthorize_post_text_after_mac_access_ends() {
        let mut app = real_cards();
        app.store.data.notices.window_names = true;
        app.store.data.notices.activity_details = true;
        app.store.data.notices.post_preview = true;
        let owner = route_id(&app.account, None, Service::Notifications);
        for (key, text, preview) in [
            ("name", "@writer replied", false),
            ("text", "@writer replied · Private excerpt", true),
        ] {
            app.alerts.enqueue(Banner::detail(
                format!("{owner}.{key}"),
                Kind::Reply,
                Zeroizing::new(text.into()),
                preview,
            ));
        }
        assert!(app.can_detail() && !app.store.data.notices.system_details(app.alerts.status()));
        frame(&mut app, vec![], true);
        let text = frame(&mut app, vec![], true);
        assert!(text.iter().any(|t| t == "@writer replied"));
        assert!(text.iter().any(|t| t == "3 unread chats"));
        assert!(text.iter().all(|t| !t.contains("Private excerpt")));
        assert_eq!(app.alerts.banners.len(), 2);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn revoking_scripting_drops_held_cards_even_while_backgrounded() {
        let mut app = real_cards();
        app.login = Default::default();
        assert!(frame(&mut app, vec![], false).is_empty());
        assert!(app.alerts.banners.is_empty());
        assert!(app.alerts.opened.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn keyboard_can_dismiss_without_opening_a_destination() {
        let mut app = real_cards();
        app.alerts.acknowledge(Service::Chat);
        frame(&mut app, vec![], true);
        frame(&mut app, vec![], true);
        let key = |key| {
            [true, false]
                .map(|pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .into()
        };
        for _ in 0..2 {
            frame(&mut app, key(Key::Tab), true);
            frame(&mut app, vec![], true);
        }
        frame(&mut app, key(Key::Enter), true);
        assert!(app.alerts.banners.is_empty());
        assert!(app.x.pane.is_none() && app.alerts.opened.is_none());
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn generic_click_uses_account_preflight_and_dismiss_only_removes_its_card() {
        let mut app = real_cards();
        frame(&mut app, vec![], true);
        let text = frame(&mut app, vec![], true);
        assert!(text.iter().any(|t| t == "3 unread chats"));
        assert!(text.iter().any(|t| t == "3 unread notifications"));
        let cards = slots(screen(), None, 2);
        click(&mut app, cards[0].right_top() + vec2(-21., 21.));
        assert!(app.x.pane.is_none() && app.alerts.opened.is_none());
        assert_eq!(app.alerts.banners.len(), 1);
        assert_eq!(app.alerts.banners[0].service, Service::Notifications);
        click(&mut app, cards[1].center());
        assert_eq!(app.x.pane, Some(Pane::CheckAccount));
        assert!(app.alerts.banners.is_empty() && app.browser_requests.is_empty());
    }

    #[test]
    fn replacement_cannot_inherit_a_mouse_press_on_an_example() {
        let mut app = real_cards();
        app.dialog = Dialog::Alerts;
        app.preview_banner();
        frame(&mut app, vec![], true);
        let pos = slots(screen(), None, 2)[0].center();
        frame(&mut app, vec![Event::PointerMoved(pos)], true);
        let button = |pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        frame(&mut app, vec![button(true)], true);
        app.alerts.examples.clear();
        frame(&mut app, vec![button(false)], true);
        assert!(app.x.pane.is_none() && app.alerts.opened.is_none());
        assert_eq!(app.alerts.banners.len(), 2);
    }

    #[test]
    fn cards_cannot_reappear_after_expiry_or_an_account_change() {
        let mut app = real_cards();
        app.store.data.notices.hide_counts = true;
        frame(&mut app, vec![], true);
        let text = frame(&mut app, vec![], true);
        assert_eq!(
            text.iter()
                .filter(|s| *s == "You have new activity on X")
                .count(),
            2
        );
        assert!(!text.iter().any(|s| s.contains("unread")));
        assert!(frame(&mut app, vec![], false).is_empty());
        app.account.id = "8".into();
        assert!(frame(&mut app, vec![], true).is_empty());
        assert!(app.alerts.banners.is_empty());
        let mut app = real_cards();
        app.dialog = Dialog::Editor;
        for item in &mut app.alerts.banners {
            item.expires = Instant::now();
        }
        assert!(frame(&mut app, vec![], true).is_empty() && app.alerts.banners.is_empty());
        assert!(app.x.pane.is_none());
    }

    #[test]
    fn three_fresh_events_replace_generic_activity_without_losing_chat() {
        let mut alerts = Alerts::default();
        alerts.enqueue(Banner::count(Service::Chat, "chat".into()));
        alerts.enqueue(Banner::count(Service::Notifications, "owner".into()));
        for n in [1, 2, 3, 3, 4] {
            alerts.enqueue(Banner::detail(
                format!("owner.{n}"),
                Kind::Reply,
                Zeroizing::new("Private synthetic text".into()),
                true,
            ));
        }
        assert_eq!(
            alerts
                .banners
                .iter()
                .map(|b| b.route.as_str())
                .collect::<Vec<_>>(),
            ["owner.4", "owner.3", "owner.2", "chat"]
        );
        let first = &alerts.banners[0];
        let prefs = Preferences {
            enabled: true,
            activity_details: true,
            post_preview: true,
            ..Default::default()
        };
        assert!(first.permitted(prefs, "owner", true));
        assert!(!first.permitted(prefs, "other", true));
        assert!(!first.permitted(prefs, "owner", false));
        for private in [
            Preferences {
                hide_counts: true,
                ..prefs
            },
            Preferences {
                post_preview: false,
                ..prefs
            },
            Preferences {
                activity_details: false,
                ..prefs
            },
            Preferences {
                enabled: false,
                ..prefs
            },
        ] {
            assert!(!first.permitted(private, "owner", true));
        }
        #[cfg(target_os = "macos")]
        {
            alerts.stop_details();
            assert_eq!(alerts.banners.len(), 1);
            assert_eq!(alerts.banners[0].service, Service::Chat);
        }
    }

    #[test]
    fn a_count_waiting_behind_a_preview_gets_its_full_lifetime_when_visible() {
        let mut app = real_cards();
        app.dialog = Dialog::Alerts;
        app.preview_banner();
        frame(&mut app, vec![], true);
        let now = Instant::now();
        assert!(
            app.alerts
                .banners
                .iter()
                .all(|b| !b.shown && b.expires > now + Duration::from_secs(250))
        );
        assert!(slots(screen(), Some(rect(160., 170., 520., 320.)), 2).is_empty());
        app.alerts.examples.clear();
        frame(&mut app, vec![], true);
        assert!(
            app.alerts
                .banners
                .iter()
                .all(|b| b.shown && b.expires <= Instant::now() + LIFETIME)
        );
    }

    #[test]
    fn stack_fits_the_minimum_window_and_skips_native_video_controls() {
        let positions = slots(screen(), None, 4);
        assert_eq!(positions.len(), 3);
        for card in &positions {
            assert!(screen().contains_rect(*card));
            assert!(card.top() >= 214. && card.bottom() <= 464.);
        }
        assert!(
            positions
                .windows(2)
                .all(|pair| !pair[0].intersects(pair[1]))
        );
        let video = positions[2];
        let available = slots(screen(), Some(video), 3);
        assert_eq!(available.len(), 2);
        assert!(available.iter().all(|r| !r.intersects(video)));
        assert!(slots(rect(0., 0., 240., 350.), None, 3).is_empty());
    }
}
