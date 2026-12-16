//! Native people lists. Search and the "Follows you" filter operate entirely
//! on the current account's loaded rows. Only an explicit action leaves here.
use super::*;
use zeroize::Zeroizing;

pub(super) struct ViewModel<'a> {
    pub(super) handle: &'a str,
    pub(super) kind: Kind,
    pub(super) people: &'a [Person],
    pub(super) loading: bool,
    pub(super) error: Option<&'a str>,
    pub(super) progress: Progress,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Action {
    Back,
    Switch(Kind),
    Refresh,
    More,
    Open(String),
}

#[derive(Default)]
pub(super) struct List {
    scope: Option<Id>,
    query: Zeroizing<String>,
    follows: bool,
    focus: bool,
    editor: Option<Editor>,
    selected: Option<Id>,
    scroll: f32,
    pending: Option<Key>,
    heights: std::collections::HashMap<Id, f32>,
}

struct Editor(Context, Id);

impl Drop for Editor {
    fn drop(&mut self) {
        let Self(ctx, id) = self;
        ctx.memory_mut(|m| m.surrender_focus(*id));
        if let Some(mut state) = text_edit::TextEditState::load(ctx, *id) {
            state.clear_undoer();
        }
        ctx.data_mut(|d| d.remove::<text_edit::TextEditState>(*id));
    }
}

fn identity(person: &Person) -> Id {
    Id::new((&person.author.id, &person.author.handle))
}

fn matches(person: &Person, query: &str, follows: bool) -> bool {
    if follows && !person.follows_you {
        return false;
    }
    let author = &person.author;
    query.is_empty()
        || author
            .handle
            .to_ascii_lowercase()
            .contains(query.strip_prefix('@').unwrap_or(query))
        || author.name.to_lowercase().contains(query)
        || person
            .bio
            .as_ref()
            .is_some_and(|bio| bio.to_lowercase().contains(query))
}

fn open(person: &Person) -> Option<Action> {
    let name = &person.author.handle;
    (!name.contains('/')
        && !name.eq_ignore_ascii_case("home")
        && zitter_api::account::valid_path(&format!("/{name}")))
    .then(|| Action::Open(name.clone()))
}

impl List {
    fn reset_position(&mut self) {
        self.selected = None;
        self.scroll = 0.;
        self.pending = None;
    }

    fn clear_search(&mut self) {
        self.query = Zeroizing::default();
        self.focus = false;
        self.editor = None;
        self.reset_position();
    }

    pub(super) fn find(&mut self) {
        self.focus = true;
    }

    pub(super) fn shortcut(&mut self, ctx: &Context) -> bool {
        let editing = self.focus
            || self
                .editor
                .as_ref()
                .is_some_and(|e| ctx.memory(|m| m.has_focus(e.1)));
        if !editing && ctx.wants_keyboard_input() {
            return false;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F))
            || !editing
                && ctx.input_mut(|i| {
                    i.modifiers.is_none() && i.consume_key(Modifiers::NONE, Key::Slash)
                })
        {
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e, Event::Text(s) if s == "/"))
            });
            self.find();
        } else if ctx
            .input_mut(|i| i.modifiers.is_none() && i.consume_key(Modifiers::NONE, Key::Escape))
        {
            if editing || !self.query.is_empty() || self.follows {
                self.clear_search();
                self.follows = false;
            } else {
                self.pending = Some(Key::Escape);
            }
        } else if !editing && ctx.input(|i| i.modifiers.is_none()) {
            let Some((key, repeat)) = ctx.input_mut(|i| {
                let (key, repeat) = i.events.iter().find_map(|event| match event {
                    Event::Key {
                        key: k @ (Key::J | Key::K | Key::Enter | Key::R),
                        repeat,
                        pressed: true,
                        modifiers,
                        ..
                    } if modifiers.is_none() => Some((*k, *repeat)),
                    _ => None,
                })?;
                i.consume_key(Modifiers::NONE, key);
                Some((key, repeat))
            }) else {
                return false;
            };
            // A held navigation key may scroll, but opening a profile and
            // refreshing the page each require a distinct press.
            if !repeat || matches!(key, Key::J | Key::K) {
                self.pending = Some(key);
            }
        } else {
            return false;
        }
        ctx.request_repaint();
        true
    }

    fn search(&mut self, ui: &mut Ui, area: Rect, scope: Id) {
        let id = scope.with("search");
        self.editor
            .get_or_insert_with(|| Editor(ui.ctx().clone(), id));
        box_fill(ui, area, 20, SIDE);
        glyph(ui, area.left_center() + vec2(20., 0.), I::Search, 17., GREY);
        let mut field = ui.new_child(UiBuilder::new().max_rect(area));
        field.set_clip_rect(area.intersect(ui.clip_rect()));
        if std::mem::take(&mut self.focus) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let edit = field.add(
            TextEdit::singleline(&mut *self.query)
                .id(id)
                .char_limit(120)
                .font(font(15., false))
                .layouter(&mut edit_layout(15.))
                .hint_text(RichText::new("Search loaded people").color(tone(ui, GREY)))
                .frame(false)
                .desired_width(f32::INFINITY)
                .min_size(area.size())
                .margin(Margin::symmetric(38, 0))
                .vertical_align(Align::Center),
        );
        border(ui, area, 20, if edit.has_focus() { INK } else { STROKE });
        if edit.changed() {
            self.reset_position();
        }
        if !self.query.is_empty()
            && icon_button(
                ui,
                area.right_center() - vec2(20., 0.),
                I::X,
                "Clear search",
            )
        {
            self.clear_search();
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        media: &mut Media,
        view: ViewModel<'_>,
    ) -> Option<Action> {
        let scope = ui.make_persistent_id(("people", view.handle, view.kind));
        if self.scope.is_some_and(|old| old != scope) {
            *self = Self::default();
        }
        self.scope = Some(scope);
        let key = self.pending.take();
        let busy = view.loading || view.progress == Progress::Loading;
        let y = area.top() + 56.;
        let left = area.left();
        let w = area.width();
        if key == Some(Key::Escape)
            || icon_button(ui, pos2(left + 32., y), I::ArrowLeft, "Back (Esc)")
        {
            return Some(Action::Back);
        }
        let refresh = pos2(area.right() - 32., y);
        if busy {
            Spinner::new().paint_at(ui, Rect::from_center_size(refresh, Vec2::splat(20.)));
        } else if key == Some(Key::R) || icon_button(ui, refresh, I::RefreshCw, "Refresh list (R)")
        {
            return Some(Action::Refresh);
        }
        for (i, (kind, label)) in [
            (Kind::Followers, "Followers"),
            (Kind::Following, "Following"),
        ]
        .into_iter()
        .enumerate()
        {
            let tab = rect(left + w * i as f32 / 2., y + 28., w / 2., 50.);
            let active = view.kind == kind;
            let response = hit(ui, tab);
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::SelectableLabel, true, active, label)
            });
            if response.hovered() || response.has_focus() {
                box_fill(ui, tab, 0, SIDE);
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
                box_fill(
                    ui,
                    rect(tab.center().x - 36., tab.bottom() - 4., 72., 4.),
                    2,
                    INK,
                );
            } else if response.clicked() {
                return Some(Action::Switch(kind));
            }
        }
        line(ui, left, y + 78., w);
        let mut field = rect(left + 18., y + 92., w - 36., 40.);
        if self.follows || view.people.iter().any(|p| p.follows_you) {
            let chip = rect(field.right() - 124., field.top() + 2., 124., 36.);
            if pill(ui, chip, "Follows you", self.follows) {
                self.follows = !self.follows;
                self.reset_position();
            }
            field.max.x = chip.left() - 12.;
        }
        self.search(ui, field, scope);
        let query = Zeroizing::new(self.query.trim().to_lowercase());
        let people: Vec<_> = view
            .people
            .iter()
            .filter(|p| matches(p, &query, self.follows))
            .collect();
        let filtering = self.follows || !query.is_empty();
        let count = if filtering {
            format!("{} of {} loaded", people.len(), view.people.len())
        } else if view.people.is_empty() && view.loading {
            "Loading…".into()
        } else {
            format!("{} loaded", people.len())
        };
        text(
            ui,
            left + 68.,
            y - 9.,
            format!("@{}", view.handle),
            20.,
            true,
            INK,
        );
        text(ui, left + 68., y + 13., count, 13., false, GREY);
        let current = self
            .selected
            .and_then(|id| people.iter().position(|p| identity(p) == id));
        let selected = match key {
            Some(Key::J) if !people.is_empty() => {
                Some(current.map_or(0, |i| (i + 1).min(people.len() - 1)))
            }
            Some(Key::K) if !people.is_empty() => {
                Some(current.map_or(people.len() - 1, |i| i.saturating_sub(1)))
            }
            _ => current,
        };
        self.selected = selected.map(|i| identity(people[i]));
        let top = field.bottom() + 14.;
        line(ui, left, top, w);
        let content = rect(left + 1., top + 1., w - 2., area.bottom() - top - 1.);
        let mut pane = ui.new_child(
            UiBuilder::new()
                .max_rect(content)
                .id_salt(scope)
                .layout(Layout::top_down(Align::Min)),
        );
        pane.set_clip_rect(content.intersect(ui.clip_rect()));
        pane.spacing_mut().item_spacing.y = 0.;
        if self.heights.len() > 256 {
            self.heights.clear();
        }
        let result = ScrollArea::vertical()
            .vertical_scroll_offset(self.scroll)
            .auto_shrink([false, false])
            .show(&mut pane, |ui| {
                if let Some(error) = view.error.filter(|_| !view.loading) {
                    message(ui, "Couldn’t refresh", error);
                    if button(ui, "Try again") {
                        return Some(Action::Refresh);
                    }
                }
                if view.people.is_empty() {
                    if view.loading {
                        ui.add_space(52.);
                        ui.vertical_centered(|ui| {
                            ui.spinner();
                        });
                    } else if view.error.is_none() {
                        let title = if view.kind == Kind::Followers {
                            "No followers visible"
                        } else {
                            "No accounts visible"
                        };
                        message(ui, title, "X hasn’t shown any accounts in this list.");
                    }
                    return None;
                }
                if people.is_empty() {
                    message(
                        ui,
                        "No matching people",
                        "Try another name, handle or word from a bio.",
                    );
                    if button(ui, "Clear filters") {
                        self.clear_search();
                        self.follows = false;
                    }
                }
                let mut action = None;
                for (i, person) in people.iter().enumerate() {
                    let active = selected == Some(i);
                    let reveal = active && matches!(key, Some(Key::J | Key::K));
                    if active && key == Some(Key::Enter) {
                        action = open(person);
                    }
                    // Avoid laying out a long bio again while it is offscreen.
                    // Width and font scale are part of the height calculation.
                    let w = ui.available_width();
                    let height_id =
                        Id::new((&person.bio, w.to_bits(), ui.pixels_per_point().to_bits()));
                    let y = ui.next_widget_position().y;
                    if !reveal
                        && let Some(&height) = self.heights.get(&height_id)
                        && (y > ui.clip_rect().bottom() || y + height < ui.clip_rect().top())
                    {
                        ui.allocate_space(vec2(w, height));
                        continue;
                    }
                    if row(ui, media, person, active, reveal) {
                        self.selected = Some(identity(person));
                        action = open(person);
                    }
                    self.heights
                        .insert(height_id, ui.next_widget_position().y - y);
                }
                if !view.loading && view.error.is_none() {
                    return action.or(footer(ui, view.progress));
                }
                action
            });
        self.scroll = result.state.offset.y;
        result.inner
    }
}

fn row(ui: &mut Ui, media: &mut Media, person: &Person, selected: bool, reveal: bool) -> bool {
    let author = &person.author;
    let w = ui.available_width();
    let width = w - 116.;
    let bio = person
        .bio
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| crate::timeline::wrapped(ui, s, 15., 20., width, 3, BODY));
    let height = 76. + bio.as_ref().map_or(0., |g| g.size().y + 6.);
    let area = ui.allocate_exact_size(vec2(w, height), Sense::hover()).0;
    if reveal {
        ui.scroll_to_rect(area, None);
    }
    if !ui.is_rect_visible(area) {
        return false;
    }
    let response = ui
        .interact(
            area,
            ui.make_persistent_id(identity(person)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::Button,
            true,
            selected,
            format!("View @{}", author.handle),
        )
    });
    if selected || response.has_focus() {
        box_fill(ui, area, 0, LIGHT);
        box_fill(ui, rect(area.left(), area.top(), 3., height), 1, INK);
    } else if response.hovered() {
        box_fill(ui, area, 0, SIDE);
    }
    avatar(ui, media, author, area.min + vec2(40., 37.), 44.);
    let x = area.left() + 75.;
    let y = area.top() + 26.;
    let name = if author.name.is_empty() {
        &author.handle
    } else {
        &author.name
    };
    let name = text(
        ui,
        x,
        y,
        elide(ui, name, 16., true, width - 24.),
        16.,
        true,
        INK,
    );
    if author.verified {
        verify(ui, pos2(name.right() + 12., y));
    }
    let handle = text(
        ui,
        x,
        y + 21.,
        format!("@{}", author.handle),
        14.5,
        false,
        GREY,
    );
    if person.follows_you {
        let badge = rect(handle.right() + 8., y + 11., 87., 20.);
        box_fill(ui, badge, 5, if selected { LINE } else { LIGHT });
        centered(ui, badge.center(), "Follows you", 12., false, GREY);
    }
    if let Some(galley) = bio {
        ui.painter()
            .galley(pos2(x, area.top() + 62.), galley, tone(ui, BODY));
    }
    glyph(
        ui,
        pos2(area.right() - 22., area.center().y),
        I::ChevronRight,
        16.,
        DIM,
    );
    line(ui, area.left(), area.bottom(), w);
    response.clicked()
}

fn message(ui: &mut Ui, title: &str, detail: &str) {
    ui.add_space(36.);
    ui.vertical_centered(|ui| {
        ui.set_max_width(390.);
        ui.label(
            RichText::new(title)
                .font(font(21., true))
                .color(tone(ui, INK)),
        );
        ui.add_space(8.);
        ui.label(
            RichText::new(detail)
                .font(font(15., false))
                .color(tone(ui, GREY)),
        );
    });
}

fn button(ui: &mut Ui, title: &str) -> bool {
    let area = ui
        .allocate_exact_size(vec2(ui.available_width(), 76.), Sense::hover())
        .0;
    pill(
        ui,
        Rect::from_center_size(area.center(), vec2(192., 38.)),
        title,
        false,
    )
}

fn footer(ui: &mut Ui, status: Progress) -> Option<Action> {
    let title = match status {
        Progress::Ready => "Load more people",
        Progress::Retry => "Try loading more",
        Progress::Resample => "Check this page again",
        Progress::Expired => "Refresh list",
        Progress::Loading | Progress::End | Progress::Limit => {
            let area = ui
                .allocate_exact_size(vec2(ui.available_width(), 76.), Sense::hover())
                .0;
            if status == Progress::Loading {
                Spinner::new()
                    .paint_at(ui, Rect::from_center_size(area.center(), Vec2::splat(20.)));
            } else {
                let message = if status == Progress::Limit {
                    format!("Showing up to {LIMIT} people")
                } else {
                    "End of available accounts".to_owned()
                };
                centered(ui, area.center(), message, 14., false, GREY);
            }
            return None;
        }
    };
    button(ui, title).then_some(if status == Progress::Expired {
        Action::Refresh
    } else {
        Action::More
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Window {
        ctx: Context,
        area: Rect,
        list: List,
        people: Vec<Person>,
        kind: Kind,
        progress: Progress,
        loading: bool,
        error: Option<&'static str>,
    }

    fn key(k: Key, modifiers: Modifiers) -> Vec<Event> {
        [true, false]
            .map(|pressed| Event::Key {
                key: k,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            })
            .into()
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    impl Window {
        fn new(width: f32, count: usize) -> Self {
            let ctx = Context::default();
            configure(&ctx);
            theme(&ctx, width < 600.);
            let people = (1..=count)
                .map(|i| Person {
                    author: zitter_api::Author {
                        id: i.to_string(),
                        name: format!("Artist {i}"),
                        handle: format!("user{i}"),
                        avatar: None,
                        verified: i == 1,
                    },
                    follows_you: i % 2 == 0,
                    bio: (i == 2).then(|| "Makes ceramics in Sydney".into()),
                })
                .collect();
            Self {
                ctx,
                area: rect(76., 0., width, 600.),
                list: List::default(),
                people,
                kind: Kind::Followers,
                progress: Progress::Ready,
                loading: false,
                error: None,
            }
        }

        fn frame(&mut self, events: Vec<Event>) -> (FullOutput, Option<Action>) {
            let mut action = None;
            let input = RawInput {
                screen_rect: Some(rect(0., 0., self.area.right() + 20., self.area.height())),
                events,
                ..Default::default()
            };
            let output = self.ctx.run(input, |ctx| {
                self.list.shortcut(ctx);
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let view = ViewModel {
                        handle: "reader",
                        kind: self.kind,
                        people: &self.people,
                        loading: self.loading,
                        error: self.error,
                        progress: self.progress,
                    };
                    action = self
                        .list
                        .show(ui, self.area, &mut Media::default(), view)
                        .or(action.take());
                });
            });
            (output, action)
        }

        fn find(&mut self, title: &str) -> Pos2 {
            self.frame(vec![])
                .0
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == title => {
                        Some(t.pos + t.galley.size() / 2.)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {title}"))
        }

        fn click(&mut self, title: &str) -> Option<Action> {
            let pos = self.find(title);
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![button(pos, true)]);
            self.frame(vec![button(pos, false)]).1
        }

        fn press(&mut self, k: Key) -> Option<Action> {
            self.frame(key(k, Modifiers::NONE)).1
        }
    }

    #[test]
    fn rows_bios_badges_and_tabs_fit_compact_and_wide_columns() {
        for width in [550., 760.] {
            let mut win = Window::new(width, 3);
            win.people[0].author.name = "An unusually long artist name ".repeat(5);
            let (output, _) = win.frame(vec![]);
            let mut badges = 0;
            for shape in output.shapes {
                if let Shape::Text(t) = shape.shape {
                    assert!(t.pos.x >= win.area.left());
                    assert!(t.pos.x + t.galley.size().x <= win.area.right() + 0.5);
                    badges += usize::from(t.galley.text() == "Follows you");
                }
            }
            assert_eq!(badges, 2);
            assert_eq!(
                win.click("Makes ceramics in Sydney"),
                Some(Action::Open("user2".into()))
            );
            assert_eq!(win.click("@user1"), Some(Action::Open("user1".into())));
            assert_eq!(win.click("Followers"), None);
            assert_eq!(
                win.click("Following"),
                Some(Action::Switch(Kind::Following))
            );
            win.kind = Kind::Following;
            win.frame(vec![]);
            assert!(win.list.selected.is_none());
            assert_eq!(
                win.click("Followers"),
                Some(Action::Switch(Kind::Followers))
            );
        }
    }

    #[test]
    fn search_and_filters_are_local_and_leave_typing_alone() {
        let mut win = Window::new(550., 4);
        let mut events = key(Key::Slash, Modifiers::NONE);
        events.push(Event::Text("/".into()));
        win.frame(events);
        assert!(win.ctx.wants_keyboard_input() && win.list.query.is_empty());
        let mut input = key(Key::J, Modifiers::NONE);
        input.extend(key(Key::R, Modifiers::NONE));
        input.push(Event::Text("CeRaMiCs".into()));
        assert_eq!(win.frame(input).1, None);
        assert!(win.list.selected.is_none());
        win.find("1 of 4 loaded");
        win.find("@user2");
        assert_eq!(win.press(Key::Escape), None);
        assert!(win.list.query.is_empty());
        win.frame(key(Key::F, Modifiers::COMMAND));
        win.frame(vec![Event::Text("@User3".into())]);
        assert_eq!(win.click("@user3"), Some(Action::Open("user3".into())));
        win.click("Follows you");
        win.find("No matching people");
        assert_eq!(win.click("Clear filters"), None);
        win.find("4 loaded");
        win.click("Follows you");
        win.find("2 of 4 loaded");
        win.press(Key::J);
        assert_eq!(win.press(Key::Enter), Some(Action::Open("user2".into())));
        assert_eq!(win.press(Key::Escape), None);
        assert_eq!(win.press(Key::Escape), Some(Action::Back));
    }

    #[test]
    fn keyboard_scroll_and_held_click_do_not_open_replaced_people() {
        let mut win = Window::new(550., 32);
        assert_eq!(win.press(Key::Enter), None);
        for _ in 0..14 {
            win.press(Key::J);
        }
        win.press(Key::K);
        for _ in 0..24 {
            win.frame(vec![]);
        }
        assert!(win.list.scroll > 0.);
        assert_eq!(win.press(Key::Enter), Some(Action::Open("user13".into())));
        let pos = win.find("@user13");
        win.frame(vec![Event::PointerMoved(pos)]);
        win.frame(vec![button(pos, true)]);
        win.people[12].author.handle = "someone_else".into();
        assert_eq!(win.frame(vec![button(pos, false)]).1, None);
        assert_eq!(win.press(Key::Enter), None);
        for invalid in [
            "home",
            "i/bookmarks",
            "abc/status/12",
            "https://example.org",
        ] {
            win.people[0].author.handle = invalid.into();
            assert_eq!(open(&win.people[0]), None);
        }
    }

    #[test]
    fn clearing_a_list_drops_search_undo_and_held_keys_do_not_refresh() {
        let mut win = Window::new(550., 3);
        win.frame(key(Key::F, Modifiers::COMMAND));
        win.frame(vec![Event::Text("Artist".into())]);
        let id = win.list.editor.as_ref().unwrap().1;
        assert!(text_edit::TextEditState::load(&win.ctx, id).is_some());
        win.list = List::default();
        assert!(text_edit::TextEditState::load(&win.ctx, id).is_none());
        assert!(!win.ctx.wants_keyboard_input());
        win.press(Key::J);
        for (k, first) in [
            (Key::R, Action::Refresh),
            (Key::Enter, Action::Open("user1".into())),
        ] {
            let held = key(k, Modifiers::NONE);
            assert_eq!(win.frame(vec![held[0].clone()]).1, Some(first));
            assert_eq!(win.frame(held).1, None);
        }
        assert_eq!(win.press(Key::Enter), Some(Action::Open("user1".into())));
    }

    #[test]
    fn pagination_errors_and_busy_states_require_a_deliberate_action() {
        let mut win = Window::new(760., 1);
        for (step, label, action) in [
            (Progress::Ready, "Load more people", Action::More),
            (Progress::Retry, "Try loading more", Action::More),
            (Progress::Resample, "Check this page again", Action::More),
            (Progress::Expired, "Refresh list", Action::Refresh),
        ] {
            win.progress = step;
            assert_eq!(win.click(label), Some(action));
        }
        win.progress = Progress::Loading;
        assert_eq!(win.press(Key::R), None);
        win.progress = Progress::End;
        win.find("End of available accounts");
        win.progress = Progress::Limit;
        win.find("Showing up to 200 people");
        win.loading = true;
        assert_eq!(win.press(Key::R), None);
        win.find("@user1");
        win.loading = false;
        win.error = Some("A temporary problem");
        assert_eq!(win.click("Try again"), Some(Action::Refresh));
        win.find("@user1");
        win.people.clear();
        win.error = None;
        win.find("No followers visible");
        assert_eq!(win.press(Key::R), Some(Action::Refresh));
    }
}
