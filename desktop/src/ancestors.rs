//! Compact context above the selected post. Rows are already ordered by the
//! account reader. A card never requests a thread, photo or video itself.
use super::*;
use crate::timeline::{age, wrapped};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Action {
    Post(String),
    Author(String),
}

const INSET: f32 = 74.;
const AVATAR_X: f32 = 40.;

pub(super) fn show(
    ui: &mut Ui,
    media: &mut Media,
    ancestors: &[Post],
    target: &Post,
) -> Option<Action> {
    let mut action = None;
    let mut seen = HashSet::new();
    for post in ancestors {
        if post.id == target.id
            || !reader::real(post)
            || post.id.starts_with('0')
            || !(2..=20).contains(&post.id.len())
            || !seen.insert(&post.id)
        {
            continue;
        }
        let scope = ui.make_persistent_id(("ancestor", &target.id, &post.id));
        let position = if seen.len() > 1 {
            Position::Continuation
        } else {
            Position::First
        };
        if let Some(hit) = card(ui, media, post, scope, position) {
            action = Some(hit);
        }
    }
    action
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Position {
    First,
    Continuation,
    Origin,
}

// This is a return link to a conversation we already have. Keep it visually
// separate from a verified parent chain, even when the authors are the same.
pub(super) fn origin(ui: &mut Ui, media: &mut Media, post: &Post, target: &Post) -> Option<Action> {
    let id = ui.make_persistent_id(("conversation-source", &target.id, &post.id));
    let (heading, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::hover());
    glyph(
        ui,
        pos2(heading.left() + 40., heading.center().y + 4.),
        I::MessageCircle,
        14.,
        GREY,
    );
    text(
        ui,
        heading.left() + INSET,
        heading.center().y + 4.,
        "Earlier in this conversation",
        13.,
        true,
        GREY,
    );
    card(ui, media, post, id, Position::Origin)
}

fn profile_link(handle: &str) -> bool {
    !handle.contains('/')
        && !handle.eq_ignore_ascii_case("home")
        && zitter_api::account::valid_path(&format!("/{handle}"))
}

fn hint(post: &Post) -> Option<(I, String)> {
    if let Some(card) = &post.link_card {
        return Some((I::Link, card.domain.clone()));
    }
    let media = match &post.video {
        Some(video) if video.gif => Some((I::Play, "GIF".to_owned())),
        Some(_) => Some((I::Play, "Video".to_owned())),
        None if post.photos.len() > 1 => Some((I::Images, format!("{} photos", post.photos.len()))),
        None if !post.photos.is_empty() => Some((I::Image, "Photo".to_owned())),
        None => None,
    };
    if let Some(quote) = &post.quote {
        let label = if profile_link(&quote.author.handle) {
            format!("Quoted @{}", quote.author.handle)
        } else {
            "Quoted post".into()
        };
        return Some(match media {
            Some((icon, kind)) => (icon, format!("{kind} · {label}")),
            None => (I::Quote, label),
        });
    }
    media
}

fn card(ui: &mut Ui, media: &mut Media, post: &Post, id: Id, position: Position) -> Option<Action> {
    let w = ui.available_width();
    let width = (w - INSET - 18.).max(32.);
    let body = (!post.text.trim().is_empty() || post.link_card.is_some()).then(|| {
        wrapped(
            ui,
            post.preview_text(),
            15.5,
            20.,
            width,
            if position == Position::Origin { 2 } else { 3 },
            BODY,
        )
    });
    let hint = hint(post);
    let height = 50.
        + body.as_ref().map_or(0., |text| text.size().y)
        + if hint.is_some() { 23. } else { 0. };
    let area = ui
        .allocate_exact_size(vec2(w, height.max(72.)), Sense::hover())
        .0;
    if !ui.is_rect_visible(area) {
        return None;
    }

    let who = &post.author;
    let response = ui
        .interact(area, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        let description = if post.text.is_empty() {
            hint.as_ref().map_or("Post", |(_, label)| label.as_str())
        } else {
            &post.text
        };
        WidgetInfo::labeled(
            WidgetType::Button,
            true,
            format!("Open post by {}. {description}", who.name),
        )
    });
    if response.hovered() || response.has_focus() {
        box_fill(ui, area, 0, SIDE);
    }
    if response.has_focus() {
        box_fill(ui, rect(area.left(), area.top(), 3., area.height()), 1, INK);
    }
    let center = area.min + vec2(AVATAR_X, 32.);
    // The full-size post immediately below uses a 44-point portrait centered
    // at x + 40, y + 34. Stop the connector just short of its top edge.
    let link = Stroke::new(2., tone(ui, STROKE));
    if position == Position::Continuation {
        ui.painter()
            .vline(center.x, area.top()..=center.y - 24., link);
    }
    if position == Position::Origin {
        line(ui, area.left(), area.bottom(), area.width());
    } else {
        let end = area.bottom() + ui.spacing().item_spacing.y + 7.;
        ui.painter().vline(center.x, (center.y + 24.)..=end, link);
    }
    avatar(ui, media, who, center, 40.);

    let pos = area.min + vec2(INSET, 22.);
    let (byline, stamp) = heading(ui, post, pos, width);
    if let Some(body) = body {
        ui.painter()
            .galley(pos2(pos.x, area.top() + 35.), body, tone(ui, BODY));
    }
    if let Some((icon, label)) = hint {
        let cy = area.bottom() - 23.;
        glyph(ui, pos2(pos.x + 8., cy), icon, 15., GREY);
        text(
            ui,
            pos.x + 22.,
            cy,
            elide(ui, &label, 14., false, width - 22.),
            14.,
            false,
            GREY,
        );
    }

    let mut action = response.clicked().then(|| Action::Post(post.id.clone()));
    if response.hover_pos().is_some_and(|p| stamp.contains(p)) {
        response.on_hover_text(
            post.created_at
                .with_timezone(&chrono::Local)
                .format("%-I:%M %p · %b %-d, %Y")
                .to_string(),
        );
    }
    if profile_link(&who.handle) {
        let owner = id.with((&who.id, &who.handle));
        for (part, bounds) in [
            ("avatar", Rect::from_center_size(center, Vec2::splat(40.))),
            ("name", byline),
        ] {
            let profile = ui
                .interact(bounds, owner.with(part), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!("View @{}", who.handle));
            profile.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Button, true, format!("View @{}", who.handle))
            });
            if profile.hovered() || profile.has_focus() {
                ui.painter().hline(
                    byline.x_range(),
                    byline.bottom(),
                    Stroke::new(1., tone(ui, INK)),
                );
            }
            if profile.clicked() {
                action = Some(Action::Author(who.handle.clone()));
            }
        }
    }
    action
}

fn heading(ui: &Ui, post: &Post, pos: Pos2, width: f32) -> (Rect, Rect) {
    let who = &post.author;
    let suffix = format!(" · {}", age(post));
    let measure = |s: &str| {
        ui.painter()
            .layout_no_wrap(s.into(), font(14.5, false), INK)
            .size()
            .x
    };
    let tag = if who.handle.is_empty() {
        String::new()
    } else {
        format!("@{}", who.handle)
    };
    let room = width - measure(&suffix);
    let badge = if who.verified { 23. } else { 0. };
    let max_name = room - measure(&tag).min(room * 0.5) - badge - 6.;
    let display = if !who.name.is_empty() && (who.name.is_ascii() || supports_name(ui, &who.name)) {
        &who.name
    } else {
        &who.handle
    };
    let name = text(
        ui,
        pos.x,
        pos.y,
        elide(ui, display, 15.5, true, max_name),
        15.5,
        true,
        INK,
    );
    if who.verified {
        verify(ui, pos2(name.right() + 12., pos.y));
    }
    let x = name.right() + badge + 6.;
    let handle = text(
        ui,
        x,
        pos.y,
        elide(ui, &tag, 14.5, false, pos.x + room - x),
        14.5,
        false,
        GREY,
    );
    let stamp = text(ui, handle.right(), pos.y, suffix, 14.5, false, GREY);
    (name.union(handle), stamp)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(id: &str, handle: &str, body: &str) -> Post {
        let mut post = examples().remove(0);
        post.id = id.into();
        post.author = Author {
            name: format!("Artist {handle}"),
            handle: handle.into(),
            id: handle.into(),
            avatar: None,
            verified: false,
        };
        post.text = body.into();
        post.created_at = "2023-02-11T02:30:00Z".parse().unwrap();
        post.photos.clear();
        post.quote = None;
        post.video = None;
        post
    }

    struct Thread {
        ctx: Context,
        width: f32,
        height: f32,
        previous: Vec<Post>,
        target: Post,
    }

    impl Thread {
        fn new(width: f32) -> Self {
            let ctx = Context::default();
            configure(&ctx);
            Self {
                ctx,
                width,
                height: 0.,
                previous: vec![
                    post("101", "sun", "Original post"),
                    post("102", "moon", "Follow up"),
                ],
                target: post("103", "star", "Selected"),
            }
        }

        fn draw(&mut self, events: Vec<Event>) -> (FullOutput, Option<Action>) {
            let mut result = None;
            let input = RawInput {
                screen_rect: Some(rect(0., 0., self.width, 600.)),
                events,
                ..Default::default()
            };
            let output = self.ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    result = show(ui, &mut Media::default(), &self.previous, &self.target);
                    self.height = ui.next_widget_position().y;
                });
            });
            (output, result)
        }

        fn click(&mut self, pos: Pos2) -> Option<Action> {
            self.draw(vec![Event::PointerMoved(pos)]);
            self.draw(vec![button(pos, true)]);
            self.draw(vec![button(pos, false)]).1
        }
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn rendered(output: &FullOutput) -> impl Iterator<Item = &epaint::TextShape> {
        // The native emoji renderer groups each line's text and image glyphs.
        fn as_text(shape: &Shape) -> Option<&epaint::TextShape> {
            match shape {
                Shape::Text(t) => Some(t),
                Shape::Vec(group) => group.iter().find_map(as_text),
                _ => None,
            }
        }
        output.shapes.iter().filter_map(|s| as_text(&s.shape))
    }

    fn locate(output: &FullOutput, text: &str) -> Pos2 {
        let shape = rendered(output)
            .find(|t| t.galley.text() == text)
            .unwrap_or_else(|| panic!("missing {text}"));
        shape.pos + shape.galley.size() / 2.
    }

    #[test]
    fn author_and_post_have_distinct_hits_for_each_ancestor() {
        let mut win = Thread::new(550.);
        let (out, _) = win.draw(vec![]);
        assert!(locate(&out, "Original post").y < locate(&out, "Follow up").y);
        for pos in [
            pos2(40., 32.),
            locate(&out, "Artist sun"),
            locate(&out, "@sun"),
        ] {
            assert_eq!(win.click(pos), Some(Action::Author("sun".into())));
        }
        for pos in [
            locate(&out, "Original post"),
            locate(&out, " · Feb 11, 2023"),
            pos2(6., 24.),
            pos2(447., 22.),
        ] {
            assert_eq!(win.click(pos), Some(Action::Post("101".into())));
        }
        assert_eq!(
            win.click(locate(&out, "@moon")),
            Some(Action::Author("moon".into()))
        );
        assert_eq!(
            win.click(locate(&out, "Follow up")),
            Some(Action::Post("102".into()))
        );
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::LineSegment {points, ..} if points[0].x == 40. && points[1].y == win.height + 7.)));
    }

    #[test]
    fn text_wraps_within_three_lines_and_preserves_media_and_quote_hint() {
        for width in [360., 550., 760.] {
            let mut win = Thread::new(width);
            win.previous.truncate(1);
            let row = &mut win.previous[0];
            row.author.verified = true;
            row.author.name = "A long artist name 👩‍💻 ".repeat(5);
            row.author.handle = "abcdefghijklmno".into();
            row.text = "Hello 👩‍💻\nsecond line\nthird line\n".repeat(20);
            row.photos = vec!["one".into(), "two".into()];
            row.quote = Some(Box::new(zitter_api::QuotedPost {
                id: "99".into(),
                author: post("99", "poet", "Poem").author,
                text: "Poem".into(),
                photo: None,
            }));
            let (out, _) = win.draw(vec![]);
            assert!(win.height < 210.);
            for shape in rendered(&out) {
                assert!(
                    shape.pos.x + shape.galley.size().x <= width,
                    "{:?}",
                    shape.galley.text()
                );
                assert!(shape.galley.rows.len() <= 3);
            }
            let body = rendered(&out)
                .find(|t| t.galley.text().starts_with("Hello"))
                .unwrap();
            assert!(body.galley.elided);
            let hint = locate(&out, "2 photos · Quoted @poet");
            assert!(body.pos.y + body.galley.size().y < hint.y - 8.);
            assert_eq!(win.click(hint), Some(Action::Post("101".into())));
        }
    }

    #[test]
    fn partial_media_only_context_skips_target_duplicates_and_stale_clicks() {
        let mut win = Thread::new(550.);
        let mut media = post("102", "moon", "");
        media.video = Some(zitter_api::Video {
            poster: None,
            gif: true,
        });
        win.previous = vec![
            post("bad", "sun", "Invalid"),
            media.clone(),
            media,
            win.target.clone(),
        ];
        let (out, _) = win.draw(vec![]);
        assert_eq!(
            rendered(&out).filter(|t| t.galley.text() == "GIF").count(),
            1
        );
        assert!(!rendered(&out).any(|t| matches!(t.galley.text(), "Invalid" | "Selected")));
        let hint = locate(&out, "GIF");
        assert_eq!(win.click(hint), Some(Action::Post("102".into())));
        win.draw(vec![button(hint, true)]);
        win.target.id = "104".into();
        assert_eq!(win.draw(vec![button(hint, false)]).1, None);
    }
}
