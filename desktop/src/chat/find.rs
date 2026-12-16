//! Search only the current transcript. The finder holds the user's query
//! and row positions, never a second copy of the conversation.
use super::*;
use zitter_api::chat::Message;

pub(super) struct Find {
    query: Zeroizing<String>,
    ctx: Context,
    matches: Vec<usize>,
    current: usize,
    changed: bool,
    jump: bool,
    focus: bool,
}

fn field() -> Id {
    Id::new("find-in-chat")
}

impl Drop for Find {
    fn drop(&mut self) {
        self.clear_editor();
    }
}

impl Find {
    pub(super) fn new(ctx: &Context) -> Self {
        Self {
            query: Zeroizing::default(),
            ctx: ctx.clone(),
            matches: vec![],
            current: 0,
            changed: true,
            jump: false,
            focus: true,
        }
    }

    fn clear_editor(&self) {
        let id = field();
        self.ctx.memory_mut(|memory| memory.surrender_focus(id));
        if let Some(mut state) = text_edit::TextEditState::load(&self.ctx, id) {
            state.clear_undoer();
        }
        self.ctx
            .data_mut(|data| data.remove::<text_edit::TextEditState>(id));
    }

    pub(super) fn focus(&mut self) {
        self.focus = true;
        self.ctx.request_repaint();
    }

    fn selected(&self) -> Option<usize> {
        self.matches.get(self.current).copied()
    }

    // While receiving updates, keep the selected message if it still exists.
    // Repeated identical messages are disambiguated by their order in the log.
    pub(super) fn replace(&mut self, old: &Transcript, new: &Transcript) {
        let index = self.selected();
        let target = index.and_then(|i| {
            let message = old.rows.get(i)?;
            let same = |row: &&Message| {
                row.text == message.text
                    && row.sender == message.sender
                    && row.mine == message.mine
                    && row.time == message.time
            };
            let nth = old.rows[..i].iter().filter(same).count();
            new.rows
                .iter()
                .enumerate()
                .filter(|(_, row)| same(row))
                .nth(nth)
                .map(|(i, _)| i)
        });
        let waiting = self.jump;
        self.rebuild(new, target);
        self.jump = self.jump && (waiting || target.is_none() || target != index);
    }

    fn rebuild(&mut self, transcript: &Transcript, keep: Option<usize>) {
        self.matches.clear();
        self.changed = false;
        let needle = Zeroizing::new(self.query.trim().to_lowercase());
        if !needle.is_empty() {
            for (i, row) in transcript.rows.iter().enumerate() {
                let text = Zeroizing::new(row.text.to_lowercase());
                if text.contains(needle.as_str()) {
                    self.matches.push(i);
                }
            }
        }
        self.current = keep
            .and_then(|i| self.matches.iter().position(|&m| i == m))
            .unwrap_or_else(|| self.matches.len().saturating_sub(1));
        self.jump = !self.matches.is_empty();
    }

    fn step(&mut self, newer: bool) {
        let n = self.matches.len();
        if n == 0 {
            return;
        }
        self.current = if newer {
            (self.current + 1) % n
        } else {
            (self.current + n - 1) % n
        };
        self.jump = true;
        self.focus();
    }

    pub(super) fn selection(&mut self) -> (Option<usize>, bool) {
        (self.selected(), std::mem::take(&mut self.jump))
    }

    // Consume Enter only while this field owns the keyboard. It must never
    // transfer an Enter keystroke to the message editor or its review buttons.
    pub(super) fn bar(&mut self, ui: &mut Ui, area: Rect, messages: &Transcript) -> bool {
        let mut ui = ui.new_child(UiBuilder::new().id_salt("chat-find-bar").max_rect(area));
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        let cy = area.center().y;
        let right = area.right() - 24.;
        let search = Rect::from_min_max(
            area.min + vec2(14., 7.),
            pos2(right - 94., area.bottom() - 7.),
        );
        let id = field();
        if std::mem::take(&mut self.focus) {
            ui.memory_mut(|mem| mem.request_focus(id));
        }
        let focused = ui.memory(|mem| mem.has_focus(id));
        let keys = if focused && !Popup::is_any_open(ui.ctx()) {
            ui.input_mut(|i| {
                if i.consume_key(Modifiers::SHIFT, Key::Enter)
                    || i.consume_key(Modifiers::NONE, Key::ArrowDown)
                {
                    Some(true)
                } else if i.consume_key(Modifiers::NONE, Key::Enter)
                    || i.consume_key(Modifiers::NONE, Key::ArrowUp)
                {
                    Some(false)
                } else {
                    None
                }
            })
        } else {
            None
        };
        box_fill(&ui, search, 19, if focused { WHITE } else { SIDE });
        border(&ui, search, 19, if focused { INK } else { LINE });
        glyph(
            &ui,
            search.left_center() + vec2(19., 0.),
            I::Search,
            16.,
            GREY,
        );
        let inner = Rect::from_min_max(search.min + vec2(34., 8.), search.max - vec2(57., 8.));
        let mut input = ui.new_child(UiBuilder::new().max_rect(inner));
        input.set_clip_rect(inner.intersect(ui.clip_rect()));
        let edit = input.add(
            TextEdit::singleline(&mut *self.query)
                .layouter(&mut crate::style::edit_layout(14.5))
                .frame(false)
                .id(id)
                .char_limit(128)
                .margin(0)
                .font(font(14.5, false))
                .desired_width(f32::INFINITY)
                .hint_text(RichText::new("Find in chat").color(tone(&ui, GREY))),
        );
        if edit.changed() && self.query.is_empty() {
            self.clear_editor();
            edit.request_focus();
        }
        if edit.changed() || self.changed {
            self.rebuild(messages, None);
        }
        if !self.query.trim().is_empty() {
            let label = if self.matches.is_empty() {
                "0/0".to_owned()
            } else {
                format!("{}/{}", self.current + 1, self.matches.len())
            };
            centered(&ui, pos2(search.right() - 29., cy), label, 13., false, GREY);
        }
        let mut step = keys;
        for (x, icon, hint, newer) in [
            (right - 68., I::ChevronUp, "Earlier match (Enter)", false),
            (
                right - 34.,
                I::ChevronDown,
                "Later match (Shift+Enter)",
                true,
            ),
        ] {
            if self.matches.is_empty() {
                glyph(&ui, pos2(x, cy), icon, 18., STROKE);
            } else if icon_button(&mut ui, pos2(x, cy), icon, hint) {
                step = Some(newer);
            }
        }
        if let Some(next) = step {
            self.step(next);
        }
        icon_button(&mut ui, pos2(right, cy), I::X, "Close search (Esc)")
    }
}

impl Chat {
    pub(super) fn start_find(&mut self, ctx: &Context) {
        if self.selected.is_some()
            && matches!(&self.phase, Phase::Messages(t) if !t.rows.is_empty())
        {
            if let Some(composer) = &mut self.composer {
                composer.focus = false;
            }
            self.find.get_or_insert_with(|| Find::new(ctx)).focus();
        } else if !self.rows.is_empty() && !matches!(self.phase, Phase::Locked) {
            self.filter.focus();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transcript(texts: &[&str]) -> Transcript {
        Transcript {
            rows: texts
                .iter()
                .map(|text| Message {
                    text: (*text).into(),
                    sender: "Private".into(),
                    mine: false,
                    time: None,
                })
                .collect(),
        }
    }

    #[test]
    fn search_runs_locally_on_text_and_wraps_through_the_current_matches() {
        let mut f = Find::new(&Context::default());
        let page = transcript(&["Café", "See you ☕", "café today", "Tomorrow"]);
        *f.query = "  CAFÉ ".to_owned();
        f.rebuild(&page, None);
        assert_eq!(f.selection(), (Some(2), true));
        assert_eq!(f.selection(), (Some(2), false));
        f.step(false);
        assert_eq!(f.selection(), (Some(0), true));
        f.step(false);
        assert_eq!(f.selection(), (Some(2), true));
        f.step(true);
        assert_eq!(f.selection(), (Some(0), true));
        *f.query = "☕".to_owned();
        f.rebuild(&page, None);
        assert_eq!(f.selection(), (Some(1), true));
        *f.query = "Private".to_owned();
        f.rebuild(&page, None);
        f.step(false);
        assert_eq!(f.selection(), (None, false));
    }

    #[test]
    fn new_transcripts_keep_the_selected_duplicate_and_never_move_it_on_an_idle_check() {
        let mut f = Find::new(&Context::default());
        let initial = transcript(&["yesterday", "hey", "hey"]);
        *f.query = "hey".into();
        f.rebuild(&initial, None);
        assert_eq!(f.selection(), (Some(2), true));
        let appended = transcript(&["yesterday", "hey", "hey", "hey again"]);
        f.replace(&initial, &appended);
        assert_eq!(f.selection(), (Some(2), false));
        let shifted = transcript(&["hey", "hey", "hey again"]);
        f.replace(&appended, &shifted);
        assert_eq!(f.selection(), (Some(1), true));
        let none = transcript(&["not a match"]);
        f.replace(&shifted, &none);
        assert_eq!(f.selection(), (None, false));
        f.replace(&none, &shifted);
        assert_eq!(f.selection(), (Some(2), true));
    }

    #[test]
    fn closing_search_clears_the_query_field_and_shared_undo_history() {
        let ctx = Context::default();
        configure(&ctx);
        let mut f = Find::new(&ctx);
        let page = transcript(&["hey", "other", "hey again"]);
        let render = |f: &mut Find, events| {
            let _ = ctx.run(
                RawInput {
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        assert!(!f.bar(ui, rect(0., 0., 440., 52.), &page));
                    });
                },
            );
        };
        render(&mut f, vec![]);
        render(&mut f, vec![Event::Text("hey".into())]);
        assert_eq!(f.selection(), (Some(2), true));
        let key = |modifiers| Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        render(&mut f, vec![key(Modifiers::NONE)]);
        assert_eq!(f.selection(), (Some(0), true));
        render(&mut f, vec![key(Modifiers::SHIFT)]);
        assert_eq!(f.selection(), (Some(2), true));
        let state = text_edit::TextEditState::load(&ctx, field()).unwrap();
        let sample = (Default::default(), "hey".to_string());
        assert!(state.undoer().has_undo(&sample));
        drop(f);
        assert!(!state.undoer().has_undo(&sample));
        assert!(text_edit::TextEditState::load(&ctx, field()).is_none());
        assert!(!ctx.wants_keyboard_input());
    }
}
