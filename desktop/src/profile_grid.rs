//! Media uses the surrounding profile's scroll area, selection and paging.
//! A thumbnail can have just a permalink and a poster. Opening it requests
//! the original post through the normal native conversation reader.
use super::*;

const GAP: f32 = 3.;

pub(super) fn grid(
    ui: &mut Ui,
    media: &mut Media,
    posts: &[&Post],
    selected: usize,
    scroll_to: bool,
) -> Option<Post> {
    let width = ui.available_width();
    if posts.is_empty() || width < 48. {
        return None;
    }
    let columns = (width / 126.).floor().clamp(1., 3.) as usize;
    let rows = posts.len().div_ceil(columns);
    let stride = (width - GAP) / columns as f32;
    let (bounds, _) =
        ui.allocate_exact_size(vec2(width, rows as f32 * stride + GAP), Sense::hover());
    let cell = |i: usize| {
        let offset = vec2((i % columns) as f32, (i / columns) as f32) * stride;
        Rect::from_min_size(
            bounds.min + offset + Vec2::splat(GAP),
            Vec2::splat(stride - GAP),
        )
    };
    if scroll_to && selected < posts.len() {
        ui.scroll_to_rect(cell(selected), Some(Align::Center));
    }

    // Reserve the whole grid for stable scroll geometry, but only touch
    // textures and register interactions for actual on-screen cells.
    let viewport = ui.clip_rect().intersect(bounds);
    if !viewport.is_positive() {
        return None;
    }
    let first = ((viewport.top() - bounds.top()) / stride).floor() as usize * columns;
    let end = ((viewport.bottom() - bounds.top()) / stride).ceil() as usize * columns;
    let mut opened = None;
    for (i, &post) in posts.iter().enumerate().take(end).skip(first) {
        let area = cell(i);
        if !ui.is_rect_visible(area) {
            continue;
        }
        let id = ui.make_persistent_id(("profile-media", &post.id));
        let response = ui
            .interact(area, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let (symbol, kind) = match &post.video {
            Some(v) if v.gif => (I::Play, "GIF"),
            Some(_) => (I::Play, "video"),
            None if post.photos.len() > 1 => (I::Images, "photos"),
            None => (I::Image, "photo"),
        };
        let description = post.photo_description(0).filter(|_| post.video.is_none());
        response.widget_info(|| {
            let mut label = format!("Open {kind} post");
            if let Some(alt) = description {
                label.push_str(". ");
                label.push_str(alt);
            }
            WidgetInfo::labeled(WidgetType::Button, true, label)
        });
        let preview = post
            .video
            .as_ref()
            .and_then(|v| v.poster.as_ref())
            .or_else(|| post.photos.first());
        let thumbnail = preview.and_then(|key| media.get(ui.ctx(), key));
        if let Some(texture) = thumbnail {
            image_at(ui, &texture, area, 4, true);
            if response.hovered() {
                ui.painter()
                    .rect_filled(area, 4, Color32::from_black_alpha(44));
            }
            if post.video.is_some() || post.photos.len() > 1 || response.hovered() {
                badge(ui, area, symbol, post.video.as_ref().is_some_and(|v| v.gif));
            }
        } else {
            box_fill(ui, area, 4, if response.hovered() { LINE } else { LIGHT });
            glyph(
                ui,
                area.center(),
                if post.video.is_some() {
                    I::CirclePlay
                } else {
                    symbol
                },
                28.,
                DIM,
            );
        }
        if i == selected || response.has_focus() {
            // A two-tone ring stays readable on both black and white images.
            for (inset, color) in [(0., INK), (2., WHITE)] {
                ui.painter().rect_stroke(
                    area.shrink(inset),
                    4,
                    Stroke::new(2., tone(ui, color)),
                    StrokeKind::Inside,
                );
            }
        }
        if response.clicked() {
            opened = Some(post.clone());
        }
        if response.hovered() {
            let text: String = description
                .unwrap_or(&post.text)
                .chars()
                .take(160)
                .collect();
            response.on_hover_text(if text.trim().is_empty() {
                format!("Open {kind} post")
            } else {
                clip(&text, 90)
            });
        }
    }
    opened
}

fn badge(ui: &Ui, area: Rect, symbol: I, gif: bool) {
    // Use constant white on a dark scrim over the photo in both themes.
    let width = if gif { 36. } else { 26. };
    let chip = rect(area.right() - width - 8., area.top() + 8., width, 25.);
    ui.painter()
        .rect_filled(chip, 8, Color32::from_black_alpha(166));
    let (mark, face) = if gif {
        ("GIF".to_owned(), font(12., true))
    } else {
        (
            char::from(symbol).to_string(),
            FontId::new(15., FontFamily::Name("icon".into())),
        )
    };
    ui.painter().text(
        chip.center(),
        Align2::CENTER_CENTER,
        mark,
        face,
        Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Post> {
        let mut items = examples();
        items.truncate(4);
        for (i, post) in items.iter_mut().enumerate() {
            post.id = (100 + i).to_string();
            post.photos = vec![format!("offline-{i}")];
            post.video = None;
            post.text.clear();
        }
        items[1].photos.clear();
        items[1].video = Some(zitter_api::Video {
            poster: None,
            gif: false,
        });
        items[2].photos.push("offline-extra".into());
        items
    }

    #[test]
    fn visible_tiles_use_cached_previews_and_reserve_the_last_row() {
        let ctx = Context::default();
        configure(&ctx);
        let mut media = Media::default();
        let items = sample();
        let posts: Vec<_> = items.iter().collect();
        let mut textures = Vec::new();
        for post in &items {
            for key in &post.photos {
                let texture = ctx.load_texture(
                    "offline",
                    ColorImage::filled([5, 3], Color32::GREEN),
                    TextureOptions::LINEAR,
                );
                textures.push(texture.id());
                media.keep(key, texture);
            }
        }
        for width in [475., 720.] {
            let mut height = 0.;
            let input = RawInput {
                screen_rect: Some(rect(0., 0., width, 150.)),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    assert!(grid(ui, &mut media, &posts, usize::MAX, true).is_none());
                    height = ui.next_widget_position().y;
                });
            });
            let painted: Vec<_> = output
                .shapes
                .iter()
                .map(|s| s.shape.texture_id())
                .filter(|id| textures.contains(id))
                .collect();
            assert_eq!(
                painted,
                textures[..2],
                "only the visible covers should be painted"
            );
            assert!((height - (2. * ((width - GAP) / 3.) + GAP)).abs() < 1.);
        }
    }

    #[test]
    fn a_posterless_video_opens_its_own_post_even_if_another_tile_is_selected() {
        let ctx = Context::default();
        configure(&ctx);
        let mut media = Media::default();
        let items = sample();
        let posts: Vec<_> = items.iter().collect();
        let mut draw = |event| {
            let mut picked = None;
            let input = RawInput {
                screen_rect: Some(rect(0., 0., 475., 360.)),
                events: vec![event],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    picked = grid(ui, &mut media, &posts, 3, false);
                });
            });
            picked
        };
        let pos = pos2(236., 83.);
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert!(draw(Event::PointerMoved(pos)).is_none());
        assert!(draw(press(true)).is_none());
        let opened = draw(press(false)).unwrap();
        assert_eq!(opened.id, items[1].id);
        assert!(opened.photos.is_empty() && opened.video.unwrap().poster.is_none());
    }
}
