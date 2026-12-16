//! Local filtering of the inbox already on screen. Only the display name
//! and unread flag participate, even when message previews are visible.
use crate::style::*;
use eframe::egui::{text_edit::TextEditState, *};
use zeroize::{Zeroize, Zeroizing};
use zitter_api::chat::Conversation;

#[derive(Default)]
pub(super) struct Filter {
    query: Zeroizing<String>,
    unread: bool,
    editor: Option<(Context, Id)>,
}

impl Drop for Filter {
    fn drop(&mut self) {
        self.forget_editor();
    }
}

impl Filter {
    pub(super) fn forget_editor(&mut self) {
        if let Some((ctx, id)) = self.editor.take() {
            ctx.memory_mut(|m| m.surrender_focus(id));
            // egui's undo stack is shared across clones of the editor state.
            if let Some(mut state) = TextEditState::load(&ctx, id) {
                state.clear_undoer();
            }
            ctx.data_mut(|d| d.remove::<TextEditState>(id));
        }
    }

    pub(super) fn focus(&self) {
        if let Some((ctx, id)) = &self.editor {
            ctx.memory_mut(|m| m.request_focus(*id));
            ctx.request_repaint();
        }
    }

    pub(super) fn dismiss_search(&mut self) -> bool {
        if self
            .editor
            .as_ref()
            .is_some_and(|(ctx, id)| ctx.memory(|m| m.has_focus(*id)))
        {
            self.query.zeroize();
            self.forget_editor();
            return true;
        }
        false
    }

    pub(super) fn clear(&mut self) {
        self.unread = false;
        self.query.zeroize();
        self.forget_editor();
    }

    pub(super) fn active(&self) -> bool {
        self.unread || !self.query.trim().is_empty()
    }

    pub(super) fn matches(&self, row: &Conversation) -> bool {
        if self.unread && !row.unread {
            return false;
        }
        let query = self.query.trim();
        if query.is_empty() {
            return true;
        }
        if query.is_ascii() && row.name.is_ascii() {
            return row
                .name
                .as_bytes()
                .windows(query.len())
                .any(|part| part.eq_ignore_ascii_case(query.as_bytes()));
        }
        let name = Zeroizing::new(row.name.to_lowercase());
        let needle = Zeroizing::new(query.to_lowercase());
        name.contains(needle.as_str())
    }

    pub(super) fn show(&mut self, ui: &mut Ui, area: Rect) {
        let pad = if area.width() < 380. { 12. } else { 20. };
        let inner = area.shrink2(vec2(pad, 8.));
        let unread = rect(inner.right() - 86., inner.top(), 86., inner.height());
        let search = Rect::from_min_max(inner.min, unread.left_bottom() - vec2(8., 0.));
        let id = ui.make_persistent_id("chat-name-filter");
        if self
            .editor
            .as_ref()
            .is_none_or(|(ctx, old)| *old != id || ctx != ui.ctx())
        {
            self.forget_editor();
            self.editor = Some((ui.ctx().clone(), id));
        }
        box_fill(ui, search, 20, WHITE);
        let cy = search.center().y;
        glyph(ui, pos2(search.left() + 19., cy), I::Search, 16., GREY);

        let mut field = search;
        if !self.query.is_empty() {
            field.max.x -= 32.;
        }
        let mut child = ui.new_child(UiBuilder::new().max_rect(field));
        child.set_clip_rect(field.intersect(ui.clip_rect()));
        let edit = child.add(
            TextEdit::singleline(&mut *self.query)
                .id(id)
                .frame(false)
                .char_limit(96)
                .desired_width(f32::INFINITY)
                .min_size(field.size())
                .vertical_align(Align::Center)
                .margin(Margin {
                    left: 34,
                    right: 6,
                    top: 0,
                    bottom: 0,
                })
                .font(font(14.5, false))
                .hint_text(RichText::new("Search names").color(tone(ui, GREY))),
        );
        border(ui, search, 20, if edit.has_focus() { INK } else { STROKE });
        if !self.query.is_empty() {
            let button = search.right_center() - vec2(19., 0.);
            if icon_button(ui, button, I::X, "Clear name search") {
                self.query.zeroize();
                self.forget_editor();
            }
        } else if edit.changed() {
            // Deleting the final character also discards prior search text.
            self.query.zeroize();
            self.forget_editor();
            edit.request_focus();
            self.editor = Some((ui.ctx().clone(), id));
        }

        let toggle = ui
            .interact(unread, id.with("unread"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if toggle.clicked() {
            self.unread = !self.unread;
        }
        toggle.widget_info(|| {
            WidgetInfo::selected(WidgetType::Checkbox, true, self.unread, "Unread")
        });
        let mut label = unread.center();
        if self.unread {
            box_fill(ui, unread, 20, if toggle.hovered() { PRESSED } else { INK });
            glyph(
                ui,
                unread.left_center() + vec2(17., 0.),
                I::Check,
                15.,
                WHITE,
            );
            label.x += 9.;
        } else {
            if toggle.hovered() {
                box_fill(ui, unread, 20, LIGHT);
            }
            border(
                ui,
                unread,
                20,
                if toggle.has_focus() { INK } else { STROKE },
            );
        }
        centered(
            ui,
            label,
            "Unread",
            14.,
            true,
            if self.unread { WHITE } else { INK },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, unread: bool) -> Conversation {
        Conversation {
            name: name.into(),
            unread,
            preview: "Private preview".into(),
            route: "/i/chat/100-200".into(),
            time: None,
        }
    }

    #[test]
    fn searches_names_only_and_combines_with_unread() {
        let mut filter = Filter::default();
        let a = row("Renée West", true);
        let b = row("RENÉE East", false);
        assert!(!filter.active() && filter.matches(&a) && filter.matches(&b));
        for term in ["preview", "100-200", "absent"] {
            filter.query = Zeroizing::new(term.to_owned());
            assert!(!filter.matches(&a) && !filter.matches(&b));
        }
        filter.query = Zeroizing::new("  nÉe ".into());
        assert!(filter.matches(&a) && filter.matches(&b));
        filter.unread = true;
        assert!(filter.matches(&a) && !filter.matches(&b));
        filter.query = Zeroizing::new("east".into());
        assert!(!filter.matches(&a) && !filter.matches(&b));
        filter.clear();
        assert!(!filter.active() && filter.matches(&b));
    }

    fn frame(ctx: &Context, filter: &mut Filter, events: Vec<Event>) {
        let area = rect(0., 0., 300., 56.);
        let input = RawInput {
            screen_rect: Some(area),
            events,
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            CentralPanel::default()
                .frame(Frame::NONE)
                .show(ctx, |ui| filter.show(ui, area));
        });
        for shape in output.shapes {
            if let Shape::Text(text) = shape.shape {
                assert!(area.contains_rect(text.visual_bounding_rect().intersect(shape.clip_rect)));
            }
        }
    }

    fn click(ctx: &Context, filter: &mut Filter, x: f32) {
        let pos = pos2(x, 28.);
        frame(ctx, filter, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                ctx,
                filter,
                vec![Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    }

    #[test]
    fn narrow_strip_search_and_clear_keep_unread_toggle_independent() {
        let ctx = Context::default();
        configure(&ctx);
        let mut filter = Filter::default();
        frame(&ctx, &mut filter, vec![]);
        click(&ctx, &mut filter, 60.);
        frame(&ctx, &mut filter, vec![Event::Text("rAe".into())]);
        assert!(filter.active() && filter.matches(&row("Rae", false)));
        assert!(!filter.matches(&row("Sam", true)));
        click(&ctx, &mut filter, 245.);
        assert!(!filter.matches(&row("Rae", false)));
        assert!(filter.matches(&row("Rae", true)));
        let id = filter.editor.as_ref().unwrap().1;
        click(&ctx, &mut filter, 175.);
        assert!(TextEditState::load(&ctx, id).is_none());
        assert!(!filter.matches(&row("Sam", false)) && filter.matches(&row("Sam", true)));
        click(&ctx, &mut filter, 245.);
        assert!(!filter.active());
    }

    #[test]
    fn clear_and_drop_release_focus_and_the_shared_undo_history() {
        let ctx = Context::default();
        configure(&ctx);
        for drop_filter in [false, true] {
            let mut filter = Filter::default();
            frame(&ctx, &mut filter, vec![]);
            click(&ctx, &mut filter, 60.);
            frame(&ctx, &mut filter, vec![Event::Text("Rae".into())]);
            let id = filter.editor.as_ref().unwrap().1;
            assert!(ctx.memory(|m| m.has_focus(id)));
            let state = TextEditState::load(&ctx, id).unwrap();
            let sample = (Default::default(), "Rae".to_string());
            assert!(state.undoer().has_undo(&sample));
            if drop_filter {
                drop(filter);
            } else {
                filter.clear();
                assert!(!filter.active());
            }
            assert!(!ctx.memory(|m| m.has_focus(id)));
            assert!(TextEditState::load(&ctx, id).is_none());
            assert!(!state.undoer().has_undo(&sample));
        }
    }
}
