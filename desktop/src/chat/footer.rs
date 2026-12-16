//! Rust-only direct message controls. No keyboard shortcut submits a message.
use super::*;
use compose::{Composer, Mode, Press};

impl Composer {
    pub(super) fn footer(&mut self, ui: &mut Ui, area: Rect, recipient: &str) -> Option<Action> {
        if self.read_only() {
            return None;
        }
        let x = area.left() + 18.;
        let w = area.width() - 36.;
        let y = area.top() + 12.;
        line(ui, area.left(), area.top(), area.width());
        let now = Instant::now();
        let writing = self.mode == Mode::Writing;
        let reviewing = self.mode == Mode::Review;
        let stopped = matches!(self.mode, Mode::Stopped(_));
        let info = |ui: &mut Ui, value: &str, at: Pos2, width: f32| {
            let text = layout_text(
                ui,
                epaint::text::LayoutJob::simple(
                    value.to_owned(),
                    font(13., false),
                    tone(ui, GREY),
                    width,
                ),
            );
            ui.painter().galley(at, text, tone(ui, GREY));
        };
        if let Mode::Stopped(reason) = self.mode
            && self.text.is_empty()
        {
            info(ui, reason, pos2(x, y), w);
            return None;
        }
        if self.mode == Mode::Inspecting {
            Spinner::new().paint_at(
                ui,
                Rect::from_center_size(pos2(x + 10., y + 11.), Vec2::splat(17.)),
            );
            info(
                ui,
                "Checking this conversation…",
                pos2(x + 30., y + 3.),
                w - 30.,
            );
            return None;
        }
        let btn_w = if reviewing { 82. } else { 98. };
        let button = rect(area.right() - 18. - btn_w, y + 9., btn_w, 38.);
        let box_width = if reviewing {
            w - 185.
        } else if stopped {
            w
        } else {
            w - btn_w - 10.
        };
        let input = rect(x, y, box_width, 57.);
        box_fill(ui, input, 18, LIGHT);
        let mut inner = input.shrink2(vec2(14., 8.));
        if writing {
            inner.max.x -= 32.;
        }
        let mut pane = ui.new_child(UiBuilder::new().max_rect(inner).id_salt("chat-draft-field"));
        pane.set_clip_rect(inner.intersect(ui.clip_rect()));
        ScrollArea::vertical()
            .id_salt("draft-scroll")
            .min_scrolled_height(0.)
            .auto_shrink([false, false])
            .show(&mut pane, |ui| {
                if writing {
                    let response = ui.add(
                        TextEdit::multiline(&mut *self.text)
                            .layouter(&mut crate::style::edit_layout(16.))
                            .id(compose::input_id())
                            .desired_width(f32::INFINITY)
                            .desired_rows(2)
                            .margin(0)
                            .frame(false)
                            .font(font(16., false))
                            .hint_text(RichText::new("Write a message").color(tone(ui, GREY))),
                    );
                    if self.focus {
                        self.focus = false;
                        response.request_focus();
                    }
                    if response.changed() || response.clicked() {
                        self.typing();
                    }
                } else {
                    let preview = layout_text(
                        ui,
                        epaint::text::LayoutJob::simple(
                            self.text.to_string(),
                            font(15.5, false),
                            tone(ui, INK),
                            ui.available_width(),
                        ),
                    );
                    ui.add(Label::new(preview).selectable(true));
                }
            });
        // Choosing an emoji edits only the local draft. A click outside
        // the popup can dismiss it, but must not also prepare a message.
        let picker_open = Popup::is_any_open(ui.ctx());
        let inserted = writing
            && emoji_picker::button(
                ui,
                input.right_center() - vec2(24., 0.),
                compose::input_id(),
                &mut self.text,
            );
        if inserted {
            self.typing();
        }
        let count = self.text.chars().count();
        let mut action = None;
        let mut label = match self.mode {
            Mode::Writing => {
                "Prepare shares the text with X. You confirm before sending.".to_owned()
            }
            Mode::Preparing => "Preparing your message on X…".into(),
            Mode::Clearing => "Removing the prepared text from X…".into(),
            Mode::Sending | Mode::Checking => "Waiting for X to confirm sending…".into(),
            Mode::Review => format!("Send this message to {recipient}?"),
            Mode::Stopped(reason) => reason.into(),
            Mode::Inspecting | Mode::ReadOnly => unreachable!(),
        };
        if writing {
            if count > 2048 {
                let extra = count - 2048;
                let unit = if extra == 1 {
                    "character"
                } else {
                    "characters"
                };
                label = format!("Remove {extra} {unit} to fit this message.");
            }
            if picker_open
                || inserted
                || Popup::is_any_open(ui.ctx())
                || self.text.trim().is_empty()
                || count > 2048
            {
                disabled_button(ui, button, "Prepare");
            } else if pill(ui, button, "Prepare", true) {
                action = Some(Action::Compose(Press::Prepare));
            }
        } else if reviewing {
            if pill(ui, button.translate(vec2(-90., 0.)), "Edit", false) {
                action = Some(Action::Compose(Press::Edit));
            }
            if !self.can_send(now) {
                disabled_button(ui, button, "Send");
            } else if pill(ui, button, "Send", true) {
                action = Some(Action::Compose(Press::Send));
            }
        } else if !stopped {
            Spinner::new().paint_at(
                ui,
                Rect::from_center_size(button.center(), Vec2::splat(20.)),
            );
        }
        info(
            ui,
            self.warning.unwrap_or(label.as_str()),
            pos2(x + 3., y + 64.),
            w - 6.,
        );
        action
    }
    pub(super) fn height(&self) -> f32 {
        match self.mode {
            Mode::ReadOnly => 0.,
            Mode::Inspecting => 55.,
            Mode::Stopped(_) if self.text.is_empty() => 65.,
            _ => 120.,
        }
    }
}

fn disabled_button(ui: &Ui, button: Rect, label: &str) {
    box_fill(ui, button, 20, LIGHT);
    centered(ui, button.center(), label, 15., true, GREY);
}

#[cfg(test)]
mod tests;
