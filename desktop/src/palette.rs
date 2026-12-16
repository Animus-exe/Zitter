//! Keyboard and pointer navigation for the native command palette.
use crate::{
    model::{Feed, View},
    style::*,
};
use eframe::egui::*;
use zitter_api::actions::Service;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Close,
    Navigate(View),
    Search,
    Prompt,
    NewFeed,
    Analytics,
    Post,
    Focus,
    Account,
    Settings,
    Open(Service),
}

impl Command {
    fn section(self) -> &'static str {
        match self {
            Self::Navigate(View::Feed(_)) | Self::NewFeed => "Smart feeds",
            Self::Navigate(_) | Self::Settings | Self::Account | Self::Open(_) => "Go to",
            _ => "Quick actions",
        }
    }

    fn shortcut(self) -> Option<&'static str> {
        match self {
            Self::Post => Some("N"),
            Self::Search => Some("/"),
            Self::Prompt => Some("G"),
            Self::Analytics => Some("A"),
            Self::Focus => Some("F"),
            _ => None,
        }
    }
}

struct Entry<'a> {
    command: Command,
    label: &'a str,
    icon: I,
}

/// Rank exact names above prefixes, then labels above keywords. Preserve the
/// original order for equal scores, including duplicate smart feed names.
fn matches<'a>(feeds: &'a [Feed], signed_in: bool, query: &str) -> Vec<Entry<'a>> {
    use Command::*;
    let q = query.trim().to_lowercase();
    let mut entries = Vec::with_capacity(33 + feeds.len());
    let mut add = |command: Command, icon, label: &'a str, aliases: &str| {
        let rank = if q.is_empty() {
            0
        } else {
            let name = label.to_lowercase();
            if name == q {
                0
            } else if name.starts_with(&q) {
                1
            } else if name.contains(&q) {
                2
            } else if q.split_whitespace().all(|word| name.contains(word)) {
                3
            } else {
                let hints = format!("{} {}", command.section(), aliases).to_lowercase();
                let keywords = hints.split(|c: char| c.is_whitespace() || c == ',');
                if !q.split_whitespace().all(|word| {
                    name.contains(word) || keywords.clone().any(|k| k.starts_with(word))
                }) {
                    return;
                }
                4
            }
        };
        entries.push((
            rank,
            Entry {
                command,
                label,
                icon,
            },
        ));
    };
    add(
        Post,
        I::Feather,
        "New draft",
        "compose write post tweet create",
    );
    add(
        Search,
        I::Search,
        "Search this view",
        "find filter paste link",
    );
    if crate::grok::AVAILABLE {
        add(
            Prompt,
            I::Sparkles,
            "Grok prompt editor",
            "prepare draft edit question",
        );
    }
    add(
        Analytics,
        I::ChartNoAxesCombined,
        "Analytics",
        "local insights stats activity export csv",
    );
    add(
        Focus,
        I::Focus,
        "Toggle focus mode",
        "reading distraction free",
    );
    add(
        Navigate(View::Timeline),
        I::House,
        "Home",
        "timeline following for you",
    );
    add(Navigate(View::Mentions), I::AtSign, "Mentions", "replies");
    add(
        Navigate(View::Saved),
        I::Bookmark,
        "Bookmarks",
        "local saved",
    );
    add(
        Navigate(View::Drafts),
        I::FilePenLine,
        "Drafts",
        "unpublished",
    );
    add(Navigate(View::Profile), I::UserRound, "Profile", "my posts");
    add(
        Account,
        I::CircleUserRound,
        if signed_in {
            "Account"
        } else {
            "Account and public feeds"
        },
        "sign in login connect",
    );
    add(
        Settings,
        I::Settings,
        "Settings",
        "preferences filters muted dark theme",
    );
    for (i, feed) in feeds.iter().enumerate() {
        add(Navigate(View::Feed(i)), I::Hash, &feed.name, &feed.terms);
    }
    add(NewFeed, I::Plus, "New smart feed", "create keyword filter");
    if signed_in {
        add(
            Open(Service::Chat),
            I::MessageCircle,
            "Chat",
            "messages direct dms inbox",
        );
        add(
            Open(Service::Notifications),
            I::Bell,
            "Notifications",
            "alerts",
        );
        add(Open(Service::Explore), I::Compass, "Explore", "discover");
        add(
            Open(Service::Lists),
            I::List,
            "Lists",
            "x lists subscribed timelines",
        );
    }
    entries.sort_by_key(|(rank, _)| *rank);
    entries.into_iter().map(|(_, entry)| entry).collect()
}

#[derive(Default)]
pub struct Palette {
    query: String,
    selected: usize,
    reset_scroll: bool,
}

impl Palette {
    pub fn open(&mut self) {
        self.query.clear();
        self.selected = 0;
        self.reset_scroll = true;
    }

    pub fn show_feeds(&mut self) {
        self.query = "smart feeds".into();
    }
    pub fn show(&mut self, ctx: &Context, feeds: &[Feed], signed_in: bool) -> Option<Command> {
        let id = Id::new("command-palette");
        // The initial view fits two section headings and eight or nine full rows.
        let rows = if ctx.content_rect().height() < 660. {
            8.
        } else {
            9.
        };
        const HEADER: f32 = 66.;
        const SECTION: f32 = 36.;
        const ROW: f32 = 44.;
        const FOOTER: f32 = 48.;
        let height = HEADER + 2. * SECTION + rows * ROW + FOOTER;
        let width = (ctx.content_rect().width() - 64.).clamp(300., 574.);
        let modal = Modal::new(id)
            .area(Modal::default_area(id).default_size(vec2(width, height)))
            .backdrop_color(Color32::from_black_alpha(
                if ctx.style().visuals.dark_mode {
                    145
                } else {
                    82
                },
            ))
            .frame(
                Frame::NONE
                    .fill(ctx.style().visuals.window_fill)
                    .corner_radius(21),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.;
                // Keep the query editor from consuming navigation or Return.
                let (up, down, enter, moved) = ui.input_mut(|i| {
                    (
                        i.consume_key(Modifiers::NONE, Key::ArrowUp),
                        i.consume_key(Modifiers::NONE, Key::ArrowDown),
                        i.consume_key(Modifiers::NONE, Key::Enter),
                        i.smooth_scroll_delta.y != 0.
                            || i.events.iter().any(|e| matches!(e, Event::PointerMoved(_))),
                    )
                });
                let (header, _) = ui.allocate_exact_size(vec2(width, HEADER), Sense::hover());
                let cy = header.center().y;
                glyph(ui, pos2(header.left() + 33., cy), I::Search, 21., INK);
                let esc = rect(header.right() - 62., cy - 13., 40., 26.);
                let dismiss = hit(ui, esc);
                keycap(ui, esc, "Esc", dismiss.hovered());
                let input_id = id.with("query");
                ui.memory_mut(|m| m.request_focus(input_id));
                let edit = TextEdit::singleline(&mut self.query)
                    .id(input_id)
                    .hint_text(
                        RichText::new("Search commands or smart feeds").color(tone(ui, GREY)),
                    )
                    .font(font(18.5, false))
                    .char_limit(128)
                    .frame(false)
                    .margin(0)
                    .desired_width(f32::INFINITY);
                let input = ui.place(rect(header.left() + 57., cy - 14., width - 132., 28.), edit);
                line(ui, header.left(), header.bottom(), width);

                let reset = input.changed() || self.reset_scroll;
                self.reset_scroll = false;
                let items = matches(feeds, signed_in, &self.query);
                let n = items.len();
                if reset || self.selected >= n {
                    self.selected = 0;
                }
                if n > 0 && (up || down) {
                    self.selected = if up {
                        (self.selected + n - 1) % n
                    } else {
                        (self.selected + 1) % n
                    };
                }
                let mut next = self.selected;
                let mut picked = None;
                let mut scroll = ScrollArea::vertical()
                    .id_salt("palette-list")
                    .animated(false)
                    .max_height(height - HEADER - FOOTER)
                    .auto_shrink([false, false]);
                if reset {
                    scroll = scroll.vertical_scroll_offset(0.);
                }
                scroll.show(ui, |ui| {
                    if n == 0 {
                        let p = ui.clip_rect().center();
                        glyph(ui, p - vec2(0., 40.), I::SearchX, 30., INK);
                        centered(ui, p, "No matching commands", 19., true, INK);
                        centered(
                            ui,
                            p + vec2(0., 26.),
                            "Try an action, feed name or keyword.",
                            14.,
                            false,
                            GREY,
                        );
                    }
                    let mut previous = "";
                    for (i, entry) in items.iter().enumerate() {
                        let section = if self.query.trim().is_empty() {
                            entry.command.section()
                        } else {
                            "Results"
                        };
                        if section != previous {
                            let (r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), SECTION),
                                Sense::hover(),
                            );
                            text(
                                ui,
                                r.left() + 23.,
                                r.center().y + 2.,
                                section,
                                13.,
                                true,
                                GREY,
                            );
                            previous = section;
                        }
                        let (r, response) =
                            ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                        let response = response.on_hover_cursor(CursorIcon::PointingHand);
                        if response.clicked() {
                            picked = Some(entry.command);
                        }
                        // A stationary pointer over the list must not steal a keyboard selection.
                        if moved && !up && !down && !reset && response.hovered() {
                            next = i;
                        }
                        if i == self.selected && (up || down) {
                            if i == 0 {
                                ui.scroll_to_rect(
                                    r.translate(vec2(0., -SECTION)),
                                    Some(Align::TOP),
                                );
                            } else {
                                response.scroll_to_me(None);
                            }
                        }
                        if ui.is_rect_visible(r) {
                            draw_entry(ui, r, entry, i == self.selected);
                        }
                    }
                });
                if next != self.selected {
                    self.selected = next;
                    ui.ctx().request_repaint();
                }
                let (footer, _) = ui.allocate_exact_size(vec2(width, FOOTER), Sense::hover());
                draw_footer(ui, footer, n);
                border(ui, header.union(footer), 21, LINE);
                if dismiss.clicked() {
                    return Some(Command::Close);
                }
                if enter && n != 0 {
                    return Some(items[self.selected].command);
                }
                picked
            });
        if modal.should_close() {
            Some(Command::Close)
        } else {
            modal.inner
        }
    }
}

fn keycap(ui: &Ui, r: Rect, label: &str, active: bool) {
    if active {
        box_fill(ui, r, 7, PRESSED);
    } else {
        box_fill(ui, r, 7, SIDE);
        border(ui, r, 7, LINE);
    }
    centered(
        ui,
        r.center(),
        label,
        12.5,
        true,
        if active { WHITE } else { GREY },
    );
}

fn draw_entry(ui: &Ui, r: Rect, entry: &Entry<'_>, selected: bool) {
    let y = r.center().y;
    if selected {
        box_fill(ui, r.shrink2(vec2(10., 1.)), 12, INK);
    }
    let icon_color = if selected { WHITE } else { GREY };
    let ink = if selected { WHITE } else { INK };
    glyph(ui, pos2(r.left() + 33., y), entry.icon, 19., icon_color);
    let label = elide(ui, entry.label, 16., selected, r.width() - 166.);
    text(ui, r.left() + 57., y, label, 16., selected, ink);
    if let Some(key) = entry.command.shortcut() {
        let width = if key.chars().count() > 1 { 48. } else { 26. };
        keycap(
            ui,
            rect(r.right() - 23. - width, y - 12., width, 24.),
            key,
            selected,
        );
    } else if matches!(entry.command, Command::Open(_)) {
        glyph(
            ui,
            pos2(r.right() - 34., y),
            I::ArrowUpRight,
            17.,
            icon_color,
        );
    } else if matches!(entry.command, Command::Navigate(View::Feed(_))) {
        text(
            ui,
            r.right() - 94.,
            y,
            "Smart feed",
            12.5,
            false,
            icon_color,
        );
    }
}

fn draw_footer(ui: &Ui, r: Rect, n: usize) {
    line(ui, r.left(), r.top(), r.width());
    let x = r.left() + 23.;
    let y = r.center().y;
    for (dx, icon) in [
        (0., I::ArrowUp),
        (28., I::ArrowDown),
        (116., I::CornerDownLeft),
    ] {
        let key = rect(x + dx, y - 11., 24., 22.);
        box_fill(ui, key, 6, SIDE);
        border(ui, key, 6, LINE);
        glyph(ui, key.center(), icon, 13., GREY);
    }
    text(ui, x + 60., y, "Move", 13., false, GREY);
    text(ui, x + 148., y, "Select", 13., false, GREY);
    if r.width() < 346. {
        return;
    }
    let count = if n == 1 {
        "1 command".to_owned()
    } else {
        format!("{n} commands")
    };
    ui.painter().text(
        pos2(r.right() - 23., y),
        Align2::RIGHT_CENTER,
        count,
        font(13., false),
        tone(ui, GREY),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_only_lists_supported_native_destinations_once() {
        let public = matches(&[], false, "");
        assert!(
            public
                .iter()
                .all(|e| !matches!(e.command, Command::Open(_)))
        );
        let signed = matches(&[], true, "");
        assert_eq!(signed.len(), public.len() + 4);
        for (query, command) in [
            ("messages", Command::Open(Service::Chat)),
            ("alerts", Command::Open(Service::Notifications)),
            ("explore", Command::Open(Service::Explore)),
            ("lists", Command::Open(Service::Lists)),
            ("analytics", Command::Analytics),
            ("bookmarks", Command::Navigate(View::Saved)),
            ("drafts", Command::Navigate(View::Drafts)),
            ("compose", Command::Post),
            ("settings", Command::Settings),
        ] {
            let found = matches(&[], true, query);
            assert_eq!(found.len(), 1, "{query}");
            assert_eq!(found[0].command, command, "{query}");
        }
        for unsupported in [
            "grok",
            "website",
            "premium",
            "scheduled",
            "creator",
            "compose on X",
        ] {
            assert!(matches(&[], true, unsupported).is_empty(), "{unsupported}");
        }
    }

    #[test]
    fn feed_search_handles_names_keywords_and_original_indices() {
        let feeds = [
            Feed {
                name: "Writing".into(),
                terms: "novel, zürich".into(),
            },
            Feed {
                name: "Zürich".into(),
                terms: "Swiss, design".into(),
            },
        ];
        let entries = matches(&feeds, false, " ZÜRICH ");
        assert_eq!(entries[0].command, Command::Navigate(View::Feed(1)));
        assert_eq!(entries[1].command, Command::Navigate(View::Feed(0)));
        assert_eq!(
            matches(&feeds, false, "smart design")[0].command,
            Command::Navigate(View::Feed(1))
        );
        assert!(matches(&feeds, false, "unmatched").is_empty());
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            pressed: true,
            repeat: false,
            physical_key: None,
            modifiers: Modifiers::NONE,
        }
    }

    fn frame(ctx: &Context, p: &mut Palette, events: Vec<Event>) -> Option<Command> {
        let mut result = None;
        let output = ctx.run(
            RawInput {
                screen_rect: Some(rect(0., 0., 700., 600.)),
                events,
                ..Default::default()
            },
            |ctx| {
                result = p.show(ctx, &[], true);
            },
        );
        assert!(!output.shapes.is_empty());
        result
    }

    #[test]
    fn keyboard_wrap_filter_return_and_dismiss_in_both_themes() {
        for dark in [false, true] {
            let ctx = Context::default();
            configure(&ctx);
            theme(&ctx, dark);
            let mut p = Palette::default();
            p.open();
            frame(&ctx, &mut p, vec![]);
            frame(&ctx, &mut p, vec![key(Key::ArrowUp)]);
            assert_eq!(p.selected, matches(&[], true, "").len() - 1);
            frame(&ctx, &mut p, vec![key(Key::ArrowDown)]);
            assert_eq!(p.selected, 0);
            frame(&ctx, &mut p, vec![Event::Text("analytics".into())]);
            assert_eq!(p.query, "analytics");
            frame(&ctx, &mut p, vec![key(Key::ArrowDown)]);
            assert_eq!(
                frame(&ctx, &mut p, vec![key(Key::Enter)]),
                Some(Command::Analytics)
            );
            p.open();
            frame(&ctx, &mut p, vec![Event::Text("unmatched".into())]);
            assert_eq!(frame(&ctx, &mut p, vec![key(Key::Enter)]), None);
            assert_eq!(
                frame(&ctx, &mut p, vec![key(Key::Escape)]),
                Some(Command::Close)
            );
        }
    }

    #[test]
    fn mouse_hover_and_click_select_a_command() {
        let ctx = Context::default();
        configure(&ctx);
        let mut p = Palette::default();
        p.open();
        frame(&ctx, &mut p, vec![]);
        frame(&ctx, &mut p, vec![]);
        let panel = ctx
            .memory(|m| m.area_rect(Id::new("command-palette")))
            .unwrap();
        assert!(rect(0., 0., 700., 600.).contains_rect(panel));
        let pos = panel.min + vec2(110., 62. + 34. + 42. + 21.);
        frame(&ctx, &mut p, vec![Event::PointerMoved(pos)]);
        assert_eq!(p.selected, 1);
        frame(&ctx, &mut p, vec![key(Key::ArrowDown)]);
        frame(&ctx, &mut p, vec![]);
        assert_eq!(p.selected, 2);
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, &mut p, vec![button(true)]);
        assert_eq!(
            frame(&ctx, &mut p, vec![button(false)]),
            Some(Command::Search)
        );
    }
}
