//! A lightbox for the current post. Only the selected image goes through
//! Media::get. The viewer keeps neither a second texture nor the source URL.
use crate::{media::Media, style::*};
use eframe::egui::*;

const LEVELS: [f32; 5] = [1., 1.5, 2., 3., 4.];
const BAR: f32 = 46.;

#[derive(Default, Clone, Copy)]
struct View {
    level: usize,
    pan: Vec2,
}

impl View {
    fn zoom(&mut self, level: usize, anchor: Vec2) {
        let ratio = LEVELS[level] / LEVELS[self.level];
        // Keep the pixel under the pointer in place, until an edge is reached.
        self.pan = anchor + (self.pan - anchor) * ratio;
        self.level = level;
    }

    fn layout(&mut self, stage: Rect, size: Vec2) -> (Rect, Rect) {
        let fit = (stage.width() / size.x).min(stage.height() / size.y);
        let scaled = size * (fit * LEVELS[self.level]);
        let limit = (scaled - stage.size()).max(Vec2::ZERO) * 0.5;
        self.pan = self.pan.clamp(-limit, limit);
        let image = Rect::from_center_size(stage.center() + self.pan, scaled);
        // Clip both the target and its UVs. No oversize widget can extend the
        // modal scroll area, intercept the controls or paint over its header.
        let target = image.intersect(stage);
        let uv = emath::RectTransform::from_to(image, rect(0., 0., 1., 1.)).transform_rect(target);
        (target, uv)
    }
}

#[derive(Clone, Copy)]
struct Session {
    image: Id,
    frame: u64,
    view: View,
    expanded: bool,
    copied_until: f64,
}

fn key() -> Id {
    Id::new("photo-viewer")
}

pub(super) fn reset(ctx: &Context) {
    ctx.data_mut(|data| {
        data.remove::<Session>(key());
        data.remove::<bool>(key());
    });
}

/// A timeline ALT button can open the next photo directly to its
/// description. Neither the request nor the session holds the text.
pub(super) fn open_description(ctx: &Context) {
    reset(ctx);
    ctx.data_mut(|data| data.insert_temp(key(), true));
}

fn button(ui: &mut Ui, at: Pos2, icon: I, hint: &str, enabled: bool) -> bool {
    let area = Rect::from_center_size(at, Vec2::splat(36.));
    if !enabled {
        glyph(ui, at, icon, 19., STROKE);
        return false;
    }
    let response = ui
        .interact(area, ui.id().with(hint), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(hint);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, hint));
    if response.hovered() || response.has_focus() {
        box_fill(ui, area, 18, LIGHT);
    }
    glyph(ui, at, icon, 19., INK);
    response.clicked()
}

fn pressed(ui: &Ui, key: Key) -> bool {
    ui.input_mut(|input| input.consume_key(Modifiers::NONE, key))
}

fn navigate(ui: &mut Ui, bar: Rect, index: &mut usize, count: usize) {
    if count < 2 {
        return;
    }
    let at = bar.left_center() + vec2(18., 0.);
    let previous = button(ui, at, I::ChevronLeft, "Previous photo (←)", true);
    let next = button(
        ui,
        at + vec2(108., 0.),
        I::ChevronRight,
        "Next photo (→)",
        true,
    );
    if previous || pressed(ui, Key::ArrowLeft) {
        *index = (*index + count - 1) % count;
    } else if next || pressed(ui, Key::ArrowRight) {
        *index = (*index + 1) % count;
    }
    centered(
        ui,
        at + vec2(54., 0.),
        format!("{} of {count}", *index + 1),
        14.,
        true,
        INK,
    );
}

fn controls(ui: &mut Ui, bar: Rect, view: &mut View) {
    let end = bar.right_center() - vec2(18., 0.);
    let middle = end - vec2(52., 0.);
    let minus = button(
        ui,
        end - vec2(104., 0.),
        I::Minus,
        "Zoom out (−)",
        view.level > 0,
    );
    let plus = button(
        ui,
        end,
        I::Plus,
        "Zoom in (+)",
        view.level + 1 < LEVELS.len(),
    );
    let fit = Rect::from_center_size(middle, vec2(60., 34.));
    let reset = hit(ui, fit).on_hover_text("Fit photo (0)");
    reset.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Fit photo"));
    if reset.hovered() || reset.has_focus() {
        box_fill(ui, fit, 17, LIGHT);
    }
    if reset.clicked() || pressed(ui, Key::Num0) {
        *view = View::default();
    } else if minus || pressed(ui, Key::Minus) {
        view.zoom(view.level.saturating_sub(1), Vec2::ZERO);
    } else if plus || pressed(ui, Key::Plus) || pressed(ui, Key::Equals) {
        view.zoom((view.level + 1).min(LEVELS.len() - 1), Vec2::ZERO);
    }
    let label = if view.level == 0 {
        "Fit".to_owned()
    } else {
        format!("{}×", LEVELS[view.level])
    };
    centered(ui, middle, label, 14., true, INK);
}

fn description_toggle(ui: &mut Ui, center: Pos2, expanded: &mut bool) {
    let area = Rect::from_center_size(center, vec2(56., 32.));
    let hint = if *expanded {
        "Hide image description (A)"
    } else {
        "Show image description (A)"
    };
    let response = ui
        .interact(area, ui.id().with("photo-alt"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(hint);
    if response.clicked() || pressed(ui, Key::A) {
        *expanded = !*expanded;
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, *expanded, hint));
    if *expanded {
        box_fill(ui, area, 16, if response.hovered() { PRESSED } else { INK });
    } else {
        if response.hovered() {
            box_fill(ui, area, 16, LIGHT);
        }
        border(ui, area, 16, STROKE);
    }
    if response.has_focus() {
        border(ui, area.expand(2.), 18, INK);
    }
    centered(
        ui,
        center,
        "ALT",
        13.,
        true,
        if *expanded { WHITE } else { INK },
    );
}

/// Reserve space above the toolbar so opening ALT never obscures a
/// corner of the photo or takes drag gestures away from the image.
fn description_panel(
    ui: &mut Ui,
    stage: &mut Rect,
    alt: &str,
    session: &mut Session,
    opening: bool,
) {
    let width = (stage.width() - 44.).max(1.);
    let galley = layout_text(
        ui,
        text::LayoutJob::simple(alt.to_owned(), font(15., false), tone(ui, BODY), width),
    );
    let height = (galley.size().y + 56.).min((stage.height() * 0.45).clamp(80., 194.));
    let panel = Rect::from_min_size(
        stage.left_bottom() - vec2(0., height),
        vec2(stage.width(), height),
    );
    stage.max.y = panel.top() - 8.;
    // A mouse press which outlives its original photo must never copy
    // a different description on release.
    let ui = &mut ui.new_child(
        UiBuilder::new()
            .max_rect(panel)
            .id_salt((session.image, alt)),
    );
    box_fill(ui, panel, 14, SIDE);
    border(ui, panel, 14, LINE);
    let heading = panel.min + vec2(16., 21.);
    text(
        ui,
        heading.x,
        heading.y,
        elide(ui, "Image description", 15., true, width - 24.),
        15.,
        true,
        INK,
    );
    let now = ui.input(|i| i.time);
    let icon = if now < session.copied_until {
        I::Check
    } else {
        I::Copy
    };
    if button(
        ui,
        panel.right_top() + vec2(-24., 21.),
        icon,
        "Copy image description",
        true,
    ) {
        ui.ctx().copy_text(alt.to_owned());
        session.copied_until = now + 1.5;
        ui.ctx().request_repaint();
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(1500));
    }
    let body = Rect::from_min_max(panel.min + vec2(16., 40.), panel.max - vec2(10., 12.));
    let mut child = ui.new_child(UiBuilder::new().max_rect(body).id_salt("photo-description"));
    child.shrink_clip_rect(body);
    let mut scroll = ScrollArea::vertical()
        .min_scrolled_height(1.)
        .max_height(body.height())
        .auto_shrink([false, false]);
    if opening {
        scroll = scroll.vertical_scroll_offset(0.);
    }
    scroll.show(&mut child, |ui| {
        ui.add(Label::new(galley).selectable(false));
        for (key, amount) in [
            (Key::ArrowUp, 36.),
            (Key::ArrowDown, -36.),
            (Key::PageUp, body.height()),
            (Key::PageDown, -body.height()),
        ] {
            if pressed(ui, key) {
                ui.scroll_with_delta(vec2(0., amount));
            }
        }
    });
}

pub(super) fn show(
    ui: &mut Ui,
    media: &mut Media,
    index: &mut usize,
    photos: &[String],
    descriptions: &[Option<String>],
) {
    if photos.is_empty() {
        reset(ui.ctx());
        return;
    }
    *index = (*index).min(photos.len() - 1);
    let split = ui.available_width() < 356. && photos.len() > 1;
    let toolbar = if split { BAR * 2. } else { BAR };
    let height = ui
        .available_height()
        .min(ui.ctx().content_rect().height() - 148.)
        .max(toolbar + 1.);
    let (body, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let mut stage = Rect::from_min_max(body.min, body.max - vec2(0., toolbar));
    let bar = Rect::from_min_max(body.left_bottom() - vec2(0., 36.), body.max);
    let nav = if split {
        bar.translate(vec2(0., -BAR))
    } else {
        bar
    };
    navigate(ui, nav, index, photos.len());

    let image = Id::new((*index, &photos[*index]));
    let frame = ui.ctx().cumulative_frame_nr();
    let mut session = ui
        .data(|data| data.get_temp::<Session>(key()))
        .filter(|s| s.image == image && frame.saturating_sub(s.frame) <= 1)
        .unwrap_or(Session {
            image,
            frame,
            view: View::default(),
            expanded: false,
            copied_until: 0.,
        });
    session.frame = frame;
    let requested = ui
        .data_mut(|data| data.remove_temp::<bool>(key()))
        .unwrap_or(false);
    let alt = descriptions
        .get(*index)
        .and_then(Option::as_deref)
        .filter(|s| !s.trim().is_empty());
    if let Some(alt) = alt {
        let center = if split {
            nav.right_center() - vec2(30., 0.)
        } else if photos.len() == 1 {
            nav.left_center() + vec2(30., 0.)
        } else {
            nav.center()
        };
        let was_open = session.expanded;
        session.expanded |= requested;
        description_toggle(ui, center, &mut session.expanded);
        if session.expanded && stage.height() >= 90. {
            description_panel(ui, &mut stage, alt, &mut session, !was_open);
        }
    } else {
        session.expanded = false;
    }

    box_fill(ui, stage, 14, SIDE);
    let texture = media.get(ui.ctx(), &photos[*index]);
    let response = ui.interact(
        stage,
        ui.id().with(image),
        if texture.is_some() {
            Sense::click_and_drag()
        } else {
            Sense::focusable_noninteractive()
        },
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, alt.unwrap_or("Photo")));
    let Some(texture) = texture else {
        if stage.height() >= 64. {
            glyph(ui, stage.center() - vec2(0., 16.), I::Image, 24., DIM);
            centered(
                ui,
                stage.center() + vec2(0., 17.),
                elide(
                    ui,
                    "Image unavailable or still loading.",
                    14.,
                    false,
                    stage.width() - 12.,
                ),
                14.,
                false,
                GREY,
            );
        }
        ui.data_mut(|data| data.insert_temp(key(), session));
        return;
    };
    let view = &mut session.view;
    if response.double_clicked() {
        if view.level == 0 {
            let anchor = response.interact_pointer_pos().unwrap_or(stage.center());
            view.zoom(2, anchor - stage.center());
        } else {
            *view = View::default();
        }
    } else if view.level > 0 {
        view.pan += response.drag_delta();
    }
    controls(ui, bar, view);
    let cursor = if view.level == 0 {
        CursorIcon::ZoomIn
    } else if response.dragged() {
        CursorIcon::Grabbing
    } else {
        CursorIcon::Grab
    };
    response.on_hover_and_drag_cursor(cursor);
    let (target, uv) = view.layout(stage, texture.size_vec2());
    Image::new(&texture)
        .uv(uv)
        .corner_radius(14)
        .paint_at(ui, target);
    border(ui, stage, 14, LINE);
    if bar.width() >= 478. && alt.is_none() {
        let hint = if view.level == 0 {
            "Double-click to zoom"
        } else {
            "Drag to pan"
        };
        centered(ui, bar.center(), hint, 13., false, GREY);
    }
    ui.data_mut(|data| data.insert_temp(key(), session));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key) -> Vec<Event> {
        [true, false]
            .into_iter()
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .collect()
    }

    fn painted(output: &FullOutput, text: &str) -> Option<Rect> {
        fn locate(shape: &Shape, text: &str) -> Option<Rect> {
            match shape {
                Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect()),
                Shape::Vec(group) => group.iter().find_map(|part| locate(part, text)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|item| locate(&item.shape, text))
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
    fn a_description_can_open_without_a_texture_and_resets_on_navigation_or_close() {
        let ctx = Context::default();
        configure(&ctx);
        let mut media = Media::default();
        let photos = ["a".into(), "b".into(), "c".into()];
        let descriptions = [Some("Café, 6 am".into()), Some("Pines".into()), None];
        let mut index = 0;
        let mut frame = |events| {
            ctx.run(
                RawInput {
                    events,
                    screen_rect: Some(rect(0., 0., 700., 600.)),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        show(ui, &mut media, &mut index, &photos, &descriptions);
                    });
                },
            )
        };
        open_description(&ctx);
        let output = frame(vec![]);
        assert!(painted(&output, "Café, 6 am").is_some());
        assert!(output.platform_output.commands.is_empty());
        let next = frame(press(Key::ArrowRight));
        assert!(painted(&next, "ALT").is_some());
        assert!(painted(&next, "Pines").is_none());
        assert!(painted(&frame(press(Key::A)), "Pines").is_some());
        assert!(painted(&frame(press(Key::A)), "Pines").is_none());
        assert!(painted(&frame(press(Key::ArrowRight)), "ALT").is_none());
        open_description(&ctx);
        frame(vec![]);
        assert!(painted(&frame(press(Key::ArrowRight)), "Café, 6 am").is_none());
        open_description(&ctx);
        reset(&ctx);
        assert!(painted(&frame(vec![]), "Café, 6 am").is_none());
    }

    #[test]
    fn narrow_gallery_wraps_and_scrolls_alt_and_copies_only_on_request() {
        let ctx = Context::default();
        configure(&ctx);
        theme(&ctx, true);
        let photos = ["a".into(), "b".into()];
        let mut media = Media::default();
        media.keep(
            "a",
            ctx.load_texture(
                "test",
                ColorImage::filled([10, 20], Color32::BLACK),
                TextureOptions::LINEAR,
            ),
        );
        let alt = format!(
            "Sunset 🌅\n{}\nhttps://example.org/",
            "Été by the sea. ".repeat(56)
        );
        let descriptions = [Some(alt.clone()), None];
        let mut index = 0;
        let mut frame = |events| {
            ctx.run(
                RawInput {
                    events,
                    screen_rect: Some(rect(0., 0., 310., 600.)),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.set_width(284.);
                        let output = ScrollArea::vertical().max_height(462.).show(ui, |ui| {
                            ui.set_width(284.);
                            show(ui, &mut media, &mut index, &photos, &descriptions);
                        });
                        assert!(output.content_size.y <= 462.);
                        assert!(output.content_size.x <= 284.);
                    });
                },
            )
        };
        let initial = frame(vec![]);
        let toggle = painted(&initial, "ALT").unwrap();
        assert!(!toggle.intersects(painted(&initial, "Fit").unwrap()));
        assert!(!toggle.intersects(painted(&initial, "1 of 2").unwrap()));
        frame(mouse(toggle.center(), true));
        let shown = frame(mouse(toggle.center(), false));
        let body = painted(&shown, &alt).unwrap();
        assert!(body.width() <= 242. && body.height() > 194.);
        assert!(shown.platform_output.commands.is_empty());
        frame(press(Key::PageDown));
        // Let egui animate the target offset over a few frames.
        for _ in 0..4 {
            frame(vec![]);
        }
        let scrolled = frame(vec![]);
        assert!(painted(&scrolled, &alt).unwrap().top() < body.top());
        let copy = painted(&scrolled, &char::from(I::Copy).to_string())
            .unwrap()
            .center();
        assert!(frame(mouse(copy, true)).platform_output.commands.is_empty());
        let clicked = frame(mouse(copy, false));
        assert_eq!(
            clicked.platform_output.commands,
            vec![OutputCommand::CopyText(alt)]
        );
        let zoomed = frame(press(Key::Plus));
        assert!(painted(&zoomed, "1.5×").is_some());
        assert!(painted(&zoomed, "Image description").is_some());
        reset(&ctx);
        assert!(painted(&frame(vec![]), "Image description").is_none());
    }

    #[test]
    fn fits_whole_image_then_clips_and_limits_pan_after_resize() {
        let stage = rect(20., 50., 500., 400.);
        let size = vec2(1000., 400.);
        let mut view = View::default();
        let (target, uv) = view.layout(stage, size);
        assert_eq!(target, rect(20., 150., 500., 200.));
        assert_eq!(uv, rect(0., 0., 1., 1.));

        // Zoom in around the right half. The same pixel stays at the anchor.
        view.zoom(2, vec2(125., 0.));
        let (target, uv) = view.layout(stage, size);
        assert_eq!(target, stage);
        assert_eq!(uv.left() + 0.75 * uv.width(), 0.75);
        view.pan = vec2(-5000., 5000.);
        let (target, uv) = view.layout(stage, size);
        assert_eq!(target, stage);
        assert_eq!(view.pan, vec2(-250., 0.));
        assert_eq!(uv, rect(0.5, 0., 0.5, 1.));

        let resized = rect(50., 10., 300., 400.);
        let (target, uv) = view.layout(resized, size);
        assert_eq!(view.pan, vec2(-150., 0.));
        assert!(resized.contains_rect(target));
        assert_eq!(uv.right(), 1.);
        view.zoom(0, Vec2::ZERO);
        let (target, uv) = view.layout(resized, vec2(400., 1000.));
        assert_eq!(view.pan, Vec2::ZERO);
        assert_eq!(target, rect(120., 10., 160., 400.));
        assert_eq!(uv, rect(0., 0., 1., 1.));
    }

    #[test]
    fn headless_gallery_navigation_zoom_drag_and_reopen_at_minimum_size() {
        let ctx = Context::default();
        configure(&ctx);
        let mut media = Media::default();
        let photos = ["a".to_owned(), "b".to_owned()];
        for source in &photos {
            media.keep(
                source,
                ctx.load_texture(
                    "fixture",
                    ColorImage::filled([20, 10], Color32::WHITE),
                    TextureOptions::LINEAR,
                ),
            );
        }
        let mut index = 0;
        let mut frame = |events| {
            let input = RawInput {
                events,
                screen_rect: Some(rect(0., 0., 700., 600.)),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(560.);
                    let output = ScrollArea::vertical().max_height(462.).show(ui, |ui| {
                        ui.set_width(560.);
                        show(ui, &mut media, &mut index, &photos, &[]);
                    });
                    assert!(output.content_size.y <= 462.);
                    assert!(output.content_size.x <= 560., "{:?}", output.content_size);
                });
            });
            let view = ctx.data(|d| d.get_temp::<Session>(key()).unwrap().view);
            (index, view.level)
        };
        assert_eq!(frame(vec![]), (0, 0));
        assert_eq!(frame(press(Key::Plus)), (0, 1));
        assert_eq!(frame(press(Key::ArrowLeft)), (1, 0));
        assert_eq!(frame(press(Key::ArrowRight)), (0, 0));
        assert_eq!(frame(press(Key::Equals)), (0, 1));
        assert_eq!(frame(press(Key::Minus)), (0, 0));
        assert_eq!(frame(press(Key::Plus)), (0, 1));
        reset(&ctx);
        assert_eq!(frame(vec![]), (0, 0));

        let at = pos2(240., 180.);
        let pointer = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(at)]);
        for level in [0, 2] {
            frame(vec![pointer(at, true)]);
            assert_eq!(frame(vec![pointer(at, false)]), (0, level));
        }
        let pan = || ctx.data(|data| data.get_temp::<Session>(key()).unwrap().view.pan);
        let old = pan();
        let delta = vec2(53., 21.);
        frame(vec![pointer(at, true)]);
        frame(vec![Event::PointerMoved(at + delta)]);
        assert_eq!(pan(), old + delta);
        frame(vec![pointer(at + delta, false)]);
        assert_eq!(frame(press(Key::Num0)), (0, 0));
        assert_eq!(pan(), Vec2::ZERO);
    }
}
