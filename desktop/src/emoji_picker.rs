//! A local picker shared by the Home composer, post editor and Chat.
//! Search terms belong to the popup. Only choosing a glyph edits a draft.
use super::*;
use eframe::egui::text::{CCursor, CCursorRange};
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroizing;

const COLUMNS: usize = 8;
const WIDTH: f32 = 320.;
const CELL: f32 = WIDTH / COLUMNS as f32;
const ROWS: usize = 3;

#[derive(Default, Clone)]
struct Picker {
    query: Zeroizing<String>,
    group: usize,
    selected: usize,
}

// Egui cursor offsets count Unicode scalar values. A cursor inside a joined
// sequence should insert after it. A selection should replace whole glyphs.
fn replace(text: &mut String, cursor: CCursorRange, glyph: &str) -> CCursorRange {
    let range = cursor.as_sorted_char_range();
    let mut start = text.len();
    let mut end = text.len();
    let mut chars = 0;
    for (byte, cluster) in text.grapheme_indices(true) {
        let next = chars + cluster.chars().count();
        if start == text.len() && (chars >= range.start || !range.is_empty() && next > range.start)
        {
            start = byte;
        }
        if chars >= range.end {
            end = byte;
            break;
        }
        chars = next;
    }
    text.replace_range(start..end, glyph);
    CCursorRange::one(CCursor::new(text[..start + glyph.len()].chars().count()))
}

fn insert(ctx: &Context, input: Id, text: &mut String, glyph: &str) {
    let mut state = TextEdit::load_state(ctx, input).unwrap_or_default();
    let cursor = state
        .cursor
        .char_range()
        .unwrap_or_else(|| CCursorRange::one(CCursor::new(text.chars().count())));
    let mut history = state.undoer();
    history.add_undo(&(cursor, text.clone()));
    let next = replace(text, cursor, glyph);
    history.feed_state(ctx.input(|i| i.time), &(next, text.clone()));
    state.set_undoer(history);
    state.cursor.set_char_range(Some(next));
    state.store(ctx, input);
}

fn control(ui: &Ui, id: Id, area: Rect, label: &str) -> Response {
    let response = ui
        .interact(area, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    if response.hovered() || response.has_focus() {
        box_fill(ui, area, 12, LIGHT);
    }
    response
}

// A conversation can close or lose access while the popup is open. Clear
// the search editor and its shared undo stack before reusing its ID.
pub(super) fn discard(ctx: &Context, input: Id) {
    let id = input.with("emoji-picker");
    let search = id.with("search");
    Popup::close_id(ctx, id);
    ctx.memory_mut(|memory| memory.surrender_focus(search));
    if let Some(mut editor) = TextEdit::load_state(ctx, search) {
        editor.clear_undoer();
    }
    ctx.data_mut(|d| {
        d.remove::<text_edit::TextEditState>(search);
        d.remove::<Picker>(id);
    });
}

pub(super) fn button(ui: &mut Ui, center: Pos2, input: Id, text: &mut String) -> bool {
    let id = input.with("emoji-picker");
    let search = id.with("search");
    let area = Rect::from_center_size(center, Vec2::splat(34.));
    let open = Popup::is_id_open(ui.ctx(), id);
    let trigger = control(ui, id.with("trigger"), area, "Add emoji").on_hover_text("Add emoji");
    glyph(ui, center, I::Smile, 19., INK);
    let prior = ui.data_mut(|d| d.remove_temp::<Picker>(id));
    if !open {
        if prior.is_some() {
            discard(ui.ctx(), input);
        }
        if !trigger.clicked() {
            return false;
        }
    }
    let mut state = prior.filter(|_| open).unwrap_or_default();
    let frame = Frame::NONE
        .fill(tone(ui, WHITE))
        .stroke(Stroke::new(1., tone(ui, STROKE)))
        .corner_radius(18)
        .inner_margin(10)
        .shadow(ui.visuals().popup_shadow);
    let result = Popup::from_toggle_button_response(&trigger)
        .id(id)
        .width(WIDTH + 22.)
        .gap(6.)
        .frame(frame)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| state.show(ui, search, !open))
        .and_then(|output| output.inner);
    if let Some(item) = result {
        insert(ui.ctx(), input, text, item);
        Popup::close_id(ui.ctx(), id);
    }
    if Popup::is_id_open(ui.ctx(), id) {
        ui.data_mut(|d| d.insert_temp(id, state));
    } else {
        discard(ui.ctx(), input);
        if result.is_some() || trigger.clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
            ui.memory_mut(|m| m.request_focus(input));
            ui.ctx().request_repaint();
        }
    }
    result.is_some()
}

type Item = (&'static str, &'static str);

impl Picker {
    fn matches(&self) -> Vec<Item> {
        let query = self.query.trim().trim_matches(':').trim().to_lowercase();
        if query.is_empty() {
            return GROUPS[self.group].2.to_vec();
        }
        let favorite = match query.as_str() {
            "heart" => "❤️",
            "joy" | "lol" => "😂",
            "rofl" => "🤣",
            "+1" | "like" | "thumbsup" => "👍",
            "-1" | "dislike" | "thumbsdown" => "👎",
            "party" => "🎉",
            _ => "",
        };
        let mut choices: Vec<_> = GROUPS
            .iter()
            .flat_map(|(_, _, items)| items.iter().copied())
            .filter(|(emoji, names)| {
                *emoji == favorite
                    || *emoji == query
                    || query.split_whitespace().all(|term| names.contains(term))
            })
            .collect();
        choices.sort_by_key(|(glyph, name)| *glyph != favorite && *name != query);
        choices
    }

    fn show(&mut self, ui: &mut Ui, search: Id, opening: bool) -> Option<&'static str> {
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let row = |ui: &mut Ui, height| {
            ui.allocate_exact_size(vec2(WIDTH, height), Sense::hover())
                .0
        };
        let bar = row(ui, 38.);
        box_fill(ui, bar, 19, SIDE);
        border(ui, bar, 19, STROKE);
        glyph(ui, bar.left_center() + vec2(19., 0.), I::Search, 16., GREY);
        let edit = rect(bar.left() + 35., bar.top() + 9., WIDTH - 71., 21.);
        let field = ui.put(
            edit,
            TextEdit::singleline(&mut *self.query)
                .id(search)
                .font(font(15., false))
                .frame(false)
                .margin(0)
                .layouter(&mut crate::style::edit_layout(15.))
                .return_key(None)
                .char_limit(48)
                .hint_text("Search emoji"),
        );
        if opening {
            field.request_focus();
        }
        let mut reset = opening || field.changed();
        if !self.query.is_empty() {
            let p = bar.right_center() - vec2(19., 0.);
            let clear = control(
                ui,
                search.with("clear"),
                Rect::from_center_size(p, Vec2::splat(28.)),
                "Clear search",
            );
            glyph(ui, p, I::X, 16., GREY);
            if clear.clicked() {
                self.query.clear();
                field.request_focus();
                reset = true;
            }
        }
        ui.add_space(4.);
        let tabs = row(ui, CELL);
        line(ui, tabs.left(), tabs.bottom() - 1., tabs.width());
        for (index, (name, icon, _)) in GROUPS.iter().enumerate() {
            let r = rect(tabs.left() + index as f32 * CELL, tabs.top(), CELL, CELL);
            let tab = control(ui, search.with(index), r.shrink(2.), name).on_hover_text(*name);
            if tab.clicked() {
                self.group = index;
                self.query.clear();
                field.request_focus();
                reset = true;
            }
            let active = self.query.is_empty() && index == self.group;
            glyph(
                ui,
                r.center(),
                *icon,
                18.,
                if active || tab.hovered() { INK } else { GREY },
            );
            if active {
                box_fill(
                    ui,
                    rect(r.center().x - 12., r.bottom() - 3., 24., 3.),
                    2,
                    INK,
                );
            }
        }
        let title = row(ui, 32.);
        text(
            ui,
            title.left() + 7.,
            title.center().y,
            if self.query.is_empty() {
                GROUPS[self.group].0
            } else {
                "Search results"
            },
            14.,
            true,
            INK,
        );
        let results = self.matches();
        let mut grid = ScrollArea::vertical()
            .id_salt(search.with("grid"))
            .auto_shrink([false, false])
            .max_height(ROWS as f32 * CELL);
        if reset {
            self.selected = 0;
            grid = grid.vertical_scroll_offset(0.);
        }
        let mut accept = false;
        if !opening && field.has_focus() {
            let last = self.selected;
            let key = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
            // Keep left and right for moving the search caret. Up and down
            // visit every match, even when all matches fit on one row.
            let step = if self.query.is_empty() { COLUMNS } else { 1 };
            if key(Key::ArrowDown) {
                self.selected += step;
            }
            if key(Key::ArrowUp) {
                self.selected = self.selected.saturating_sub(step);
            }
            if self.query.is_empty() {
                if key(Key::ArrowRight) {
                    self.selected += 1;
                }
                if key(Key::ArrowLeft) {
                    self.selected = self.selected.saturating_sub(1);
                }
            }
            self.selected = self.selected.min(results.len().saturating_sub(1));
            if last != self.selected {
                let row = (self.selected / COLUMNS).saturating_sub(ROWS - 1);
                grid = grid.vertical_scroll_offset(row as f32 * CELL);
            }
            accept = key(Key::Enter);
        }
        let mut chosen = None;
        let mut preview = self.selected;
        if results.is_empty() {
            let empty = row(ui, ROWS as f32 * CELL);
            centered(ui, empty.center(), "No emoji found", 15., false, GREY);
        } else {
            grid.show_rows(ui, CELL, results.len().div_ceil(COLUMNS), |ui, rows| {
                for i in rows {
                    let r = row(ui, CELL);
                    for j in 0..COLUMNS {
                        let index = i * COLUMNS + j;
                        let Some(&(emoji, name)) = results.get(index) else {
                            break;
                        };
                        let cell = rect(r.left() + j as f32 * CELL, r.top(), CELL, CELL).shrink(1.);
                        let button = control(ui, search.with(emoji), cell, name);
                        if field.has_focus() && self.selected == index {
                            border(ui, cell, 10, STROKE);
                        }
                        centered(ui, cell.center(), emoji, 24., false, INK);
                        if button.hovered() || button.has_focus() {
                            preview = index;
                        }
                        if button.clicked() {
                            chosen = Some(emoji);
                        }
                    }
                }
            });
        }
        let footer = row(ui, 35.);
        line(ui, footer.left(), footer.top() + 3., WIDTH);
        if let Some(&(emoji, name)) = results.get(preview) {
            let y = footer.center().y + 3.;
            centered(ui, pos2(footer.left() + 19., y), emoji, 20., false, INK);
            text(ui, footer.left() + 40., y, name, 14., false, BODY);
            if field.has_focus() && preview == self.selected {
                let key = rect(footer.right() - 53., y - 11., 49., 22.);
                border(ui, key, 6, STROKE);
                centered(ui, key.center(), "Enter", 12., false, GREY);
            }
        }
        if accept {
            results.get(self.selected).map(|item| item.0)
        } else {
            chosen
        }
    }
}

const GROUPS: [(&str, I, &[Item]); COLUMNS] = [
    (
        "Smileys",
        I::Smile,
        &[
            ("😀", "grinning happy smile"),
            ("😃", "smiling face"),
            ("😄", "smiling eyes"),
            ("😁", "big grin"),
            ("😂", "tears of joy laughing"),
            ("🤣", "rolling on the floor laughing"),
            ("😅", "nervous smile with sweat"),
            ("😊", "blush smile"),
            ("😉", "wink"),
            ("😍", "heart eyes"),
            ("🥰", "smiling with hearts"),
            ("😘", "blowing a kiss"),
            ("😎", "cool sunglasses"),
            ("🤩", "star struck"),
            ("🥳", "partying face"),
            ("😇", "angel halo"),
            ("🤔", "thinking"),
            ("🫡", "salute"),
            ("🤗", "hug"),
            ("🫠", "melting"),
            ("😏", "smirk"),
            ("🤭", "hand over mouth"),
            ("🫣", "peeking"),
            ("😬", "grimace"),
            ("🤪", "silly"),
            ("😜", "winking tongue"),
            ("😋", "delicious"),
            ("😌", "relieved"),
            ("🥹", "holding back tears"),
            ("🥺", "pleading"),
            ("😢", "sad crying"),
            ("😭", "loudly crying"),
            ("🙃", "upside down"),
            ("😩", "weary"),
            ("😴", "sleepy"),
            ("🙄", "eye roll"),
            ("😐", "neutral"),
            ("😒", "unamused"),
            ("😮", "surprised"),
            ("😳", "flushed"),
            ("🤯", "mind blown"),
            ("😱", "screaming"),
            ("😤", "steam"),
            ("😡", "angry"),
            ("🤬", "cursing"),
            ("🤡", "clown"),
            ("💀", "skull"),
            ("👻", "ghost"),
        ],
    ),
    (
        "People",
        I::Hand,
        &[
            ("👋", "waving hand hello"),
            ("👍", "thumbs up like"),
            ("👎", "thumbs down dislike"),
            ("👏", "clapping hands"),
            ("🙌", "hands raised"),
            ("🫶", "heart hands"),
            ("🤝", "handshake"),
            ("🙏", "prayer thanks"),
            ("💪", "flex muscle"),
            ("✌️", "peace victory"),
            ("🤞", "fingers crossed"),
            ("🤟", "love you"),
            ("🤘", "rock on"),
            ("👌", "ok hand"),
            ("🤌", "pinched fingers"),
            ("🫰", "finger heart"),
            ("👀", "eyes"),
            ("👁️", "eye"),
            ("🤷", "shrug"),
            ("🤦", "facepalm"),
            ("👩‍💻", "woman coding laptop"),
            ("👨‍💻", "man coding laptop"),
            ("🧑‍🚀", "astronaut space"),
            ("👨‍👩‍👧‍👦", "family"),
            ("👋🏻", "wave light skin"),
            ("👋🏼", "wave medium light skin"),
            ("👋🏽", "wave medium skin"),
            ("👋🏾", "wave medium dark skin"),
            ("👋🏿", "wave dark skin"),
            ("🤙", "call me"),
            ("👊", "fist bump"),
            ("✊", "raised fist"),
            ("👍🏻", "thumbs up light"),
            ("👍🏼", "thumbs up medium light"),
            ("👍🏽", "thumbs up medium"),
            ("👍🏾", "thumbs up medium dark"),
            ("👍🏿", "thumbs up dark"),
            ("👩🏽‍💻", "woman developer"),
            ("💅", "nail polish"),
            ("🫵", "pointing at you"),
        ],
    ),
    (
        "Animals and nature",
        I::Cat,
        &[
            ("🐶", "dog"),
            ("🐱", "cat"),
            ("🐭", "mouse"),
            ("🐰", "rabbit"),
            ("🦊", "fox"),
            ("🐻", "bear"),
            ("🐼", "panda"),
            ("🐨", "koala"),
            ("🐸", "frog"),
            ("🐵", "monkey"),
            ("🦁", "lion"),
            ("🐯", "tiger"),
            ("🐴", "horse"),
            ("🦄", "unicorn"),
            ("🐝", "bee"),
            ("🦋", "butterfly"),
            ("🐦", "bird"),
            ("🐧", "penguin"),
            ("🦅", "eagle"),
            ("🦉", "owl"),
            ("🐙", "octopus"),
            ("🐬", "dolphin"),
            ("🐳", "whale"),
            ("🦈", "shark"),
            ("🌸", "cherry blossom"),
            ("🌹", "rose"),
            ("🌻", "sunflower"),
            ("🌱", "sprout"),
            ("🍀", "lucky clover"),
            ("🌴", "palm tree"),
            ("🌵", "cactus"),
            ("🍄", "mushroom"),
        ],
    ),
    (
        "Food and drink",
        I::Pizza,
        &[
            ("🍎", "red apple"),
            ("🍉", "watermelon"),
            ("🍌", "banana"),
            ("🍓", "strawberry"),
            ("🥑", "avocado"),
            ("🌽", "corn"),
            ("🍇", "grapes"),
            ("🍊", "orange"),
            ("🍕", "pizza"),
            ("🍔", "burger"),
            ("🍟", "fries"),
            ("🌮", "taco"),
            ("🍜", "noodles ramen"),
            ("🍣", "sushi"),
            ("🍿", "popcorn"),
            ("🥐", "croissant"),
            ("🍩", "donut"),
            ("🍰", "cake"),
            ("🍫", "chocolate"),
            ("🍦", "ice cream"),
            ("☕", "coffee"),
            ("🍵", "tea"),
            ("🍺", "beer"),
            ("🥂", "cheers"),
        ],
    ),
    (
        "Activities",
        I::Trophy,
        &[
            ("⚽", "soccer football"),
            ("🏀", "basketball"),
            ("🏈", "american football"),
            ("⚾", "baseball"),
            ("🎾", "tennis"),
            ("🏉", "rugby"),
            ("🏏", "cricket"),
            ("🏐", "volleyball"),
            ("🏆", "trophy winner"),
            ("🥇", "gold medal"),
            ("🥈", "silver medal"),
            ("🥉", "bronze medal"),
            ("🎮", "game controller"),
            ("🎯", "target"),
            ("🎲", "dice"),
            ("♟️", "chess"),
            ("🎸", "guitar"),
            ("🎤", "microphone"),
            ("🎧", "headphones"),
            ("🎵", "music note"),
            ("🎨", "art palette"),
            ("🎬", "movie"),
            ("📷", "camera"),
            ("💻", "computer laptop"),
        ],
    ),
    (
        "Travel and places",
        I::Plane,
        &[
            ("🚀", "rocket space"),
            ("✈️", "airplane travel"),
            ("🚗", "car"),
            ("🏎️", "racing"),
            ("🚲", "bicycle"),
            ("🚂", "train"),
            ("🚢", "ship"),
            ("🛸", "ufo"),
            ("🏡", "home"),
            ("🏙️", "city"),
            ("🏖️", "beach"),
            ("🏝️", "island"),
            ("⛰️", "mountain"),
            ("🌋", "volcano"),
            ("🌊", "wave ocean"),
            ("🌍", "world earth"),
            ("☀️", "sun"),
            ("🌙", "moon"),
            ("🌈", "rainbow"),
            ("☁️", "cloud"),
            ("⚡", "lightning"),
            ("❄️", "snowflake"),
            ("☔", "rain"),
            ("🌅", "sunrise"),
        ],
    ),
    (
        "Hearts and symbols",
        I::Heart,
        &[
            ("❤️", "red heart love"),
            ("🧡", "orange heart"),
            ("💛", "yellow heart"),
            ("💚", "green heart"),
            ("💙", "blue heart"),
            ("💜", "purple heart"),
            ("🖤", "black heart"),
            ("🤍", "white heart"),
            ("🩷", "pink heart"),
            ("🤎", "brown heart"),
            ("💕", "two hearts"),
            ("💔", "broken heart"),
            ("❤️‍🔥", "heart on fire"),
            ("❤️‍🩹", "healing heart"),
            ("💘", "cupid"),
            ("💯", "hundred"),
            ("🔥", "fire"),
            ("✨", "sparkles"),
            ("⭐", "star"),
            ("💥", "boom"),
            ("💎", "diamond"),
            ("🎉", "party popper"),
            ("🎂", "birthday cake"),
            ("🎁", "gift"),
            ("✅", "check mark"),
            ("❌", "cross"),
            ("⚠️", "warning"),
            ("❓", "question"),
            ("‼️", "exclamation"),
            ("🔔", "bell"),
            ("📌", "pin"),
            ("🔗", "link"),
        ],
    ),
    (
        "Flags",
        I::Flag,
        &[
            ("🇦🇺", "australia flag"),
            ("🇳🇿", "new zealand flag"),
            ("🇺🇸", "usa united states flag"),
            ("🇨🇦", "canada flag"),
            ("🇬🇧", "uk united kingdom flag"),
            ("🇮🇪", "ireland flag"),
            ("🇪🇺", "european union flag"),
            ("🇺🇳", "united nations flag"),
            ("🇯🇵", "japan flag"),
            ("🇰🇷", "south korea flag"),
            ("🇮🇳", "india flag"),
            ("🇨🇳", "china flag"),
            ("🇸🇬", "singapore flag"),
            ("🇵🇭", "philippines flag"),
            ("🇮🇩", "indonesia flag"),
            ("🇹🇭", "thailand flag"),
            ("🇪🇸", "spain flag"),
            ("🇩🇪", "germany flag"),
            ("🇫🇷", "france flag"),
            ("🇮🇹", "italy flag"),
            ("🇧🇷", "brazil flag"),
            ("🇲🇽", "mexico flag"),
            ("🇿🇦", "south africa flag"),
            ("🏳️‍🌈", "pride rainbow flag"),
        ],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn range(x: usize, y: usize) -> CCursorRange {
        CCursorRange::two(CCursor::new(x), CCursor::new(y))
    }

    #[test]
    fn catalog_is_searchable_and_uses_one_glyph_per_choice() {
        let mut glyphs = HashSet::new();
        for (_, _, items) in GROUPS {
            for &(glyph, name) in items {
                assert!(glyphs.insert(glyph));
                assert_eq!(glyph.graphemes(true).count(), 1, "{name}");
                assert!(!name.is_empty());
            }
        }
        for (term, expected) in [
            (":thumbsup:", "👍"),
            ("heart", "❤️"),
            ("fire", "🔥"),
            ("🇦🇺", "🇦🇺"),
            ("australia flag", "🇦🇺"),
            (":ROCKET:", "🚀"),
            ("heart on fire", "❤️‍🔥"),
            ("developer", "👩🏽‍💻"),
        ] {
            let picker = Picker {
                query: Zeroizing::new(term.to_owned()),
                ..Default::default()
            };
            assert_eq!(picker.matches()[0].0, expected);
        }
    }

    #[test]
    fn replacing_a_partial_selection_never_tears_a_joined_glyph() {
        let mut body = "café👩🏽‍💻!".to_owned();
        let next = replace(&mut body, range(7, 5), "🇦🇺");
        assert_eq!(body, "café🇦🇺!");
        assert_eq!(next.as_sorted_char_range(), 6..6);
        let next = replace(&mut body, range(5, 5), "❤️‍🔥");
        assert_eq!(body, "café🇦🇺❤️‍🔥!");
        assert_eq!(next.as_sorted_char_range(), 10..10);
        replace(&mut body, range(40, 40), "👋");
        assert_eq!(body, "café🇦🇺❤️‍🔥!👋");
    }

    fn frame(app: &mut App, events: Vec<Event>) {
        let _ = app.ctx.clone().run(
            RawInput {
                screen_rect: Some(rect(0., 0., 700., 600.)),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    }
    fn click(app: &mut App, point: Pos2) {
        frame(app, vec![Event::PointerMoved(point)]);
        for pressed in [true, false] {
            frame(
                app,
                vec![Event::PointerButton {
                    pos: point,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        frame(app, vec![]);
    }
    fn key(app: &mut App, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            frame(
                app,
                vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                }],
            );
        }
    }
    fn app() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        app
    }

    fn open(app: &mut App, editor: Id) -> Id {
        let id = editor.with("emoji-picker");
        let button = app.ctx.read_response(id.with("trigger")).unwrap().rect;
        click(app, button.center());
        let search = id.with("search");
        assert!(Popup::is_id_open(&app.ctx, id));
        assert!(app.ctx.memory(|m| m.has_focus(search)));
        let area = app.ctx.memory(|m| m.area_rect(id)).unwrap();
        assert!(app.ctx.content_rect().contains_rect(area), "{area:?}");
        search
    }

    #[test]
    fn home_search_replaces_the_selection_as_one_undoable_edit() {
        let mut app = app();
        let y = if cfg!(target_os = "macos") {
            116.
        } else {
            100.
        };
        click(&mut app, pos2(276., y));
        frame(&mut app, vec![Event::Text("Hi world!".into())]);
        assert_eq!(app.store.data.quick, "Hi world!");
        let editor = app.ctx.memory(|m| m.focused().unwrap());
        let mut input = TextEdit::load_state(&app.ctx, editor).unwrap();
        input.cursor.set_char_range(Some(range(3, 8)));
        input.store(&app.ctx, editor);
        let search = open(&mut app, editor);
        key(&mut app, Key::N, Modifiers::NONE);
        assert!(app.dialog == Dialog::None);
        frame(&mut app, vec![Event::Text("developer".into())]);
        assert_eq!(app.store.data.quick, "Hi world!");
        key(&mut app, Key::Enter, Modifiers::NONE);
        assert_eq!(app.store.data.quick, "Hi 👩🏽‍💻!");
        assert!(!Popup::is_any_open(&app.ctx));
        assert!(TextEdit::load_state(&app.ctx, search).is_none());
        assert!(app.ctx.memory(|m| m.has_focus(editor)));
        assert!(app.save_at.is_some());
        key(&mut app, Key::Z, Modifiers::COMMAND);
        assert_eq!(app.store.data.quick, "Hi world!");
        key(&mut app, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
        assert_eq!(app.store.data.quick, "Hi 👩🏽‍💻!");
        frame(&mut app, vec![Event::Text(" ok".into())]);
        assert_eq!(app.store.data.quick, "Hi 👩🏽‍💻 ok!");
        assert!(app.dialog == Dialog::None && !app.confirming && app.browser_requests.is_empty());
    }

    #[test]
    fn arrow_keys_can_select_a_second_match_without_typing_into_the_post() {
        let mut app = app();
        app.edit(app.new_draft());
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        let editor = app.ctx.memory(|m| m.focused().unwrap());
        open(&mut app, editor);
        frame(&mut app, vec![Event::Text("thumbs".into())]);
        key(&mut app, Key::ArrowDown, Modifiers::NONE);
        assert!(app.draft.body.is_empty() && app.store.data.drafts.is_empty());
        key(&mut app, Key::Enter, Modifiers::NONE);
        assert_eq!(app.draft.body, "👎");
        assert!(app.dialog == Dialog::Editor && !app.confirming && app.browser_requests.is_empty());
    }

    #[test]
    fn editor_cancel_restores_the_draft_and_category_click_inserts_without_review() {
        let mut app = app();
        app.edit(app.new_draft());
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        let editor = app.ctx.memory(|m| m.focused().unwrap());
        frame(&mut app, vec![Event::Text("Hello ".into())]);
        let search = open(&mut app, editor);
        frame(&mut app, vec![Event::Text("unknown glyph".into())]);
        key(&mut app, Key::Enter, Modifiers::NONE);
        assert!(Popup::is_any_open(&app.ctx));
        key(&mut app, Key::Escape, Modifiers::NONE);
        assert!(!Popup::is_any_open(&app.ctx));
        assert!(app.dialog == Dialog::Editor && !app.confirming);
        assert_eq!(app.draft.body, "Hello ");
        assert!(app.ctx.memory(|m| m.has_focus(editor)));
        open(&mut app, editor);
        let flags = app.ctx.read_response(search.with(7usize)).unwrap().rect;
        click(&mut app, flags.center());
        let australia = app.ctx.read_response(search.with("🇦🇺")).unwrap().rect;
        click(&mut app, australia.center());
        assert_eq!(app.draft.body, "Hello 🇦🇺");
        assert_eq!(app.store.data.drafts[0].body, "Hello 🇦🇺");
        assert!(app.dialog == Dialog::Editor && !app.confirming);
        assert!(app.ctx.memory(|m| m.has_focus(editor)));
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }
}
