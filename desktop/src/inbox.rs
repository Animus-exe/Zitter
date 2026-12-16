//! A native, in-memory list. Nothing here opens URLs, observes credentials
//! or retains cards in the account library.
use crate::{
    activity::OWNER_CHANGED, media::Media, notifications::MutedActivity, style::*,
    timeline::wrapped,
};
use chrono::{Local, Utc};
use eframe::egui::*;
use zeroize::Zeroizing;
use zitter_api::inbox::{Kind, Notification, Snapshot};

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Back,
    Refresh,
    Earlier,
    Settings,
    Open(String),
    Mute(String),
}

#[derive(Default)]
enum State {
    #[default]
    Loading,
    Loaded(Snapshot, Refresh),
    Failed(String),
    OwnerChanged,
}

enum Refresh {
    Ready,
    Checking,
    Failed,
}

#[derive(Clone, Copy, Default, Hash, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Mentions,
    Reactions,
    Follows,
}

impl Filter {
    fn accepts(self, kind: Kind) -> bool {
        match self {
            Self::All => true,
            Self::Follows => kind == Kind::Follow,
            Self::Mentions => matches!(kind, Kind::Mention | Kind::Reply),
            Self::Reactions => matches!(kind, Kind::Like | Kind::Repost),
        }
    }
}

// The scroll cursor is held only while the verified page is available.
// Reaching the cap never schedules a second visit to X.
const MAX_ROWS: usize = 256;

pub(super) use crate::column::Progress as Earlier;

impl crate::column::Column for Inbox {
    fn accepts(&self, path: &str) -> bool {
        path == "/notifications"
    }

    fn request(&self, owner: &zitter_api::Author, moved: bool) -> Result<String, String> {
        let build = if moved {
            zitter_api::inbox::probe_owner
        } else {
            zitter_api::inbox::advance_owner
        };
        Ok(build(&owner.handle, &owner.id))
    }

    fn merge(&mut self, owner: &zitter_api::Author, raw: &str) -> Result<Option<Earlier>, String> {
        let Some(page) = zitter_api::inbox::parse_snapshot(raw, &owner.handle)? else {
            return Ok(None);
        };
        if !self.append(page) {
            return Ok(None);
        }
        Ok(Some(if self.earlier == Earlier::Limit {
            Earlier::Limit
        } else {
            Earlier::Ready
        }))
    }
}

fn same_event(a: &Notification, b: &Notification) -> bool {
    if a.kind != b.kind {
        return false;
    }
    if matches!(a.kind, Kind::Post | Kind::Mention | Kind::Reply)
        && let (Some(a), Some(b)) = (&a.target, &b.target)
        && a.contains("/status/")
        && b.contains("/status/")
    {
        return a.eq_ignore_ascii_case(b);
    }
    // An overlapping row can gain a timestamp or an author link as it
    // scrolls into view. Never collapse different actors or post targets.
    let compatible = |a: &Option<String>, b: &Option<String>| {
        a.as_ref()
            .zip(b.as_ref())
            .is_none_or(|(x, y)| x.eq_ignore_ascii_case(y))
    };
    compatible(&a.target, &b.target)
        && compatible(&a.actor, &b.actor)
        && a.time.zip(b.time).is_none_or(|(x, y)| x == y)
        && a.title == b.title
        && a.body == b.body
}

fn newer_page(loaded: &[Notification], sample: &[Notification]) -> bool {
    // A reaction's time may be the date of the referenced post. Only use
    // the author's own timestamped post as ordering evidence. A disjoint
    // viewport with incomplete timing is still possible on a virtual list.
    let dated_post = |row: &Notification| {
        if !matches!(row.kind, Kind::Reply | Kind::Mention | Kind::Post) {
            return None;
        }
        let (author, _) = row
            .target
            .as_deref()?
            .strip_prefix('/')?
            .split_once("/status/")?;
        if !author.eq_ignore_ascii_case(row.actor.as_deref()?) {
            return None;
        }
        row.time
    };
    let Some(newest) = loaded.iter().filter_map(dated_post).max() else {
        return false;
    };
    !sample.is_empty()
        && sample
            .iter()
            .all(|row| dated_post(row).is_some_and(|date| date > newest))
}

#[derive(Default)]
struct Search {
    text: Zeroizing<String>,
    focus: bool,
    editor: Option<(Context, Id)>,
}

impl Drop for Search {
    fn drop(&mut self) {
        if let Some((ctx, id)) = self.editor.take() {
            ctx.memory_mut(|m| m.surrender_focus(id));
            if let Some(mut state) = text_edit::TextEditState::load(&ctx, id) {
                state.clear_undoer();
            }
            ctx.data_mut(|data| data.remove::<text_edit::TextEditState>(id));
        }
    }
}

impl Search {
    fn show(&mut self, ui: &mut Ui, r: Rect) -> bool {
        let id = ui.make_persistent_id("notification-search");
        self.editor = Some((ui.ctx().clone(), id));
        box_fill(ui, r, 20, SIDE);
        glyph(ui, r.left_center() + vec2(19., 0.), I::Search, 17., GREY);
        let mut field = ui.new_child(UiBuilder::new().max_rect(r));
        field.set_clip_rect(r.intersect(ui.clip_rect()));
        let edit = field.add(
            TextEdit::singleline(&mut *self.text)
                .id(id)
                .char_limit(120)
                .frame(false)
                .min_size(r.size())
                .margin(Margin {
                    left: 36,
                    right: 12,
                    top: 0,
                    bottom: 0,
                })
                .vertical_align(Align::Center)
                .desired_width(f32::INFINITY)
                .font(font(15., false))
                .layouter(&mut edit_layout(15.))
                .hint_text(
                    RichText::new(if r.width() >= 260. {
                        "Search loaded notifications"
                    } else {
                        "Search"
                    })
                    .color(tone(ui, GREY)),
                ),
        );
        if std::mem::take(&mut self.focus) {
            edit.request_focus();
        }
        border(ui, r, 20, if edit.has_focus() { INK } else { STROKE });
        edit.changed()
    }
}

fn matches_query(row: &Notification, query: &str) -> bool {
    query.is_empty()
        || row.actor.as_deref().is_some_and(|name| {
            name.to_ascii_lowercase()
                .contains(query.strip_prefix('@').unwrap_or(query))
        })
        || row.title.to_lowercase().contains(query)
        || row.body.to_lowercase().contains(query)
}

#[derive(Default)]
pub struct Inbox {
    state: State,
    filter: Filter,
    expanded: Option<usize>,
    selected: Option<usize>,
    reveal: bool,
    activate: Option<usize>,
    fresh: bool,
    search: Option<Search>,
    scroll: f32,
    pub(super) earlier: Earlier,
}

impl Inbox {
    pub(super) fn recent_people(
        &self,
        limit: usize,
        muted: &MutedActivity,
    ) -> Vec<(&str, &Notification)> {
        let State::Loaded(page, _) = &self.state else {
            return Vec::new();
        };
        let mut people: Vec<(&str, &Notification)> = Vec::new();
        for row in &page.rows {
            if people.len() == limit {
                break;
            }
            if let Some(name) = row.actor.as_deref()
                && !name.eq_ignore_ascii_case(&page.handle)
                && !muted.hides(row)
                && !people
                    .iter()
                    .any(|(known, _)| name.eq_ignore_ascii_case(known))
            {
                people.push((name, row));
            }
        }
        people
    }

    pub(super) fn can_mute(&self, name: &str, owner: &str) -> bool {
        matches!(&self.state, State::Loaded(page,_) if page.handle.eq_ignore_ascii_case(owner)
            && !name.eq_ignore_ascii_case(owner)
            && page.rows.iter().any(|row| row.actor.as_deref() == Some(name)))
    }

    pub(super) fn clear_selection(&mut self) {
        self.expanded = None;
        self.selected = None;
        self.reveal = false;
        self.activate = None;
    }

    pub(super) fn new_activity(&mut self) {
        if !matches!(self.state, State::OwnerChanged) {
            self.fresh = true;
        }
    }

    pub(super) fn search(&mut self) {
        self.search.get_or_insert_with(Search::default).focus = true;
    }

    pub(super) fn close_search(&mut self) -> bool {
        if self.search.take().is_some() {
            self.reset_scroll();
            true
        } else {
            false
        }
    }

    fn reset_scroll(&mut self) {
        self.clear_selection();
        self.scroll = 0.;
    }

    pub(super) fn has_rows(&self) -> bool {
        matches!(&self.state, State::Loaded(page, _) if !page.rows.is_empty())
    }

    fn query(&self) -> Zeroizing<String> {
        Zeroizing::new(
            self.search
                .as_ref()
                .map_or_else(String::new, |s| s.text.trim().to_lowercase()),
        )
    }

    pub(super) fn shortcut(&mut self, ctx: &Context, muted: &MutedActivity) -> bool {
        if ctx.wants_keyboard_input()
            || self.search.as_ref().is_some_and(|s| s.focus)
            || !ctx.input(|i| i.modifiers.is_none())
        {
            return false;
        }
        let Some(key) = ctx.input_mut(|i| {
            [Key::J, Key::K, Key::Enter]
                .into_iter()
                .find(|&key| i.consume_key(Modifiers::NONE, key))
        }) else {
            return false;
        };
        let State::Loaded(page, _) = &self.state else {
            return true;
        };
        if key == Key::Enter {
            // Resolve against the current filtered rows in show(). Fresh
            // snapshots and changes to the filter invalidate this selection.
            self.activate = self.selected;
        } else {
            let query = self.query();
            let mut matches = page
                .rows
                .iter()
                .enumerate()
                .filter(|(_, row)| {
                    self.filter.accepts(row.kind) && !muted.hides(row) && matches_query(row, &query)
                })
                .map(|(index, _)| index);
            let next = if key == Key::J {
                matches.find(|&index| self.selected.is_none_or(|i| index > i))
            } else {
                matches.rfind(|&index| self.selected.is_none_or(|i| index < i))
            };
            self.selected = next.or(self.selected);
            self.reveal = self.selected.is_some();
        }
        ctx.request_repaint();
        true
    }

    pub(super) fn append(&mut self, incoming: Snapshot) -> bool {
        let State::Loaded(page, Refresh::Ready) = &mut self.state else {
            return false;
        };
        if !page.handle.eq_ignore_ascii_case(&incoming.handle) {
            self.forget();
            return false;
        }
        let before = page.rows.len();
        // A refresh at the top of a virtual list can prepend new activity
        // during a scroll. For overlapping samples, the last match must
        // be the tail of the current list. A conflicting page is resampled
        // at the same position without another scroll or a new visit.
        let mut rows = incoming.rows;
        let last_match = rows.iter().enumerate().rev().find_map(|(index, row)| {
            page.rows
                .iter()
                .rposition(|old| same_event(old, row))
                .map(|known| (index, known))
        });
        let start = match last_match {
            Some((index, known)) if known + 1 == before => index + 1,
            Some(_) => return false,
            None if newer_page(&page.rows, &rows) => return false,
            None => 0,
        };
        for row in &mut rows[..start] {
            let Some(old) = page.rows.iter_mut().find(|old| same_event(old, row)) else {
                continue;
            };
            if old.target.is_none() {
                old.target = row.target.take();
            }
            if old.actor.is_none() {
                old.actor = row.actor.take();
                old.avatar = row.avatar.take();
            } else if old.avatar.is_none()
                && old
                    .actor
                    .as_ref()
                    .zip(row.actor.as_ref())
                    .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
            {
                old.avatar = row.avatar.take();
            }
            old.unread = row.unread.or(old.unread);
            old.time = old.time.or(row.time);
        }
        for row in rows.into_iter().skip(start) {
            if page.rows.len() == MAX_ROWS {
                break;
            }
            if !page.rows.iter().any(|old| same_event(old, &row)) {
                page.rows.push(row);
            }
        }
        if page.rows.len() == MAX_ROWS {
            self.earlier = Earlier::Limit;
        }
        page.rows.len() > before
    }

    pub fn loading(&mut self) {
        // Keep the last verified viewport and its local search in place.
        // Its old pagination cursor is gone as soon as a refresh starts.
        self.fresh = false;
        self.earlier = Earlier::Expired;
        match &mut self.state {
            State::Loaded(_, refresh) => *refresh = Refresh::Checking,
            State::OwnerChanged => (),
            _ => self.state = State::Loading,
        }
    }

    pub fn loaded(&mut self, snapshot: Snapshot) {
        if matches!(&self.state, State::Loaded(page, _) if !page.handle.eq_ignore_ascii_case(&snapshot.handle))
            || matches!(self.state, State::OwnerChanged)
        {
            self.forget();
            return;
        }
        self.reset_scroll();
        self.earlier = Earlier::Ready;
        self.state = State::Loaded(snapshot, Refresh::Ready);
    }

    fn forget(&mut self) {
        *self = Self {
            state: State::OwnerChanged,
            earlier: Earlier::Expired,
            ..Self::default()
        };
    }

    pub fn failed(&mut self, error: String) {
        if error == OWNER_CHANGED || matches!(self.state, State::OwnerChanged) {
            self.forget();
        } else if let State::Loaded(_, refresh) = &mut self.state {
            *refresh = Refresh::Failed;
            self.earlier = Earlier::Expired;
        } else {
            self.state = State::Failed(error);
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        media: &mut Media,
        muted: &MutedActivity,
    ) -> Option<Action> {
        let activate = self.activate.take();
        let reveal = std::mem::take(&mut self.reveal);
        let y = area.top() + if cfg!(target_os = "macos") { 56. } else { 40. };
        let x = area.left();
        let settings = pos2(area.right() - 32., y);
        if icon_button(ui, settings, I::Settings, "Desktop notifications") {
            return Some(Action::Settings);
        }
        let refresh = settings - vec2(42., 0.);
        let find = refresh - vec2(42., 0.);
        // Keep activity in the header. A badge can arrive mid-click or while
        // reading earlier rows and must never move a notification or its hit area.
        let mut field_right = find.x - 24.;
        if let State::Loaded(_, status) = &self.state
            && (!matches!(status, Refresh::Ready) || self.fresh)
        {
            let width = match status {
                Refresh::Failed | Refresh::Checking if area.width() >= 620. => 235.,
                _ if area.width() < 465. => 108.,
                _ => 148.,
            };
            let slot = rect(field_right - width, y - 17., width, 34.);
            if header_update(ui, slot, status) {
                return Some(Action::Refresh);
            }
            field_right = slot.left() - 10.;
        }
        if let Some(search) = &mut self.search {
            let field = rect(x + 17., y - 20., field_right - x - 17., 40.);
            if search.show(ui, field) {
                self.reset_scroll();
            }
            if icon_button(ui, find, I::X, "Close notification search") {
                self.close_search();
            }
        } else {
            if icon_button(ui, pos2(x + 25., y), I::ArrowLeft, "Back") {
                return Some(Action::Back);
            }
            // Reserve room for the compact new-activity button even when
            // it appears between pointer down and pointer up.
            let size = if area.width() < 490. { 16. } else { 21. };
            text(ui, x + 47., y, "Notifications", size, true, INK);
            if self.has_rows()
                && icon_button(ui, find, I::Search, "Search loaded notifications (⌘F)")
            {
                self.search();
                ui.ctx().request_repaint();
            }
        }
        if matches!(
            self.state,
            State::Loading | State::Loaded(_, Refresh::Checking)
        ) || self.earlier == Earlier::Loading
        {
            Spinner::new().paint_at(ui, Rect::from_center_size(refresh, Vec2::splat(20.)));
        } else if !matches!(self.state, State::OwnerChanged)
            && icon_button(ui, refresh, I::RefreshCw, "Refresh notifications")
        {
            return Some(Action::Refresh);
        }

        let tabs = [
            (Filter::All, "All"),
            (Filter::Mentions, "Mentions"),
            (Filter::Reactions, "Reactions"),
            (Filter::Follows, "Follows"),
        ];
        let width = area.width() / tabs.len() as f32;
        for (i, (filter, title)) in tabs.into_iter().enumerate() {
            let tab = rect(x + width * i as f32, y + 28., width, 50.);
            let resp = hit(ui, tab);
            resp.widget_info(|| {
                WidgetInfo::selected(
                    WidgetType::SelectableLabel,
                    true,
                    self.filter == filter,
                    title,
                )
            });
            if resp.hovered() || resp.has_focus() {
                box_fill(ui, tab, 0, SIDE);
            }
            if resp.clicked() && filter != self.filter {
                self.filter = filter;
                self.reset_scroll();
            }
            let active = filter == self.filter;
            centered(
                ui,
                tab.center(),
                title,
                15.,
                active,
                if active { INK } else { GREY },
            );
            if active {
                let w = (title.len() as f32 * 8.).max(38.);
                box_fill(
                    ui,
                    rect(tab.center().x - w / 2., tab.bottom() - 4., w, 4.),
                    2,
                    INK,
                );
            }
        }
        let top = y + 78.;
        line(ui, x, top, area.width());
        let content = rect(
            x + 1.,
            top + 1.,
            area.width() - 2.,
            area.bottom() - top - 1.,
        );
        let mut pane = ui.new_child(
            UiBuilder::new()
                .id_salt("notifications")
                .max_rect(content)
                .layout(Layout::top_down(Align::Min)),
        );
        pane.set_clip_rect(content.intersect(ui.clip_rect()));
        pane.spacing_mut().item_spacing.y = 0.;
        let page = match &self.state {
            State::Loading => {
                message(
                    &mut pane,
                    "Checking notifications…",
                    "Looking for recent activity on X.",
                );
                return None;
            }
            State::Failed(detail) => {
                message(&mut pane, "Notifications unavailable", detail);
                return centered_button(&mut pane, "Try again").then_some(Action::Refresh);
            }
            State::OwnerChanged => {
                message(&mut pane, "Check your account", OWNER_CHANGED);
                return None;
            }
            State::Loaded(page, _) if page.rows.is_empty() => {
                message(
                    &mut pane,
                    "No notifications yet",
                    "New activity will appear here.",
                );
                return None;
            }
            State::Loaded(page, _) => page,
        };
        let query = self.query();
        let filter = self.filter;
        let mut visible = page
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                filter.accepts(row.kind) && !muted.hides(row) && matches_query(row, &query)
            })
            .peekable();
        let result = ScrollArea::vertical()
            .id_salt("inbox-rows")
            .vertical_scroll_offset(self.scroll)
            .auto_shrink([false, false])
            .show(&mut pane, |ui| {
                let mut action = None;
                if visible.peek().is_none() && page.rows.iter().all(|row| muted.hides(row)) {
                    message(
                        ui,
                        "Activity hidden",
                        "All loaded notifications came from accounts you muted in Zitter.",
                    );
                    if centered_button(ui, "Manage mutes") {
                        action = Some(Action::Settings);
                    }
                } else if visible.peek().is_none() {
                    message(
                        ui,
                        "No matches yet",
                        "Try another filter or look through earlier notifications.",
                    );
                    if centered_button(ui, "Show all") {
                        self.filter = Filter::All;
                        self.search = None;
                        self.expanded = None;
                        self.selected = None;
                    }
                }
                for (index, row) in visible {
                    let expanded = self.expanded == Some(index);
                    let selected = self.selected == Some(index);
                    let click = card(
                        ui,
                        media,
                        row,
                        expanded,
                        &page.handle,
                        selected,
                        reveal && selected,
                    );
                    if let Some(CardHit::Mute(name)) = click {
                        action = Some(Action::Mute(name));
                    } else if let Some(CardHit::Profile(path)) = click {
                        self.selected = Some(index);
                        action = Some(Action::Open(path));
                    } else if click.is_some() || selected && activate == Some(index) {
                        self.selected = Some(index);
                        if let Some(path) = &row.target {
                            action = Some(Action::Open(path.clone()));
                        } else {
                            self.expanded = (!expanded).then_some(index);
                        }
                    }
                }
                ui.add_space(18.);
                let more = matches!(self.state, State::Loaded(_, Refresh::Ready))
                    .then(|| footer(ui, self.earlier))
                    .flatten();
                ui.add_space(28.);
                action.or(more)
            });
        self.scroll = result.state.offset.y;
        result.inner
    }
}

fn header_update(ui: &mut Ui, slot: Rect, status: &Refresh) -> bool {
    let wide = slot.width() > 220.;
    if matches!(status, Refresh::Checking) {
        centered(
            ui,
            slot.center(),
            if wide {
                "Refreshing notifications…"
            } else {
                "Refreshing…"
            },
            14.,
            false,
            GREY,
        );
        return false;
    }
    let retry = matches!(status, Refresh::Failed);
    let label = if retry { "Try again" } else { "New activity" };
    let button = if retry && wide {
        let button = rect(slot.right() - 94., slot.top(), 94., 34.);
        text(
            ui,
            slot.left(),
            slot.center().y,
            "Couldn’t refresh",
            15.,
            false,
            GREY,
        );
        button
    } else {
        slot
    };
    let response = ui
        .interact(
            button,
            ui.make_persistent_id(("inbox-update", retry)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let active = response.hovered() || response.has_focus();
    box_fill(ui, button, 17, if active { PRESSED } else { INK });
    let center = button.center();
    let arrow = !retry && button.width() >= 140.;
    if arrow {
        glyph(ui, center - vec2(52., 0.), I::ArrowUp, 17., WHITE);
    }
    centered(
        ui,
        center + vec2(if arrow { 10. } else { 0. }, 0.),
        label,
        14.,
        true,
        WHITE,
    );
    response
        .on_hover_text(if retry {
            "Couldn’t refresh notifications. Try again (R)"
        } else {
            "Refresh notifications (R)"
        })
        .clicked()
}

fn footer(ui: &mut Ui, state: Earlier) -> Option<Action> {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.), Sense::hover());
    let button = Rect::from_center_size(r.center(), vec2(222., 38.));
    match state {
        Earlier::Ready | Earlier::Retry | Earlier::Resample => {
            let label = match state {
                Earlier::Retry => "Try loading earlier again",
                Earlier::Resample => "Check this page again",
                _ => "Load earlier notifications",
            };
            return pill(ui, button, label, false).then_some(Action::Earlier);
        }
        Earlier::Expired => {
            return pill(ui, button, "Refresh notifications", false).then_some(Action::Refresh);
        }
        Earlier::Loading => {
            Spinner::new().paint_at(ui, Rect::from_center_size(r.center(), Vec2::splat(20.)))
        }
        Earlier::End => centered(
            ui,
            r.center(),
            "No more activity available",
            14.,
            false,
            GREY,
        ),
        Earlier::Limit => centered(
            ui,
            r.center(),
            "Showing the latest 256 notifications",
            14.,
            false,
            GREY,
        ),
    }
    None
}

fn message(ui: &mut Ui, title: &str, detail: &str) {
    ui.add_space(78.);
    ui.vertical_centered(|ui| {
        ui.set_max_width(360.);
        ui.label(
            RichText::new(title)
                .font(font(23., true))
                .color(tone(ui, INK)),
        );
        ui.add_space(10.);
        ui.label(
            RichText::new(detail)
                .font(font(15., false))
                .color(tone(ui, GREY)),
        );
        ui.add_space(22.);
    });
}

fn centered_button(ui: &mut Ui, label: &str) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.), Sense::hover());
    pill(
        ui,
        Rect::from_center_size(r.center(), vec2(140., 38.)),
        label,
        false,
    )
}

enum CardHit {
    Row,
    Profile(String),
    Mute(String),
}

// Keep the options control tied to the same card as the individual actor
// link. A refresh during a press must never apply it to the next row.
fn actor_menu(ui: &mut Ui, id: Id, pos: Pos2, actor: &str) -> Option<CardHit> {
    let r = Rect::from_center_size(pos, Vec2::splat(32.));
    let options = ui
        .interact(r, id.with("options"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    options.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            true,
            format!("Notification options for @{actor}"),
        )
    });
    if options.hovered() || options.has_focus() {
        box_fill(ui, r, 16, LIGHT);
    }
    glyph(ui, pos, I::Ellipsis, 17., GREY);
    let mut action = None;
    Popup::menu(&options).width(260.).gap(4.).show(|ui| {
        ui.set_width(248.);
        // A profile link is valid even if X did not supply its portrait.
        // The row itself still opens the matched post when available.
        if crate::dialogs::command(ui, I::UserRound, "View profile") {
            action = Some(CardHit::Profile(format!("/{actor}")));
            ui.close();
        }
        if crate::dialogs::command(ui, I::BellOff, "Mute notifications") {
            action = Some(CardHit::Mute(actor.to_owned()));
            ui.close();
        }
        crate::dialogs::note(
            ui,
            format!(
                "Hide notifications and detailed alerts from @{actor} in Zitter on this Mac. \
                 Unread counts may still include them."
            ),
        );
    });
    action
}

fn card(
    ui: &mut Ui,
    media: &mut Media,
    row: &Notification,
    expanded: bool,
    handle: &str,
    selected: bool,
    reveal: bool,
) -> Option<CardHit> {
    let (icon, kind) = match row.kind {
        Kind::Follow => (I::UserRoundPlus, "Follow"),
        Kind::Like => (I::Heart, "Like"),
        Kind::Repost => (I::Repeat2, "Repost"),
        Kind::Mention => (I::AtSign, "Mention"),
        Kind::Reply => (I::Reply, "Reply"),
        Kind::Post => (I::MessageCircle, "Post"),
        Kind::Other => (I::Bell, "Notification"),
    };
    let w = ui.available_width();
    let age = row
        .time
        .map(|time| match (Utc::now() - time).num_seconds() {
            ..60 => "now".into(),
            s @ 60..3600 => format!("{}m", s / 60),
            s @ 3600..86400 => format!("{}h", s / 3600),
            _ => time.format("%b %-d").to_string(),
        });
    let inset = 74.;
    let width = w - inset - 40.;
    let title = if row.title.is_empty() {
        "Activity"
    } else {
        &row.title
    };
    let title_width = if age.is_some() { width - 60. } else { width };
    let summary = wrapped(
        ui,
        title,
        15.5,
        21.,
        title_width,
        if expanded { usize::MAX } else { 3 },
        BODY,
    );
    let body = (!row.body.is_empty()).then(|| {
        wrapped(
            ui,
            &row.body,
            15.,
            21.,
            width,
            if expanded { usize::MAX } else { 4 },
            GREY,
        )
    });
    let details = expanded.then(|| {
        // The signed-in handle is the recipient. Only a verified actor
        // belongs in the byline, and grouped activity may have none.
        let mut label = kind.to_owned();
        if let Some(actor) = row.actor.as_deref() {
            label.push_str(" · @");
            label.push_str(actor);
        }
        if let Some(time) = row.time {
            label.push_str(
                &time
                    .with_timezone(&Local)
                    .format(" · %-d %b %Y, %-I:%M %p")
                    .to_string(),
            );
        }
        wrapped(ui, &label, 13., 18., width, 2, GREY)
    });
    let h = summary.size().y
        + body.as_ref().map_or(0., |g| g.size().y + 6.)
        + details.as_ref().map_or(0., |g| g.size().y + 12.);
    let (r, slot) = ui.allocate_exact_size(vec2(w, (h + 36.).max(72.)), Sense::hover());
    if reveal {
        ui.scroll_to_rect(r, None);
    }
    if !ui.is_rect_visible(r) {
        return None;
    }
    // A completed refresh can replace the row under a held pointer. Keep
    // its release from activating a different post at the same position.
    let id = slot.id.with((
        handle,
        &row.target,
        &row.actor,
        &row.title,
        &row.body,
        row.time,
    ));
    let response = ui.interact(r, id, Sense::click());
    let unread = row.unread == Some(true);
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::Button,
            true,
            selected,
            if unread {
                format!("Unread · {title}")
            } else {
                title.to_owned()
            },
        )
    });
    if selected || response.has_focus() {
        box_fill(ui, r, 0, LIGHT);
        box_fill(ui, rect(r.left(), r.top(), 3., r.height()), 1, INK);
    } else if response.hovered() || unread {
        box_fill(ui, r, 0, SIDE);
    }
    let y = r.center().y - h / 2.;
    let x = r.left() + inset;
    let portrait = rect(r.left() + 20., r.top() + 16., 40., 40.);
    let mut portrait_hit = None;
    if unread {
        ui.painter().circle_filled(
            pos2(r.left() + 11., portrait.center().y),
            3.5,
            tone(ui, INK),
        );
    }
    if ui.is_rect_visible(portrait) {
        if let Some(actor) = row.actor.as_deref()
            && let Some(texture) = row
                .avatar
                .as_deref()
                .and_then(|key| media.get(ui.ctx(), key))
        {
            image_at(ui, &texture, portrait, 20, true);
            let badge = portrait.right_bottom() - vec2(3., 3.);
            ui.painter().circle_filled(badge, 11., tone(ui, WHITE));
            ui.painter().circle_filled(badge, 9., tone(ui, INK));
            glyph(ui, badge, icon, 12., WHITE);
            // Use only the profile link paired with the rendered portrait.
            // Neither the post's author nor a name in the summary identifies it.
            let profile = ui.interact(portrait, id.with("profile"), Sense::click());
            let inside = |pos: Pos2| portrait.center().distance(pos) <= 20.;
            let label = format!("View @{actor}");
            profile.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
            if profile.has_focus() || profile.hover_pos().is_some_and(inside) {
                ui.painter()
                    .circle_stroke(portrait.center(), 20., Stroke::new(1., tone(ui, INK)));
            }
            if profile.clicked() {
                portrait_hit = Some(if profile.interact_pointer_pos().is_none_or(inside) {
                    CardHit::Profile(format!("/{actor}"))
                } else {
                    CardHit::Row
                });
            }
            if profile.hover_pos().is_some_and(inside) {
                profile
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(label);
            }
        } else {
            glyph(ui, portrait.center(), icon, 23., INK);
        }
    }
    if let Some(age) = age {
        ui.painter().text(
            pos2(r.right() - 39., y + 10.),
            Align2::RIGHT_CENTER,
            age,
            font(13., false),
            tone(ui, GREY),
        );
    }
    let body_top = y + summary.size().y + 6.;
    ui.painter().galley(pos2(x, y), summary, tone(ui, BODY));
    if let Some(body) = body {
        ui.painter().galley(pos2(x, body_top), body, tone(ui, GREY));
    }
    if let Some(details) = details {
        ui.painter()
            .galley(pos2(x, y + h - details.size().y), details, tone(ui, GREY));
    }
    let end = pos2(r.right() - 20., y + 11.);
    if let Some(actor) = row
        .actor
        .as_deref()
        .filter(|name| !name.eq_ignore_ascii_case(handle))
    {
        if let Some(action) = actor_menu(ui, id, end, actor) {
            return Some(action);
        }
    } else {
        glyph(
            ui,
            end,
            if row.target.is_some() {
                I::ChevronRight
            } else if expanded {
                I::ChevronUp
            } else {
                I::ChevronDown
            },
            15.,
            DIM,
        );
    }
    line(ui, r.left(), r.bottom(), w);
    let hint = match &row.target {
        Some(path) if path.contains("/status/") => "View post".to_owned(),
        Some(path) => format!("View @{}", path.trim_start_matches('/')),
        None if expanded => "Hide details".to_owned(),
        None => "Show details".to_owned(),
    };
    let clicked = response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(hint)
        .clicked();
    portrait_hit.or_else(|| clicked.then_some(CardHit::Row))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zitter_api::inbox::parse_snapshot;

    fn frame(
        ctx: &Context,
        inbox: &mut Inbox,
        area: Rect,
        media: &mut Media,
        events: Vec<Event>,
    ) -> (FullOutput, Option<Action>) {
        frame_with_mutes(ctx, inbox, area, media, events, &MutedActivity::default())
    }

    fn frame_with_mutes(
        ctx: &Context,
        inbox: &mut Inbox,
        area: Rect,
        media: &mut Media,
        events: Vec<Event>,
        muted: &MutedActivity,
    ) -> (FullOutput, Option<Action>) {
        let mut action = None;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_max(Pos2::ZERO, area.max + vec2(40., 0.))),
            events,
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            inbox.shortcut(ctx, muted);
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                action = inbox.show(ui, area, media, muted).or(action.take());
            });
        });
        (output, action)
    }

    fn position(output: &FullOutput, label: &str) -> Option<Pos2> {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() / 2.)
            }
            _ => None,
        })
    }

    fn key(k: Key) -> Vec<Event> {
        [true, false]
            .map(|pressed| Event::Key {
                key: k,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .into()
    }

    fn click(ctx: &Context, inbox: &mut Inbox, pos: Pos2) -> Option<Action> {
        click_at(ctx, inbox, rect(0., 0., 560., 700.), pos)
    }

    fn click_at(ctx: &Context, inbox: &mut Inbox, area: Rect, pos: Pos2) -> Option<Action> {
        click_with_media(ctx, inbox, area, pos, &mut Media::default())
    }

    fn click_with_media(
        ctx: &Context,
        inbox: &mut Inbox,
        area: Rect,
        pos: Pos2,
        media: &mut Media,
    ) -> Option<Action> {
        let mut action = None;
        for event in [None, Some(true), Some(false)] {
            let mut events = vec![Event::PointerMoved(pos)];
            if let Some(pressed) = event {
                events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
            action = frame(ctx, inbox, area, media, events).1.or(action);
        }
        action
    }

    const WINDOWS: [(f32, f32, bool); 2] = [(414., 480., true), (666., 805., false)];

    #[test]
    fn mute_menu_selects_actor_without_opening_the_underlying_post() {
        for (w, h, dark) in WINDOWS {
            let ctx = Context::default();
            configure(&ctx);
            theme(&ctx, dark);
            let area = rect(76., 0., w, h);
            let mut inbox = Inbox::default();
            let mut media = Media::default();
            inbox.loaded(posts(1..=2));
            let more = pos2(area.right() - 21., 164.);
            assert_eq!(click_at(&ctx, &mut inbox, area, more), None);
            frame(&ctx, &mut inbox, area, &mut media, vec![]);
            let (output, _) = frame(&ctx, &mut inbox, area, &mut media, vec![]);
            let mute = position(&output, "Mute notifications").unwrap();
            assert!(area.contains(mute));
            assert_eq!(
                click_at(&ctx, &mut inbox, area, mute),
                Some(Action::Mute("Writer1".into()))
            );
            assert!(inbox.selected.is_none());
        }
    }

    #[test]
    fn reaction_actor_can_open_their_profile_without_a_portrait_or_changing_the_row_target() {
        for (w, h, dark) in WINDOWS {
            let ctx = Context::default();
            configure(&ctx);
            theme(&ctx, dark);
            let area = rect(76., 0., w, h);
            let mut inbox = Inbox::default();
            let mut media = Media::default();
            let page = r#"{"path":"/notifications","handle":"reader","empty":false,"rows":[
                {"post":false,"reply":false,"title":"Ada liked your post","body":"An article",
                "actor":"ada","target":"/reader/status/85"}]}"#;
            inbox.loaded(parse_snapshot(page, "reader").unwrap().unwrap());
            assert_eq!(
                click_at(&ctx, &mut inbox, area, pos2(area.right() - 21., 164.)),
                None
            );
            frame(&ctx, &mut inbox, area, &mut media, vec![]);
            let (out, _) = frame(&ctx, &mut inbox, area, &mut media, vec![]);
            let profile = position(&out, "View profile").unwrap();
            assert!(area.contains(profile));
            assert_eq!(
                click_at(&ctx, &mut inbox, area, profile),
                Some(Action::Open("/ada".into()))
            );
            assert_eq!(inbox.selected, Some(0));
            assert_eq!(
                frame(&ctx, &mut inbox, area, &mut media, key(Key::Enter)).1,
                Some(Action::Open("/reader/status/85".into()))
            );
        }
    }

    #[test]
    fn expanded_events_never_attribute_group_activity_to_the_recipient() {
        let ctx = Context::default();
        configure(&ctx);
        let area = rect(0., 0., 560., 700.);
        let mut media = Media::default();
        for (actor, description) in [(None, "Like"), (Some("ada"), "Like · @ada")] {
            let mut inbox = Inbox::default();
            let mut page = posts([8]);
            let row = &mut page.rows[0];
            row.kind = Kind::Like;
            row.actor = actor.map(String::from);
            row.target = None;
            inbox.loaded(page);
            assert_eq!(click_at(&ctx, &mut inbox, area, pos2(137., 164.)), None);
            let (out, _) = frame(&ctx, &mut inbox, area, &mut media, vec![]);
            assert!(position(&out, description).is_some());
            assert!(position(&out, "Like · @reader").is_none());
        }
    }

    #[test]
    fn only_the_linked_actor_can_hide_a_card() {
        let muted = MutedActivity::from(vec!["writer1".into()]);
        let mut row = posts([1]).rows.remove(0);
        assert!(muted.hides(&row));
        row.actor = None;
        row.title = "@writer1 and others liked your post".into();
        assert!(!muted.hides(&row));
        row.actor = Some("other".into());
        assert!(!muted.hides(&row));
    }

    #[test]
    fn hidden_rows_are_skipped_by_navigation_search_and_activation() {
        let ctx = Context::default();
        configure(&ctx);
        let area = rect(0., 0., 560., 700.);
        let mut inbox = Inbox::default();
        let mut media = Media::default();
        let muted = MutedActivity::from(vec!["wrITer1".to_owned()]);
        inbox.loaded(posts([1, 2]));
        let (output, _) = frame_with_mutes(&ctx, &mut inbox, area, &mut media, key(Key::J), &muted);
        assert!(position(&output, "Artist 1").is_none());
        assert!(position(&output, "Artist 2").is_some());
        assert_eq!(inbox.selected, Some(1));
        assert_eq!(
            frame_with_mutes(&ctx, &mut inbox, area, &mut media, key(Key::Enter), &muted).1,
            Some(Action::Open("/writer2/status/2".into()))
        );
        inbox.search();
        frame_with_mutes(&ctx, &mut inbox, area, &mut media, vec![], &muted);
        let (output, _) = frame_with_mutes(
            &ctx,
            &mut inbox,
            area,
            &mut media,
            vec![Event::Text("writer1".into())],
            &muted,
        );
        assert!(position(&output, "No matches yet").is_some());
        inbox.close_search();
        inbox.loaded(posts([1]));
        let (output, action) =
            frame_with_mutes(&ctx, &mut inbox, area, &mut media, key(Key::Enter), &muted);
        assert!(position(&output, "Manage mutes").is_some());
        assert_eq!(action, None);
    }

    #[test]
    fn back_from_notifications_works_while_loading_and_after_a_badge() {
        for (w, h, dark) in WINDOWS {
            let ctx = Context::default();
            configure(&ctx);
            theme(&ctx, dark);
            let area = rect(76., 0., w, h);
            let mut inbox = Inbox::default();
            let back = pos2(area.left() + 25., 56.);
            assert_eq!(click_at(&ctx, &mut inbox, area, back), Some(Action::Back));
            inbox.loaded(posts(1..=20));
            inbox.new_activity();
            assert_eq!(click_at(&ctx, &mut inbox, area, back), Some(Action::Back));
        }
    }

    #[test]
    fn releasing_after_a_refresh_does_not_open_a_replacement_row() {
        let ctx = Context::default();
        configure(&ctx);
        let area = rect(0., 0., 560., 700.);
        let pos = pos2(195., 207.);
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut media = Media::default();
        let mut inbox = Inbox::default();
        inbox.loaded(posts([1]));
        inbox.loading();
        frame(
            &ctx,
            &mut inbox,
            area,
            &mut media,
            vec![Event::PointerMoved(pos)],
        );
        frame(&ctx, &mut inbox, area, &mut media, vec![button(true)]);
        inbox.loaded(posts([2]));
        let (_, action) = frame(&ctx, &mut inbox, area, &mut media, vec![button(false)]);
        assert_eq!(action, None);
        assert_eq!(
            click(&ctx, &mut inbox, pos),
            Some(Action::Open("/writer2/status/2".into()))
        );
    }

    #[test]
    fn activity_and_failed_refresh_keep_search_and_rows_in_both_layouts() {
        for (w, h, dark) in WINDOWS {
            let ctx = Context::default();
            configure(&ctx);
            theme(&ctx, dark);
            let area = rect(76., 0., w, h);
            let mut inbox = Inbox::default();
            inbox.loaded(posts(1..=15));
            inbox.search();
            inbox.filter = Filter::Mentions;
            let mut media = Media::default();
            frame(&ctx, &mut inbox, area, &mut media, vec![]);
            frame(
                &ctx,
                &mut inbox,
                area,
                &mut media,
                vec![Event::Text("@writer4".into())],
            );
            inbox.new_activity();
            inbox.new_activity();
            let (output, action) = frame(&ctx, &mut inbox, area, &mut media, vec![]);
            assert_eq!(action, None);
            let pill = position(&output, "New activity").unwrap();
            assert!(position(&output, "Artist 4").is_some());
            assert!(position(&output, "Artist 3").is_none());
            assert_eq!(
                click_at(&ctx, &mut inbox, area, pill),
                Some(Action::Refresh)
            );
            inbox.loading();
            let (output, _) = frame(&ctx, &mut inbox, area, &mut media, vec![]);
            assert!(
                position(
                    &output,
                    if w >= 620. {
                        "Refreshing notifications…"
                    } else {
                        "Refreshing…"
                    }
                )
                .is_some()
            );
            assert!(position(&output, "New activity").is_none());
            assert!(position(&output, "Load earlier notifications").is_none());
            assert!(position(&output, "Artist 4").is_some());
            assert_eq!(click_at(&ctx, &mut inbox, area, pill), None);
            inbox.failed("Timeout".into());
            let (output, _) = frame(&ctx, &mut inbox, area, &mut media, vec![]);
            let retry = position(&output, "Try again").unwrap();
            if w >= 620. {
                assert!(retry.x > position(&output, "Couldn’t refresh").unwrap().x + 120.);
            }
            let row = position(&output, "Artist 4").unwrap();
            assert_eq!(
                click_at(&ctx, &mut inbox, area, row),
                Some(Action::Open("/writer4/status/4".into()))
            );
            assert_eq!(
                click_at(&ctx, &mut inbox, area, retry),
                Some(Action::Refresh)
            );
            inbox.loading();
            inbox.loaded(posts(4..=7));
            let (output, _) = frame(&ctx, &mut inbox, area, &mut media, vec![]);
            assert!(position(&output, "Try again").is_none());
            assert!(position(&output, "New activity").is_none());
            assert!(position(&output, "Artist 4").is_some());
            assert!(position(&output, "Artist 5").is_none());
            assert!(inbox.filter == Filter::Mentions);
            assert_eq!(&**inbox.search.as_ref().unwrap().text, "@writer4");
            assert!(inbox.selected.is_none());
        }
    }

    #[test]
    fn keyboard_follows_filtered_rows_scrolls_and_leaves_typing_alone() {
        for (w, h, dark) in WINDOWS {
            let ctx = Context::default();
            configure(&ctx);
            theme(&ctx, dark);
            let area = rect(76., 0., w, h);
            let mut inbox = Inbox::default();
            let mut page = posts(1..=24);
            for row in page.rows.iter_mut().step_by(2) {
                row.kind = Kind::Follow;
            }
            page.rows[3].target = None;
            inbox.loaded(page);
            inbox.filter = Filter::Mentions;
            let mut media = Media::default();
            let mut press =
                |inbox: &mut Inbox, k: Key| frame(&ctx, inbox, area, &mut media, key(k)).1;
            assert_eq!(press(&mut inbox, Key::Enter), None);
            assert_eq!(press(&mut inbox, Key::J), None);
            assert_eq!(inbox.selected, Some(1));
            assert_eq!(
                press(&mut inbox, Key::Enter),
                Some(Action::Open("/writer2/status/2".into()))
            );
            press(&mut inbox, Key::J);
            assert_eq!(press(&mut inbox, Key::Enter), None);
            assert_eq!(inbox.expanded, Some(3));
            assert_eq!(press(&mut inbox, Key::Enter), None);
            assert_eq!(inbox.expanded, None);
            for _ in 0..13 {
                press(&mut inbox, Key::J);
            }
            assert_eq!(inbox.selected, Some(23));
            press(&mut inbox, Key::K);
            assert_eq!(inbox.selected, Some(21));
            assert_eq!(
                press(&mut inbox, Key::Enter),
                Some(Action::Open("/writer22/status/22".into()))
            );
            for _ in 0..24 {
                frame(&ctx, &mut inbox, area, &mut media, vec![]);
            }
            assert!(inbox.scroll > 0.);
            let (output, _) = frame(&ctx, &mut inbox, area, &mut media, vec![]);
            assert!(area.contains(position(&output, "Artist 22").unwrap()));
            inbox.search();
            frame(&ctx, &mut inbox, area, &mut media, vec![]);
            let mut events = key(Key::J);
            events.push(Event::Text("j".into()));
            events.extend(key(Key::K));
            events.push(Event::Text("k".into()));
            let (_, action) = frame(&ctx, &mut inbox, area, &mut media, events);
            assert_eq!(action, None);
            assert_eq!(&**inbox.search.as_ref().unwrap().text, "jk");
            assert!(inbox.selected.is_none());
            assert_eq!(
                frame(&ctx, &mut inbox, area, &mut media, key(Key::Enter)).1,
                None
            );
            assert!(inbox.expanded.is_none());
        }
    }

    #[test]
    fn changed_owner_drops_targets_search_undo_and_pending_actions() {
        let area = rect(0., 0., 560., 700.);
        for mismatch in 0..3 {
            let ctx = Context::default();
            configure(&ctx);
            let mut inbox = Inbox::default();
            inbox.loaded(posts([1]));
            inbox.search();
            let mut media = Media::default();
            frame(&ctx, &mut inbox, area, &mut media, vec![]);
            frame(
                &ctx,
                &mut inbox,
                area,
                &mut media,
                vec![Event::Text("artist".into())],
            );
            let (_, id) = inbox.search.as_ref().unwrap().editor.clone().unwrap();
            inbox.selected = Some(0);
            inbox.activate = Some(0);
            inbox.new_activity();
            let mut foreign = posts([2]);
            foreign.handle = "different".into();
            match mismatch {
                0 => inbox.failed(OWNER_CHANGED.into()),
                1 => assert!(!inbox.append(foreign)),
                _ => inbox.loaded(foreign),
            }
            assert!(!inbox.has_rows() && !inbox.fresh && inbox.search.is_none());
            assert!(inbox.selected.is_none() && inbox.activate.is_none());
            assert!(text_edit::TextEditState::load(&ctx, id).is_none());
            let (output, action) = frame(&ctx, &mut inbox, area, &mut media, key(Key::Enter));
            assert!(position(&output, "Check your account").is_some());
            assert!(position(&output, "Try again").is_none());
            assert_eq!(action, None);
            assert_eq!(click(&ctx, &mut inbox, pos2(486., 56.)), None);
        }
    }

    #[test]
    fn visible_actor_portrait_opens_profile_but_row_keyboard_and_fallback_open_post() {
        for (w, h, dark) in WINDOWS {
            let ctx = Context::default();
            configure(&ctx);
            theme(&ctx, dark);
            let area = rect(76., 0., w, h);
            let mut inbox = Inbox::default();
            let mut media = Media::default();
            media.insert(&ctx, "fixture", include_bytes!("../assets/avatar-1.jpg"));
            let mut page = posts([1]);
            page.rows[0].actor = Some("artist".into());
            page.rows[0].avatar = Some("fixture".into());
            inbox.loaded(page);
            let portrait = area.min + vec2(41., 171.);
            let row = area.min + vec2(155., 171.);
            let target = || Some(Action::Open("/writer1/status/1".into()));
            assert_eq!(
                click_with_media(&ctx, &mut inbox, area, portrait, &mut media),
                Some(Action::Open("/artist".into()))
            );
            assert_eq!(
                frame(&ctx, &mut inbox, area, &mut media, key(Key::Enter)).1,
                target()
            );
            assert_eq!(
                click_with_media(&ctx, &mut inbox, area, row, &mut media),
                target()
            );
            let corner = portrait - vec2(17., 17.);
            assert_eq!(
                click_with_media(&ctx, &mut inbox, area, corner, &mut media),
                target()
            );
            // Without a texture, even an actor and a valid avatar key must
            // leave the glyph area part of the normal row.
            assert_eq!(click_at(&ctx, &mut inbox, area, portrait), target());
            let mut no_actor = posts([1]);
            no_actor.rows[0].actor = None;
            no_actor.rows[0].avatar = Some("fixture".into());
            inbox.loaded(no_actor);
            assert_eq!(
                click_with_media(&ctx, &mut inbox, area, portrait, &mut media),
                target()
            );
        }
    }

    #[test]
    fn a_badge_during_a_pointer_press_keeps_the_row_in_place() {
        for (w, h, dark) in WINDOWS {
            let ctx = Context::default();
            configure(&ctx);
            theme(&ctx, dark);
            let area = rect(76., 0., w, h);
            let mut inbox = Inbox::default();
            let mut media = Media::default();
            inbox.loaded(posts(1..=20));
            let (output, _) = frame(&ctx, &mut inbox, area, &mut media, vec![]);
            let pos = position(&output, "Artist 2").unwrap();
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(
                &ctx,
                &mut inbox,
                area,
                &mut media,
                vec![Event::PointerMoved(pos)],
            );
            frame(&ctx, &mut inbox, area, &mut media, vec![button(true)]);
            inbox.new_activity();
            let (output, action) = frame(&ctx, &mut inbox, area, &mut media, vec![button(false)]);
            assert_eq!(position(&output, "Artist 2"), Some(pos));
            assert_eq!(action, Some(Action::Open("/writer2/status/2".into())));
            let hint = position(&output, "New activity").unwrap();
            assert!(hint.x > position(&output, "Notifications").unwrap().x + 112.);
            assert!(hint.x < area.right() - 160.);
            assert_eq!(
                click_at(&ctx, &mut inbox, area, hint),
                Some(Action::Refresh)
            );
        }
    }

    #[test]
    fn only_explicit_unread_and_visible_bundled_avatars_get_indicators() {
        let ctx = Context::default();
        configure(&ctx);
        let mut inbox = Inbox::default();
        let mut media = Media::default();
        media.insert(&ctx, "fixture", include_bytes!("../assets/avatar-1.jpg"));
        let mut page = posts(1..=15);
        page.rows[0].unread = Some(true);
        page.rows[1].unread = Some(false);
        page.rows[0].avatar = Some("fixture".into());
        page.rows[14].avatar = Some("fixture".into());
        inbox.loaded(page);
        let area = rect(0., 0., 414., 480.);
        let (output, _) = frame(&ctx, &mut inbox, area, &mut media, vec![]);
        assert_eq!(
            output
                .shapes
                .iter()
                .filter(|s| matches!(&s.shape, Shape::Circle(c) if c.radius == 3.5))
                .count(),
            1
        );
        assert_eq!(
            output
                .shapes
                .iter()
                .filter(|s| matches!(&s.shape, Shape::Rect(r) if r.brush.is_some()))
                .count(),
            1
        );
    }

    fn posts(ids: impl IntoIterator<Item = usize>) -> Snapshot {
        Snapshot {
            handle: "reader".into(),
            rows: ids
                .into_iter()
                .map(|i| Notification {
                    kind: Kind::Reply,
                    actor: Some(format!("Writer{i}")),
                    avatar: None,
                    unread: None,
                    title: format!("Artist {i}"),
                    body: format!("Report #{} from Melbourne", i),
                    time: None,
                    target: Some(format!("/writer{i}/status/{i}")),
                })
                .collect(),
        }
    }

    #[test]
    fn contradictory_earlier_samples_never_add_or_change_newer_rows() {
        let dated = |ids: &[usize]| {
            let mut page = posts(ids.iter().copied());
            for (row, &id) in page.rows.iter_mut().zip(ids) {
                row.time = chrono::DateTime::from_timestamp(1_760_000_000 + id as i64, 0);
            }
            page
        };
        let mut inbox = Inbox::default();
        inbox.loaded(dated(&[25, 24, 23]));
        inbox.selected = Some(1);
        inbox.scroll = 15.;
        assert!(!inbox.append(dated(&[30, 29, 28])));
        let mut missing_tail = dated(&[26, 25, 24, 22]);
        missing_tail.rows[1].unread = Some(true);
        assert!(!inbox.append(missing_tail));
        let State::Loaded(page, _) = &inbox.state else {
            panic!()
        };
        assert_eq!(page.rows[0].unread, None);
        assert_eq!(page.rows.len(), 3);
        assert!(inbox.append(dated(&[24, 23, 22])));
        assert!(inbox.append(dated(&[21, 20])));
        assert_eq!(inbox.selected, Some(1));
        assert_eq!(inbox.scroll, 15.);
        // A referenced post's timestamp cannot order a reaction.
        let mut reactions = dated(&[31]);
        reactions.rows[0].kind = Kind::Like;
        assert!(inbox.append(reactions));
        assert!(inbox.append(posts([17])));
    }

    #[test]
    fn overlap_adds_only_earlier_rows_and_keeps_reactions_from_different_people() {
        let mut inbox = Inbox::default();
        inbox.loaded(posts(2..=5));
        inbox.scroll = 42.;
        inbox.filter = Filter::Mentions;
        assert!(!inbox.append(posts([4, 5])));
        assert!(inbox.append(posts([1, 4, 5, 6, 6, 7])));
        let mut reactions = posts([8, 9]);
        for item in &mut reactions.rows {
            item.kind = Kind::Like;
            item.title = "Sam liked your post".into();
            item.body = "A project".into();
            item.target = Some("/reader/status/122".into());
        }
        assert!(inbox.append(reactions));
        assert!(inbox.filter == Filter::Mentions && inbox.scroll == 42.);
        let State::Loaded(page, _) = &inbox.state else {
            panic!()
        };
        assert_eq!(page.rows.len(), 8);
        assert_eq!(page.rows[4].target.as_deref(), Some("/writer6/status/6"));
        assert_eq!(page.rows[5].target.as_deref(), Some("/writer7/status/7"));
        for i in (10..300).step_by(20) {
            inbox.append(posts(i..i + 20));
        }
        let State::Loaded(page, _) = &inbox.state else {
            panic!()
        };
        assert_eq!(page.rows.len(), MAX_ROWS);
        assert_eq!(inbox.earlier, Earlier::Limit);
        assert!(!inbox.append(posts([555])));
    }

    #[test]
    fn earlier_button_has_no_action_while_pending_or_exhausted() {
        let ctx = Context::default();
        configure(&ctx);
        let mut inbox = Inbox::default();
        inbox.loaded(posts([7]));
        let bottom = pos2(267., 257.);
        assert_eq!(click(&ctx, &mut inbox, bottom), Some(Action::Earlier));
        for phase in [Earlier::Loading, Earlier::End, Earlier::Limit] {
            inbox.earlier = phase;
            assert_eq!(click(&ctx, &mut inbox, bottom), None);
        }
        inbox.earlier = Earlier::Expired;
        assert_eq!(click(&ctx, &mut inbox, bottom), Some(Action::Refresh));
    }

    #[test]
    fn search_by_actor_or_text_filters_current_tab_and_discards_undo_on_close() {
        let ctx = Context::default();
        configure(&ctx);
        let mut inbox = Inbox::default();
        inbox.loaded(posts(1..=5));
        click(&ctx, &mut inbox, pos2(444., 56.));
        let area = rect(0., 0., 560., 700.);
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(area),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let _ = inbox.show(ui, area, &mut Media::default(), &MutedActivity::default());
                });
            },
        );
        let (_, id) = inbox.search.as_ref().unwrap().editor.clone().unwrap();
        assert!(ctx.memory(|m| m.has_focus(id)));
        let input = RawInput {
            screen_rect: Some(area),
            events: vec![Event::Text("@WRiter4".into())],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                assert_eq!(
                    inbox.show(ui, area, &mut Media::default(), &MutedActivity::default()),
                    None
                );
            });
        });
        assert_eq!(
            click(&ctx, &mut inbox, pos2(190., 170.)),
            Some(Action::Open("/writer4/status/4".into()))
        );
        *inbox.search.as_mut().unwrap().text = "RePoRt #3".into();
        assert_eq!(
            click(&ctx, &mut inbox, pos2(190., 170.)),
            Some(Action::Open("/writer3/status/3".into()))
        );
        click(&ctx, &mut inbox, pos2(488., 105.));
        assert_eq!(click(&ctx, &mut inbox, pos2(190., 170.)), None);
        assert!(inbox.close_search());
        assert!(text_edit::TextEditState::load(&ctx, id).is_none());
        assert!(inbox.filter == Filter::Follows);
    }

    #[test]
    fn actions_follow_filtered_rows_and_refresh_preserves_expanded_rows() {
        let ctx = Context::default();
        configure(&ctx);
        theme(&ctx, true);
        let mut inbox = Inbox::default();
        let data = r#"{"path":"/notifications","handle":"reader","empty":false,"rows":[
          {"post":false,"reply":false,"title":"Ada followed you","body":"","target":"/ada"},
          {"post":true,"reply":true,"title":"Lee","body":"Hi!","target":"/lee/status/8"},
          {"post":false,"reply":false,"title":"Max liked your post","body":"Example"}
        ]}"#;
        inbox.loaded(parse_snapshot(data, "reader").unwrap().unwrap());
        let row = pos2(170., 170.);
        assert_eq!(
            click(&ctx, &mut inbox, row),
            Some(Action::Open("/ada".into()))
        );
        click(&ctx, &mut inbox, pos2(212., 105.));
        assert_eq!(
            click(&ctx, &mut inbox, row),
            Some(Action::Open("/lee/status/8".into()))
        );
        click(&ctx, &mut inbox, pos2(349., 105.));
        assert_eq!(click(&ctx, &mut inbox, row), None);
        assert_eq!(inbox.expanded, Some(2));
        assert_eq!(click(&ctx, &mut inbox, row), None);
        assert_eq!(inbox.expanded, None);
        assert_eq!(click(&ctx, &mut inbox, row), None);
        assert_eq!(inbox.expanded, Some(2));
        assert_eq!(
            click(&ctx, &mut inbox, pos2(486., 56.)),
            Some(Action::Refresh)
        );
        inbox.loading();
        assert_eq!(inbox.expanded, Some(2));
        assert!(inbox.has_rows());
        assert_eq!(click(&ctx, &mut inbox, row), None);
        inbox.failed("Try again.".into());
        assert_eq!(
            click(&ctx, &mut inbox, pos2(528., 56.)),
            Some(Action::Settings)
        );
    }
}
