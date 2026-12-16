//! Review and single-turn answer view. Remote text is selectable plain text.
//! No HTML rendering, link navigation, URL previews or saved conversation list.
use super::*;

impl Grok {
    pub(super) fn turn(&mut self, ui: &mut Ui, area: Rect) -> Option<Command> {
        let width = (area.width() - 52.).min(624.);
        let left = area.center().x - width / 2.;
        let right = left + width;
        let top = area.top() + 28.;
        let controls = area.bottom() - 72.;
        let review = matches!(self.live.phase, Phase::Preparing | Phase::Prepared);
        let show_answer = !self.live.answer.is_empty();
        let question = self.prompt().unwrap_or_default();
        let title = if review {
            "Review your question"
        } else {
            "You"
        };
        let title = self.active_handle().map_or_else(
            || title.to_owned(),
            |handle| format!("{title}  ·  @{handle}"),
        );
        text(ui, left, top, title, 17., true, INK);
        if icon_button(ui, pos2(right - 14., top), I::Copy, "Copy question") {
            return Some(Command::CopyAndOpen(question));
        }
        let bottom = if review {
            controls - 68.
        } else {
            let rows = (question.chars().count() as f32 / (width / 9.)).ceil()
                + question.matches('\n').count() as f32;
            (top + 58. + rows.max(1.) * 22.).min(top + area.height() * 0.3)
        };
        let bubble = Rect::from_min_max(pos2(left, top + 24.), pos2(right, bottom));
        box_fill(ui, bubble, 18, SIDE);
        border(ui, bubble, 18, LINE);
        message(
            ui,
            "question",
            bubble.shrink2(vec2(16., 12.)),
            &question,
            16.,
        );
        let status = match self.live.phase {
            Phase::Preparing => "Preparing on X…",
            Phase::Prepared => "Ask Grok sends the text above. X may save this chat.",
            Phase::Sending => "Sending your question…",
            Phase::Reading if !show_answer => "Waiting for Grok’s answer…",
            Phase::Reading => "Grok is responding…",
            _ => "Grok",
        };
        let y = bottom + 32.;
        if review {
            glyph(ui, pos2(left + 10., y), I::LockKeyhole, 16., GREY);
            text(ui, left + 30., y, status, 14., false, GREY);
        } else {
            spark(ui, pos2(left + 13., y), 24.);
            text(ui, left + 38., y, status, 17., true, INK);
            if self.live.phase != Phase::Done {
                ui.put(
                    Rect::from_center_size(pos2(right - 15., y), Vec2::splat(20.)),
                    Spinner::new(),
                );
            }
            if show_answer {
                let body = Rect::from_min_max(pos2(left, y + 25.), pos2(right, controls - 24.));
                message(ui, "response", body, &self.live.answer, 17.);
            }
        }
        line(ui, left, controls - 13., width);
        let edit = rect(left, controls, 155., 42.);
        if button(ui,edit,I::PenLine,"Edit question",ButtonKind::Outline)
            .on_hover_text("Close this session and return to the local prompt. Sent questions can’t be recalled.")
            .clicked() {
            self.disconnect();
            self.focus = true;
            self.reset = true;
            ui.ctx().request_repaint();
            return None;
        }
        let primary = rect(right - 156., controls, 156., 42.);
        if self.live.phase == Phase::Prepared
            && button(ui, primary, I::ArrowUp, "Ask Grok", ButtonKind::Solid).clicked()
        {
            return Some(Command::Send);
        }
        if show_answer && button(ui, primary, I::Copy, "Copy answer", ButtonKind::Solid).clicked() {
            ui.ctx().copy_text(self.live.answer.to_string());
        }
        None
    }
}

fn message(ui: &mut Ui, key: &'static str, area: Rect, content: &str, size: f32) {
    let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt(("grok-turn", key)));
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                Label::new(
                    RichText::new(content)
                        .font(font(size, false))
                        .color(tone(ui, BODY)),
                )
                .wrap()
                .selectable(true),
            );
        });
}
