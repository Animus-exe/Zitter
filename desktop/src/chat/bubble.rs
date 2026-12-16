//! The full message stays selectable, even when it spans several screens.
//! Only an explicit copy command sends any text to the system clipboard.
use crate::style::*;
use chrono::{Datelike, Local, NaiveDate};
use eframe::egui::{epaint::text::LayoutJob, *};
use std::time::Duration;
use zitter_api::chat::Message;

fn date_label(day: NaiveDate, previous: Option<NaiveDate>, today: NaiveDate) -> Option<String> {
    if previous == Some(day) {
        None
    } else if day == today {
        Some("Today".into())
    } else if Some(day) == today.pred_opt() {
        Some("Yesterday".into())
    } else if day.year() == today.year() {
        Some(day.format("%a, %b %-d").to_string())
    } else {
        Some(day.format("%b %-d, %Y").to_string())
    }
}

fn separator(ui: &mut Ui, label: &str) {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.), Sense::hover());
    if !ui.is_rect_visible(area) {
        return;
    }
    let center = area.center();
    let date = ui
        .painter()
        .layout_no_wrap(label.into(), font(13., true), tone(ui, GREY));
    if !ui
        .clip_rect()
        .contains_rect(Rect::from_center_size(center, date.size()))
    {
        return;
    }
    let edge = (area.width() - date.size().x) * 0.5 - 36.;
    if edge > 0. {
        line(ui, area.left() + 22., center.y, edge);
        line(ui, area.right() - 22. - edge, center.y, edge);
    }
    ui.painter()
        .galley(center - date.size() * 0.5, date, tone(ui, GREY));
}

fn copy_message(ui: &mut Ui, id: Id, body: Rect, row: &Message) {
    let x = if row.mine {
        body.left() - 23.
    } else {
        body.right() + 23.
    };
    // Keep the action beside a long message as its first line leaves the screen.
    let y = (body.top().max(ui.clip_rect().top()) + 19.).min(body.bottom() - 18.);
    let p = pos2(x, y);
    let target = Rect::from_center_size(p, Vec2::splat(32.));
    let button = ui
        .interact(target, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let now = ui.input(|i| i.time);
    let feedback = Id::new("chat-copy-feedback");
    if button.clicked() {
        ui.ctx().copy_text(row.text.clone());
        // Keep one transient checkmark, without a copy of the message.
        ui.data_mut(|d| d.insert_temp(feedback, (id, now + 1.5)));
    }
    let copied = ui
        .data_mut(|d| d.get_temp::<(Id, f64)>(feedback))
        .filter(|(last, until)| *last == id && now < *until);
    if let Some((_, until)) = copied {
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(until - now));
    }
    let hint = if copied.is_some() {
        "Copied"
    } else {
        "Copy message"
    };
    button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), hint));
    if button.hovered() || button.has_focus() {
        box_fill(ui, target, 16, LIGHT);
    }
    if copied.is_some() {
        glyph(ui, p, I::Check, 17., INK);
    } else {
        glyph(
            ui,
            p,
            I::Copy,
            15.,
            if button.hovered() { INK } else { GREY },
        );
    }
    button.on_hover_text(hint);
}

pub(super) fn bubble(
    ui: &mut Ui,
    row: &Message,
    prev: Option<&Message>,
    selected: bool,
    jump: bool,
) {
    let time = row.time.map(|t| t.with_timezone(&Local));
    if let Some(t) = time
        && let Some(label) = date_label(
            t.date_naive(),
            prev.and_then(|p| p.time)
                .map(|t| t.with_timezone(&Local).date_naive()),
            Local::now().date_naive(),
        )
    {
        separator(ui, &label);
    }
    let width = ui.available_width();
    let limit = (width * 0.78).min(width - 74.).clamp(52., 540.);
    let (background, foreground) = if row.mine { (INK, WHITE) } else { (LIGHT, INK) };
    let text = layout_text(
        ui,
        LayoutJob::simple(
            row.text.clone(),
            font(15.5, false),
            tone(ui, foreground),
            limit - 28.,
        ),
    );
    let size = text.size() + vec2(28., 20.);
    let sender = if row.mine { "You" } else { row.sender.trim() };
    let meta = if time.is_some() || !sender.is_empty() {
        22.
    } else {
        0.
    };
    let (area, response) = ui.allocate_exact_size(vec2(width, size.y + meta + 14.), Sense::hover());
    let left = if row.mine {
        area.right() - 22. - size.x
    } else {
        area.left() + 22.
    };
    let body = Rect::from_min_size(pos2(left, area.top() + meta), size);
    if jump {
        // Land on the first lines of an oversized message, never in its middle.
        let mut target = body;
        target.max.y = target
            .max
            .y
            .min(target.top() + ui.clip_rect().height() * 0.65);
        ui.scroll_to_rect(target, Some(Align::Center));
    }
    if !ui.is_rect_visible(area) {
        // Reserve the same child id as visible rows for stable text selection.
        ui.skip_ahead_auto_ids(1);
        return;
    }
    if meta > 0. {
        let caption = match time {
            Some(t) if sender.is_empty() => t.format("%H:%M").to_string(),
            Some(t) => format!(
                "{}  ·  {}",
                elide(ui, sender, 12.5, false, limit - 66.),
                t.format("%H:%M")
            ),
            None => elide(ui, sender, 12.5, false, limit),
        };
        let caption = layout_text(
            ui,
            LayoutJob::simple_singleline(caption, font(12.5, false), tone(ui, GREY)),
        );
        let x = if row.mine {
            body.right() - caption.size().x
        } else {
            body.left()
        };
        ui.painter()
            .galley(pos2(x, area.top()), caption, tone(ui, GREY));
    }
    box_fill(ui, body, 17, background);
    if selected {
        ui.painter().rect_stroke(
            body.expand(4.),
            21,
            Stroke::new(1.8, tone(ui, INK)),
            StrokeKind::Inside,
        );
    }
    // A fresh transcript can replace a row between mouse-down and release.
    // Bind the button and label to that row's content as well as position.
    let id = response
        .id
        .with((row.mine, row.time, &row.sender, &row.text));
    copy_message(ui, id.with("copy"), body, row);
    let mut label = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(body.shrink2(vec2(14., 10.))),
    );
    if row.mine {
        label.visuals_mut().selection.bg_fill = tone(ui, GREY);
    }
    label.add(Label::new(text).selectable(true));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_day_headers_distinguish_a_year_boundary_and_group_same_day_messages() {
        let today = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let yesterday = today.pred_opt().unwrap();
        let earlier = yesterday.pred_opt().unwrap();
        assert_eq!(date_label(today, None, today).as_deref(), Some("Today"));
        assert_eq!(date_label(today, Some(today), today), None);
        assert_eq!(
            date_label(yesterday, Some(earlier), today).as_deref(),
            Some("Yesterday")
        );
        assert_eq!(
            date_label(earlier, None, today).as_deref(),
            Some("Dec 30, 2025")
        );
    }

    fn message(mine: bool) -> Message {
        Message {
            sender: "Rae".into(),
            text: "Line one\nLine two 👩🏽‍💻 🇦🇺".into(),
            mine,
            time: None,
        }
    }

    fn paint(ctx: &Context, row: &Message, now: f64, events: Vec<Event>) -> FullOutput {
        ctx.run(
            RawInput {
                screen_rect: Some(rect(0., 0., 320., 480.)),
                time: Some(now),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    bubble(ui, row, None, true, false);
                });
            },
        )
    }

    fn icon(out: &FullOutput, symbol: I) -> Option<Pos2> {
        let key = char::from(symbol).to_string();
        out.shapes.iter().find_map(|item| match &item.shape {
            Shape::Text(t) if t.galley.text() == key => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
    }

    fn mouse(pos: Pos2, pressed: bool) -> Vec<Event> {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn copy_requires_a_matching_click_and_only_copies_the_unmodified_body() {
        for mine in [false, true] {
            let ctx = Context::default();
            configure(&ctx);
            theme(&ctx, mine);
            let mut row = message(mine);
            let first = paint(&ctx, &row, 0., vec![]);
            let pos = icon(&first, I::Copy).unwrap();
            assert!(first.platform_output.commands.is_empty());
            assert!(
                paint(&ctx, &row, 0.1, mouse(pos, true))
                    .platform_output
                    .commands
                    .is_empty()
            );
            let clicked = paint(&ctx, &row, 0.2, mouse(pos, false));
            assert!(matches!(clicked.platform_output.commands.as_slice(),
                 [OutputCommand::CopyText(t)] if *t == row.text));
            assert!(icon(&clicked, I::Check).is_some());
            let expired = paint(&ctx, &row, 2., vec![]);
            assert!(icon(&expired, I::Copy).is_some());
            assert!(expired.platform_output.commands.is_empty());
            paint(&ctx, &row, 2.1, mouse(pos, true));
            row.text = row.text.replace("one", "two");
            let replaced = paint(&ctx, &row, 2.2, mouse(pos, false));
            assert!(replaced.platform_output.commands.is_empty());
        }
    }

    #[test]
    fn native_text_selection_can_copy_a_single_word_without_the_header() {
        let ctx = Context::default();
        configure(&ctx);
        let mut row = message(false);
        row.text = "Line one\nLine two".into();
        let first = paint(&ctx, &row, 0., vec![]);
        let body = first
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == row.text => Some(t),
                _ => None,
            })
            .unwrap();
        let pos = |index| {
            body.pos
                + body
                    .galley
                    .pos_from_cursor(eframe::egui::text::CCursor::new(index))
                    .center()
                    .to_vec2()
        };
        paint(&ctx, &row, 0.1, mouse(pos(5), true));
        paint(&ctx, &row, 0.2, vec![Event::PointerMoved(pos(8))]);
        let release = paint(&ctx, &row, 0.3, mouse(pos(8), false));
        assert!(release.platform_output.commands.is_empty());
        let copy = paint(&ctx, &row, 0.4, vec![Event::Copy]);
        assert!(matches!(copy.platform_output.commands.as_slice(),
            [OutputCommand::CopyText(t)] if t == "one"));
    }

    #[test]
    fn a_full_length_message_wraps_without_elision_in_a_narrow_conversation() {
        let ctx = Context::default();
        configure(&ctx);
        let mut row = message(true);
        row.text = "a".repeat(2048);
        let frame = paint(&ctx, &row, 0., vec![]);
        let message = frame
            .shapes
            .iter()
            .find_map(|item| match &item.shape {
                Shape::Text(t) if t.galley.text() == row.text => Some(t),
                _ => None,
            })
            .unwrap();
        assert!(!message.galley.elided);
        assert!(message.galley.rows.len() > 2);
        assert!(message.visual_bounding_rect().left() > 40.);
        assert!(message.visual_bounding_rect().right() < 320.);
    }

    #[test]
    fn jump_targets_an_offscreen_result_before_skipping_its_paint() {
        let ctx = Context::default();
        configure(&ctx);
        let frame = |searching: bool, jump: bool| {
            let mut offset = 0.;
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., 360., 245.)),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        let scroll = ScrollArea::vertical()
                            .animated(false)
                            .stick_to_bottom(!searching)
                            .show(ui, |ui| {
                                for i in 0..14 {
                                    let mut row = message(i % 2 == 0);
                                    row.text = format!("Text {i}");
                                    bubble(ui, &row, None, searching && i == 3, jump && i == 3);
                                }
                            });
                        offset = scroll.state.offset.y;
                    });
                },
            );
            let result = output.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == "Text 3" => Some(t.visual_bounding_rect()),
                _ => None,
            });
            (offset, result)
        };
        let (bottom, _) = frame(false, false);
        let (moved, offscreen) = frame(true, true);
        assert!(offscreen.is_none() && moved < bottom && moved > 0.);
        let (_, visible) = frame(true, false);
        assert!((visible.unwrap().center().y - 122.).abs() < 12.);
    }
}
