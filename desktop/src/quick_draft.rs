use super::*;

impl App {
    /// Both quick composers edit the same local buffer. Move it once on save.
    pub(crate) fn save_quick_draft(&mut self) {
        if self.store.data.quick.trim().is_empty() {
            return;
        }
        let mut draft = self.new_draft();
        draft.body = std::mem::take(&mut self.store.data.quick);
        self.store.data.put(&draft);
        self.store.save();
        self.draft_saved_notice();
    }

    pub(crate) fn draft_saved_notice(&mut self) {
        if self.store.error.is_some() {
            return;
        }
        self.notify(
            if self.signed_in() && self.x.profile.is_none() && self.account.id.is_empty() {
                "Draft kept for this session"
            } else {
                "Draft saved on this device"
            },
        );
    }

    pub(crate) fn quick_draft_card(&mut self, ui: &mut Ui, area: Rect) {
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(area).id_salt("quick-draft-card"));
        let id = ui.make_persistent_id("rail-quick");
        if !ui.is_rect_visible(area) {
            ui.memory_mut(|m| m.surrender_focus(id));
            return;
        }
        let x = area.left() + 17.;
        let y = area.top();
        let right = area.right() - 17.;
        border(ui, area, 17, LINE);
        text(ui, x, y + 25., "Quick draft", 19., true, INK);
        let expand = icon_button(
            ui,
            pos2(right - 9., y + 25.),
            I::Maximize2,
            "Open draft editor",
        );

        let input = rect(x, y + 44., right - x, 60.);
        let mut editor = ui.new_child(UiBuilder::new().max_rect(input).id_salt("rail-input"));
        editor.set_clip_rect(input.intersect(ui.clip_rect()));
        let response = ScrollArea::vertical()
            .min_scrolled_height(0.)
            .auto_shrink([false, false])
            .show(&mut editor, |ui| {
                ui.add(
                    TextEdit::multiline(&mut self.store.data.quick)
                        .layouter(&mut crate::style::edit_layout(16.))
                        .id(id)
                        .desired_width(f32::INFINITY)
                        .desired_rows(3)
                        .font(font(16., false))
                        .frame(false)
                        .margin(0)
                        .hint_text(RichText::new("What’s happening?").color(tone(ui, DIM))),
                )
            })
            .inner;
        if response.changed() {
            self.save_soon();
        }
        line(ui, x, y + 109., right - x);
        let cy = y + 135.;
        let card = hit(ui, rect(x - 8., cy - 16., 74., 32.))
            .on_hover_text("Make an image card from this draft");
        if card.hovered() || card.has_focus() {
            box_fill(ui, card.rect, 16, LIGHT);
        }
        glyph(ui, pos2(x + 9., cy), I::ImagePlus, 18., INK);
        text(ui, x + 25., cy, "Card", 14., true, INK);
        let empty = self.store.data.quick.trim().is_empty();
        let save = rect(right - 104., cy - 16., 104., 32.);
        if crate::grok::AVAILABLE
            && !empty
            && icon_button(ui, pos2(x + 89., cy), I::Sparkles, "Prepare a Grok prompt")
        {
            self.ask_draft(&self.store.data.quick.clone());
        }
        if empty {
            box_fill(ui, save, 16, LIGHT);
            centered(ui, save.center(), "Save draft", 14., true, DIM);
        } else if pill(ui, save, "Save draft", true) {
            self.save_quick_draft();
        }
        if card.clicked() {
            self.quick_edit(true);
        } else if expand {
            self.quick_edit(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        )
    }

    fn frame(app: &mut App, width: f32, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(rect(0., 0., 400., 210.)),
            events,
            ..Default::default()
        };
        let _ = app.ctx.clone().run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                app.quick_draft_card(ui, rect(10., 10., width, 162.));
            });
        });
    }

    fn click(app: &mut App, width: f32, pos: Pos2) {
        frame(app, width, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                app,
                width,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    }

    #[test]
    fn long_quick_draft_is_saved_once_without_truncation() {
        let mut app = app();
        let content = "First thought.\nSecond thought.\n".repeat(20);
        click(&mut app, 254., pos2(48., 76.));
        frame(&mut app, 254., vec![Event::Paste(content.clone())]);
        assert_eq!(app.store.data.quick, content);
        assert!(app.save_at.is_some());
        for _ in 0..2 {
            click(&mut app, 254., pos2(196., 145.));
        }
        assert_eq!(app.store.data.drafts.len(), 1);
        assert_eq!(app.store.data.drafts[0].body, content);
        assert!(app.store.data.quick.is_empty());
        assert!(app.dialog == Dialog::None);
    }

    #[test]
    fn grok_preview_leaves_the_local_buffer_intact() {
        let mut app = app();
        app.store.data.quick = "A local idea".into();
        click(&mut app, 254., pos2(116., 145.));
        assert_eq!(app.desk, Desk::Feed);
        assert_eq!(app.store.data.quick, "A local idea");
        assert!(app.store.data.drafts.is_empty());
        assert!(app.x.pane.is_none() && app.job.is_none());
    }

    #[test]
    fn both_editor_actions_move_text_into_one_local_draft() {
        for (width, pos, card) in [
            (254., pos2(48., 145.), true),
            (340., pos2(324., 35.), false),
        ] {
            let mut app = app();
            let content = "A line\nand another.";
            app.store.data.quick = content.into();
            click(&mut app, width, pos);
            assert!(app.dialog == Dialog::Editor);
            assert!(app.store.data.quick.is_empty());
            assert_eq!(app.draft.card.as_deref(), card.then_some(content));
            assert_eq!(app.draft.body, if card { "" } else { content });
            app.close_dialog();
            assert_eq!(app.store.data.drafts.len(), 1);
            assert_eq!(app.store.data.drafts[0].title(), content);
        }
    }
}
