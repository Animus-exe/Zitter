use super::*;
use eframe::egui;
use egui::text::{LayoutJob, TextFormat};
use zitter_api::actions::{SearchTab, Service};

mod link_card;
#[path = "profile_header.rs"]
mod profile_header;
#[cfg(target_os = "macos")]
mod quote;

// Keep the full navigation and utility rails aligned with the 600-point reading column.
const MAC_TOP: f32 = if cfg!(target_os = "macos") { 30. } else { 14. };
const FEED_INSET: f32 = 68.;
const SEARCH_SCOPE: &str = "search-scope";

#[derive(Clone, Copy, PartialEq)]
enum Jump {
    Post,
    Replies,
}

fn replies_button(ui: &Ui, origin: Pos2, space: f32) -> bool {
    if space < 32. {
        return false;
    }
    let wide = space >= 90.;
    let area = rect(origin.x, origin.y - 16., if wide { 90. } else { 32. }, 32.);
    let resp = ui
        .interact(
            area,
            ui.make_persistent_id("jump-to-replies"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Jump to replies");
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Jump to replies"));
    let color = if resp.hovered() || resp.has_focus() {
        box_fill(ui, area, 16, LIGHT);
        INK
    } else {
        GREY
    };
    glyph(ui, origin + vec2(16., 0.), I::ArrowDown, 15., color);
    if wide {
        text(ui, origin.x + 28., origin.y, "Replies", 14., true, color);
    }
    resp.clicked()
}

// Breathe for a moment, then sleep between pulses. Keep the same phase
// as the control moves from the composer to the top of the timeline.
fn new_posts_pulse(ui: &Ui) -> f32 {
    let Some(now) = ui.input(|input| {
        (input.focused && input.viewport().minimized != Some(true)).then_some(input.time)
    }) else {
        return 0.;
    };
    if ui.style().animation_time <= 0. {
        return 0.;
    }
    let frame = ui.ctx().cumulative_frame_nr();
    let id = Id::new("home-update-pulse");
    let start = ui.data_mut(|data| {
        let (last, start) = data.get_temp::<(u64, f64)>(id).unwrap_or((frame, now));
        let start = if frame.saturating_sub(last) > 1 {
            now
        } else {
            start
        };
        data.insert_temp(id, (frame, start));
        start
    });
    const PERIOD: f64 = 3.2;
    const ACTIVE: f64 = 1.4;
    let phase = (now - start).rem_euclid(PERIOD);
    if phase >= ACTIVE {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(PERIOD - phase));
        return 0.;
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(60));
    (std::f64::consts::PI * phase / ACTIVE).sin().powi(2) as f32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HomeLoad {
    New(usize),
    Older,
    Loading,
    Retry,
}

impl HomeLoad {
    fn label(self) -> String {
        match self {
            Self::New(_) => "Show posts".into(),
            Self::Older => "Load older posts".into(),
            Self::Loading => "Loading posts…".into(),
            Self::Retry => "Retry older posts".into(),
        }
    }

    fn button(self, ui: &Ui, center: Pos2, enabled: bool) -> bool {
        let fresh = matches!(self, Self::New(_));
        let enabled = enabled && self != Self::Loading;
        let ink = if fresh {
            WHITE
        } else if enabled {
            INK
        } else {
            GREY
        };
        let fg = tone(ui, ink);
        let label = ui
            .painter()
            .layout_no_wrap(self.label(), font(14., true), fg);
        // X can signal that updates exist without providing a total.
        let badge = match self {
            Self::New(n) if n > 0 => Some(ui.painter().layout_no_wrap(
                grouped_count(n as u64),
                font(12., true),
                tone(ui, INK),
            )),
            _ => None,
        };
        let badge_width = badge.as_ref().map_or(0., |b| (b.size().x + 12.).max(21.));
        let extra = if badge.is_some() {
            badge_width + 8.
        } else {
            0.
        };
        let r = Rect::from_center_size(center, vec2(label.size().x + 94. + extra, 38.));
        // A pending pointer press must not switch from paging to refreshing.
        let id = ui.make_persistent_id(("home-load", fresh));
        let response = ui.interact(
            r,
            id,
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        response.widget_info(|| {
            let name = match self {
                Self::New(1) => "Show 1 new post".into(),
                Self::New(n) if n > 1 => format!("Show {} new posts", grouped_count(n as u64)),
                _ => label.text().to_owned(),
            };
            WidgetInfo::labeled(WidgetType::Button, enabled, name)
        });
        if ui.is_rect_visible(r) {
            let hot = enabled && (response.hovered() || response.has_focus());
            let pulse = if fresh && enabled {
                new_posts_pulse(ui)
            } else {
                0.
            };
            let t = ui.ctx().animate_bool_with_time(id.with("halo"), hot, 0.15);
            let glow = tone(ui, INK);
            for (blur, strength) in [(18, 0.17), (6, 0.12)] {
                let shadow = egui::epaint::Shadow {
                    offset: [0, 0],
                    blur,
                    spread: 0,
                    color: glow.gamma_multiply(if enabled {
                        strength + 0.13 * t + 0.16 * pulse
                    } else {
                        0.04
                    }),
                };
                ui.painter().add(shadow.as_shape(r, 19));
            }
            let fill = match (fresh, response.is_pointer_button_down_on(), hot) {
                (true, true, _) => PRESSED,
                (true, _, _) => INK,
                (false, true, _) => LIGHT,
                (false, _, true) => SIDE,
                _ => WHITE,
            };
            box_fill(ui, r, 19, fill);
            ui.painter().rect_stroke(
                r,
                19,
                Stroke::new(1., glow.gamma_multiply(0.38 + 0.52 * t)),
                StrokeKind::Inside,
            );
            let mark = pos2(r.left() + 25., center.y);
            if pulse > 0. {
                ui.painter().circle_stroke(
                    mark,
                    12. + 4. * pulse,
                    Stroke::new(1., fg.gamma_multiply(0.32 * pulse)),
                );
            }
            brand_color(ui, mark, 19. + 3. * pulse, ink);
            ui.painter().vline(
                r.left() + 45.,
                center.y - 8. ..=center.y + 8.,
                Stroke::new(1., fg.gamma_multiply(0.3)),
            );
            ui.painter().galley(
                pos2(r.left() + 56., center.y - label.size().y / 2.),
                label,
                fg,
            );
            if let Some(number) = badge {
                let pill = Rect::from_center_size(
                    pos2(r.right() - 38. - badge_width / 2., center.y),
                    vec2(badge_width, 21.),
                );
                box_fill(ui, pill, 11, WHITE);
                ui.painter()
                    .galley(pill.center() - number.size() * 0.5, number, tone(ui, INK));
            }
            let p = pos2(r.right() - 21., center.y);
            if self == Self::Loading {
                Spinner::new()
                    .color(fg)
                    .paint_at(ui, Rect::from_center_size(p, vec2(15., 15.)));
            } else {
                glyph(
                    ui,
                    p,
                    if fresh { I::ArrowUp } else { I::ArrowDown },
                    16.,
                    ink,
                );
            }
        }
        enabled && response.on_hover_cursor(CursorIcon::PointingHand).clicked()
    }
}

// Keep the new-posts shortcut reachable after the composer scrolls away.
fn pinned_updates(ui: &Ui, center_x: f32, top: f32, count: usize) -> bool {
    let size = vec2(280., 58.);
    Area::new(Id::new("home-new-posts"))
        .order(Order::Middle)
        .movable(false)
        .default_size(size)
        .fixed_pos(pos2(center_x - size.x / 2., top))
        .sense(Sense::hover())
        .show(ui.ctx(), |ui| {
            let (r, _) = ui.allocate_exact_size(size, Sense::hover());
            HomeLoad::New(count).button(ui, r.center(), true)
        })
        .inner
}

#[derive(Clone, Copy)]
enum Destination {
    Local(View),
    OnX(Service),
    Analytics,
    Dialog(Dialog),
    Commands,
    SmartFeeds,
    NewFeed,
    Post,
    ToggleTheme,
}

const NAVIGATION: [(I, &str, Destination); 10] = [
    (I::House, "Home", Destination::Local(View::Timeline)),
    (I::Search, "Explore", Destination::OnX(Service::Explore)),
    (
        I::Bell,
        "Notifications",
        Destination::OnX(Service::Notifications),
    ),
    (I::Mail, "Chat", Destination::OnX(Service::Chat)),
    (I::Sparkles, "Grok", Destination::OnX(Service::Grok)),
    (I::Bookmark, "Bookmarks", Destination::Local(View::Saved)),
    (I::List, "Lists", Destination::OnX(Service::Lists)),
    (I::UserRound, "Profile", Destination::Local(View::Profile)),
    (I::ChartNoAxesColumn, "Analytics", Destination::Analytics),
    (I::CircleEllipsis, "More", Destination::Dialog(Dialog::More)),
];

fn sidebar_width(width: f32, full: bool) -> f32 {
    if full {
        (width * 0.20).clamp(209., 266.)
    } else {
        76.
    }
}

// Use the same columns while opening a post and after its replies arrive.
// The title bar and all three columns are positioned in window coordinates.
struct Columns {
    full: bool,
    nav: Rect,
    main: Rect,
    rail: Rect,
}

impl Columns {
    fn new(bounds: Rect, focus: bool) -> Self {
        let (w, h) = (bounds.width(), bounds.height());
        let full = w >= 845. && !focus;
        let right = w >= 1080. && !focus;
        let side = if focus { 0. } else { sidebar_width(w, full) };
        let rail = if right {
            (w * 0.275).clamp(298., 360.)
        } else {
            0.
        };
        let center = (w - side - rail).min(if focus {
            700.
        } else if right {
            666.
        } else {
            760.
        });
        let origin = ((w - side - rail - center) / 2.).floor();
        Self {
            full,
            nav: rect(origin, 0., side, h),
            main: rect(origin + side, 0., center, h),
            rail: rect(origin + side + center, 0., rail, h),
        }
    }

    fn dividers(&self, ui: &Ui) {
        for x in [self.main.left(), self.main.right()] {
            ui.painter()
                .vline(x, 0.0..=self.main.bottom(), Stroke::new(1., tone(ui, LINE)));
        }
    }
}

fn navigation_icon(ui: &Ui, center: Pos2, icon: I, active: bool) {
    if active && matches!(icon, I::House) {
        // Filled home with a cut-out doorway. The nested shape follows the surface.
        let p = |x, y| center + vec2(x, y);
        let paint = ui.painter();
        paint.add(Shape::convex_polygon(
            vec![
                p(-10., -2.),
                p(0., -11.),
                p(10., -2.),
                p(10., 8.),
                p(8., 10.),
                p(-8., 10.),
                p(-10., 8.),
            ],
            tone(ui, INK),
            Stroke::NONE,
        ));
        paint.rect_filled(rect(center.x - 3., center.y, 6., 12.), 3, tone(ui, WHITE));
    } else {
        glyph(ui, center, icon, 24., if active { INK } else { BODY });
        if active {
            glyph(ui, center + vec2(0.65, 0.), icon, 24., INK);
        }
    }
}

impl App {
    pub fn layout(&mut self, ui: &mut Ui) {
        let bounds = ui.max_rect();
        let columns = Columns::new(bounds, self.focus);
        let area = columns.main;
        let h = bounds.height();
        let right = columns.rail.is_positive();
        if cfg!(target_os = "macos") {
            let top = rect(0., 0., bounds.width(), 30.);
            if ui
                .interact(top, Id::new("drag"), Sense::drag())
                .drag_started()
            {
                ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
            }
        }
        self.draw_navigation(ui, &columns);
        #[cfg(target_os = "macos")]
        let split_chat = self.desk == Desk::Chat;
        #[cfg(not(target_os = "macos"))]
        let split_chat = false;
        if right && !split_chat {
            let rail = columns.rail;
            match self.desk {
                #[cfg(target_os = "macos")]
                Desk::Inbox => self.activity_sidebar(ui, rail),
                #[cfg(target_os = "macos")]
                Desk::Connections => self.connections_sidebar(ui, rail),
                #[cfg(target_os = "macos")]
                Desk::Discover if self.discover.is_list() => self.lists_sidebar(ui, rail),
                Desk::Analytics | Desk::Prompt => self.tool_rail(ui, rail.left(), rail.width(), h),
                _ => self.rail(ui, rail.left(), rail.width(), h),
            }
        }
        match self.desk {
            Desk::Feed => self.center(ui, area, right),
            Desk::Analytics => self.analytics_page(ui, area),
            #[cfg(target_os = "macos")]
            Desk::Inbox => self.inbox_page(ui, area),
            #[cfg(target_os = "macos")]
            Desk::Connections => self.connections_page(ui, area),
            #[cfg(target_os = "macos")]
            Desk::Chat => {
                // The inbox and transcript share the entire workspace.
                // Only Chat knows where their interior divider belongs.
                let main = area.union(columns.rail);
                self.chat_page(ui, main);
                Columns { main, ..columns }.dividers(ui);
                return;
            }
            #[cfg(target_os = "macos")]
            Desk::Discover => self.discover_page(ui, area),
            Desk::Prompt => {
                let signed = self.signed_in() || self.browser();
                if let Some(action) = self.grok.show(ui, area, signed) {
                    self.grok_action(action);
                }
            }
        }
        columns.dividers(ui);
    }

    fn draw_navigation(&mut self, ui: &mut Ui, columns: &Columns) {
        let nav = columns.nav;
        if nav.is_positive() {
            self.sidebar(
                ui,
                nav.left(),
                nav.width(),
                nav.height(),
                columns.full,
                columns.rail.is_positive(),
            );
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn reading_column(&self, bounds: Rect) -> Rect {
        Columns::new(bounds, self.focus).main
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn account_sidebar(&mut self, ui: &mut Ui) -> f32 {
        let area = ui.max_rect();
        if matches!(self.x.pane, Some(Pane::Thread { append: false, .. })) {
            let columns = Columns::new(area, self.focus);
            self.draw_navigation(ui, &columns);
            columns.dividers(ui);
            // Leave the rail inactive until the post opens. The normal rail
            // can edit a draft or request avatars from recent bookmarks.
            if columns.rail.is_positive() {
                let rail = columns.rail.shrink2(vec2(22., 0.));
                let row = |y, h| rect(rail.left(), y, rail.width(), h);
                border(ui, row(36., 41.), 22, LINE);
                glyph(ui, pos2(rail.left() + 20., 56.), I::Search, 17., DIM);
                for (y, h) in [(96., 162.), (274., 98.)] {
                    border(ui, row(y, h), 17, LINE);
                    box_fill(ui, rect(rail.left() + 17., y + 18., 96., 14.), 7, LIGHT);
                    box_fill(ui, rect(rail.left() + 17., y + 53., 154., 12.), 6, LIGHT);
                }
            }
            return columns.main.left();
        }
        let full = area.width() >= 890.;
        let w = sidebar_width(area.width(), full);
        let h = area.height();
        // Keep hit targets independent of the changing WebKit toolbar.
        let mut side = ui.new_child(
            UiBuilder::new()
                .id_salt("account-sidebar")
                .max_rect(rect(0., 0., w, h)),
        );
        self.sidebar(&mut side, 0., w, h, full, false);
        ui.painter()
            .vline(w, 0.0..=h, Stroke::new(1., tone(ui, LINE)));
        w
    }

    fn sidebar_action(&mut self, action: Destination) {
        if matches!(action, Destination::OnX(Service::Grok)) && !crate::grok::AVAILABLE {
            return;
        }
        if self.x.pane.is_some() {
            self.end_pane();
            if self.x.pane.is_some() {
                return;
            }
        }
        match action {
            Destination::Local(view) => self.choose_feed(view),
            Destination::OnX(service) => self.service(service, None),
            Destination::Analytics => self.workspace(Desk::Analytics),
            Destination::Dialog(dialog) => self.dialog = dialog,
            Destination::Commands => self.open_palette(),
            Destination::SmartFeeds => {
                self.open_palette();
                self.palette.show_feeds();
            }
            Destination::NewFeed => {
                self.edit_index = None;
                self.edit_feed = Feed::default();
                self.dialog = Dialog::Feed;
            }
            Destination::Post => self.edit(self.new_draft()),
            Destination::ToggleTheme => {
                self.store.data.dark = !self.store.data.dark;
                self.store.save();
                self.ctx.request_repaint();
            }
        }
    }

    fn sidebar(&mut self, ui: &mut Ui, x: f32, w: f32, h: f32, full: bool, feeds_in_rail: bool) {
        let left = x + 16.;
        let m = x + w / 2.;
        let top = MAC_TOP + 26.;
        let mark = pos2(if full { x + 41. } else { m }, top);
        let logo_response =
            hit(ui, Rect::from_center_size(mark, Vec2::splat(44.))).on_hover_text(if full {
                "Home"
            } else {
                "Commands (Cmd / Ctrl K)"
            });
        if logo_response.hovered() {
            box_fill(ui, logo_response.rect, 22, LIGHT);
        }
        brand(ui, mark, 30.);
        if logo_response.clicked() {
            self.sidebar_action(if full {
                Destination::Local(View::Timeline)
            } else {
                Destination::Commands
            });
        }
        if full {
            if icon_button(
                ui,
                pos2(x + w - 76., top),
                if self.store.data.dark {
                    I::Sun
                } else {
                    I::Moon
                },
                if self.store.data.dark {
                    "Switch to light mode"
                } else {
                    "Switch to dark mode"
                },
            ) {
                self.sidebar_action(Destination::ToggleTheme);
            }
            if icon_button(
                ui,
                pos2(x + w - 35., top),
                I::Command,
                "Commands (Cmd / Ctrl K)",
            ) {
                self.sidebar_action(Destination::Commands);
            }
        }
        let list_in_sidebar = !feeds_in_rail && full && h >= 760.;
        // Reserve the account and utility rows before sizing the navigation.
        // Even the shortest window keeps a separate hit target for every row.
        let tight = h < 675.;
        let mut y = top + if tight { 28. } else { 33. };
        let post_height = if tight {
            38.
        } else if full {
            48.
        } else {
            44.
        };
        let gap = if tight { 7. } else { 11. };
        let limit = h - if list_in_sidebar { 277. } else { 187. };
        let show_lists = cfg!(target_os = "macos") && self.signed_in();
        let rows = NAVIGATION.len() - usize::from(!show_lists);
        let step = ((limit - y - post_height - 2. * gap) / rows as f32).min(51.);
        let px = if full { x + 41. } else { m };
        let local_feed = self.x.pane.is_none() && self.desk == Desk::Feed;
        for (icon, label, destination) in NAVIGATION {
            if !show_lists && matches!(destination, Destination::OnX(Service::Lists)) {
                continue;
            }
            let active = match destination {
                #[cfg(target_os = "macos")]
                Destination::OnX(Service::Notifications) if self.x.pane.is_none() => {
                    self.desk == Desk::Inbox
                }
                #[cfg(target_os = "macos")]
                Destination::OnX(Service::Chat) => self.desk == Desk::Chat,
                #[cfg(target_os = "macos")]
                Destination::OnX(Service::Explore) => {
                    self.desk == Desk::Discover && !self.discover.is_list()
                }
                #[cfg(target_os = "macos")]
                Destination::OnX(Service::Lists) => {
                    self.desk == Desk::Discover && self.discover.is_list()
                }
                Destination::OnX(Service::Grok) => self.desk == Desk::Prompt,
                Destination::OnX(_) => false,
                Destination::Local(view) => local_feed && self.view == view,
                Destination::Analytics => self.x.pane.is_none() && self.desk == Desk::Analytics,
                Destination::Dialog(dialog) => self.dialog == dialog,
                _ => false,
            };
            let r = rect(left, y, w - 32., step - 2.);
            let cy = r.center().y;
            if matches!(destination, Destination::OnX(Service::Grok)) && !crate::grok::AVAILABLE {
                ui.interact(r, ui.id().with("locked-grok"), Sense::hover())
                    .on_hover_text(crate::grok::LOCKED);
                if full {
                    glyph(ui, pos2(px, cy), icon, 23., DIM);
                    let caption = text(
                        ui,
                        x + 72.,
                        cy,
                        label,
                        if w >= 224. && step >= 40. { 20. } else { 18. },
                        false,
                        DIM,
                    );
                    glyph(
                        ui,
                        pos2(caption.right() + 16., cy),
                        I::LockKeyhole,
                        14.,
                        DIM,
                    );
                } else {
                    glyph(ui, pos2(px, cy), icon, 21., DIM);
                    glyph(ui, pos2(px + 12., cy + 8.), I::LockKeyhole, 12., GREY);
                }
                y += step;
                continue;
            }
            let resp = hit(ui, r).on_hover_text(label);
            if resp.hovered() || resp.has_focus() || (active && !full) {
                box_fill(ui, r, 24, LIGHT);
            }
            navigation_icon(ui, pos2(px, cy), icon, active);
            if let Destination::OnX(service @ (Service::Notifications | Service::Chat)) =
                destination
                && let Some(count) = self.alerts.badge(service)
            {
                let size = match count.as_str() {
                    "•" => Vec2::splat(9.),
                    _ => vec2(16. + 5.5 * count.len().saturating_sub(1) as f32, 16.),
                };
                let badge = Rect::from_center_size(pos2(px + 12., cy - 8.), size);
                box_fill(ui, badge.expand(1.5), 10, WHITE);
                box_fill(ui, badge, 8, INK);
                if count != "•" {
                    centered(ui, badge.center(), count, 10.5, true, WHITE);
                }
            }
            if full {
                let size = if w >= 224. && step >= 40. { 20. } else { 18. };
                let caption = text(
                    ui,
                    x + 72.,
                    cy,
                    label,
                    size,
                    active,
                    if active { INK } else { BODY },
                );
                if matches!(destination, Destination::Local(View::Saved))
                    && !self.store.data.saved.is_empty()
                    && x + w - caption.right() >= 68.
                {
                    ui.painter().text(
                        pos2(x + w - 25., cy),
                        Align2::RIGHT_CENTER,
                        metric(self.store.data.saved.len() as u64),
                        font(13., false),
                        tone(ui, DIM),
                    );
                }
            }
            if resp.clicked() {
                self.sidebar_action(destination);
            }
            y += step;
        }
        let width = if full { w - 36. } else { post_height };
        let r = rect(m - width * 0.5, y + gap, width, post_height);
        let resp = hit(ui, r).on_hover_text("Compose a post (N)");
        box_fill(ui, r, 28, if resp.hovered() { PRESSED } else { INK });
        if full {
            centered(
                ui,
                r.center(),
                if self.demo() || self.can_post() {
                    "Post"
                } else {
                    "Write"
                },
                17.,
                true,
                WHITE,
            );
        } else {
            glyph(ui, r.center(), I::Feather, 19., WHITE);
        }
        if resp.clicked() {
            self.sidebar_action(Destination::Post);
        }
        y = r.bottom() + 32.;
        if list_in_sidebar {
            text(ui, x + 29., y, "Smart feeds", 15., true, GREY);
            if icon_button(ui, pos2(x + w - 36., y), I::Plus, "New keyword feed") {
                self.sidebar_action(Destination::NewFeed);
            }
            y += 17.;
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect(left, y, w - 32., (h - y - 153.).max(0.)))
                    .id_salt("feeds"),
            );
            child.set_clip_rect(child.max_rect().intersect(ui.clip_rect()));
            let mut go = None;
            ScrollArea::vertical()
                .min_scrolled_height(0.)
                .show(&mut child, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    for (idx, feed) in self.store.data.feeds.iter().enumerate() {
                        let (row, resp) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
                        let cy = row.center().y;
                        let active = local_feed && self.view == View::Feed(idx);
                        if active || resp.hovered() {
                            box_fill(ui, row, 10, LIGHT);
                        }
                        glyph(ui, pos2(px, cy), I::Hash, 18., GREY);
                        text(
                            ui,
                            x + 65.,
                            cy,
                            elide(ui, &feed.name, 16., false, w - 99.),
                            16.,
                            active,
                            BODY,
                        );
                        if resp
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(format!("{} · {}", feed.name, feed.terms))
                            .clicked()
                        {
                            go = Some(idx);
                        }
                    }
                });
            if let Some(idx) = go {
                self.sidebar_action(Destination::Local(View::Feed(idx)));
            }
        } else {
            let drafts = feeds_in_rail && self.desk == Desk::Feed;
            let cy = h - 169.;
            let (icon, label) = if drafts {
                (I::FilePenLine, "Drafts")
            } else {
                (I::Hash, "Smart feeds")
            };
            let active = local_feed
                && if drafts {
                    self.view == View::Drafts
                } else {
                    matches!(self.view, View::Feed(_))
                };
            let response = hit(ui, rect(left, cy - 18., w - 32., 36.)).on_hover_text(label);
            if response.hovered() || active {
                box_fill(ui, response.rect, 18, LIGHT);
            }
            glyph(ui, pos2(px, cy), icon, 19., if active { INK } else { GREY });
            if full {
                text(ui, x + 65., cy, label, 16., active, BODY);
                if drafts && !self.store.data.drafts.is_empty() {
                    ui.painter().text(
                        pos2(x + w - 25., cy),
                        Align2::RIGHT_CENTER,
                        self.store.data.drafts.len(),
                        font(13., false),
                        tone(ui, DIM),
                    );
                }
            }
            if response.clicked() {
                self.sidebar_action(if drafts {
                    Destination::Local(View::Drafts)
                } else {
                    Destination::SmartFeeds
                });
            }
        }
        for (icon, label, cy, dialog) in [
            (I::Keyboard, "Shortcuts", h - 131., Dialog::Keys),
            (I::Settings, "Settings", h - 93., Dialog::Filters),
        ] {
            let r = rect(left, cy - 18., w - 32., 36.);
            let resp = hit(ui, r).on_hover_text(label);
            if resp.hovered() {
                box_fill(ui, r, 18, LIGHT);
            }
            glyph(ui, pos2(px, cy), icon, 19., GREY);
            if full {
                text(ui, x + 65., cy, label, 16., false, BODY);
            }
            if resp.clicked() {
                self.sidebar_action(Destination::Dialog(dialog));
            }
        }
        line(ui, left + 4., h - 65., w - 40.);
        let resp =
            hit(ui, rect(left - 4., h - 61., w - 24., 56.)).on_hover_text("Account and live feeds");
        if resp.hovered() {
            box_fill(ui, resp.rect, 12, SIDE);
        }
        if self.browser() {
            glyph(ui, pos2(px, h - 33.), I::Globe, 26., INK);
        } else {
            avatar(ui, &mut self.media, &self.account, pos2(px, h - 33.), 36.);
        }
        if full {
            let demo = self.demo();
            let name = if self.signed_in() || self.browser() {
                &self.account.name
            } else if demo {
                "Demo account"
            } else {
                "Public feeds"
            };
            text(
                ui,
                x + 69.,
                h - 43.,
                elide(ui, name, 15., true, w - 115.),
                15.,
                true,
                INK,
            );
            let subtitle = if self.signed_in() {
                format!("@{}", self.account.handle)
            } else if self.browser() {
                "Sign-in options".into()
            } else if demo {
                if cfg!(target_os = "macos") {
                    "Sign in to X".into()
                } else {
                    "Live feeds".into()
                }
            } else {
                format!(
                    "{} · Manage",
                    if self.store.data.handles.len() == 1 {
                        "1 feed".into()
                    } else {
                        format!("{} feeds", self.store.data.handles.len())
                    }
                )
            };
            text(
                ui,
                x + 69.,
                h - 24.,
                elide(ui, &subtitle, 14., false, w - 115.),
                14.,
                false,
                if demo { INK } else { GREY },
            );
            glyph(ui, pos2(x + w - 32., h - 33.), I::Ellipsis, 19., BODY);
        }
        if resp.clicked() {
            self.sidebar_action(Destination::Dialog(Dialog::Account));
        }
    }
    fn search_scope(&mut self, ui: &mut Ui, r: Rect) {
        const TABS: [(SearchTab, &str); 5] = [
            (SearchTab::Top, "Top"),
            (SearchTab::Latest, "Latest"),
            (SearchTab::People, "People"),
            (SearchTab::Media, "Media"),
            (SearchTab::Lists, "Lists"),
        ];
        let resp =
            hit(ui, r).on_hover_text("Choose which results to show on X. Press Enter to search.");
        let open = Popup::is_id_open(ui.ctx(), Id::new(SEARCH_SCOPE));
        if resp.hovered() || open || resp.has_focus() {
            box_fill(ui, r, 15, LIGHT);
        }
        if resp.is_pointer_button_down_on() {
            // Keep an empty compact search field alive through the click.
            ui.memory_mut(|m| m.request_focus(Id::new("search")));
        }
        let label = TABS
            .iter()
            .find(|(tab, _)| *tab == self.search_tab)
            .unwrap()
            .1;
        centered(ui, r.center() - vec2(7., 0.), label, 13., true, INK);
        glyph(
            ui,
            pos2(r.right() - 12., r.center().y),
            I::ChevronDown,
            13.,
            GREY,
        );
        Popup::menu(&resp)
            .id(Id::new(SEARCH_SCOPE))
            .width(120.)
            .gap(5.)
            .show(|ui| {
                for (tab, label) in TABS {
                    if ui
                        .selectable_value(&mut self.search_tab, tab, label)
                        .clicked()
                    {
                        self.search_active = true;
                        ui.close();
                    }
                }
            });
    }
    fn search(&mut self, ui: &mut Ui, r: Rect) {
        let id = Id::new("search");
        let focused = ui.memory(|m| m.has_focus(id));
        box_fill(ui, r, 22, WHITE);
        border(ui, r, 22, if focused { INK } else { STROKE });
        glyph(ui, pos2(r.left() + 20., r.center().y), I::Search, 17., GREY);
        let on_x = self.signed_in() && !matches!(self.view, View::Drafts | View::Saved);
        let mut edit = r.shrink2(vec2(37., 10.));
        if on_x {
            edit.max.x -= 78.;
        }
        let mut child = ui.new_child(UiBuilder::new().max_rect(edit));
        let hint = match self.view {
            View::Drafts => "Search drafts",
            View::Saved => "Search bookmarks",
            _ if on_x => "Search X",
            _ => "Search",
        };
        let response = child.add(
            TextEdit::singleline(&mut self.query)
                .id(id)
                .font(font(15.5, false))
                .desired_width(f32::INFINITY)
                .frame(false)
                .hint_text(RichText::new(hint).color(tone(ui, GREY)))
                .margin(0),
        );
        if self.search_active {
            response.request_focus();
            self.search_active = false;
        }
        if response.changed() {
            self.reset_selection();
        }
        if response.lost_focus()
            && !matches!(self.view, View::Drafts | View::Saved)
            && !Popup::is_id_open(ui.ctx(), Id::new(SEARCH_SCOPE))
            && ui.input(|i| i.key_pressed(Key::Enter))
            && !self.query.trim().is_empty()
        {
            let input = self.query.trim().to_owned();
            if reader::id_from_link(&input).is_some()
                || self.signed_in() && zitter_api::links::list_id(&input).is_some()
            {
                self.query.clear();
            }
            self.lookup(input, false);
        }
        if on_x {
            self.search_scope(ui, rect(edit.right() + 3., r.center().y - 15., 74., 30.));
        }
        if self.query.is_empty() {
            let key = rect(r.right() - 32., r.center().y - 10., 19., 20.);
            border(ui, key, 5, LINE);
            centered(ui, key.center(), "/", 13., false, GREY);
        } else if icon_button(
            ui,
            pos2(r.right() - 20., r.center().y),
            I::X,
            "Clear search",
        ) {
            self.query.clear();
            self.reset_selection();
        }
    }
    fn rail(&mut self, ui: &mut Ui, x: f32, w: f32, h: f32) {
        let left = x + 22.;
        let inner = w - 44.;
        let end = left + inner;
        let top = if cfg!(target_os = "macos") { 36. } else { 20. };
        self.search(ui, rect(left, top, inner, 41.));
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect(left, top + 60., inner, h - top - 60.))
                .id_salt("tools"),
        );
        ScrollArea::vertical().show(&mut child, |ui| {
            #[cfg(target_os = "macos")]
            self.home_rail(ui, inner);
            if self.browser() || !matches!(self.view, View::Timeline | View::Feed(_)) {
                let (area, _) = ui.allocate_exact_size(vec2(inner, 162.), Sense::hover());
                self.quick_draft_card(ui, area);
                ui.add_space(16.);
            }
            let sx = left + 17.;
            let feeds = self.store.data.feeds.len();
            let n = self.store.data.saved.len().min(3);
            let list_height = (feeds.max(1) as f32 * 38.).min(228.);
            let card_height = list_height + 60.;
            let (bounds, _) = ui.allocate_exact_size(
                vec2(inner, card_height + 300. + n.max(1) as f32 * 75.),
                Sense::hover(),
            );
            let y = bounds.top();
            border(ui, rect(left, y, inner, card_height), 17, LINE);
            text(ui, sx, y + 26., "Smart feeds", 19., true, INK);
            if icon_button(ui, pos2(end - 26., y + 26.), I::Plus, "New keyword feed") {
                self.edit_index = None;
                self.edit_feed = Feed::default();
                self.dialog = Dialog::Feed;
            }
            if feeds == 0 {
                text(ui, sx, y + 68., "Add a feed with +", 15., false, GREY);
            }
            let mut list = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect(left + 1., y + 48., inner - 2., list_height))
                    .id_salt("smart_rail"),
            );
            let mut go = None;
            ScrollArea::vertical().show(&mut list, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                for (idx, feed) in self.store.data.feeds.iter().enumerate() {
                    let (row, response) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 38.), Sense::click());
                    if !ui.is_rect_visible(row) {
                        continue;
                    }
                    let active = self.view == View::Feed(idx);
                    if active || response.hovered() {
                        box_fill(ui, row, 0, SIDE);
                    }
                    let y = row.center().y;
                    glyph(
                        ui,
                        pos2(sx + 9., y),
                        I::Hash,
                        17.,
                        if active { INK } else { GREY },
                    );
                    text(
                        ui,
                        sx + 29.,
                        y,
                        elide(ui, &feed.name, 15.5, active, inner - 100.),
                        15.5,
                        active,
                        BODY,
                    );
                    glyph(
                        ui,
                        pos2(end - 26., y),
                        if active { I::Check } else { I::ChevronRight },
                        16.,
                        GREY,
                    );
                    if response
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(&feed.terms)
                        .clicked()
                    {
                        go = Some(idx);
                    }
                }
            });
            if let Some(idx) = go {
                self.navigate(View::Feed(idx));
            }
            let y = y + card_height + 19.;
            border(ui, rect(left, y, inner, 187.), 17, LINE);
            text(ui, sx, y + 27., "Feed controls", 19., true, INK);
            if icon_button(
                ui,
                pos2(end - 26., y + 27.),
                I::SlidersHorizontal,
                "All filters and muted words",
            ) {
                self.dialog = Dialog::Filters;
            }
            let f = &mut self.store.data.filters;
            let mut changed = false;
            for (j, (label, i, state)) in [
                ("Hide reposts", I::Repeat2, &mut f.no_reposts),
                ("Hide replies", I::MessageCircle, &mut f.no_replies),
                ("Hide metrics", I::ChartNoAxesColumn, &mut f.no_metrics),
            ]
            .into_iter()
            .enumerate()
            {
                changed |= toggle(
                    ui,
                    rect(sx, y + 48. + j as f32 * 42., inner - 34., 41.),
                    label,
                    i,
                    state,
                );
            }
            if changed {
                self.store.save();
                self.reset_selection();
            }
            let y = y + 207.;
            border(
                ui,
                rect(left, y, inner, 62. + (n.max(1) as f32) * 75.),
                17,
                LINE,
            );
            text(ui, sx, y + 28., "Recent bookmarks", 19., true, INK);
            if icon_button(
                ui,
                pos2(end - 26., y + 28.),
                I::ArrowUpRight,
                "Open bookmarks",
            ) {
                self.navigate(View::Saved);
            }
            if n == 0 {
                text(
                    ui,
                    sx,
                    y + 80.,
                    "Saved posts will appear here.",
                    14.,
                    false,
                    GREY,
                );
            }
            for (j, p) in self.store.data.saved.iter().take(n).enumerate() {
                let cy = y + 51. + 75. * j as f32;
                let row = rect(left + 6., cy, inner - 12., 73.);
                let resp = hit(ui, row);
                if resp.hovered() {
                    box_fill(ui, row, 10, SIDE);
                }
                avatar(
                    ui,
                    &mut self.media,
                    &p.author,
                    pos2(sx + 16., cy + 20.),
                    32.,
                );
                text(
                    ui,
                    sx + 43.,
                    cy + 18.,
                    elide(ui, &p.author.name, 15., true, inner - 77.),
                    15.,
                    true,
                    INK,
                );
                let preview = p.preview_text();
                let g = wrapped(ui, preview, 14.5, 18., inner - 78., 2, GREY);
                ui.painter()
                    .galley(pos2(sx + 43., cy + 30.), g, tone(ui, GREY));
                if resp.clicked() {
                    self.target = Some(p.clone());
                    self.dialog = Dialog::PostMenu;
                }
            }
        });
    }
    /// The same local quick draft as before. Opening Post goes through the
    /// full editor and its existing account confirmation flow.
    fn inline_composer(&mut self, ui: &mut Ui) {
        let id = ui.make_persistent_id("home-quick");
        let empty = self.store.data.quick.trim().is_empty();
        let focused = ui.memory(|m| m.has_focus(id));
        let width = ui.available_width();
        let lines = if empty {
            1.
        } else {
            wrapped(
                ui,
                &self.store.data.quick,
                19.,
                24.,
                width - FEED_INSET - 60.,
                5,
                BODY,
            )
            .rows
            .len()
            .clamp(1, 5) as f32
        };
        let (r, _) = ui.allocate_exact_size(vec2(width, 111. + (lines - 1.) * 24.), Sense::hover());
        if !ui.is_rect_visible(r) {
            ui.memory_mut(|m| m.surrender_focus(id));
            return;
        }
        avatar(
            ui,
            &mut self.media,
            &self.account,
            pos2(r.left() + 36., r.top() + 35.),
            40.,
        );
        let x = r.left() + FEED_INSET;
        let right = r.right() - 16.;
        let edit_box = rect(x, r.top() + 22., right - x - 40., lines * 24. + 1.);
        let mut editor = ui.new_child(UiBuilder::new().max_rect(edit_box).id_salt("home-input"));
        editor.set_clip_rect(edit_box.intersect(ui.clip_rect()));
        let response = ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut editor, |ui| {
                ui.add(
                    TextEdit::multiline(&mut self.store.data.quick)
                        .id(id)
                        .desired_width(f32::INFINITY)
                        .desired_rows(1)
                        .font(font(19., false))
                        .layouter(&mut crate::style::edit_layout(19.))
                        .frame(false)
                        .margin(0)
                        .hint_text(RichText::new("What’s happening?").color(tone(ui, DIM))),
                )
            })
            .inner;
        if response.changed() {
            self.save_soon();
        }
        if icon_button(
            ui,
            pos2(right - 13., r.top() + 32.),
            I::Maximize2,
            "Open full composer",
        ) {
            self.quick_edit(false);
        }
        let cy = r.bottom() - 30.;
        if focused || !empty {
            line(ui, x, cy - 25., right - x);
        }
        for (i, (icon, tip)) in [
            (
                I::Image,
                if self.can_post() {
                    "Add photos"
                } else {
                    "Make an image card"
                },
            ),
            (I::Sparkles, "Prepare a Grok prompt"),
            (I::FilePenLine, "Save to drafts"),
        ]
        .into_iter()
        .enumerate()
        {
            if i == 1 && !crate::grok::AVAILABLE {
                continue;
            }
            let slot = i - usize::from(i == 2 && !crate::grok::AVAILABLE);
            let center = pos2(x + 10. + slot as f32 * 34., cy);
            let enabled = i != 2 || !empty;
            let response = if enabled {
                hit(ui, Rect::from_center_size(center, Vec2::splat(34.))).on_hover_text(tip)
            } else {
                ui.interact(
                    Rect::from_center_size(center, Vec2::splat(34.)),
                    id.with("empty-save"),
                    Sense::hover(),
                )
                .on_hover_text("Write something to save a draft")
            };
            if response.hovered() && enabled {
                box_fill(ui, response.rect, 18, LIGHT);
            }
            glyph(ui, center, icon, 19., if enabled { INK } else { DIM });
            if enabled && response.clicked() {
                match i {
                    #[cfg(target_os = "macos")]
                    0 if self.can_post() => {
                        self.quick_edit(false);
                        self.choose_photos();
                    }
                    0 => self.quick_edit(true),
                    1 if empty => self.workspace(Desk::Prompt),
                    1 => self.ask_draft(&self.store.data.quick.clone()),
                    _ => self.save_quick_draft(),
                }
            }
        }
        if self.dialog == Dialog::None
            && emoji_picker::button(ui, pos2(x + 112., cy), id, &mut self.store.data.quick)
        {
            self.save_soon();
        }
        let post = rect(right - 76., cy - 18., 76., 36.);
        let post_label = if self.demo() || self.can_post() {
            "Post"
        } else {
            "Draft"
        };
        if empty {
            box_fill(ui, post, 18, DIM);
            centered(ui, post.center(), post_label, 15., true, WHITE);
        } else {
            let n = self.store.data.quick.chars().count();
            ui.painter().text(
                pos2(post.left() - 15., cy),
                Align2::RIGHT_CENTER,
                format!("{n} / 280"),
                font(13., false),
                tone(ui, if n > 280 { INK } else { GREY }),
            );
            if pill(ui, post, post_label, true) {
                self.quick_edit(false);
                #[cfg(target_os = "macos")]
                if self.can_post() && n <= 280 {
                    self.start_review();
                }
            }
        }
        line(ui, r.left(), r.bottom() - 0.5, r.width());
    }
    pub(super) fn center(&mut self, ui: &mut Ui, area: Rect, right: bool) {
        #[cfg(target_os = "macos")]
        let area = self.quote_panel(ui, area);
        let x = area.left();
        let w = area.width();
        let end = area.right();
        let mut top = if cfg!(target_os = "macos") { 56. } else { 40. };
        let compact_home = self.view == View::Timeline && !self.restored;
        let mut scroll_profile = None;
        let mut jump = None;
        let mut tabs_width = w;
        if compact_home {
            // Home is headed by the feed tabs themselves, as on X.
            let mut bx = end - 25.;
            if self.job.is_some() || self.x.updates.refreshing() {
                ui.put(rect(bx - 8., top - 8., 16., 16.), Spinner::new());
            } else if icon_button(
                ui,
                pos2(bx, top),
                I::RefreshCw,
                if self.browser() {
                    "Refresh public feeds (R)"
                } else {
                    "Refresh (R)"
                },
            ) {
                self.refresh(false);
            }
            bx -= 38.;
            if icon_button(
                ui,
                pos2(bx, top),
                if self.focus { I::Minimize } else { I::Scan },
                if self.focus {
                    "Exit focus mode (F)"
                } else {
                    "Focus mode (F)"
                },
            ) {
                self.focus = !self.focus;
            }
            if !right {
                bx -= 38.;
                if icon_button(ui, pos2(bx, top), I::SlidersHorizontal, "Feed filters") {
                    self.dialog = Dialog::Filters;
                }
                bx -= 38.;
                if icon_button(ui, pos2(bx, top), I::Search, "Search (/)") {
                    self.search_active = true;
                }
            }
            tabs_width = bx - x - 22.;
            top = MAC_TOP;
        } else {
            let profile = profile_header::Header::current(self);
            let title = match self.view {
                View::Timeline => "Home",
                View::Thread => "Post",
                View::Results => &self.lookup,
                View::Saved => "Bookmarks",
                View::Drafts => "Drafts",
                View::Mentions => "Mentions",
                View::Profile => "Profile",
                View::Feed(i) => &self.store.data.feeds[i].name,
            };
            let title = elide(ui, title, 24., true, w - 280.);
            let back = matches!(self.view, View::Thread | View::Results);
            if back && icon_button(ui, pos2(x + 31., top), I::ArrowLeft, "Back") {
                self.back();
            }
            if let Some(header) = &profile {
                header.title(ui, pos2(x + if back { 58. } else { 25. }, top), w - 280.);
            } else if back {
                let title = text(ui, x + 58., top, &title, 23., true, INK);
                if self.view == View::Thread {
                    let post = ui
                        .interact(
                            title.expand(4.),
                            ui.make_persistent_id("jump-to-post"),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Return to the post");
                    post.widget_info(|| {
                        WidgetInfo::labeled(WidgetType::Button, true, "Return to the post")
                    });
                    if post.clicked() {
                        jump = Some(Jump::Post);
                    }
                }
            } else {
                text(ui, x + 25., top, &title, 24., true, INK);
            }
            if self.restored
                && self.view == View::Timeline
                && let Some(snapshot) = &self.store.data.snapshot
            {
                let stamp = snapshot
                    .fetched
                    .with_timezone(&chrono::Local)
                    .format("%b %-d, %H:%M");
                text(
                    ui,
                    x + 108.,
                    top,
                    format!("Saved {stamp}"),
                    14.,
                    false,
                    GREY,
                );
            }
            let mut bx = end - 34.;
            if crate::grok::AVAILABLE && self.view == View::Thread {
                if icon_button(
                    ui,
                    pos2(bx, top),
                    I::Sparkles,
                    "Prepare a prompt about this conversation (Shift G)",
                ) {
                    self.ask_thread();
                }
                bx -= 39.;
            }
            if let View::Feed(idx) = self.view {
                if icon_button(ui, pos2(bx, top), I::Pencil, "Edit this smart feed") {
                    self.edit_index = Some(idx);
                    self.edit_feed = self.store.data.feeds[idx].clone();
                    self.dialog = Dialog::Feed;
                }
                bx -= 39.;
            }
            if self.view == View::Drafts {
                if icon_button(ui, pos2(bx, top), I::Plus, "New draft") {
                    self.edit(self.new_draft());
                }
                bx -= 40.;
            } else if self.view != View::Saved || self.remote_bookmarks() {
                if self.job.is_some() {
                    ui.put(rect(bx - 9., top - 9., 18., 18.), Spinner::new());
                } else if icon_button(ui, pos2(bx, top), I::RefreshCw, "Refresh (R)") {
                    self.refresh(false);
                }
                bx -= 40.;
            }
            if !right {
                if icon_button(ui, pos2(bx, top), I::Search, "Search (/)") {
                    self.search_active = true;
                }
                bx -= 40.;
            }
            if icon_button(ui, pos2(bx, top), I::SlidersHorizontal, "Feed filters") {
                self.dialog = Dialog::Filters;
            }
            let compact = self.view == View::Thread && bx - x < 333.;
            let focus = if compact {
                rect(bx - 56., top - 16., 32., 32.)
            } else {
                rect(bx - 111., top - 16., 84., 32.)
            };
            if self.view == View::Thread
                && (self.posts.len() > 1
                    && (self.query.is_empty() && self.store.data.filters.muted.is_empty()
                        || self.keyboard_posts().len() > 1)
                    || self.signed_in()
                        && self.posts.len() == 1
                        && self.next.is_some()
                        && self.query.is_empty()
                        && !self.keyboard_posts().is_empty())
                && replies_button(ui, pos2(x + 120., top), focus.left() - x - 128.)
            {
                jump = Some(Jump::Replies);
            }
            let resp = hit(ui, focus).on_hover_text("Focus mode hides side panels and metrics (F)");
            let color = if self.focus { INK } else { GREY };
            box_fill(ui, focus, 20, if self.focus { LIGHT } else { SIDE });
            glyph(
                ui,
                pos2(focus.left() + if compact { 16. } else { 18. }, top),
                I::Scan,
                16.,
                color,
            );
            if !compact {
                text(
                    ui,
                    focus.left() + 32.,
                    top,
                    if self.focus { "Exit" } else { "Focus" },
                    14.5,
                    true,
                    color,
                );
            }
            if resp.clicked() {
                self.focus = !self.focus;
            }
            top += 29.;
            if let Some(header) = profile {
                if header.details.is_some() || self.live_profile() {
                    scroll_profile = Some(header);
                } else {
                    top += header.show(self, ui, area, top);
                }
            }
        }
        let search_box = !right
            && (self.search_active
                || !self.query.is_empty()
                || Popup::is_id_open(ui.ctx(), Id::new(SEARCH_SCOPE))
                || ui.memory(|m| m.has_focus(Id::new("search"))));
        if search_box && !compact_home {
            self.search(ui, rect(x + 23., top + 4., w - 46., 41.));
            top += 53.;
        }
        #[cfg(target_os = "macos")]
        if self.view == View::Saved && self.allow_x_bookmarks() {
            let strip = rect(x + 22., top + 4., w - 44., 37.);
            box_fill(ui, strip, 19, SIDE);
            for (remote, label) in [(false, "On this Mac"), (true, "On X")] {
                let half = strip.width() / 2.;
                let region = rect(
                    strip.left() + if remote { half } else { 0. },
                    strip.top(),
                    half,
                    strip.height(),
                )
                .shrink(3.);
                let chosen = remote == self.x_bookmarks.remote;
                if chosen {
                    box_fill(ui, region, 17, INK);
                }
                centered(
                    ui,
                    region.center(),
                    label,
                    14.,
                    true,
                    if chosen { WHITE } else { GREY },
                );
                if hit(ui, region).clicked() && !chosen {
                    self.x_bookmarks.remote = remote;
                    self.sort = Sort::Following;
                    self.query.clear();
                    self.error = None;
                    self.reset_selection();
                }
            }
            top += 43.;
        }
        if compact_home && self.signed_in() {
            self.home_tabs(ui, rect(x, top, tabs_width, 52.));
            top += 52.;
        } else if !matches!(self.view, View::Drafts | View::Thread) && scroll_profile.is_none() {
            let home_tab = self.x.home_tab.clone();
            for (i, (label, sort)) in [
                (
                    match self.view {
                        View::Timeline if self.browser() => "Home",
                        View::Timeline if self.signed_in() => home_tab
                            .as_deref()
                            .filter(|s| s.chars().count() <= 14)
                            .unwrap_or("X Home"),
                        View::Timeline => "Following",
                        View::Saved => "Recent",
                        _ => "Latest",
                    },
                    Sort::Following,
                ),
                (
                    if matches!(
                        self.session,
                        Session::Reader(Reader::Public) | Session::Browser
                    ) && !matches!(self.view, View::Thread | View::Saved)
                    {
                        "Originals"
                    } else {
                        "Popular"
                    },
                    Sort::Popular,
                ),
                ("Media", Sort::Media),
            ]
            .into_iter()
            .enumerate()
            {
                let r = rect(x + i as f32 * tabs_width / 3., top, tabs_width / 3., 52.);
                let resp = hit(ui, r).on_hover_text(match sort {
                    Sort::Popular if label == "Originals" => "Only original posts from this feed",
                    Sort::Popular => "Most likes, reposts and replies among loaded posts",
                    Sort::Media => "Posts with photos, videos or GIFs",
                    _ if self.signed_in() => "As shown on X",
                    _ => "Newest first",
                });
                if resp.hovered() {
                    box_fill(ui, r, 0, SIDE);
                }
                let active =
                    sort == self.sort || (label == "Originals" && self.sort == Sort::Originals);
                centered(
                    ui,
                    r.center(),
                    label,
                    15.5,
                    active,
                    if active { INK } else { GREY },
                );
                if active {
                    let width = ui
                        .painter()
                        .layout_no_wrap(label.into(), font(15.5, true), INK)
                        .size()
                        .x;
                    box_fill(
                        ui,
                        rect(r.center().x - width / 2., r.bottom() - 4., width, 4.),
                        3,
                        INK,
                    );
                }
                if resp.clicked() {
                    self.sort = if label == "Originals" {
                        Sort::Originals
                    } else {
                        sort
                    };
                    self.reset_selection();
                }
            }
            top += 52.;
        }
        if search_box && compact_home {
            self.search(ui, rect(x + 18., top + 9., w - 36., 41.));
            top += 59.;
        }
        line(ui, x, top, w);
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect(x + 1., top + 1., w - 2., area.bottom() - top - 1.))
                .id_salt("main"),
        );
        let mut scroll = ScrollArea::vertical()
            .id_salt((
                self.view,
                self.sort,
                self.profile_tab(),
                matches!(self.view, View::Thread | View::Results)
                    .then_some((&self.lookup, self.details.depth())),
            ))
            .auto_shrink([false, false]);
        if self.to_top {
            scroll = scroll.vertical_scroll_offset(0.);
            self.to_top = false;
        }
        let home = compact_home
            && self.signed_in()
            && self.source == Source::Home
            && self.query.is_empty()
            && self.sort == Sort::Following;
        let fresh = self.x.updates.new_count().filter(|_| home);
        let mut pin_updates = true;
        let enabled = self.dialog == Dialog::None
            && !Popup::is_any_open(ui.ctx())
            && !self.x.updates.refreshing()
            && self.job.is_none();
        #[cfg(target_os = "macos")]
        let enabled = enabled && self.can_switch_home() && !self.home_paging();
        scroll.show(&mut child, |ui| {
            let mut older_visible = false;
            ui.spacing_mut().item_spacing.y = 0.;
            if self.view == View::Drafts {
                self.draft_list(ui);
            } else {
                if let Some(header) = scroll_profile {
                    header.scroll(self, ui);
                }
                if self.browser() && self.view == View::Timeline && self.query.is_empty() {
                    self.browser_tools(ui);
                }
                #[cfg(target_os = "macos")]
                let quoting = self.manual.quote.is_some();
                #[cfg(not(target_os = "macos"))]
                let quoting = false;
                if !(quoting || self.browser() && right)
                    && matches!(self.view, View::Timeline | View::Feed(_))
                    && !self.focus
                    && self.query.is_empty()
                {
                    self.inline_composer(ui);
                    if home && (fresh.is_some() || self.next.is_some()) {
                        let (row, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 58.), Sense::hover());
                        line(ui, row.left(), row.bottom() - 1., row.width());
                        pin_updates = row.top() < top;
                        if let Some(count) = fresh {
                            if !pin_updates
                                && HomeLoad::New(count).button(ui, row.center(), enabled)
                            {
                                self.checkpoint("Activated Show posts below the composer");
                                self.reselect_home();
                            }
                        } else {
                            older_visible = row.top() >= ui.clip_rect().top()
                                && row.bottom() <= ui.clip_rect().bottom();
                            #[cfg(target_os = "macos")]
                            let button = if self.home_paging() || self.x.updates.refreshing() {
                                HomeLoad::Loading
                            } else if self.home_retry() {
                                HomeLoad::Retry
                            } else {
                                HomeLoad::Older
                            };
                            #[cfg(not(target_os = "macos"))]
                            let button = HomeLoad::Older;
                            if button.button(ui, row.center(), enabled) {
                                #[cfg(target_os = "macos")]
                                self.load_older_from_header();
                                #[cfg(not(target_os = "macos"))]
                                self.refresh(true);
                            }
                        }
                    }
                }
                if !(self.browser()
                    && self.view == View::Timeline
                    && self.posts.is_empty()
                    && self.query.is_empty())
                {
                    self.feed(ui, jump, older_visible);
                }
            }
        });
        if pin_updates
            && enabled
            && !ui.ctx().wants_keyboard_input()
            && let Some(count) = fresh
            && pinned_updates(ui, area.center().x, top + 1., count)
        {
            self.checkpoint("Activated pinned Show posts");
            self.reselect_home();
        }
    }
    fn draft_list(&mut self, ui: &mut Ui) {
        let mut edit = None;
        let mut shown = false;
        let q = self.query.to_lowercase();
        for d in &self.store.data.drafts {
            if !q.is_empty()
                && !format!("{} {}", d.title(), d.body)
                    .to_lowercase()
                    .contains(&q)
            {
                continue;
            }
            shown = true;
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 99.), Sense::hover());
            let x = row.left() + 26.;
            let y = row.top();
            let resp = hit(ui, rect(row.left(), y, row.width() - 68., 98.));
            if resp.hovered() {
                box_fill(ui, resp.rect, 10, SIDE);
            }
            let (icon, label) = if d.card.is_some() {
                (I::Image, "Image card")
            } else if d.reply {
                (I::Reply, "Reply")
            } else if d.quote {
                (I::Quote, "Quote")
            } else {
                (I::FilePenLine, "Text post")
            };
            glyph(ui, pos2(x + 9., y + 29.), icon, 18., INK);
            text(ui, x + 27., y + 29., label, 15., true, INK);
            if d.publication_pending {
                ui.painter().text(
                    pos2(resp.rect.right() - 8., y + 29.),
                    Align2::RIGHT_CENTER,
                    "Check publication",
                    font(14., true),
                    tone(ui, INK),
                );
            }
            text(
                ui,
                x,
                y + 62.,
                elide(ui, d.title(), 17., false, row.width() - 104.),
                17.,
                false,
                BODY,
            );
            line(ui, row.left(), row.bottom(), row.width());
            if resp.clicked() {
                edit = Some(d.clone());
            }
            if icon_button(
                ui,
                pos2(row.right() - 36., y + 47.),
                I::Trash2,
                "Delete draft",
            ) {
                self.draft = d.clone();
                self.dialog = Dialog::DeleteDraft;
            }
        }
        if let Some(d) = edit {
            // Opening a specific saved reply chooses which draft to
            // resume from the post, even after restarting the app.
            if d.reply && !d.quote && d.card.is_none() {
                self.edit_reply(d);
            } else {
                self.edit(d);
            }
        }
        if !shown {
            empty(
                ui,
                "No drafts here",
                "Start a post with N. Your drafts stay on this device.",
            );
        }
    }
}

fn empty(ui: &mut Ui, title: &str, detail: &str) {
    ui.add_space(80.);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(title).font(font(23., true)));
        ui.add_space(10.);
        ui.label(
            RichText::new(detail)
                .font(font(15., false))
                .color(tone(ui, GREY)),
        );
    });
}
pub fn wrapped(
    ui: &Ui,
    s: &str,
    size: f32,
    height: f32,
    w: f32,
    rows: usize,
    color: Color32,
) -> std::sync::Arc<Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = w;
    job.wrap.max_rows = rows;
    let format = TextFormat {
        font_id: font(size, false),
        color: tone(ui, color),
        line_height: Some(height),
        ..Default::default()
    };
    for token in s.split_inclusive(char::is_whitespace) {
        if token.starts_with(['#', '@']) || token.starts_with("https://") {
            job.append(
                token,
                0.,
                TextFormat {
                    color: tone(ui, INK),
                    font_id: font(size, true),
                    ..format.clone()
                },
            );
        } else {
            job.append(token, 0., format.clone());
        }
    }
    layout_text(ui, job)
}
pub(super) fn metric(count: u64) -> String {
    match count {
        0 => String::new(),
        1..=999 => count.to_string(),
        1000..=999999 => format!("{:.1}K", count as f32 / 1000.),
        _ => format!("{:.1}M", count as f32 / 1e6),
    }
}
pub(super) fn age(p: &Post) -> String {
    let age = (Utc::now() - p.created_at).num_seconds();
    if age < 60 {
        "now".into()
    } else if age < 3600 {
        format!("{}m", age / 60)
    } else if age < 86400 {
        format!("{}h", age / 3600)
    } else if age >= 365 * 86400 {
        p.created_at.format("%b %-d, %Y").to_string()
    } else {
        p.created_at.format("%b %-d").to_string()
    }
}

const DETAIL_ACTIONS: f32 = 52.;
mod reply;
pub(super) use reply::Reply;

fn grouped_count(count: u64) -> String {
    let digits = count.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn detail_stamp(ui: &Ui, post: &Post, width: f32, quiet: bool) -> std::sync::Arc<Galley> {
    let stamp = post
        .created_at
        .with_timezone(&chrono::Local)
        .format("%-I:%M %p · %b %-d, %Y");
    let mut job = LayoutJob::simple(stamp.to_string(), font(15., false), tone(ui, GREY), width);
    if let Some(count) = post.views
        && !quiet
    {
        let style = TextFormat::simple(font(15., false), tone(ui, GREY));
        job.append(" · ", 0., style.clone());
        job.append(
            &grouped_count(count),
            0.,
            TextFormat::simple(font(15., true), tone(ui, INK)),
        );
        job.append(if count == 1 { " View" } else { " Views" }, 0., style);
    }
    layout_text(ui, job)
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Link(zitter_api::links::Target),
    Thread,
    Parent,
    QuotedPost,
    Reply,
    WriteInline,
    #[cfg(target_os = "macos")]
    AdvanceReply(reply::Next),
    #[cfg(target_os = "macos")]
    CancelReply,
    CollapseReply,
    Like,
    Repost,
    #[cfg(target_os = "macos")]
    Quote,
    Menu,
    Bookmark,
    ViewPhoto(usize),
    PhotoDescription(usize),
    Share,
    Grok,
    Analytics,
    Author,
    Play,
}

// The badge has its own target inside the photo. Keep both the picture
// and the description usable even when the texture is unavailable.
fn photo_action(ui: &mut Ui, tile: Rect, post: &Post, index: usize) -> Option<Action> {
    let alt = post.photo_description(index);
    let image = ui
        .interact(tile, ui.id().with(("photo", index)), Sense::click())
        .on_hover_cursor(CursorIcon::ZoomIn);
    image.widget_info(|| {
        let mut label = format!("Open photo {} of {}", index + 1, post.photos.len());
        if let Some(description) = alt {
            label.push_str(". ");
            label.push_str(description);
        }
        WidgetInfo::labeled(WidgetType::Button, true, label)
    });
    if image.has_focus() {
        for (inset, color) in [(0., Color32::BLACK), (2., Color32::WHITE)] {
            ui.painter().rect_stroke(
                tile.shrink(inset),
                8,
                Stroke::new(2., color),
                StrokeKind::Inside,
            );
        }
    }
    if alt.is_some() && tile.width() >= 56. && tile.height() >= 44. {
        let badge = rect(tile.left() + 9., tile.bottom() - 32., 38., 23.);
        let read = ui
            .interact(badge.expand(4.), image.id.with("alt"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Read image description");
        read.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                true,
                format!("Read description of photo {}", index + 1),
            )
        });
        let active = read.hovered() || read.has_focus();
        ui.painter().rect_filled(
            badge,
            6,
            Color32::from_black_alpha(if active { 245 } else { 188 }),
        );
        if active {
            ui.painter().rect_stroke(
                badge,
                6,
                Stroke::new(1.5, Color32::WHITE),
                StrokeKind::Inside,
            );
        }
        ui.painter().text(
            badge.center(),
            Align2::CENTER_CENTER,
            "ALT",
            font(12., true),
            Color32::WHITE,
        );
        if read.clicked() {
            return Some(Action::PhotoDescription(index));
        }
    }
    image.clicked().then_some(Action::ViewPhoto(index))
}

// Reply, repost, like, bookmark, share, quote and views. Quote has a
// separate target between repost and like, even on compact timelines.
fn live_action_centers(width: f32, detail: bool, views: bool) -> [f32; 7] {
    if detail {
        let step = (width - 22.) / 5.;
        return [
            11.,
            11. + step,
            11. + 3. * step,
            11. + 4. * step,
            width - 11.,
            11. + 2. * step,
            0.,
        ];
    }
    let mark = width - 52.;
    let step = (mark - 9. - 44.) / if views { 4. } else { 3. };
    let quote = 9. + 2. * step;
    [
        9.,
        9. + step,
        quote + 44.,
        mark,
        width - 9.,
        quote,
        if views { mark - step } else { 0. },
    ]
}

struct Row<'a> {
    post: &'a Post,
    disclosure: inline_links::Disclosure,
    parent: Option<&'a str>,
    // A full post has an inline reply prompt for the current account.
    reply_as: Option<reply::Prompt<'a>>,
    imported: bool,
    selected: bool,
    liked: bool,
    like_pending: bool,
    can_like: bool,
    can_reply: bool,
    signed_in: bool,
    reposted: bool,
    repost_pending: bool,
    repost_status: Option<String>,
    saved: bool,
    remote_bookmark: bool,
    quiet: bool,
    mine: bool,
    scroll: bool,
}
impl Row<'_> {
    fn draw(
        self,
        ui: &mut Ui,
        media: &mut Media,
        #[cfg(target_os = "macos")] player: Option<&mut video::Playback>,
        #[cfg(target_os = "macos")] gif: &mut video::Gif,
    ) -> Option<Action> {
        let post = self.post;
        let width = ui.available_width();
        let detail = self.reply_as.is_some();
        let inset = if detail { 18. } else { FEED_INSET };
        let available = width - inset - 17.;
        let body = inline_links::body(ui, post, available, detail, self.disclosure);
        // Link metadata isn't saved with local bookmarks. Give a restored
        // attachment-only row a visible way back into its conversation.
        let missing = self.signed_in
            && post.text.is_empty()
            && post.photos.is_empty()
            && post.video.is_none()
            && post.quote.is_none()
            && post.link_card.is_none();
        let th = if missing { 23. } else { body.height() };
        let context = if !detail && (post.reposted_by.is_some() || post.reply_to.is_some()) {
            22.
        } else {
            0.
        };
        let header = if detail {
            if th == 0. { 56. } else { 69. }
        } else {
            36. + context
        };
        let picture = if post.photos.is_empty() {
            0.
        } else if post.photos[0] == "dusk" {
            available * 0.44 + 13.
        } else {
            available * 0.5625 + 13.
        };
        let video_height = match &post.video {
            Some(v) if self.signed_in || v.poster.is_some() && post.photos.is_empty() => {
                available * 0.5625 + 13.
            }
            Some(_) => 71.,
            None => 0.,
        };
        let quoted = post.quote.as_ref().map(|item| {
            let thumb = if item.photo.is_some() { 78. } else { 0. };
            let quote = wrapped(
                ui,
                &item.text,
                15.,
                20.,
                (available - 26. - thumb).max(60.),
                if detail { usize::MAX } else { 5 },
                BODY,
            );
            let h = (quote.size().y + 52.).max(if thumb > 0. { 90. } else { 48. });
            (item, quote, h)
        });
        let quote_height = quoted.as_ref().map_or(0., |(_, _, h)| h + 11.);
        let preview = post
            .link_card
            .as_deref()
            .filter(|_| self.signed_in && !self.imported)
            .map(|card| link_card::Preview::new(ui, card, available));
        let preview_height = preview.as_ref().map_or(0., |p| p.height() + 11.);
        let stamp = detail.then(|| detail_stamp(ui, post, available, self.quiet));
        let reply_height = self.reply_as.as_ref().map_or(0., reply::Prompt::height);
        let footer = stamp
            .as_ref()
            .map_or(44., |s| s.size().y + 32. + DETAIL_ACTIONS + reply_height);
        let status = self
            .repost_status
            .as_ref()
            .map(|s| wrapped(ui, s, 13., 18., available, 4, BODY));
        let status_height = status.as_ref().map_or(0., |text| text.size().y + 10.);
        let height = header
            + th
            + picture
            + video_height
            + quote_height
            + preview_height
            + footer
            + status_height;
        let (r, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        if self.scroll {
            ui.scroll_to_rect(r, Some(if detail { Align::Min } else { Align::Center }));
        }
        // A fast wheel gesture can skip the byline while leaving a tall
        // photo in view. Warm nearby portraits only for laid-out feed rows.
        let viewport = ui.clip_rect();
        if self.signed_in
            && !detail
            && viewport.is_positive()
            && r.bottom() >= viewport.top() - 180.
            && r.top() < viewport.bottom() + (viewport.height() * 2.).min(1800.)
            && (r.top() < viewport.top() || r.top() >= viewport.bottom())
        {
            media.prepare_avatar(ui.ctx(), post.author.avatar.as_deref());
        }
        if !ui.is_rect_visible(r) {
            return None;
        }
        // Register the card first. Egui gives the smaller controls drawn on
        // top of it priority, including a photo, quoted post or playback.
        let mut action = None;
        if !detail {
            let card = hit(ui, r.with_max_y(r.bottom() - status_height));
            let real = reader::real(post);
            card.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Button,
                    true,
                    if real { "Open post" } else { "Post details" },
                )
            });
            if card.clicked() {
                action = Some(if real { Action::Thread } else { Action::Menu });
            }
        }
        if self.selected && !detail {
            box_fill(ui, r, 0, LIGHT);
            box_fill(ui, rect(r.left(), r.top(), 3., r.height()), 2, INK);
        } else if !detail && ui.rect_contains_pointer(r) {
            box_fill(ui, r, 0, SIDE);
        }
        let x = r.left() + inset;
        let y = r.top() + 13. + context;
        if !detail && let Some(name) = &post.reposted_by {
            glyph(ui, pos2(x - 18., y - 12.), I::Repeat2, 15., GREY);
            text(
                ui,
                x,
                y - 12.,
                format!("{} reposted", clip(name, 40)),
                14.,
                true,
                GREY,
            );
        } else if !detail && post.reply_to.is_some() {
            glyph(ui, pos2(x - 18., y - 12.), I::Reply, 14., GREY);
            if let Some(handle) = self.parent {
                let label = format!("Replying to @{handle}");
                let area = text(ui, x, y - 12., label, 14., false, GREY);
                let link =
                    hit(ui, area.expand2(vec2(3., 1.))).on_hover_text("Go to the parent post");
                if link.hovered() || link.has_focus() {
                    ui.painter().hline(
                        area.x_range(),
                        area.bottom(),
                        Stroke::new(1., tone(ui, INK)),
                    );
                }
                if link.clicked() {
                    action = Some(Action::Parent);
                }
            } else {
                text(ui, x, y - 12., "Reply", 14., true, GREY);
            }
        }
        let av = pos2(r.left() + if detail { 40. } else { 36. }, y + 21.);
        avatar(ui, media, &post.author, av, if detail { 44. } else { 40. });
        let who = &post.author;
        let display = if !who.name.is_empty()
            && (who.name.is_ascii() || crate::style::supports_name(ui, &who.name))
        {
            &who.name
        } else {
            &who.handle
        };
        let name_x = if detail { av.x + 34. } else { x };
        let name_size = if detail { 17. } else { 15.5 };
        let name_width = if detail {
            r.right() - name_x - 110.
        } else {
            available * 0.46
        };
        let name = elide(ui, display, name_size, true, name_width);
        let name_rect = text(ui, name_x, y + 10., name, name_size, true, INK);
        let mut right = name_rect.right();
        if who.verified {
            verify(ui, pos2(right + 12., y + 10.));
            right += 23.;
        }
        let tag = if detail {
            pos2(name_x, y + 33.)
        } else {
            pos2(right + 6., y + 10.)
        };
        let suffix = if detail {
            String::new()
        } else if self.imported && who.handle.is_empty() {
            "Pasted from X".into()
        } else if self.imported {
            " · Pasted".into()
        } else {
            format!(" · {}", age(post))
        };
        let tag_width = r.right() - tag.x - 85.;
        let handle = if who.handle.is_empty() {
            String::new()
        } else {
            elide(
                ui,
                &format!("@{}", who.handle),
                15.,
                false,
                tag_width - if detail { 0. } else { 55. },
            )
        };
        let tag_rect = text(ui, tag.x, tag.y, handle, 15., false, GREY);
        if !suffix.is_empty() {
            let width = r.right() - tag_rect.right() - 84.;
            text(
                ui,
                tag_rect.right(),
                tag.y,
                elide(ui, &suffix, 15., false, width),
                15.,
                false,
                GREY,
            );
        }
        let author_tip = if reader::real(post) {
            "View profile"
        } else {
            "Filter by this author"
        };
        for target in [
            Rect::from_center_size(av, Vec2::splat(44.)),
            name_rect,
            tag_rect,
        ] {
            if target.is_positive() && hit(ui, target).on_hover_text(author_tip).clicked() {
                action = Some(Action::Author);
            }
        }
        if icon_button(
            ui,
            pos2(r.right() - 24., y + 10.),
            I::Ellipsis,
            "Post details and actions",
        ) {
            action = Some(Action::Menu);
        }
        if crate::grok::AVAILABLE
            && icon_button(
                ui,
                pos2(r.right() - 60., y + 10.),
                I::Sparkles,
                "Prepare a Grok prompt about this post",
            )
        {
            action = Some(Action::Grok);
        }
        let ty = r.top() + header;
        if missing {
            let label = if detail {
                "Preview unavailable"
            } else {
                "Open post to view attachment"
            };
            text(
                ui,
                x,
                ty + 11.,
                elide(ui, label, 15., false, available),
                15.,
                false,
                GREY,
            );
        }
        if th > 0.
            && let Some(target) = body.draw(ui, pos2(x, ty))
        {
            action = Some(Action::Link(target));
        }
        if let Some(open) = body.disclose(ui, pos2(x, ty)) {
            action = open.then_some(Action::Thread);
        }
        if picture > 0. {
            let pictures = post.photos.len().min(4);
            let base = rect(x, ty + th + 13., available, picture - 13.);
            for (idx, key) in post.photos.iter().take(4).enumerate() {
                let w = if pictures == 1 {
                    available
                } else {
                    (available - 3.) / 2.
                };
                let h = if pictures <= 2 || pictures == 3 && idx == 0 {
                    base.height()
                } else {
                    (base.height() - 3.) / 2.
                };
                let col = if pictures == 3 && idx == 2 {
                    1
                } else {
                    idx % 2
                };
                let tile = rect(
                    x + (w + 3.) * col as f32,
                    base.top() + (h + 3.) * (idx / 2) as f32,
                    w,
                    h,
                );
                // The post header can be visible while a gallery is still
                // below the viewport. Defer fetching each tile until needed.
                if ui.is_rect_visible(tile) {
                    if let Some(t) = media.get(ui.ctx(), key) {
                        image_at(ui, &t, tile, if pictures == 1 { 15 } else { 8 }, true);
                    } else {
                        box_fill(ui, tile, 15, LIGHT);
                        glyph(ui, tile.center(), I::Image, 26., DIM);
                    }
                }
                if let Some(selected) = photo_action(ui, tile, post, idx) {
                    action = Some(selected);
                }
            }
        }
        if let Some(video) = &post.video {
            let tile = rect(x, ty + th + picture + 13., available, video_height - 13.);
            #[cfg(target_os = "macos")]
            if video.gif && self.signed_in && !self.imported {
                gif.observe(post, tile, ui.clip_rect());
            }
            #[cfg(target_os = "macos")]
            let playing = player.is_some_and(|active| active.paint(post, ui, tile));
            #[cfg(not(target_os = "macos"))]
            let playing = false;
            if !playing {
                let play = hit(ui, tile).on_hover_text(if self.signed_in {
                    "Play inline"
                } else {
                    "Open the post"
                });
                let large = tile.height() > 60.;
                let preview = video
                    .poster
                    .as_ref()
                    .filter(|_| large && ui.is_rect_visible(tile))
                    .and_then(|url| media.get(ui.ctx(), url));
                let label = if video.gif { "GIF" } else { "Video" };
                if let Some(preview) = preview {
                    image_at(ui, &preview, tile, 15, true);
                    let point = tile.center();
                    ui.painter().circle_filled(
                        point,
                        if play.hovered() { 29. } else { 26. },
                        Color32::from_black_alpha(190),
                    );
                    ui.painter().add(Shape::convex_polygon(
                        vec![
                            point + vec2(-6., -11.),
                            point + vec2(12., 0.),
                            point + vec2(-6., 11.),
                        ],
                        Color32::WHITE,
                        Stroke::NONE,
                    ));
                    let name = rect(tile.left() + 10., tile.bottom() - 34., 54., 24.);
                    ui.painter()
                        .rect_filled(name, 7, Color32::from_black_alpha(200));
                    ui.painter().text(
                        name.center(),
                        Align2::CENTER_CENTER,
                        label,
                        font(13., true),
                        Color32::WHITE,
                    );
                } else {
                    box_fill(ui, tile, 15, if play.hovered() { LIGHT } else { SIDE });
                    let point = if large {
                        tile.center()
                    } else {
                        pos2(tile.left() + 30., tile.center().y)
                    };
                    glyph(ui, point, I::CirclePlay, if large { 42. } else { 25. }, INK);
                    if large {
                        centered(
                            ui,
                            point + vec2(0., 39.),
                            if self.signed_in {
                                "Play video".into()
                            } else {
                                format!("{label} preview")
                            },
                            15.,
                            true,
                            INK,
                        );
                    } else {
                        text(
                            ui,
                            tile.left() + 54.,
                            point.y,
                            format!("{label} preview"),
                            15.,
                            true,
                            INK,
                        );
                        glyph(
                            ui,
                            pos2(tile.right() - 25., point.y),
                            I::ArrowUpRight,
                            19.,
                            GREY,
                        );
                    }
                }
                border(ui, tile, 15, LINE);
                if play.clicked() {
                    action = Some(Action::Play);
                }
            }
        }
        if let Some((item, excerpt, h)) = quoted {
            let card = rect(x, ty + th + picture + video_height + 11., available, h);
            let resp = hit(ui, card).on_hover_text("Open quoted post");
            box_fill(ui, card, 15, if resp.hovered() { LIGHT } else { WHITE });
            border(ui, card, 15, LINE);
            let item_y = card.top() + 21.;
            avatar(ui, media, &item.author, pos2(x + 23., item_y), 21.);
            let right = card.right() - if item.photo.is_some() { 90. } else { 12. };
            let title = elide(ui, &item.author.name, 14.5, true, (right - x - 40.) * 0.52);
            let mut end = text(ui, x + 40., item_y, title, 14.5, true, INK).right();
            if item.author.verified {
                verify(ui, pos2(end + 11., item_y));
                end += 22.;
            }
            let handle = elide(
                ui,
                &format!("@{}", item.author.handle),
                14.,
                false,
                (right - end - 5.).max(0.),
            );
            text(ui, end + 5., item_y, handle, 14., false, GREY);
            ui.painter()
                .galley(pos2(x + 13., card.top() + 40.), excerpt, tone(ui, BODY));
            let thumbnail = rect(card.right() - 79., card.top() + 11., 68., 68.);
            if let Some(key) = &item.photo
                && ui.is_rect_visible(thumbnail)
                && let Some(t) = media.get(ui.ctx(), key)
            {
                image_at(ui, &t, thumbnail, 9, true);
            }
            if resp.clicked() {
                action = Some(Action::QuotedPost);
            }
        }
        if let Some(preview) = preview
            && let Some(link) = preview.draw(
                ui,
                media,
                pos2(x, ty + th + picture + video_height + quote_height + 11.),
            )
        {
            action = Some(link);
        }
        let cy = if let Some(stamp) = stamp {
            let divider = r.bottom() - reply_height - status_height - DETAIL_ACTIONS;
            let place = pos2(x, divider - 16. - stamp.size().y);
            if self.mine
                && post.views.is_some()
                && !self.quiet
                && hit(ui, Rect::from_min_size(place, stamp.size()))
                    .on_hover_text("See analytics")
                    .clicked()
            {
                action = Some(Action::Analytics);
            }
            ui.painter().galley(place, stamp, tone(ui, GREY));
            line(ui, x, divider, available);
            divider + DETAIL_ACTIONS / 2.
        } else {
            r.bottom() - status_height - 22.
        };
        let live =
            cfg!(target_os = "macos") && self.signed_in && !self.imported && reader::real(post);
        let show_views =
            !detail && !self.quiet && post.views.is_some() && (!live || available >= 400.);
        let positions = live_action_centers(available, detail, show_views);
        if let Some(views) = post.views
            && show_views
        {
            let cx = x + if live {
                positions[6]
            } else {
                9. + available * 0.674
            };
            let tip = if self.mine {
                format!("{views} views · See analytics")
            } else {
                format!("{views} views · Post details")
            };
            let res = hit(ui, rect(cx - 14., cy - 16., 76., 32.)).on_hover_text(tip);
            let color = if res.hovered() { INK } else { GREY };
            glyph(ui, pos2(cx, cy), I::ChartNoAxesColumn, 18.5, color);
            text(
                ui,
                cx + 17.,
                cy,
                if views == 0 {
                    "0".into()
                } else {
                    metric(views)
                },
                14.,
                false,
                color,
            );
            if res.clicked() {
                action = Some(if self.mine {
                    Action::Analytics
                } else {
                    Action::Menu
                });
            }
        }
        for (index, (icon, tip, count, active, color, act)) in [
            (
                I::MessageCircle,
                "Reply",
                post.replies,
                false,
                INK,
                Action::Reply,
            ),
            (
                I::Repeat2,
                if self.reposted {
                    "Undo repost"
                } else {
                    "Repost"
                },
                post.reposts,
                self.reposted,
                if self.reposted && live {
                    rgb(0x00ad73)
                } else {
                    INK
                },
                Action::Repost,
            ),
            (
                I::Heart,
                if self.liked { "Unlike" } else { "Like" },
                post.likes,
                self.liked,
                INK,
                Action::Like,
            ),
            (
                I::Bookmark,
                if self.remote_bookmark {
                    "Remove from X bookmarks"
                } else if self.saved {
                    "Remove local bookmark"
                } else {
                    "Bookmark on this device"
                },
                0,
                self.saved,
                INK,
                Action::Bookmark,
            ),
            (I::Share, "Copy link or share", 0, false, INK, Action::Share),
            #[cfg(target_os = "macos")]
            (I::Quote, "Quote", 0, false, INK, Action::Quote),
        ]
        .into_iter()
        .enumerate()
        {
            if index == 5 && !live {
                continue;
            }
            let cx = if live {
                x + positions[index]
            } else if detail {
                x + 11. + (available - 22.) * index as f32 / 4.
            } else {
                x + 9.
                    + match index {
                        0 => 0.,
                        1 => available * if show_views { 0.22 } else { 0.254 },
                        2 => available * if show_views { 0.44 } else { 0.51 },
                        3 => available - 61.,
                        _ => available - 18.,
                    }
            };
            // Keep quote and repost physically separate. Also keep IDs
            // stable if another action gains a count or a view counter.
            let hit_width = if index >= 3 {
                32.
            } else if live {
                positions
                    .iter()
                    .filter(|p| **p > positions[index])
                    .fold(68_f32, |w, p| w.min(*p - positions[index] - 1.))
            } else {
                68.
            };
            let resp = ui
                .interact(
                    rect(cx - 15., cy - 16., hit_width, 32.),
                    ui.id().with(("post-action", &post.id, index)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(if reader::real(post) {
                    match index {
                        0 if !self.can_reply => "Draft a reply",
                        1 if self.repost_pending => "Checking repost…",
                        1 if !self.signed_in => "Connect your X account to repost",
                        2 if self.like_pending => "Checking this like…",
                        2 if !self.signed_in => "Connect your X account to like posts",
                        2 if !self.can_like => "Enable likes in Settings",
                        _ => tip,
                    }
                } else {
                    tip
                });
            let pending = index == 1 && self.repost_pending || index == 2 && self.like_pending;
            let locked = index == 2 && reader::real(post) && !self.can_like;
            resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, !locked && !pending, tip));
            let ink = if locked && !active {
                DIM
            } else if active || resp.hovered() {
                color
            } else {
                GREY
            };
            if resp.hovered() {
                ui.painter()
                    .circle_filled(pos2(cx, cy), 16., tone(ui, color).gamma_multiply(0.1));
            }
            if pending {
                Spinner::new().paint_at(ui, Rect::from_center_size(pos2(cx, cy), Vec2::splat(17.)));
            } else if index == 3 && active {
                let p = pos2(cx, cy);
                box_fill(ui, rect(cx - 6.6, cy - 8., 13.2, 12.), 1, ink);
                for sign in [-1., 1.] {
                    ui.painter().add(Shape::convex_polygon(
                        vec![
                            p + vec2(0., 3.),
                            p + vec2(sign * 6.6, 3.),
                            p + vec2(sign * 6.6, 8.5),
                        ],
                        tone(ui, ink),
                        Stroke::NONE,
                    ));
                }
            } else if index == 2 && active {
                centered(ui, pos2(cx, cy), "♥", 22., false, ink);
            } else {
                glyph(ui, pos2(cx, cy), icon, if detail { 21. } else { 18.5 }, ink);
            }
            if !self.quiet && index < 3 {
                let size = if detail { 14.5 } else { 13. };
                text(ui, cx + 16., cy, metric(count), size, false, ink);
            }
            if resp.clicked() && !locked && !pending {
                action = Some(act);
            }
        }
        if let Some(status) = status {
            ui.painter().galley(
                pos2(x, r.bottom() - reply_height - status_height),
                status,
                tone(ui, BODY),
            );
        }
        if let Some(prompt) = self.reply_as
            && let Some(response) = prompt.draw(
                ui,
                media,
                post,
                rect(r.left(), r.bottom() - reply_height, width, reply_height),
            )
        {
            action = Some(response);
        }
        line(ui, r.left(), r.bottom() - 0.5, width);
        action
    }
}
impl App {
    fn feed(&mut self, ui: &mut Ui, jump: Option<Jump>, older_visible: bool) {
        let thread_id = (self.view == View::Thread)
            .then(|| reader::id_from_link(&self.lookup))
            .flatten();
        self.reply.retain_target(thread_id.as_deref(), self.dialog);
        let mut list = self.store.data.list(
            &self.posts,
            self.remote_bookmarks().then_some(&self.x_bookmarks.posts),
            self.view,
            self.list_sort(),
            &self.query,
        );
        let mut earlier_action = None;
        let mut by_id = HashMap::new();
        if let Some(id) = &thread_id
            && let Some(target) = list.first().copied().filter(|p| &p.id == id)
        {
            self.details.thread.order.apply(&mut list, id);
            self.selected = self.selection_index(&list);
            let parents = self
                .details
                .thread
                .visible_parents(&self.store.data.filters.muted);
            let top = ui.next_widget_position().y;
            if !self.browser()
                && parents.len() == self.details.thread.parents.len()
                && let Some(parent) = conversation::parent_id(parents.first().unwrap_or(target))
            {
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 42.), Sense::click());
                let response = response.on_hover_cursor(CursorIcon::PointingHand);
                response.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::Button, true, "Show previous post")
                });
                if response.hovered() || response.has_focus() {
                    box_fill(ui, r, 0, SIDE);
                }
                glyph(
                    ui,
                    pos2(r.left() + 40., r.center().y),
                    I::ArrowUp,
                    16.,
                    GREY,
                );
                text(
                    ui,
                    r.left() + 74.,
                    r.center().y,
                    "Show previous post",
                    14.,
                    true,
                    INK,
                );
                if response.clicked() {
                    earlier_action = Some(ancestors::Action::Post(parent.into()));
                }
            }
            if self.signed_in()
                && let Some(origin) = self.details.origin(target, &self.store.data.filters.muted)
            {
                earlier_action = ancestors::origin(ui, &mut self.media, origin, target);
                if self.check_session
                    && !self.details.thread.reported_context
                    && ui.next_widget_position().y > ui.clip_rect().top()
                    && top < ui.clip_rect().bottom()
                {
                    self.details.thread.reported_context = true;
                    self.checkpoint("Native conversation return card displayed");
                }
            } else if !parents.is_empty() {
                earlier_action =
                    ancestors::show(ui, &mut self.media, parents, target).or(earlier_action);
                // A long parent chain mustn't push the selected post below the
                // fold. Leave the tail of the preceding post in view.
                let end = ui.next_widget_position().y;
                if self.details.thread.position_focal && end - top > 145. {
                    ui.scroll_to_rect(
                        rect(ui.min_rect().left(), end - 105., 1., 1.),
                        Some(Align::Min),
                    );
                }
                if self.check_session
                    && !self.details.thread.reported_context
                    && end > ui.clip_rect().top()
                    && top < ui.clip_rect().bottom()
                {
                    self.details.thread.reported_context = true;
                    self.checkpoint("Native earlier post displayed");
                }
            }
            self.details.thread.position_focal = false;
            if list.len() > 1 {
                by_id.extend(
                    list.iter()
                        .map(|p| (p.id.as_str(), p.author.handle.as_str())),
                );
            }
        }
        let no_replies = match list.as_slice() {
            [post] if thread_id.as_deref() == Some(post.id.as_str()) && !self.loading_replies() => {
                Some(if self.next.is_some() {
                    "Replies haven’t loaded yet"
                } else if post.replies == 0 {
                    "No replies yet"
                } else {
                    "No replies visible"
                })
            }
            _ => None,
        };
        let quiet = self.focus || self.store.data.filters.no_metrics;
        let mut do_action = None;
        if list.is_empty() {
            let (title, detail) = if self.x.updates.refreshing() && self.signed_in() {
                ("Loading Home…", "Checking for posts from your account.")
            } else if self.job.is_some() {
                ("Loading posts…", "Waiting for the public feed.")
            } else if !self.query.is_empty() {
                ("No matches", "Try a name, a handle, or another phrase.")
            } else if self.posts.is_empty()
                && profile_header::Header::current(self).is_some_and(|h| h.details.is_some())
            {
                self.profile_tab().empty()
            } else if self.view == View::Mentions
                && matches!(self.session, Session::Reader(Reader::Public))
            {
                (
                    "No mentions in your feeds",
                    "This view checks your chosen public feeds for the first handle.",
                )
            } else if self.remote_bookmarks() {
                self.x_bookmarks.empty()
            } else if self.view == View::Saved {
                (
                    "No bookmarks here",
                    "Save a post with the bookmark icon or B.",
                )
            } else {
                (
                    "No posts to show",
                    "Check your filters or refresh to load posts.",
                )
            };
            empty(ui, title, detail);
        }
        #[cfg(target_os = "macos")]
        let list = if self.profile_tab() == profile_tabs::Tab::Media {
            do_action = profile_grid::grid(
                ui,
                &mut self.media,
                &list,
                self.selected.unwrap_or(usize::MAX),
                self.scroll_to,
            )
            .map(|p| (Action::Thread, p));
            Vec::new()
        } else {
            list
        };
        // Keep only heights for offscreen rows. Scrolling doesn't reshape hundreds of posts.
        if self.row_heights.len() > 4096 {
            self.row_heights.clear();
        }
        let width = ui.available_width();
        let scope = Id::new((
            &self.account.id,
            &self.account.handle,
            &self.x.profile,
            &self.x.home_tab,
            self.view,
            self.sort,
            self.profile_tab(),
            matches!(self.view, View::Thread | View::Results).then_some(&self.lookup),
        ));
        for (i, p) in list.into_iter().enumerate() {
            // Scroll to the measured row, even when virtualization will
            // skip painting it. Never open another post or request a page.
            if thread_id.is_some()
                && matches!((i, jump), (0, Some(Jump::Post)) | (1, Some(Jump::Replies)))
            {
                let point = ui.next_widget_position();
                ui.scroll_to_rect_animation(
                    rect(point.x, point.y, 1., 1.),
                    Some(Align::Min),
                    egui::style::ScrollAnimation::none(),
                );
                self.scroll_to = false;
            }
            if i == 1
                && thread_id.is_some()
                && reply_order::picker(ui, &mut self.details.thread.order)
            {
                self.selected = None;
                self.details.thread.selection = None;
                self.scroll_to = false;
                ui.ctx().request_repaint();
            }
            let selected = self.selected == Some(i);
            let focal = thread_id.as_deref() == Some(p.id.as_str());
            #[cfg(target_os = "macos")]
            let stage = self.inline_reply_stage(p);
            let imported = self.browser_feed.pasted.contains(&p.id);
            let native = self.signed_in() && !imported;
            #[cfg(target_os = "macos")]
            let repost_status = self.repost_status(&p.id).map(str::to_owned);
            #[cfg(not(target_os = "macos"))]
            let repost_status: Option<String> = None;
            let disclosure = inline_links::Disclosure::for_post(ui, p, native && !focal, scope);
            let id = Id::new((
                (focal, focal && self.reply.expanded(), &repost_status),
                (
                    native,
                    p.truncated,
                    disclosure.expanded(),
                    p.link_card.as_ref().map(|c| (&c.title, c.image.is_some())),
                ),
                &p.id,
                &p.text,
                &p.links,
                (p.photos.len(), p.video.as_ref().map(|v| v.poster.is_some())),
                p.quote
                    .as_ref()
                    .map(|q| (&q.id, &q.text, q.photo.is_some())),
                p.reply_to.is_some(),
                p.reposted_by.is_some(),
                width.to_bits(),
                ui.pixels_per_point().to_bits(),
            ));
            let y = ui.next_widget_position().y;
            if !(self.scroll_to && selected)
                && let Some(&height) = self.row_heights.get(&id)
                && (y > ui.clip_rect().bottom() || y + height < ui.clip_rect().top())
            {
                ui.allocate_space(vec2(width, height));
                continue;
            }
            #[cfg(target_os = "macos")]
            let can_reply = self.can_interact() && self.allow_replies();
            #[cfg(not(target_os = "macos"))]
            let can_reply = false;
            let draft_only = focal && reader::real(p) && !can_reply;
            let row = Row {
                post: p,
                disclosure,
                parent: conversation::parent_id(p)
                    .and_then(|id| by_id.get(id).copied())
                    .filter(|h| !h.is_empty()),
                imported,
                selected,
                scroll: selected && self.scroll_to,
                liked: self.liked.contains(&p.id),
                signed_in: self.signed_in(),
                can_reply,
                #[cfg(target_os = "macos")]
                can_like: self.allow_likes(),
                #[cfg(not(target_os = "macos"))]
                can_like: false,
                #[cfg(target_os = "macos")]
                like_pending: self.heart_pending(p),
                #[cfg(not(target_os = "macos"))]
                like_pending: false,
                reposted: self.reposted.contains(&p.id),
                #[cfg(target_os = "macos")]
                repost_pending: self.repost_busy(&p.id),
                #[cfg(not(target_os = "macos"))]
                repost_pending: false,
                repost_status,
                remote_bookmark: self.remote_bookmarks(),
                saved: self.remote_bookmarks() || self.store.data.saved(&p.id),
                quiet,
                mine: self.signed_in()
                    && p.author.handle.eq_ignore_ascii_case(&self.account.handle),
                reply_as: focal.then(|| {
                    self.reply.prompt(
                        &self.account,
                        p,
                        &self.store.data,
                        draft_only,
                        #[cfg(target_os = "macos")]
                        stage,
                    )
                }),
            };
            if let Some(action) = ui
                .push_id(&p.id, |ui| {
                    row.draw(
                        ui,
                        &mut self.media,
                        #[cfg(target_os = "macos")]
                        self.inline_video.as_mut(),
                        #[cfg(target_os = "macos")]
                        &mut self.gif,
                    )
                })
                .inner
            {
                do_action = Some((action, p.clone()));
            }
            let height = ui.next_widget_position().y - y;
            self.row_heights.insert(id, height);
            if self.check_session
                && self.view == View::Timeline
                && native
                && y + height > ui.clip_rect().top()
                && y + 56. < ui.clip_rect().bottom()
            {
                let report = |message: &'static str| {
                    if ui.ctx().data_mut(|data| {
                        let reported = data.get_temp_mut_or_default::<bool>(Id::new(message));
                        !std::mem::replace(reported, true)
                    }) {
                        self.checkpoint(message);
                    }
                };
                if !p.links.is_empty() {
                    report("Native Home displayed a post with inline links");
                }
                if p.link_card.is_some() {
                    report("Native Home rendered a post with a website preview");
                }
                if p.truncated {
                    report("Native Home rendered a post with Show more");
                }
            }
            if self.check_session
                && !self.details.reported_reply
                && !focal
                && thread_id.is_some()
                && y + height > ui.clip_rect().top() + 18.
                && y + 18. < ui.clip_rect().bottom()
            {
                self.details.reported_reply = true;
                self.checkpoint("Native reply row displayed");
            }
        }
        if self.reply.save_if_changed(&mut self.store.data) {
            self.save_soon();
        }
        self.scroll_to = false;
        if let Some(label) = no_replies {
            let (r, _) = ui.allocate_exact_size(vec2(width, 62.), Sense::hover());
            centered(ui, r.center(), label, 15., false, GREY);
        } else if self.signed_in()
            && thread_id.is_some()
            && self.query.is_empty()
            && self.next.is_none()
            && self.posts.len() > 1
        {
            let (r, _) = ui.allocate_exact_size(vec2(width, 58.), Sense::hover());
            centered(ui, r.center(), "End of visible replies", 14., false, GREY);
        }
        #[cfg(target_os = "macos")]
        if self.remote_bookmarks() {
            self.bookmarks_footer(ui);
        }
        if self.next.is_some()
            && self.view != View::Saved
            && self.job.is_none()
            && !self.posts.is_empty()
        {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 80.), Sense::hover());
            // Use the same bounded pager when the post fills the screen.
            // A jump never reloads the post or acts on a reply button.
            if jump == Some(Jump::Replies) && thread_id.is_some() && self.posts.len() == 1 {
                ui.scroll_to_rect_animation(
                    r,
                    Some(Align::Max),
                    egui::style::ScrollAnimation::none(),
                );
                #[cfg(target_os = "macos")]
                self.jump_to_replies();
            }
            #[cfg(target_os = "macos")]
            let native = self.signed_in() && self.x.surface.is_some();
            #[cfg(not(target_os = "macos"))]
            let native = false;
            if native {
                #[cfg(target_os = "macos")]
                self.paging_footer(ui, r, older_visible);
            } else if !older_visible
                && pill(
                    ui,
                    Rect::from_center_size(r.center(), vec2(170., 38.)),
                    if self.signed_in() {
                        "Load older posts"
                    } else if self.view == View::Thread {
                        "Load more replies"
                    } else {
                        "Load older posts"
                    },
                    false,
                )
            {
                self.refresh(true);
            }
        }
        if let Some(action) = earlier_action {
            match action {
                ancestors::Action::Post(id) => self.open_parent(&id),
                ancestors::Action::Author(handle) => {
                    if self.signed_in() {
                        self.discover_target(&format!("/{handle}"));
                    } else if let Some(parent) = self
                        .details
                        .thread
                        .parents
                        .iter()
                        .find(|p| p.author.handle.eq_ignore_ascii_case(&handle))
                        .cloned()
                    {
                        self.service(Service::Profile, Some(&parent));
                    }
                }
            }
        } else if let Some((action, p)) = do_action {
            match action {
                Action::Link(target) => self.open_inline_target(target),
                Action::Parent => {
                    if let Some(id) = conversation::parent_id(&p) {
                        self.open_parent(id);
                    }
                }
                Action::QuotedPost => {
                    if let Some(quote) = &p.quote {
                        let path = format!("/{}/status/{}", quote.author.handle, quote.id);
                        if self.signed_in() {
                            self.discover_target(&path);
                        } else if zitter_api::account::valid_path(&path) {
                            self.lookup(format!("https://x.com{path}"), false);
                        }
                    }
                }
                Action::Like => self.react(&p, Reaction::Like),
                #[cfg(target_os = "macos")]
                Action::Repost if self.signed_in() => self.direct_repost(&p),
                #[cfg(target_os = "macos")]
                Action::Quote => self.begin_inline_quote(&p),
                Action::Repost => {
                    self.target = Some(p);
                    self.dialog = Dialog::Repost;
                }
                Action::Bookmark => self.bookmark(&p),
                Action::ViewPhoto(i) | Action::PhotoDescription(i) => {
                    if matches!(action, Action::PhotoDescription(_)) {
                        photo_viewer::open_description(&self.ctx);
                    }
                    self.photo = i;
                    self.target = Some(p);
                    self.dialog = Dialog::Image;
                }
                Action::Reply => self.write_about(p, true),
                Action::WriteInline => self.start_inline_reply(p),
                #[cfg(target_os = "macos")]
                Action::AdvanceReply(next) => self.advance_inline_reply(p, next),
                #[cfg(target_os = "macos")]
                Action::CancelReply => self.cancel_inline_reply(),
                Action::CollapseReply => self.reply.close(),
                Action::Grok => self.ask_post(&p),
                Action::Analytics => self.service(actions::Service::PostAnalytics, Some(&p)),
                #[cfg(target_os = "macos")]
                Action::Play if self.signed_in() => self.play_video(&p),
                Action::Play => self.service(Service::Post, Some(&p)),
                Action::Author if p.author.handle.is_empty() => {
                    self.service(Service::Post, Some(&p))
                }
                Action::Author if reader::real(&p) => self.service(Service::Profile, Some(&p)),
                Action::Author => {
                    self.query = format!("@{}", p.author.handle);
                    self.reset_selection();
                }
                Action::Thread if self.browser() => self.service(Service::Post, Some(&p)),
                Action::Thread => {
                    self.lookup(
                        format!("https://x.com/{}/status/{}", p.author.handle, p.id),
                        false,
                    );
                }
                Action::Menu => {
                    self.target = Some(p);
                    self.dialog = Dialog::PostMenu;
                }
                Action::Share => {
                    let live = reader::real(&p);
                    let text = if live && p.author.handle.is_empty() {
                        format!("https://x.com/i/status/{}", p.id)
                    } else if live {
                        format!("https://x.com/{}/status/{}", p.author.handle, p.id)
                    } else {
                        p.text
                    };
                    self.ctx.copy_text(text);
                    self.notify(if live {
                        "Post link copied"
                    } else {
                        "Sample post text copied"
                    });
                }
            }
        }
    }
    pub fn write_about(&mut self, p: Post, reply: bool) {
        #[cfg(target_os = "macos")]
        if self.inline_reply_busy() {
            return;
        }
        if reply {
            self.edit_reply(self.reply_draft(p));
            return;
        }
        let mut d = self.new_draft();
        d.reference = Some(p);
        self.edit(d);
    }
}

#[cfg(test)]
mod post_tests {
    use super::*;

    pub(super) fn post() -> Post {
        let mut p = examples().remove(0);
        p.id = "197".into();
        p.author.name = "Mika".into();
        p.author.handle = "terrain".into();
        p.author.avatar = None;
        p.author.verified = false;
        p.reply_to = None;
        p.reposted_by = None;
        p.text = "A short post".into();
        p.photos.clear();
        p.views = Some(1234567);
        p
    }

    struct Card {
        ctx: Context,
        post: Post,
        detail: bool,
        height: f32,
    }
    impl Card {
        fn new(post: Post, detail: bool) -> Self {
            let ctx = Context::default();
            configure(&ctx);
            Self {
                ctx,
                post,
                detail,
                height: 0.,
            }
        }
        fn draw(&mut self, events: Vec<Event>) -> (FullOutput, Option<Action>) {
            let mut result = None;
            let input = RawInput {
                screen_rect: Some(rect(0., 0., 560., 1500.)),
                events,
                ..Default::default()
            };
            let output = self.ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    let row = Row {
                        post: &self.post,
                        disclosure: inline_links::Disclosure::for_post(
                            ui,
                            &self.post,
                            !self.detail,
                            (),
                        ),
                        parent: None,
                        reply_as: self
                            .detail
                            .then_some(reply::Prompt::empty(&self.post.author)),
                        imported: false,
                        selected: false,
                        liked: false,
                        like_pending: false,
                        can_like: true,
                        can_reply: true,
                        signed_in: true,
                        reposted: false,
                        repost_pending: false,
                        repost_status: None,
                        saved: false,
                        remote_bookmark: false,
                        quiet: false,
                        mine: false,
                        scroll: false,
                    };
                    result = row.draw(
                        ui,
                        &mut Media::default(),
                        #[cfg(target_os = "macos")]
                        None,
                        #[cfg(target_os = "macos")]
                        &mut video::Gif::default(),
                    );
                    self.height = ui.next_widget_position().y;
                });
            });
            (output, result)
        }
        fn click(&mut self, pos: Pos2) -> Option<Action> {
            self.draw(vec![Event::PointerMoved(pos)]);
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.draw(vec![button(true)]);
            self.draw(vec![button(false)]).1
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn quote_repost_and_like_have_separate_targets_in_the_feed_and_thread() {
        for detail in [false, true] {
            for views in [false, true] {
                let mut p = post();
                if !views {
                    p.views = None;
                }
                let mut card = Card::new(p, detail);
                card.draw(vec![]);
                let inset = if detail { 18. } else { FEED_INSET };
                let positions = live_action_centers(560. - inset - 17., detail, views);
                let cy = card.height
                    - if detail {
                        76. + DETAIL_ACTIONS / 2.
                    } else {
                        22.
                    };
                for (idx, action) in [(5, Action::Quote), (1, Action::Repost), (2, Action::Like)] {
                    assert_eq!(card.click(pos2(inset + positions[idx], cy)), Some(action));
                }
            }
        }
    }

    #[test]
    fn card_padding_and_time_open_post_but_children_have_priority() {
        let mut card = Card::new(post(), false);
        let (out, _) = card.draw(vec![]);
        let locate = |label: &str| {
            out.shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text().contains(label) => {
                        Some(t.pos + t.galley.size() / 2.)
                    }
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(card.click(pos2(32., 35.)), Some(Action::Author));
        assert_eq!(card.click(locate("Mika")), Some(Action::Author));
        assert_eq!(card.click(locate("@terrain")), Some(Action::Author));
        assert_eq!(card.click(locate(" · ")), Some(Action::Thread));
        assert_eq!(card.click(pos2(415., 24.)), Some(Action::Thread));
        assert_eq!(card.click(pos2(5., 49.)), Some(Action::Thread));
        assert_eq!(card.click(locate("A short post")), Some(Action::Thread));
        assert_eq!(card.click(pos2(536., 23.)), Some(Action::Menu));
        assert_eq!(
            card.click(pos2(77., card.height - 22.)),
            Some(Action::Reply)
        );
    }

    #[test]
    fn link_preview_has_its_own_target_and_does_not_change_the_reply_target() {
        use zitter_api::{link_card::LinkCard, links::Target};
        for detail in [false, true] {
            let mut p = post();
            p.text.clear();
            p.link_card = Some(Box::new(LinkCard {
                title: "Read this headline".into(),
                domain: "t.co".into(),
                displayed_domain: Some("example.org".into()),
                url: "https://t.co/abc123".into(),
                image: None,
            }));
            let mut card = Card::new(p, detail);
            let (out, _) = card.draw(vec![]);
            let label = |s: &str| {
                out.shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        Shape::Text(t) if t.galley.text() == s => {
                            Some(t.pos + t.galley.size() / 2.)
                        }
                        _ => None,
                    })
                    .unwrap()
            };
            for s in ["t.co · example.org", "Read this headline"] {
                assert_eq!(
                    card.click(label(s)),
                    Some(Action::Link(Target::Web("https://t.co/abc123".into())))
                );
            }
            if !detail {
                assert_eq!(card.click(pos2(5., 49.)), Some(Action::Thread));
                assert_eq!(
                    card.click(pos2(77., card.height - 22.)),
                    Some(Action::Reply)
                );
            }
        }
    }

    #[test]
    fn gallery_badge_opens_only_the_described_photo_in_feed_and_conversation() {
        for detail in [false, true] {
            let mut p = post();
            p.photos = (1..=4).map(|i| format!("photo-{i}")).collect();
            p.photo_descriptions = vec![None, None, None, Some("Two trees".into())];
            let mut card = Card::new(p, detail);
            let (out, _) = card.draw(vec![]);
            let badges: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Text(t) if t.galley.text() == "ALT" => {
                        Some(t.pos + t.galley.size() / 2.)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(badges.len(), 1);
            assert_eq!(card.click(badges[0]), Some(Action::PhotoDescription(3)));
            assert_eq!(
                card.click(badges[0] + vec2(80., 0.)),
                Some(Action::ViewPhoto(3))
            );
            card.post.photo_descriptions.clear();
            assert_eq!(card.click(badges[0]), Some(Action::ViewPhoto(3)));
        }
    }

    #[test]
    fn media_only_and_nested_replies_keep_independent_targets() {
        let mut p = post();
        p.text.clear();
        p.photos.push("dusk".into());
        let mut card = Card::new(p, false);
        assert_eq!(card.click(pos2(19., 117.)), Some(Action::Thread));
        assert_eq!(card.click(pos2(205., 120.)), Some(Action::ViewPhoto(0)));
        card.post.photos.clear();
        card.post.video = Some(zitter_api::Video {
            poster: None,
            gif: false,
        });
        assert_eq!(card.click(pos2(205., 120.)), Some(Action::Play));
        card.post.video = None;
        card.post.reply_to = Some("121".into());
        card.post.quote = Some(Box::new(zitter_api::QuotedPost {
            id: "242".into(),
            author: card.post.author.clone(),
            text: "A quoted post".into(),
            photo: None,
        }));
        assert_eq!(card.click(pos2(22., 101.)), Some(Action::Thread));
        assert_eq!(card.click(pos2(205., 110.)), Some(Action::QuotedPost));
    }

    #[test]
    fn detail_has_full_body_date_views_and_reply_target_at_compact_width() {
        let mut p = post();
        p.text = (1..=20)
            .map(|i| format!("Post line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut card = Card::new(p, true);
        let output = card.draw(Vec::new()).0;
        let mut body = false;
        let mut stamp = false;
        for shape in output.shapes {
            if let Shape::Text(text) = shape.shape {
                assert!(text.pos.x + text.galley.size().x <= 560.5);
                if text.galley.text() == card.post.text {
                    assert!(!text.galley.elided);
                    assert_eq!(text.galley.rows.len(), 20);
                    body = true;
                }
                if text.galley.text().contains("1,234,567 Views") {
                    let year = card
                        .post
                        .created_at
                        .with_timezone(&chrono::Local)
                        .format("%Y");
                    assert!(text.galley.text().contains(&year.to_string()));
                    stamp = true;
                }
            }
        }
        assert!(body && stamp);
        assert_eq!(card.click(pos2(90., 47.)), Some(Action::Author));
        assert_eq!(card.click(pos2(110., 110.)), None);
        assert_eq!(
            card.click(pos2(200., card.height - 35.)),
            Some(Action::WriteInline)
        );
        assert_eq!(
            card.click(pos2(510., card.height - 35.)),
            Some(Action::WriteInline)
        );
    }

    #[test]
    fn thread_lookup_identifies_one_expanded_root_and_preserves_paging() {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        let mut root = post();
        root.replies = 0;
        app.posts = vec![root];
        app.view = View::Thread;
        app.lookup = "https://x.com/terrain/status/197".into();
        let draw = |app: &mut App| {
            let input = RawInput {
                screen_rect: Some(rect(0., 0., 560., 920.)),
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    app.center(ui, ui.max_rect(), true);
                });
            })
            .shapes
            .into_iter()
            .filter_map(|shape| match shape.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
        };
        let empty = draw(&mut app);
        assert!(empty.iter().any(|s| s == "Post"));
        assert!(empty.iter().any(|s| s == "No replies yet"));
        assert!(
            !empty
                .iter()
                .any(|s| matches!(s.as_str(), "Thread" | "Popular" | "Media"))
        );
        app.next = Some("next".into());
        assert!(
            draw(&mut app)
                .iter()
                .any(|s| s == "Replies haven’t loaded yet")
        );
        app.posts[0].replies = 2;
        let waiting = draw(&mut app);
        assert!(waiting.iter().any(|s| s == "Replies haven’t loaded yet"));
        assert!(waiting.iter().any(|s| s == "Load more replies"));
        for (id, parent) in [("198", "197"), ("199", "198")] {
            let mut reply = post();
            reply.id = id.into();
            reply.reply_to = Some(parent.into());
            reply.text = format!("Reply to {parent}");
            app.posts.push(reply);
        }
        let populated = draw(&mut app);
        assert!(!populated.iter().any(|s| s.starts_with("No replies")));
        assert_eq!(
            populated
                .iter()
                .filter(|s| s.contains("1,234,567 Views"))
                .count(),
            1
        );
        for parent in ["197", "198"] {
            assert!(populated.iter().any(|s| s == &format!("Reply to {parent}")));
        }
    }
}

#[cfg(test)]
mod sidebar_tests {
    use super::*;

    fn app() -> App {
        App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        )
    }

    #[test]
    fn active_home_only_scrolls_when_there_is_no_pending_batch() {
        let mut app = app();
        app.session = Session::SignedIn;
        app.posts.clear();
        app.store.data.quick = "Unsent".into();
        app.to_top = false;
        app.selected = Some(1);
        app.sort = Sort::Media;
        app.query = "topic".into();
        let popup = Id::new("filter");
        Popup::open_id(&app.ctx, popup);
        app.sidebar_action(Destination::Local(View::Timeline));
        assert!(!app.to_top && app.selected == Some(1) && app.query == "topic");
        Popup::close_id(&app.ctx, popup);
        app.sidebar_action(Destination::Local(View::Timeline));
        assert!(app.to_top && app.selected.is_none() && app.query.is_empty());
        assert!(app.sort == Sort::Following && !app.x.updates.refreshing());
        app.to_top = false;
        let ctx = app.ctx.clone();
        let _ = ctx.run(
            RawInput {
                events: vec![Event::Key {
                    key: Key::Num1,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                }],
                ..Default::default()
            },
            |ctx| app.shortcuts(ctx),
        );
        assert!(app.to_top && !app.x.updates.refreshing());
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        assert_eq!(app.store.data.quick, "Unsent");
    }

    #[test]
    fn only_visible_actionable_updates_pulse_and_the_hit_target_stays_put() {
        let ctx = Context::default();
        configure(&ctx);
        let draw = |time, mode: HomeLoad, enabled, focused, minimized, onscreen| {
            let mut input = RawInput {
                time: Some(time),
                focused,
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .minimized = Some(minimized);
            let out = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    mode.button(ui, pos2(if onscreen { 220. } else { -400. }, 120.), enabled);
                });
            });
            let ring = out.shapes.iter().any(|s| {
                matches!(&s.shape, Shape::Circle(c)
                if c.radius > 12. && c.radius <= 16. && c.stroke.width > 0.)
            });
            let title = out.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "Show posts" => Some(t.pos),
                _ => None,
            });
            (ring, title)
        };
        let fresh = HomeLoad::New(4);
        let (start, title) = draw(0., fresh, true, true, false, true);
        assert!(!start && title.is_some());
        assert_eq!(draw(0.7, fresh, true, true, false, true), (true, title));
        assert_eq!(draw(2., fresh, true, true, false, true), (false, title));
        assert_eq!(draw(3.9, fresh, true, true, false, true), (true, title));
        assert!(!draw(4., fresh, false, true, false, true).0);
        assert!(!draw(4.1, fresh, true, false, false, true).0);
        assert!(!draw(4.2, fresh, true, true, true, true).0);
        assert!(!draw(4.3, fresh, true, true, false, false).0);
        assert_eq!(
            draw(4.4, HomeLoad::Older, true, true, false, true),
            (false, None)
        );
        assert_eq!(
            draw(5., HomeLoad::Retry, true, true, false, true),
            (false, None)
        );
        let unknown = HomeLoad::New(0);
        assert!(!draw(6., unknown, true, true, false, true).0);
        assert!(draw(6.7, unknown, true, true, false, true).0);
        ctx.style_mut(|style| style.animation_time = 0.);
        assert!(!draw(6.8, unknown, true, true, false, true).0);
    }

    #[test]
    fn home_load_requires_a_click_on_the_same_available_action() {
        for dark in [false, true] {
            let ctx = Context::default();
            configure(&ctx);
            theme(&ctx, dark);
            let p = pos2(222., 160.);
            let frame = |mode: HomeLoad, enabled: bool, press: Option<bool>| {
                let mut events = vec![Event::PointerMoved(p)];
                if let Some(pressed) = press {
                    events.push(Event::PointerButton {
                        pos: p,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    });
                }
                let mut clicked = false;
                let out = ctx.run(
                    RawInput {
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().show(ctx, |ui| {
                            clicked = mode.button(ui, p, enabled);
                        });
                    },
                );
                assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t)
                    if t.galley.text() == mode.label() && (t.pos.y + t.galley.size().y/2. - p.y).abs() < 1.)));
                clicked
            };
            for (mode, enabled) in [
                (HomeLoad::Older, true),
                (HomeLoad::Retry, true),
                (HomeLoad::Loading, true),
                (HomeLoad::New(8), false),
                (HomeLoad::New(2), true),
            ] {
                assert!(!frame(mode, enabled, None));
                assert!(!frame(mode, enabled, Some(true)));
                assert_eq!(
                    frame(mode, enabled, Some(false)),
                    enabled && mode != HomeLoad::Loading
                );
            }
            frame(HomeLoad::Older, true, None);
            assert!(!frame(HomeLoad::Older, true, Some(true)));
            assert!(!frame(HomeLoad::New(3), true, Some(false)));
        }
    }

    #[test]
    fn home_load_uses_its_own_row_below_a_multiline_draft() {
        let mut app = app();
        app.session = Session::SignedIn;
        app.source = Source::Home;
        app.view = View::Timeline;
        app.sort = Sort::Following;
        app.next = Some("visible".into());
        app.store.data.quick = "First line\nSecond line\nThird line".into();
        let ctx = app.ctx.clone();
        configure(&ctx);
        let mut draw = || {
            ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    app.center(ui, rect(0., 0., 600., 720.), false);
                });
            })
        };
        draw();
        let out = draw();
        let bounds = |title: &str| {
            out.shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == title => {
                        Some(Rect::from_min_size(t.pos, t.galley.size()))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {title}"))
        };
        let load = bounds("Load older posts");
        assert_eq!(
            out.shapes
                .iter()
                .filter(
                    |s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == "Load older posts")
                )
                .count(),
            1
        );
        assert!(load.top() > bounds("Draft").bottom() + 14.);
        assert!((load.center().x - 309.).abs() <= 2.);
        assert_eq!(app.store.data.quick, "First line\nSecond line\nThird line");
    }

    #[test]
    fn pinned_new_posts_stay_centered_below_the_tabs() {
        let ctx = Context::default();
        configure(&ctx);
        let area = Columns::new(rect(0., 0., 1080., 600.), false).main;
        for (count, number) in [(0, None), (1, Some("1")), (9_999, Some("9,999"))] {
            let draw = |ctx: &Context| {
                CentralPanel::default().show(ctx, |ui| {
                    pinned_updates(ui, area.center().x, 120., count);
                });
            };
            let _ = ctx.run(RawInput::default(), draw);
            let out = ctx.run(RawInput::default(), draw);
            let button = ctx
                .memory(|m| m.area_rect(Id::new("home-new-posts")))
                .unwrap();
            assert!((button.center().x - area.center().x).abs() <= 1.);
            assert!(button.left() >= area.left() && button.right() <= area.right());
            assert!((button.top() - 120.).abs() <= 1.);
            let shown: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Text(t) if t.pos.x + t.galley.size().x < button.right() => {
                        Some(t.galley.text())
                    }
                    _ => None,
                })
                .collect();
            assert!(shown.contains(&"Show posts"));
            assert_eq!(
                shown
                    .iter()
                    .find(|s| s.starts_with(|c: char| c.is_ascii_digit()))
                    .copied(),
                number
            );
        }
    }

    #[test]
    fn account_menu_is_reachable_from_sign_in_at_both_sidebar_sizes() {
        let mut app = app();
        app.focus = true;
        let ctx = app.ctx.clone();
        for (width, height, expected) in [
            (700., 600., 76.),
            (889., 760., 76.),
            (890., 760., 209.),
            (1210., 805., 242.),
            (1600., 900., 266.),
        ] {
            app.dialog = Dialog::None;
            app.x.pane = Some(Pane::SignIn);
            app.launch = Launch::Grok;
            let pos = pos2(38., height - 33.);
            let mut frame = |event| {
                let input = RawInput {
                    screen_rect: Some(rect(0., 0., width, height)),
                    events: vec![event],
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        assert_eq!(app.account_sidebar(ui), expected);
                    });
                });
            };
            frame(Event::PointerMoved(pos));
            for pressed in [true, false] {
                frame(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
            assert!(app.x.pane.is_none() && app.dialog == Dialog::Account);
            assert!(matches!(app.launch, Launch::Home));
        }
    }

    #[test]
    fn reselecting_grok_preserves_the_session_but_post_opens_the_native_editor() {
        let mut app = app();
        app.sidebar_action(Destination::OnX(Service::Grok));
        app.sidebar_action(Destination::OnX(Service::Grok));
        assert_eq!(app.desk, Desk::Feed);
        app.sidebar_action(Destination::Post);
        assert!(app.x.pane.is_none());
        assert!(app.dialog == Dialog::Editor);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_different_service_replaces_the_interrupted_login_destination() {
        let mut app = app();
        app.x.pane = Some(Pane::SignIn);
        app.launch = Launch::Service(Service::Notifications);
        app.sidebar_action(Destination::OnX(Service::Chat));
        assert!(app.x.pane.is_none() && app.dialog == Dialog::Account);
        assert!(matches!(app.launch, Launch::Service(Service::Chat)));
    }
}
