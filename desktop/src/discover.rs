//! Native Explore and search. Each request owns a single off-screen companion.
//! Replacing the request also discards its callback and its account context.
use super::*;
use actions::SearchTab;
use zitter_api::discover::{Card, Kind, Page as Destination, Target};

#[derive(Default)]
pub(super) struct Discover {
    page: Destination,
    owner: Option<Id>,
    input: String,
    focus: bool,
    editor: Option<Editor>,
    advanced: Option<advanced::Advanced>,
    visit: Option<Visit>,
    result: Option<Result<Vec<Card>, String>>,
    revision: u64,
    scroll: f32,
    cursor: Option<Cursor>,
    more: Progress,
    list: lists::ListView,
    history: VecDeque<Snapshot>,
    loaded: Option<Instant>,
    covered: bool,
    origin: Option<Box<Origin>>,
    pub(super) unwind: bool,
}

use column::Visit;
use column::{Column, Cursor, Progress};
use std::collections::VecDeque;
mod advanced;
mod lists;
mod results;
use results::{Editor, Snapshot};

use zitter_api::inbox::OWNER_CHANGED as ACCOUNT_CHANGED;

// A hashtag can be opened from a post that itself came from a search
// or inbox. Park only the native data and release any outstanding visit.
struct Origin {
    previous: Option<Discover>,
    inbox: Option<Box<activity::Activity>>,
    tab: SearchTab,
    focus: bool,
}

impl Discover {
    pub(super) fn is_from_post(&self) -> bool {
        self.origin.is_some()
    }

    fn park(&mut self) -> Self {
        self.visit = None;
        if self.cursor.take().is_some() {
            self.more = Progress::Expired;
        }
        self.editor = None;
        self.advanced = None;
        // Match the maximum number of previous native detail screens.
        let mut current = &mut *self;
        for _ in 0..7 {
            let Some(prev) = current.origin.as_mut().and_then(|o| o.previous.as_mut()) else {
                return std::mem::take(self);
            };
            current = prev;
        }
        current.origin = None;
        std::mem::take(self)
    }
}

impl App {
    pub(super) fn search_from_post(&mut self, term: &str) {
        self.discover_from_feed(Destination::Search(term.into(), SearchTab::Top));
    }

    pub(super) fn discover_from_feed(&mut self, page: Destination) {
        if self.desk != Desk::Feed
            || !self.signed_in()
            || self.alerts.suspended()
            || !self.login.scripting_allowed()
            || page.url().is_err()
        {
            return;
        }
        let owner = self.discovery_owner();
        let origin = Origin {
            previous: (self.discover.covered && self.discovery_available())
                .then(|| self.discover.park()),
            inbox: self.park_covered_inbox(),
            tab: self.search_tab,
            focus: self.focus,
        };
        self.discover = Discover {
            owner: Some(owner),
            origin: Some(Box::new(origin)),
            ..Default::default()
        };
        self.show_discovery(page);
    }

    pub(super) fn return_to_post(&mut self) -> bool {
        if !self.discovery_available() {
            return false;
        }
        let Some(origin) = self.discover.origin.take() else {
            return false;
        };
        let unwind = self.discover.unwind;
        self.workspace(Desk::Feed);
        if unwind {
            self.restore_detail();
        }
        self.focus = origin.focus;
        self.search_tab = origin.tab;
        self.discover = origin.previous.unwrap_or_default();
        if let Some(activity) = origin.inbox {
            self.activity = *activity;
        }
        self.ctx.request_repaint();
        true
    }

    pub(super) fn open_discover(&mut self, query: &str, tab: SearchTab) {
        let page = match query.trim() {
            "" if tab == SearchTab::People => Destination::People,
            "" => Destination::Explore,
            s => Destination::Search(s.into(), tab),
        };
        self.show_discovery(page);
    }

    pub(super) fn open_trending(&mut self) {
        self.show_discovery(Destination::Trending);
    }

    pub(super) fn open_lists(&mut self) {
        if !self.thread_session() {
            self.notify("Verify your account on Home to open Lists.");
            return;
        }
        if self.desk == Desk::Discover
            && self.discover.page == Destination::Lists
            && self.discovery_available()
        {
            self.discover.scroll = 0.;
            return;
        }
        self.show_discovery(Destination::Lists);
    }

    fn discovery_owner(&self) -> Id {
        Id::new((
            "explore",
            &self.account.handle,
            &self.account.id,
            &self.x.profile,
        ))
    }

    pub(super) fn discovery_available(&self) -> bool {
        self.signed_in()
            && self.login.scripting_allowed()
            && !self.alerts.suspended()
            && self.discover.owner == Some(self.discovery_owner())
    }

    pub(super) fn show_discovery(&mut self, page: Destination) {
        if !self.signed_in() {
            return;
        }
        if let Err(error) = page.url() {
            self.error = Some(error);
            return;
        }
        self.close_dialog();
        let owner = self.discovery_owner();
        if self.desk == Desk::Discover
            && self.discover.page == page
            && self.discover.result.is_none()
            && self.discover.owner == Some(owner)
        {
            return;
        }
        self.job = None;
        self.error = None;
        self.focus = false;
        if self.discover.covered && self.desk != Desk::Discover {
            self.discover.covered = false;
            self.discover.unwind = true;
        }
        self.workspace(Desk::Discover);
        if self.discover.owner != Some(owner) {
            self.discover = Discover {
                owner: Some(owner),
                revision: self.discover.revision,
                ..Default::default()
            };
        }
        if let Destination::Search(_, tab) = &page {
            self.search_tab = *tab;
        }
        self.discover.visit_page(page);
    }

    fn discovery_back(&mut self) {
        if let Some(saved) = self.discover.history.pop_back() {
            if let Destination::Search(_, tab) = saved.page {
                self.search_tab = tab;
            }
            self.discover.restore(saved);
            self.ctx.request_repaint();
        } else if self.discover.is_from_post() || self.discover.is_list() {
            self.leave_workspace();
        } else if self.discover.page != Destination::Explore {
            self.discover.clear_page(Destination::Explore);
            self.ctx.request_repaint();
        } else {
            self.leave_workspace();
        }
    }

    pub(super) fn discovery_navigation(&mut self, next: Desk) {
        if next == Desk::Discover
            || next == Desk::Prompt
            || (self.desk == Desk::Prompt && next == self.grok_back)
        {
            return;
        }
        if next == Desk::Feed
            && self.discover.owner.is_some()
            && matches!(self.x.pane, Some(Pane::Thread { .. } | Pane::Author { .. }))
        {
            self.discover.covered = true;
        } else {
            self.discover = Discover::default();
        }
    }

    pub(super) fn uncover_discovery(&mut self) -> bool {
        if !self.discover.covered || !self.discovery_available() {
            return false;
        }
        self.discover.covered = false;
        self.discover.unwind = true;
        self.workspace(Desk::Discover);
        true
    }

    pub(super) fn find_discovery(&mut self) {
        if self.discover.advanced.is_none() && self.discovery_available() {
            self.discover.focus = true;
        }
    }

    pub(super) fn discovery_shortcut(&mut self, ctx: &Context) -> bool {
        if self.desk != Desk::Discover {
            return false;
        }
        if self.discover.advanced.is_some() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.discover.advanced = None;
                ctx.request_repaint();
            }
            return true;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.discover.dismiss_list_filter(ctx) {
                return true;
            }
            self.discovery_back();
            return true;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F))
            || !ctx.wants_keyboard_input()
                && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Slash))
        {
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Text(t) if t=="/")));
            self.find_discovery();
            return true;
        }
        if !ctx.wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::R))
        {
            self.show_discovery(self.discover.page.clone());
            return true;
        }
        false
    }

    pub(super) fn poll_discover(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if self.discover.owner.is_none() {
            return;
        }
        if !self.discovery_available() {
            self.discover = Discover::disconnected();
            return;
        }
        let state = &mut self.discover;
        if state.cursor.as_ref().is_some_and(|c| c.idle(ctx)) {
            state.cursor = None;
            state.more = Progress::Expired;
        }
        if self.desk != Desk::Discover
            || self.x.pane.is_some()
            || self.dialog != Dialog::None
            || !ctx.input(|i| i.focused && i.viewport().minimized != Some(true))
        {
            if let Some(visit) = &mut state.visit {
                visit.pause();
            }
            return;
        }
        if state.result.is_some() {
            if state.poll_more(ctx, &self.account).is_err() {
                self.alerts.suspend();
                self.discover = Discover::disconnected();
            }
            return;
        }
        if state.visit.is_none() {
            let start = self
                .x
                .surface
                .as_ref()
                .ok_or_else(|| "Sign in again to search.".to_owned())
                .and_then(|source| {
                    Visit::start(
                        frame,
                        source,
                        state.page.url_for(&self.account.handle)?,
                        state
                            .page
                            .probe_owner(&self.account.handle, &self.account.id)?,
                    )
                });
            match start {
                Ok(visit) => state.visit = Some(visit),
                Err(error) => state.result = Some(Err(error)),
            }
        }
        if let Some(mut visit) = state.visit.take() {
            let paused = visit.paused();
            match visit.poll(
                ctx,
                |path| state.page.accepts(path),
                |raw| state.page.parse_with_suggestions(raw, &self.account.handle),
            ) {
                Ok(None) => {
                    let changed = !paused && visit.paused();
                    state.visit = Some(visit);
                    if changed {
                        self.checkpoint("Results paused while the window is covered");
                    }
                }
                Ok(Some((rows, suggestions))) => {
                    state.list.suggestions = suggestions;
                    let directory =
                        matches!(state.page, Destination::Trending | Destination::People).then(
                            || {
                                zitter_api::home_sidebar::Sidebar::from_directory(
                                    &state.page,
                                    &rows,
                                    &self.account.handle,
                                )
                            },
                        );
                    if !rows.is_empty() {
                        state.cursor = Some(Cursor::new(visit.web));
                    }
                    let status = match state.page {
                        Destination::Lists if !state.list.suggestions.is_empty() => {
                            "Native Lists received a separate suggestions section"
                        }
                        Destination::Lists if rows.is_empty() => "Native Lists directory empty",
                        Destination::Lists => "Native Lists directory loaded",
                        Destination::List(_) if rows.is_empty() => "Native list timeline empty",
                        Destination::List(_) => "Native list timeline loaded",
                        _ => "Native Explore results ready",
                    };
                    state.loaded = Some(Instant::now());
                    state.result = Some(Ok(rows));
                    if let Some(data) = directory
                        && (!data.trends.is_empty() || !data.suggestions.is_empty())
                    {
                        self.receive_recommendations(data, false);
                    }
                    self.checkpoint(status);
                }
                Err(error) if error == ACCOUNT_CHANGED => {
                    self.alerts.suspend();
                    self.discover = Discover::disconnected();
                }
                Err(error) => state.result = Some(Err(error)),
            }
        }
    }

    pub(super) fn discover_page(&mut self, ui: &mut Ui, area: Rect) {
        let action = self
            .discover
            .show(ui, area, &mut self.media, &self.store.data.filters.muted);
        match action {
            Some(Action::Load(page)) => self.show_discovery(page),
            Some(Action::Back) => self.discovery_back(),
            Some(Action::More) if self.discovery_available() => self.discover.load_more(&self.ctx),
            Some(Action::More) => (),
            Some(Action::Open(path)) => self.discover_target(&path),
            None => {}
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Load(Destination),
    Open(String),
    More,
    Back,
}

impl Action {
    fn from_target(target: &Target) -> Self {
        match target {
            Target::Local(path) => Self::Open(path.clone()),
            Target::Topic(topic) => Self::Load(Destination::Search(topic.clone(), SearchTab::Top)),
            Target::List(id) => Self::Load(Destination::List(id.clone())),
        }
    }
}

impl Discover {
    fn search(&mut self, ui: &mut Ui, area: Rect) -> Option<Action> {
        let y = area.top() + 56.;
        let left = area.left() + 21.;
        if icon_button(ui, pos2(left + 8., y), I::ArrowLeft, "Back") {
            return Some(Action::Back);
        }
        let tab = match self.page {
            Destination::Search(_, tab) => Some(tab),
            _ => None,
        };
        let mut x = left + 36.;
        if tab.is_none() && area.width() >= 490. {
            text(ui, x, y, "Explore", 21., true, INK);
            x += 95.;
        }
        let bar = rect(x, y - 20., area.right() - x - 98., 40.);
        if icon_button(
            ui,
            pos2(area.right() - 69., y),
            I::SlidersHorizontal,
            "Advanced search",
        ) {
            self.advanced = Some(advanced::Advanced::new(&self.input));
            ui.ctx().request_repaint();
            return None;
        }
        let id = Id::new("discover-search");
        self.editor
            .get_or_insert_with(|| Editor(ui.ctx().clone(), id));
        let focused = ui.memory(|m| m.has_focus(id));
        box_fill(ui, bar, 20, if focused { WHITE } else { SIDE });
        border(ui, bar, 20, if focused { INK } else { LINE });
        let submit = icon_button(ui, pos2(x + 22., y), I::Search, "Search X");
        let mut child = ui.new_child(UiBuilder::new().max_rect(bar.shrink2(vec2(41., 10.))));
        let response = child.add(
            TextEdit::singleline(&mut self.input)
                .id(id)
                .font(font(15.5, false))
                .desired_width(f32::INFINITY)
                .frame(false)
                .margin(0)
                .char_limit(4096)
                .hint_text(RichText::new("Search X").color(tone(ui, GREY))),
        );
        if std::mem::take(&mut self.focus) {
            response.request_focus();
        }
        if !self.input.is_empty()
            && icon_button(ui, pos2(bar.right() - 20., y), I::X, "Clear search")
        {
            self.input.clear();
            response.request_focus();
        }
        if submit || response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let term = self.input.trim();
            if term.is_empty() {
                response.request_focus();
            } else if let Some(id) = reader::id_from_link(term) {
                return Some(Action::Open(format!("/i/status/{id}")));
            } else if let Some(id) = zitter_api::links::list_id(term) {
                return Some(Action::Load(Destination::List(id)));
            } else {
                return Some(Action::Load(Destination::Search(
                    term.into(),
                    tab.unwrap_or_default(),
                )));
            }
        }
        let refresh = pos2(area.right() - 30., y);
        if self.result.is_none() {
            ui.put(
                Rect::from_center_size(refresh, Vec2::splat(18.)),
                Spinner::new(),
            );
        } else if icon_button(ui, refresh, I::RefreshCw, "Refresh results") {
            return Some(Action::Load(self.page.clone()));
        }
        let items = match &self.page {
            Destination::Search(q, _) => [
                ("Top", SearchTab::Top),
                ("Latest", SearchTab::Latest),
                ("People", SearchTab::People),
                ("Media", SearchTab::Media),
                ("Lists", SearchTab::Lists),
            ]
            .into_iter()
            .map(|(label, t)| (label, Destination::Search(q.clone(), t)))
            .collect::<Vec<_>>(),
            _ => vec![
                ("For you", Destination::Explore),
                ("Trending", Destination::Trending),
                ("People", Destination::People),
            ],
        };
        let w = area.width() / items.len() as f32;
        for (i, (label, dest)) in items.into_iter().enumerate() {
            let tab = rect(area.left() + w * i as f32, y + 30., w, 48.);
            let active = self.page == dest;
            let response = hit(ui, tab);
            if response.hovered() {
                box_fill(ui, tab, 0, SIDE);
            }
            if response.clicked() && !active {
                return Some(Action::Load(dest));
            }
            centered(
                ui,
                tab.center(),
                label,
                15.,
                active,
                if active { INK } else { GREY },
            );
            if active {
                let underline = (label.len() as f32 * 8.).max(36.);
                box_fill(
                    ui,
                    rect(
                        tab.center().x - underline / 2.,
                        tab.bottom() - 4.,
                        underline,
                        4.,
                    ),
                    2,
                    INK,
                );
            }
        }
        None
    }

    fn show(&mut self, ui: &mut Ui, area: Rect, media: &mut Media, muted: &str) -> Option<Action> {
        if self.is_list() {
            return self.show_lists(ui, area, media, muted);
        }
        if let Some(form) = &mut self.advanced {
            let choice = form.show(ui, area)?;
            self.advanced = None;
            ui.ctx().request_repaint();
            return match choice {
                advanced::Choice::Cancel => None,
                advanced::Choice::Search(query) => {
                    let tab = match self.page {
                        Destination::Search(_, SearchTab::Latest) => SearchTab::Latest,
                        _ => SearchTab::Top,
                    };
                    Some(Action::Load(Destination::Search(query, tab)))
                }
            };
        }
        if let Some(action) = self.search(ui, area) {
            return Some(action);
        }
        let y = area.top() + 134.;
        line(ui, area.left(), y, area.width());
        let panel = Rect::from_min_max(pos2(area.left() + 1., y + 1.), area.max - vec2(1., 0.));
        let mut body = ui.new_child(
            UiBuilder::new()
                .id_salt("discover")
                .max_rect(panel)
                .layout(Layout::top_down(Align::Min)),
        );
        body.set_clip_rect(panel.intersect(ui.clip_rect()));
        body.spacing_mut().item_spacing.y = 0.;
        let rows = match &self.result {
            Some(Ok(rows)) if !rows.is_empty() => rows,
            Some(Err(error)) => {
                notice(&mut body, "Results unavailable", error);
                let retry = rect(area.center().x - 65., y + 180., 130., 38.);
                return pill(&mut body, retry, "Try again", false)
                    .then(|| Action::Load(self.page.clone()));
            }
            Some(Ok(_)) => {
                notice(
                    &mut body,
                    "No results",
                    "Try a different search term or another tab.",
                );
                return None;
            }
            None => {
                for i in 0..4 {
                    let top = y + i as f32 * 100.;
                    box_fill(
                        &body,
                        rect(area.left() + 20., top + 21., 40., 40.),
                        20,
                        LIGHT,
                    );
                    for (offset, width) in [(22., 0.25), (46., 0.64), (64., 0.47)] {
                        box_fill(
                            &body,
                            rect(area.left() + 75., top + offset, area.width() * width, 10.),
                            5,
                            LIGHT,
                        );
                    }
                    line(&body, panel.left(), top + 100., panel.width());
                }
                return None;
            }
        };
        let response = ScrollArea::vertical()
            .id_salt("discovery-results")
            .vertical_scroll_offset(self.scroll)
            .auto_shrink([false, false])
            .show(&mut body, |ui| {
                let mut selected = None;
                for row in rows {
                    if let Some(action) = card(ui, media, row) {
                        selected = Some(action);
                    }
                }
                let footer = results::footer(ui, self.more, &self.page);
                selected.or(footer)
            });
        self.scroll = response.state.offset.y;
        response.inner
    }
}

fn notice(ui: &mut Ui, title: &str, detail: &str) {
    ui.add_space(76.);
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
    });
}

fn card(ui: &mut Ui, media: &mut Media, row: &Card) -> Option<Action> {
    if row.kind == Kind::List {
        return lists::directory_row(ui, media, row);
    }
    let w = ui.available_width();
    let has_image = row.preview.is_some();
    let width = w - 114. - if has_image { 82. } else { 0. };
    let body = (!row.body.is_empty()).then(|| {
        timeline::wrapped(
            ui,
            &row.body,
            15.5,
            21.,
            width,
            5,
            if row.kind == Kind::Post { BODY } else { GREY },
        )
    });
    let h =
        (52. + body.as_ref().map_or(0., |g| g.size().y)).max(if has_image { 104. } else { 78. });
    let (r, response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if !ui.is_rect_visible(r) {
        return None;
    }
    if response.hovered() || response.has_focus() {
        box_fill(ui, r, 0, SIDE);
    }
    let icon = pos2(r.left() + 39., r.top() + 37.);
    let x = r.left() + 73.;
    let y = r.top() + 27.;
    if let Some(author) = &row.author {
        avatar(ui, media, author, icon, 42.);
        if row.kind == Kind::Post
            && hit(ui, Rect::from_center_size(icon, Vec2::splat(42.)))
                .on_hover_text("View profile")
                .clicked()
        {
            return Some(Action::Open(format!("/{}", author.handle)));
        }
    } else {
        ui.painter().circle_filled(icon, 21., tone(ui, LIGHT));
        glyph(ui, icon, I::TrendingUp, 21., INK);
    }
    let title = elide(
        ui,
        &row.title,
        16.,
        true,
        if row.author.is_some() {
            width * 0.55
        } else {
            width
        },
    );
    let name = text(ui, x, y, title, 16., true, INK);
    if let Some(author) = &row.author {
        let mut meta = format!("@{}", author.handle);
        if let Some(time) = row.time {
            meta.push_str(&time.format(" · %b %-d").to_string());
        }
        let detail = elide(ui, &meta, 14., false, x + width - name.right() - 7.);
        text(ui, name.right() + 7., y, detail, 14., false, GREY);
    }
    if let Some(galley) = body {
        ui.painter()
            .galley(pos2(x, y + 15.), galley, tone(ui, BODY));
    }
    if let Some(src) = &row.preview {
        let preview = Rect::from_center_size(pos2(r.right() - 78., r.center().y), Vec2::splat(72.));
        box_fill(ui, preview, 12, LIGHT);
        if let Some(t) = media.get(ui.ctx(), src) {
            image_at(ui, &t, preview, 12, true);
        }
    }
    glyph(
        ui,
        pos2(r.right() - 20., r.center().y),
        I::ChevronRight,
        16.,
        DIM,
    );
    line(ui, r.left(), r.bottom(), w);
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
        .then(|| Action::from_target(&row.target))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn frame(ctx: &Context, state: &mut Discover, events: Vec<Event>) -> Option<Action> {
        let area = rect(0., 0., 560., 680.);
        let mut result = None;
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(area),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    result = state
                        .show(ui, area, &mut Media::default(), "")
                        .or(result.take());
                });
            },
        );
        result
    }

    pub(super) fn click(ctx: &Context, state: &mut Discover, pos: Pos2) -> Option<Action> {
        let mut result = None;
        for button in [None, Some(true), Some(false)] {
            let mut events = vec![Event::PointerMoved(pos)];
            if let Some(pressed) = button {
                events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
            result = frame(ctx, state, events).or(result);
        }
        result
    }

    const FILTERED: &str = r#"rust "open source" -jobs from:writer since:2024-02-29 until:2025-01-01 min_faves:5 filter:videos"#;

    pub(super) fn filtered_results() -> App {
        let ctx = Context::default();
        configure(&ctx);
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.posts = examples();
        app.open_discover(FILTERED, SearchTab::Latest);
        let raw = r#"{"handle":"reader","path":"/search","empty":false,"rows":[
            {"kind":"Post","title":"Writer","body":"Rust","path":"/writer/status/42"}
        ]}"#;
        let rows = app.discover.page.parse(raw, "reader").unwrap().unwrap();
        app.discover.result = Some(Ok(rows));
        app.discover.loaded = Some(Instant::now());
        app.discover.scroll = 226.;
        app
    }

    fn assert_filtered_results(app: &App) {
        let state = &app.discover;
        assert_eq!(app.desk, Desk::Discover);
        assert_eq!(app.search_tab, SearchTab::Latest);
        assert_eq!(
            state.page,
            Destination::Search(FILTERED.into(), SearchTab::Latest)
        );
        assert_eq!(state.input, FILTERED);
        assert_eq!(state.scroll, 226.);
        let rows = state.result.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].target, Target::Local("/writer/status/42".into()));
        assert!(state.visit.is_none() && app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    pub(super) fn open_result(app: &mut App) {
        app.discover_target("/writer/status/42");
        let pane = app.x.pane.clone().unwrap();
        let snapshot = zitter_api::account::parse_snapshot(
            r#"{"path":"/writer/status/42","account":{"id":"7","handle":"reader","name":"Reader"},
                "posts":[{"id":"42","text":"Rust","author":{"id":"21","name":"Writer","handle":"writer"},
                "created_at":"2024-05-16T11:00:00Z","likes":8,"reposts":1}]}"#,
        )
        .unwrap();
        app.import_page(pane, snapshot, false).unwrap();
        assert!(app.discover.covered && app.view == View::Thread);
    }

    #[test]
    fn hashtag_result_can_be_the_original_post_and_preserves_both_lists() {
        let mut app = filtered_results();
        let home = app.posts[0].id.clone();
        open_result(&mut app);
        app.open_inline_target(zitter_api::links::Target::Search("#rust".into()));
        let page = Destination::Search("#rust".into(), SearchTab::Top);
        assert_eq!(app.discover.page, page);
        app.discover.result = Some(Ok(Vec::new()));
        app.discover.scroll = 115.;
        open_result(&mut app);
        app.back();
        assert_eq!(app.desk, Desk::Discover);
        assert_eq!(app.discover.page, page);
        assert_eq!(app.discover.scroll, 115.);
        assert!(app.discover.visit.is_none() && app.x.pane.is_none());
        app.discovery_back();
        assert_eq!(app.desk, Desk::Feed);
        assert_eq!(app.view, View::Thread);
        assert_eq!(app.posts[0].id, "42");
        assert!(app.discover.covered);
        app.back();
        assert_filtered_results(&app);
        app.leave_workspace();
        assert_eq!(app.view, View::Timeline);
        assert_eq!(app.posts[0].id, home);
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn thread_back_uncovers_results_and_leaving_explore_restores_the_original_feed() {
        let mut app = filtered_results();
        let home_len = app.posts.len();
        let revision = app.discover.revision;
        open_result(&mut app);
        app.back();
        assert_filtered_results(&app);
        assert_eq!(app.discover.revision, revision);
        assert!(app.discover.unwind && !app.discover.covered);
        app.leave_workspace();
        assert_eq!(app.desk, Desk::Feed);
        assert_eq!(app.view, View::Timeline);
        assert_eq!(app.posts.len(), home_len);
        assert!(app.discover.owner.is_none() && app.discover.result.is_none());
    }

    #[test]
    fn back_skips_failed_and_pending_pages_and_reopens_the_same_advanced_filters() {
        let mut app = filtered_results();
        app.open_discover(FILTERED, SearchTab::Top);
        app.discover.result = Some(Err("Unavailable".into()));
        app.open_discover("other", SearchTab::People);
        app.open_trending();
        assert_eq!(app.discover.history.len(), 1);
        app.discovery_back();
        assert_filtered_results(&app);
        assert!(app.discover.history.is_empty() && app.discover.cursor.is_none());
        assert_eq!(app.discover.more, Progress::Expired);
        // Reopening the native form must not add new operators or reset Latest.
        assert_eq!(click(&app.ctx, &mut app.discover, pos2(491., 56.)), None);
        assert!(app.discover.advanced.is_some());
        assert_eq!(
            click(&app.ctx, &mut app.discover, pos2(483., 644.)),
            Some(Action::Load(Destination::Search(
                FILTERED.into(),
                SearchTab::Latest
            )))
        );
        assert!(app.discover.advanced.is_none());
    }

    #[test]
    fn tab_revisits_use_only_fresh_rows_but_back_keeps_the_original_screen() {
        let mut app = filtered_results();
        app.discover.more = Progress::End;
        app.open_discover(FILTERED, SearchTab::People);
        assert!(app.discover.result.is_none());
        app.open_discover(FILTERED, SearchTab::Latest);
        assert_filtered_results(&app);
        assert_eq!(app.discover.more, Progress::End);
        app.discover.loaded = Some(Instant::now() - Duration::from_secs(121));
        app.open_discover(FILTERED, SearchTab::Top);
        app.discovery_back();
        assert_filtered_results(&app);
        app.open_discover(FILTERED, SearchTab::Top);
        app.open_discover(FILTERED, SearchTab::Latest);
        assert!(app.discover.result.is_none() && app.discover.loaded.is_none());
        assert_eq!(app.discover.scroll, 0.);
        assert_eq!(app.discover.more, Progress::Ready);
        assert!(app.discover.history.is_empty());
    }

    #[test]
    fn stale_identity_or_revoked_access_cannot_uncover_or_reuse_search_results() {
        for change in 0..4 {
            let mut app = filtered_results();
            app.discover.covered = true;
            match change {
                0 => app.account.id = "8".into(),
                1 => app.x.profile = Some("other".into()),
                2 => app.alerts.suspend(),
                _ => app.login = Default::default(),
            }
            assert!(!app.uncover_discovery());
            if change < 2 {
                app.open_trending();
                assert!(app.discover.history.is_empty());
                app.open_discover(FILTERED, SearchTab::Latest);
                assert!(app.discover.result.is_none());
            }
        }
    }

    #[test]
    fn paging_merges_late_details_once_and_rejects_cross_account_rows() {
        let mut app = filtered_results();
        let state = &mut app.discover;
        let raw = r#"{"handle":"reader","path":"/search","empty":false,"rows":[
            {"kind":"Post","title":"Writer","body":"Rust release","path":"/Writer/status/42",
             "preview":"https://pbs.twimg.com/media/example.jpg"},
            {"kind":"Post","title":"Writer","body":"Earlier","path":"/writer/status/41"}
        ]}"#;
        for invalid in [
            raw.replace("reader", "other"),
            raw.replace("/search", "/explore"),
        ] {
            assert!(state.merge(&app.account, &invalid).is_err());
            let rows = state.result.as_ref().unwrap().as_ref().unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].body, "Rust");
            assert!(rows[0].preview.is_none());
        }
        assert_eq!(state.merge(&app.account, "null").unwrap(), None);
        assert_eq!(
            state.merge(&app.account, raw).unwrap(),
            Some(Progress::Ready)
        );
        assert_eq!(state.merge(&app.account, raw).unwrap(), None);
        let rows = state.result.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].body, "Rust release");
        assert!(rows[0].preview.is_some());
        assert_eq!(rows[1].target, Target::Local("/writer/status/41".into()));
        assert_eq!(state.scroll, 226.);
    }

    #[test]
    fn history_evicts_the_oldest_completed_search_and_refresh_forces_a_new_read() {
        let mut app = filtered_results();
        for i in 0..7 {
            app.open_discover(&format!("term {i}"), SearchTab::Top);
            app.discover.result = Some(Ok(Vec::new()));
            app.discover.loaded = Some(Instant::now());
        }
        assert_eq!(app.discover.history.len(), 6);
        app.open_discover(FILTERED, SearchTab::Latest);
        assert!(app.discover.result.is_none());
        app.open_discover("term 6", SearchTab::Top);
        assert!(matches!(&app.discover.result, Some(Ok(rows)) if rows.is_empty()));
        app.open_discover("term 6", SearchTab::Top);
        assert!(app.discover.result.is_none() && app.discover.loaded.is_none());
    }

    #[test]
    fn paging_stops_at_the_native_row_limit_even_mid_batch() {
        let mut app = filtered_results();
        let state = &mut app.discover;
        // One initial card and five full 32-row responses would total 161.
        for page in 0..5 {
            let rows: Vec<_> = (0..32)
                .map(|i| {
                    serde_json::json!({
                        "kind":"Post", "title":"Writer", "body":"Result",
                        "path":format!("/writer/status/{}", 1000 + page * 32 + i),
                    })
                })
                .collect();
            let raw = serde_json::json!({
                "path":"/search", "handle":"reader", "empty":false, "rows":rows,
            });
            let status = state.merge(&app.account, &raw.to_string()).unwrap();
            assert_eq!(
                status,
                Some(if page == 4 {
                    Progress::Limit
                } else {
                    Progress::Ready
                })
            );
        }
        let rows = state.result.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(rows.len(), 160);
        assert_eq!(
            rows[159].target,
            Target::Local("/writer/status/1158".into())
        );
    }

    #[test]
    fn coalesce_only_an_identical_pending_query_for_the_current_account() {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.open_discover("rust", SearchTab::Top);
        let rev = app.discover.revision;
        app.open_discover(" rust ", SearchTab::Top);
        assert_eq!(app.discover.revision, rev);
        app.open_discover("rust", SearchTab::Latest);
        assert_eq!(app.discover.revision, rev + 1);
        app.open_discover("compiler", SearchTab::Latest);
        assert_eq!(app.discover.revision, rev + 2);
        app.account.id = "8".into();
        app.open_discover("compiler", SearchTab::Latest);
        assert_eq!(app.discover.revision, rev + 3);
        app.discover.result = Some(Ok(Vec::new()));
        app.open_discover("compiler", SearchTab::Latest);
        assert_eq!(app.discover.revision, rev + 4);
        app.workspace(Desk::Feed);
        assert!(app.discover.owner.is_none() && app.discover.visit.is_none());
    }

    #[test]
    fn every_explore_tab_has_a_clickable_back_arrow() {
        let ctx = Context::default();
        configure(&ctx);
        let mut state = Discover::default();
        for page in [
            Destination::Explore,
            Destination::Trending,
            Destination::People,
            Destination::Search("#rust".into(), SearchTab::Top),
        ] {
            state.clear_page(page);
            assert_eq!(click(&ctx, &mut state, pos2(29., 56.)), Some(Action::Back));
        }
    }

    #[test]
    fn tapping_cards_and_tabs_emits_only_native_destinations() {
        let ctx = Context::default();
        configure(&ctx);
        theme(&ctx, true);
        let mut state = Discover::default();
        let raw = r#"{"handle":"reader","path":"/explore","empty":false,"rows":[
            {"kind":"Trend","title":"Rust","body":"Trending"},
            {"kind":"Post","title":"Alex","body":"News","path":"/alex/status/22"}
        ]}"#;
        state.result = Some(Ok(state.page.parse(raw, "reader").unwrap().unwrap()));
        assert_eq!(
            click(&ctx, &mut state, pos2(165., 166.)),
            Some(Action::Load(Destination::Search(
                "Rust".into(),
                SearchTab::Top
            )))
        );
        assert_eq!(
            click(&ctx, &mut state, pos2(165., 246.)),
            Some(Action::Open("/alex/status/22".into()))
        );
        assert_eq!(
            click(&ctx, &mut state, pos2(40., 248.)),
            Some(Action::Open("/alex".into()))
        );
        assert_eq!(
            click(&ctx, &mut state, pos2(265., 108.)),
            Some(Action::Load(Destination::Trending))
        );
        state.result = None;
        assert_eq!(click(&ctx, &mut state, pos2(165., 166.)), None);
    }

    #[test]
    fn native_search_submits_query_and_switches_result_types() {
        let ctx = Context::default();
        configure(&ctx);
        let mut state = Discover {
            focus: true,
            ..Default::default()
        };
        frame(&ctx, &mut state, Vec::new());
        frame(&ctx, &mut state, vec![Event::Text("rust lang".into())]);
        let action = frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        state.page = Destination::Search("rust lang".into(), SearchTab::Top);
        assert_eq!(action, Some(Action::Load(state.page.clone())));
        assert_eq!(
            click(&ctx, &mut state, pos2(280., 108.)),
            Some(Action::Load(Destination::Search(
                "rust lang".into(),
                SearchTab::People
            )))
        );
    }
}
