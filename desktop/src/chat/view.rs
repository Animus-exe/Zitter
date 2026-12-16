use super::bubble::bubble;
use super::*;

impl Chat {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        can_open: bool,
        badge: &ChatBadgeStatus,
    ) -> Option<Action> {
        let wide = area.width() >= 760. && can_open && !self.rows.is_empty();
        if wide {
            let width = (area.width() * 0.38).clamp(305., 374.).round();
            let (list, pane) = area.split_left_right_at_x(area.left() + width);
            ui.painter()
                .vline(pane.left(), pane.y_range(), Stroke::new(1., tone(ui, LINE)));
            let list_action = self.list(ui, list, can_open, badge);
            let right = if self.selected.is_some() {
                self.thread(ui, pane)
            } else {
                let p = pane.center();
                glyph(ui, p - vec2(0., 43.), I::MessagesSquare, 34., INK);
                centered(ui, p, "Select a chat", 23., true, INK);
                centered(
                    ui,
                    p + vec2(0., 31.),
                    "Choose a conversation from your inbox.",
                    15.,
                    false,
                    GREY,
                );
                None
            };
            return list_action.or(right);
        }
        if self.selected.is_some() {
            self.filter.forget_editor();
            self.thread(ui, area)
        } else {
            self.list(ui, area, can_open, badge)
        }
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        can_open: bool,
        badge: &ChatBadgeStatus,
    ) -> Option<Action> {
        let left = area.left() + 22.;
        let right = area.right() - 32.;
        let y = area.top() + 56.;
        text(ui, left, y, "Chat", 22., true, INK);
        let locked = matches!(self.phase, Phase::Locked);
        let helper = if locked {
            "Private messages"
        } else if can_open {
            "Opening a chat may mark it as read on X."
        } else {
            "Previews only"
        };
        text(
            ui,
            left,
            y + 28.,
            elide(ui, helper, 14., false, area.width() - 38.),
            14.,
            false,
            GREY,
        );
        if locked {
            let top = y + 54.;
            line(ui, area.left(), top, area.width());
            return protected_inbox(
                ui,
                Rect::from_min_max(pos2(area.left(), top), area.max),
                badge,
            );
        }
        let loading = matches!(self.phase, Phase::Requested | Phase::Reading(_));
        if loading {
            spinner(ui, pos2(right, y));
        } else if self.can_leave() && icon_button(ui, pos2(right, y), I::RefreshCw, "Refresh chats")
        {
            return Some(if self.selected.is_none() {
                Action::Refresh
            } else {
                Action::RefreshList
            });
        }
        if self.can_leave() {
            let x = right - if self.rows.is_empty() { 42. } else { 84. };
            let access = if x - left >= 170. {
                pill(ui, rect(x - 102., y - 17., 118., 34.), "Chat access", false)
            } else {
                icon_button(ui, pos2(x, y), I::Settings, "Chat access")
            };
            if access {
                return Some(Action::Access);
            }
        }
        let mut top = y + 54.;
        if !self.rows.is_empty() {
            let (icon, hint) = if self.hide_previews {
                (I::Eye, "Show previews")
            } else {
                (I::EyeOff, "Hide previews")
            };
            if icon_button(ui, pos2(right - 42., y), icon, hint) {
                self.hide_previews = !self.hide_previews;
                self.expanded = None;
            }
            self.filter
                .show(ui, rect(area.left(), top - 6., area.width(), 56.));
            top += 54.;
        }
        line(ui, area.left(), top, area.width());
        let content = Rect::from_min_max(pos2(area.left() + 1., top + 1.), area.max - vec2(1., 0.));
        let mut pane = child(ui, content, "chat-list");
        if self.rows.is_empty() {
            let (title, detail) = match &self.phase {
                Phase::Failed(detail) => ("Chat unavailable", detail.as_str()),
                Phase::Requested | Phase::Reading(_) => {
                    ("Loading chats…", "Checking your X inbox.")
                }
                Phase::List => ("No chats yet", "New conversations will appear here."),
                _ => ("Chat previews", "Refresh to see available conversations."),
            };
            return empty(&mut pane, content, title, detail, !loading);
        }
        if self.filter.active() && !self.rows.iter().any(|row| self.filter.matches(row)) {
            centered(
                &pane,
                content.center() - vec2(0., 28.),
                "No matching chats",
                18.,
                true,
                INK,
            );
            if pill(
                &mut pane,
                Rect::from_center_size(content.center() + vec2(0., 22.), vec2(142., 38.)),
                "Clear filters",
                false,
            ) {
                self.filter.clear();
            }
            return None;
        }
        let mut action = None;
        ScrollArea::vertical()
            .id_salt("chat-rows")
            .auto_shrink([false, false])
            .show(&mut pane, |ui| {
                for (i, row) in self.rows.iter().enumerate() {
                    if !self.filter.matches(row) {
                        continue;
                    }
                    let expanded = self.expanded == Some(i);
                    if conversation(
                        ui,
                        row,
                        self.hide_previews,
                        expanded,
                        can_open,
                        self.selected == Some(i),
                    ) {
                        if can_open {
                            if self.can_leave() && !loading {
                                action = Some(Action::Open(i));
                            }
                        } else {
                            self.expanded = (!expanded).then_some(i);
                        }
                    }
                }
            });
        action
    }

    fn thread(&mut self, ui: &mut Ui, area: Rect) -> Option<Action> {
        let left = area.left() + 22.;
        let right = area.right() - 32.;
        let y = area.top() + 56.;
        let index = self.selected?;
        let access = self.composer.as_ref().is_none_or(Composer::read_only)
            && matches!(self.phase, Phase::Messages(_));
        let searchable = matches!(&self.phase, Phase::Messages(t) if !t.rows.is_empty());
        if searchable
            && icon_button(
                ui,
                pos2(right - if access { 84. } else { 42. }, y),
                I::Search,
                "Find in conversation (⌘F)",
            )
        {
            self.start_find(ui.ctx());
        }
        let selected = self.rows.get(index)?;
        if self.can_leave() && icon_button(ui, pos2(left + 6., y), I::ArrowLeft, "Back to chats") {
            return Some(Action::Back);
        }
        if access && icon_button(ui, pos2(right - 42., y), I::Settings, "Chat access") {
            return Some(Action::Access);
        }
        let reserve = if access { 116. } else { 74. } + if searchable { 42. } else { 0. };
        let title = elide(ui, &selected.name, 21., true, right - left - reserve);
        text(ui, left + 38., y, title, 21., true, INK);
        let subtitle = if let (Some(composer), Some(owner)) = (&self.composer, &self.owner) {
            match composer.mode {
                compose::Mode::ReadOnly | compose::Mode::Stopped(_) => "Read only".to_owned(),
                _ => format!("Direct chat  ·  From @{}", owner.handle.as_str()),
            }
        } else {
            "Recent visible text  ·  Read only".to_owned()
        };
        text(
            ui,
            left + 38.,
            y + 28.,
            elide(ui, &subtitle, 14., false, right - left - 30.),
            14.,
            false,
            GREY,
        );
        let loading = matches!(self.phase, Phase::Requested | Phase::Reading(_));
        if loading || self.composer.as_ref().is_some_and(Composer::reading) {
            spinner(ui, pos2(right, y));
        } else if self.composer.as_ref().is_none_or(|c| {
            matches!(
                c.mode,
                compose::Mode::ReadOnly | compose::Mode::Writing | compose::Mode::Stopped(_)
            )
        }) && icon_button(ui, pos2(right, y), I::RefreshCw, "Refresh conversation")
        {
            return Some(Action::Refresh);
        }
        let top = y + 54.;
        line(ui, area.left(), top, area.width());
        let mut content =
            Rect::from_min_max(pos2(area.left() + 1., top + 1.), area.max - vec2(1., 0.));
        if let (Some(search), Phase::Messages(messages)) = (&mut self.find, &self.phase) {
            let bar = rect(content.left(), content.top(), content.width(), 52.);
            if search.bar(ui, bar, messages) {
                self.find = None;
            } else {
                line(ui, bar.left(), bar.bottom(), bar.width());
                content.min.y = bar.bottom() + 1.;
            }
        }
        if let Some(composer) = self.composer.as_mut().filter(|c| !c.read_only()) {
            let footer = rect(
                content.left(),
                content.bottom() - composer.height(),
                content.width(),
                composer.height(),
            );
            content.max.y = footer.top();
            if let Some(action) = composer.footer(ui, footer, &selected.name) {
                return Some(action);
            }
        }
        let mut pane = child(ui, content, "chat-thread");
        let (title, detail) = match &self.phase {
            Phase::Messages(messages) if messages.rows.is_empty() => {
                ("No messages yet", "This conversation has no messages.")
            }
            Phase::Messages(messages) => {
                let (hit, jump) = self
                    .find
                    .as_mut()
                    .map(find::Find::selection)
                    .unwrap_or_default();
                ScrollArea::vertical()
                    .id_salt(("chat-messages", self.selected))
                    .stick_to_bottom(hit.is_none())
                    .auto_shrink([false, false])
                    .show(&mut pane, |ui| {
                        ui.add_space(16.);
                        let mut previous = None;
                        for (index, row) in messages.rows.iter().enumerate() {
                            let active = hit == Some(index);
                            bubble(ui, row, previous, active, active && jump);
                            previous = Some(row);
                        }
                        ui.add_space(16.);
                    });
                return None;
            }
            Phase::Failed(detail) => ("Chat unavailable", detail.as_str()),
            _ => (
                "Loading conversation…",
                "Checking this chat and your X account.",
            ),
        };
        empty(&mut pane, content, title, detail, !loading)
    }
}

fn badge_label(badge: &ChatBadgeStatus) -> String {
    use ChatBadgeStatus::*;
    match badge {
        Disabled => "Chat monitoring is off".into(),
        Hidden => "Unread counts are hidden".into(),
        Waiting => "Waiting for the Chat badge on Home".into(),
        Clear => "No unread chats shown on Home".into(),
        Unread(n) if n == "•" => "Home shows unread chats".into(),
        Unread(n) if n == "1" => "1 unread chat on Home".into(),
        Unread(n) => format!("{n} unread chats on Home"),
    }
}

fn protected_inbox(ui: &mut Ui, area: Rect, badge: &ChatBadgeStatus) -> Option<Action> {
    let mid = area.center().x;
    let width = (area.width() - 48.).clamp(160., 372.);
    let left = mid - width / 2.;
    let y = area.top() + ((area.height() - 308.) * 0.35).clamp(24., 138.);
    glyph(ui, pos2(left + 17., y + 17.), I::LockKeyhole, 34., INK);
    text(ui, left, y + 68., "Chat is locked", 27., true, INK);
    let detail = ui.painter().layout(
        "X requires a passcode to open this inbox. Zitter keeps protected messages locked and never asks for your passcode.".into(),
        font(16., false), tone(ui, GREY), width,
    );
    let status_y = y + 111. + detail.size().y;
    ui.painter()
        .galley(pos2(left, y + 92.), detail, tone(ui, GREY));
    let status = layout_text(
        ui,
        epaint::text::LayoutJob::simple(
            badge_label(badge),
            font(14.5, true),
            tone(ui, INK),
            width - 58.,
        ),
    );
    let row = rect(left, status_y, width, status.size().y + 24.);
    box_fill(ui, row, 14, SIDE);
    border(ui, row, 14, LINE);
    glyph(
        ui,
        pos2(left + 23., row.center().y),
        if matches!(badge, ChatBadgeStatus::Disabled) {
            I::BellOff
        } else {
            I::Bell
        },
        17.,
        GREY,
    );
    ui.painter()
        .galley(pos2(left + 43., row.top() + 12.), status, tone(ui, INK));
    let bottom = row.bottom();
    if pill(ui, rect(left, bottom + 24., 132., 40.), "Check again", true) {
        return Some(Action::Refresh);
    }
    let alerts = if width >= 296. {
        rect(left + 144., bottom + 24., 148., 40.)
    } else {
        rect(left, bottom + 74., 148., 40.)
    };
    pill(ui, alerts, "Manage alerts", false).then_some(Action::Alerts)
}

fn child(ui: &mut Ui, content: Rect, id: &'static str) -> Ui {
    let mut pane = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(content)
            .layout(Layout::top_down(Align::Min)),
    );
    pane.set_clip_rect(content.intersect(ui.clip_rect()));
    pane.spacing_mut().item_spacing.y = 0.;
    pane
}

fn spinner(ui: &mut Ui, p: Pos2) {
    Spinner::new().paint_at(ui, Rect::from_center_size(p, Vec2::splat(20.)));
}

fn empty(ui: &mut Ui, content: Rect, title: &str, detail: &str, refresh: bool) -> Option<Action> {
    let center = content.center().x;
    let y = content.top() + (content.height() * 0.23).min(110.);
    glyph(ui, pos2(center, y), I::MessageCircle, 36., INK);
    centered(ui, pos2(center, y + 45.), title, 21., true, INK);
    let width = (content.width() - 42.).min(380.);
    let label = ui
        .painter()
        .layout(detail.into(), font(15., false), tone(ui, GREY), width);
    let h = label.size().y;
    ui.painter().galley(
        pos2(center - label.size().x * 0.5, y + 70.),
        label,
        tone(ui, GREY),
    );
    (refresh
        && pill(
            ui,
            rect(center - 62., y + 92. + h, 124., 38.),
            "Refresh",
            false,
        ))
    .then_some(Action::Refresh)
}

fn conversation(
    ui: &mut Ui,
    row: &Conversation,
    hide: bool,
    expanded: bool,
    can_open: bool,
    selected: bool,
) -> bool {
    let w = ui.available_width();
    let width = w - 130.;
    let preview = if hide || row.preview.is_empty() {
        None
    } else {
        Some(timeline::wrapped(
            ui,
            &row.preview,
            14.5,
            20.,
            width,
            20,
            GREY,
        ))
    };
    let can_expand = preview.as_ref().is_some_and(|body| body.size().y > 42.);
    let preview = if can_expand && !expanded {
        Some(timeline::wrapped(
            ui,
            &row.preview,
            14.5,
            20.,
            width,
            2,
            GREY,
        ))
    } else {
        preview
    };
    let height = 74. + preview.as_ref().map_or(0., |body| body.size().y - 10.);
    let sense = if can_open || can_expand {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (r, response) = ui.allocate_exact_size(vec2(w, height), sense);
    if !ui.is_rect_visible(r) {
        return false;
    }
    if selected {
        box_fill(ui, r, 0, LIGHT);
        box_fill(ui, rect(r.right() - 3., r.top(), 3., r.height()), 0, INK);
    } else if (can_expand || can_open) && (response.hovered() || response.has_focus()) {
        box_fill(ui, r, 0, SIDE);
    }
    let x = r.left() + 80.;
    let y = r.top() + if preview.is_some() { 27. } else { 37. };
    let avatar = pos2(r.left() + 42., r.top() + 37.);
    ui.painter().circle_filled(avatar, 22., tone(ui, LIGHT));
    centered(
        ui,
        avatar,
        row.name.chars().find(|c| !c.is_whitespace()).unwrap_or('?'),
        20.,
        true,
        INK,
    );
    if row.unread {
        ui.painter()
            .circle_filled(pos2(r.left() + 9., avatar.y), 3., tone(ui, INK));
    }
    let title = elide(ui, &row.name, 16., true, width - 68.);
    text(ui, x, y, title, 16., true, INK);
    if let Some(time) = row.time {
        let age = match (Utc::now() - time).num_seconds() {
            ..60 => "now".into(),
            s @ 60..3600 => format!("{}m", s / 60),
            s @ 3600..86400 => format!("{}h", s / 3600),
            _ => time.format("%b %-d").to_string(),
        };
        ui.painter().text(
            pos2(
                r.right()
                    - if can_open && preview.is_none() {
                        42.
                    } else {
                        22.
                    },
                y,
            ),
            Align2::RIGHT_CENTER,
            age,
            font(13., false),
            tone(ui, GREY),
        );
    }
    let cy = if preview.is_some() { y + 26. } else { y };
    if let Some(body) = preview {
        ui.painter().galley(pos2(x, y + 14.), body, tone(ui, GREY));
    }
    line(ui, r.left(), r.bottom(), w);
    if can_open || can_expand {
        let icon = if can_open {
            I::ChevronRight
        } else if expanded {
            I::ChevronUp
        } else {
            I::ChevronDown
        };
        glyph(ui, pos2(r.right() - 22., cy), icon, 16., GREY);
        return response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(if can_open {
                "Open conversation"
            } else if expanded {
                "Collapse preview"
            } else {
                "Expand preview"
            })
            .clicked();
    }
    false
}
