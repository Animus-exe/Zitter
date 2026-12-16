//! Local query builder. The parent owns navigation and receives a query only
//! after an explicit press on Search X.
use crate::style::*;
use chrono::NaiveDate;
use eframe::egui::{text_edit::TextEditState, *};
use zeroize::{Zeroize, Zeroizing};

pub(super) enum Choice {
    Cancel,
    Search(String),
}

#[derive(Clone, Copy)]
enum Field {
    Words,
    Phrase,
    Omit,
    From,
    To,
    Since,
    Before,
    Likes,
}
use Field::*;

const INPUTS: [(&str, &str); 8] = [
    ("All words", "Words, hashtags or search operators"),
    ("Exact phrase", "These words together"),
    ("Exclude words", "Words to leave out"),
    ("From account", "@username"),
    ("To account", "@username"),
    ("Since", "YYYY-MM-DD"),
    ("Before", "YYYY-MM-DD"),
    ("Minimum likes", "0"),
];
const OPERATORS: [(Field, &str); 5] = [
    (From, "from:"),
    (To, "to:"),
    (Since, "since:"),
    (Before, "until:"),
    (Likes, "min_faves:"),
];
const MEDIA: [(&str, &str); 4] = [
    ("All", ""),
    ("Media", "filter:media"),
    ("Photos", "filter:images"),
    ("Videos", "filter:videos"),
];

#[derive(Default)]
pub(super) struct Advanced {
    values: [Zeroizing<String>; INPUTS.len()],
    media: usize,
    context: Option<Context>,
}

impl Drop for Advanced {
    fn drop(&mut self) {
        self.clear();
    }
}

fn tokens(query: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    query
        .split(move |c: char| {
            if c == '"' {
                quoted = !quoted;
            }
            !quoted && c.is_whitespace()
        })
        .filter(|s| !s.is_empty())
}

fn append(output: &mut String, prefix: &str, value: &str) {
    if !output.is_empty() {
        output.push(' ');
    }
    output.push_str(prefix);
    output.push_str(value);
}

fn valid_date(s: &str) -> bool {
    s.is_empty()
        || (s.len() == 10
            && !s.starts_with("0000")
            && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok_and(|d| d.to_string() == s))
}

impl Advanced {
    pub(super) fn new(query: &str) -> Self {
        let mut form = Self::default();
        // Leave grouped or escaped syntax in place. Moving a clause out of an
        // OR expression could change the set of matching posts.
        if query.contains(['(', ')', '\\'])
            || query.chars().any(char::is_control)
            || tokens(query).any(|term| term == "OR")
            || !query.matches('"').count().is_multiple_of(2)
        {
            form.values[Words as usize].push_str(query);
            return form;
        }
        for term in tokens(query) {
            if let Some(i) = MEDIA.iter().position(|(_, operator)| *operator == term)
                && (form.media == 0 || form.media == i)
            {
                form.media = i;
                continue;
            }
            if let Some((field, value)) = OPERATORS.iter().find_map(|(field, prefix)| {
                term.strip_prefix(prefix)
                    .filter(|s| !s.is_empty())
                    .map(|s| (*field, s))
            }) {
                let slot = &mut form.values[field as usize];
                if slot.is_empty() || slot.as_str() == value {
                    if slot.is_empty() {
                        slot.push_str(value);
                    }
                    continue;
                }
            }
            if let Some(phrase) = term.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
                && !phrase.is_empty()
                && !phrase.contains('"')
                && form.values[Phrase as usize].is_empty()
            {
                form.values[Phrase as usize].push_str(phrase);
            } else if let Some(omit) = term
                .strip_prefix('-')
                .filter(|s| !s.is_empty() && !s.starts_with('-'))
            {
                append(&mut form.values[Omit as usize], "", omit);
            } else {
                append(&mut form.values[Words as usize], "", term);
            }
        }
        form
    }

    fn value(&self, field: Field) -> &str {
        self.values[field as usize].trim()
    }

    fn query(&self) -> Result<Zeroizing<String>, &'static str> {
        if self.values.iter().any(|v| v.chars().any(char::is_control)) {
            return Err("Keep search terms on a single line.");
        }
        if [Words, Omit]
            .iter()
            .any(|field| !self.value(*field).matches('"').count().is_multiple_of(2))
        {
            return Err("Close the quotation marks in your search.");
        }
        let mut output = Zeroizing::new(self.value(Words).to_owned());
        let phrase = self.value(Phrase);
        let phrase = phrase
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(phrase);
        if phrase.contains('"') {
            return Err("Remove quotation marks inside the exact phrase.");
        }
        if !phrase.is_empty() {
            append(&mut output, "\"", phrase);
            output.push('"');
        }
        for term in tokens(self.value(Omit)) {
            let word = term.trim_start_matches('-');
            if word.is_empty() {
                return Err("Add a word after the minus sign.");
            }
            append(&mut output, "-", word);
        }
        let (start, end) = (self.value(Since), self.value(Before));
        if !valid_date(start) || !valid_date(end) {
            return Err("Enter a valid date in YYYY-MM-DD format.");
        }
        if !start.is_empty() && !end.is_empty() && end <= start {
            return Err("Before must be later than Since.");
        }
        for (field, prefix) in OPERATORS {
            let mut value = self.value(field);
            if value.is_empty() {
                continue;
            }
            if matches!(field, From | To) {
                value = value.strip_prefix('@').unwrap_or(value);
                if !(1..=15).contains(&value.len())
                    || !value
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                {
                    return Err("Use 1–15 letters, numbers or underscores for each username.");
                }
            }
            if matches!(field, Likes)
                && (!value.bytes().all(|c| c.is_ascii_digit()) || value.parse::<u32>().is_err())
            {
                return Err("Enter a whole number from 0 to 4,294,967,295 for likes.");
            }
            append(&mut output, prefix, value);
        }
        if self.media != 0 {
            append(&mut output, "", MEDIA[self.media].1);
        }
        if output.is_empty() {
            return Err("Add words or a filter to preview your search.");
        }
        if output.len() > 4096 {
            return Err("Shorten your search to 4,096 bytes or fewer.");
        }
        Ok(output)
    }

    fn clear(&mut self) {
        for value in &mut self.values {
            value.zeroize();
        }
        self.media = 0;
        if let Some(ctx) = self.context.take() {
            for index in 0..INPUTS.len() {
                Self::forget(&ctx, Self::editor_id(index));
            }
            ctx.request_repaint();
        }
    }

    fn editor_id(index: usize) -> Id {
        Id::new(("explore-advanced-search", index))
    }

    fn forget(ctx: &Context, id: Id) {
        ctx.memory_mut(|m| m.surrender_focus(id));
        if let Some(mut state) = TextEditState::load(ctx, id) {
            state.clear_undoer();
        }
        ctx.data_mut(|d| d.remove::<TextEditState>(id));
    }

    fn input(&mut self, ui: &mut Ui, r: Rect, field: Field) {
        let index = field as usize;
        let (label, hint) = INPUTS[index];
        let id = Self::editor_id(index);
        text(ui, r.left(), r.top() + 9., label, 14., true, INK);
        let area = rect(r.left(), r.top() + 23., r.width(), 38.);
        box_fill(ui, area, 11, WHITE);
        let mut child = ui.new_child(UiBuilder::new().max_rect(area));
        child.set_clip_rect(ui.clip_rect().intersect(area));
        let response = child.add(
            TextEdit::singleline(&mut *self.values[index])
                .id(id)
                .frame(false)
                .char_limit(4097)
                .min_size(area.size())
                .vertical_align(Align::Center)
                .desired_width(f32::INFINITY)
                .font(font(15., false))
                .margin(Margin::symmetric(11, 0))
                .hint_text(RichText::new(hint).color(tone(ui, DIM))),
        );
        border(
            ui,
            area,
            11,
            if response.has_focus() { INK } else { STROKE },
        );
        if response.changed() && self.values[index].is_empty() {
            self.values[index].zeroize();
            Self::forget(ui.ctx(), id);
            response.request_focus();
        }
    }

    fn fields(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.;
        ui.add_space(12.);
        let row = |ui: &mut Ui| {
            ui.allocate_exact_size(vec2(ui.available_width(), 70.), Sense::hover())
                .0
        };
        let first = row(ui);
        self.input(ui, first, Words);
        for (left, right) in [(Phrase, Omit), (From, To), (Since, Before)] {
            let r = row(ui);
            let width = (r.width() - 12.) * 0.5;
            self.input(ui, rect(r.left(), r.top(), width, 70.), left);
            self.input(ui, rect(r.right() - width, r.top(), width, 70.), right);
        }
        let last = row(ui);
        let likes = rect(last.right() - 126., last.top(), 126., 70.);
        self.input(ui, likes, Likes);
        text(
            ui,
            last.left(),
            last.top() + 9.,
            "Post type",
            14.,
            true,
            INK,
        );
        let strip = rect(last.left(), last.top() + 23., last.width() - 138., 38.);
        box_fill(ui, strip, 19, LIGHT);
        let width = (strip.width() - 4.) / MEDIA.len() as f32;
        for (i, (label, _)) in MEDIA.iter().enumerate() {
            let button = rect(
                strip.left() + 2. + width * i as f32,
                strip.top() + 2.,
                width,
                34.,
            );
            let response = hit(ui, button);
            if response.clicked() {
                self.media = i;
            }
            let on = self.media == i;
            response
                .widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, *label));
            if on {
                box_fill(ui, button, 17, INK);
            } else if response.hovered() || response.has_focus() {
                box_fill(ui, button, 17, WHITE);
            }
            centered(
                ui,
                button.center(),
                label,
                13.5,
                true,
                if on { WHITE } else { INK },
            );
        }
        ui.add_space(5.);
    }

    pub(super) fn show(&mut self, ui: &mut Ui, area: Rect) -> Option<Choice> {
        self.context = Some(ui.ctx().clone());
        let inner = area.shrink2(vec2(20., 0.));
        let y = area.top() + 56.;
        let back = icon_button(
            ui,
            pos2(area.left() + 30., y),
            I::ArrowLeft,
            "Back to search",
        );
        text(ui, area.left() + 59., y, "Advanced search", 21., true, INK);
        let clear = pill(
            ui,
            rect(inner.right() - 90., y - 17., 90., 34.),
            "Clear all",
            false,
        );
        line(ui, area.left(), y + 28., area.width());

        let divider = inner.bottom() - 136.;
        let body = Rect::from_min_max(pos2(inner.left(), y + 29.), pos2(inner.right(), divider));
        let mut form = ui.new_child(UiBuilder::new().max_rect(body).id_salt("advanced-fields"));
        form.set_clip_rect(ui.clip_rect().intersect(body));
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut form, |ui| self.fields(ui));

        line(ui, area.left(), divider, area.width());
        text(
            ui,
            inner.left(),
            divider + 19.,
            "Search query",
            14.,
            true,
            INK,
        );
        let query = self.query();
        let preview = rect(inner.left(), divider + 33., inner.width(), 40.);
        let mut panel = ui.new_child(
            UiBuilder::new()
                .max_rect(preview)
                .id_salt("advanced-preview"),
        );
        panel.set_clip_rect(ui.clip_rect().intersect(preview));
        ScrollArea::vertical().show(&mut panel, |ui| {
            let (label, color) = match &query {
                Ok(q) => (q.as_str(), BODY),
                Err(reason) => (*reason, GREY),
            };
            ui.add(
                Label::new(
                    RichText::new(label)
                        .font(font(15., false))
                        .color(tone(ui, color)),
                )
                .wrap()
                .selectable(false),
            );
        });
        let buttons = inner.bottom() - 56.;
        let cancel = pill(
            ui,
            rect(inner.right() - 220., buttons, 96., 40.),
            "Cancel",
            false,
        );
        let search = rect(inner.right() - 114., buttons, 114., 40.);
        let choice = if let Ok(mut query) = query {
            pill(ui, search, "Search X", true).then(|| Choice::Search(std::mem::take(&mut *query)))
        } else {
            box_fill(ui, search, 20, LIGHT);
            centered(ui, search.center(), "Search X", 15., true, GREY);
            None
        };
        if clear || cancel || back || choice.is_some() {
            self.clear();
        }
        if back || cancel {
            Some(Choice::Cancel)
        } else {
            choice
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_round_trip_and_existing_filters_can_be_replaced() {
        let mut form = Advanced::new("rust lang:en from:dev from:dev filter:media filter:media");
        assert_eq!(form.value(Words), "rust lang:en");
        assert_eq!(form.value(From), "dev");
        assert_eq!(form.media, 1);
        for (field, value) in [
            (Phrase, "open source"),
            (Omit, r#"jobs -ads "for hire""#),
            (From, "@dev_1"),
            (To, "reader"),
            (Since, "2024-02-29"),
            (Before, "2024-03-01"),
            (Likes, "50"),
        ] {
            form.values[field as usize] = Zeroizing::new(value.to_owned());
        }
        form.media = 3;
        let expected = r#"rust lang:en "open source" -jobs -ads -"for hire" from:dev_1 to:reader since:2024-02-29 until:2024-03-01 min_faves:50 filter:videos"#;
        assert_eq!(form.query().unwrap().as_str(), expected);
        let next = Advanced::new(expected);
        assert_eq!(next.query().unwrap().as_str(), expected);
        assert_eq!(next.value(Omit), r#"jobs ads "for hire""#);
        assert_eq!(next.value(Phrase), "open source");
        assert_eq!(next.media, 3);
        for raw in [
            "from:one OR from:two",
            "(from:one OR from:two) filter:images",
        ] {
            let form = Advanced::new(raw);
            assert_eq!(form.value(Words), raw);
            assert_eq!(form.query().unwrap().as_str(), raw);
        }
    }

    #[test]
    fn rejects_malformed_fields_and_bounds_the_complete_encoded_text() {
        for invalid in [
            "",
            "   ",
            "from:@",
            "from:two-words",
            "to:@@name",
            "from:abcdefghijklmnop",
            "to:ñ",
            "since:2024-2-29",
            "since:0000-02-01",
            "until:2023-02-29",
            "since:2025-02-15 until:2025-02-15",
            "since:2025-03-15 until:2025-02-15",
            "min_faves:-1",
            "min_faves:1.2",
            "min_faves:4294967296",
            "a\nb",
            "\"open",
        ] {
            assert!(Advanced::new(invalid).query().is_err());
        }
        let mut form = Advanced::new(&"é".repeat(2048));
        assert_eq!(form.query().unwrap().len(), 4096);
        form.media = 2;
        assert!(form.query().is_err());
        form.clear();
        form.media = 2;
        assert_eq!(form.query().unwrap().as_str(), "filter:images");
    }

    fn frame(ctx: &Context, form: &mut Advanced, events: Vec<Event>) -> Option<Choice> {
        let area = rect(0., 0., 475., 600.);
        let input = RawInput {
            screen_rect: Some(area),
            events,
            ..Default::default()
        };
        let mut choice = None;
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                if choice.is_none() {
                    choice = form.show(ui, area);
                }
            });
        });
        for shape in output.shapes {
            if let Shape::Text(t) = shape.shape {
                assert!(area.contains_rect(t.visual_bounding_rect().intersect(shape.clip_rect)));
            }
        }
        choice
    }

    fn click(ctx: &Context, form: &mut Advanced, pos: Pos2) -> Option<Choice> {
        assert!(frame(ctx, form, vec![Event::PointerMoved(pos)]).is_none());
        let button = |pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        assert!(frame(ctx, form, vec![button(true)]).is_none());
        frame(ctx, form, vec![button(false)])
    }

    #[test]
    fn explicit_submit_returns_the_preview_and_clears_editors() {
        let ctx = Context::default();
        configure(&ctx);
        let mut form = Advanced::new("");
        let search = pos2(398., 564.);
        assert!(click(&ctx, &mut form, search).is_none());
        assert!(click(&ctx, &mut form, pos2(110., 137.)).is_none());
        assert!(frame(&ctx, &mut form, vec![Event::Text("local".into())]).is_none());
        assert!(click(&ctx, &mut form, pos2(278., 420.)).is_none());
        assert_eq!(form.query().unwrap().as_str(), "local filter:videos");
        assert!(
            matches!(click(&ctx, &mut form, search), Some(Choice::Search(q)) if q == "local filter:videos")
        );
        assert!(form.query().is_err());
        for index in 0..INPUTS.len() {
            assert!(TextEditState::load(&ctx, Advanced::editor_id(index)).is_none());
        }
    }

    #[test]
    fn clear_cancel_and_drop_release_focus_and_undo_history() {
        let ctx = Context::default();
        configure(&ctx);
        for action in ["clear", "cancel", "drop"] {
            let mut form = Advanced::new("filter:media");
            assert!(click(&ctx, &mut form, pos2(90., 138.)).is_none());
            frame(&ctx, &mut form, vec![Event::Text("local".into())]);
            let id = Advanced::editor_id(Words as usize);
            assert!(ctx.memory(|m| m.has_focus(id)));
            let state = TextEditState::load(&ctx, id).unwrap();
            let sample = (Default::default(), "local".to_string());
            assert!(state.undoer().has_undo(&sample));
            match action {
                "clear" => {
                    assert!(click(&ctx, &mut form, pos2(409., 56.)).is_none());
                    assert!(form.query().is_err());
                }
                "cancel" => assert!(matches!(
                    click(&ctx, &mut form, pos2(283., 564.)),
                    Some(Choice::Cancel)
                )),
                _ => drop(form),
            }
            assert!(!ctx.memory(|m| m.has_focus(id)));
            assert!(TextEditState::load(&ctx, id).is_none());
            assert!(!state.undoer().has_undo(&sample));
        }
    }
}
