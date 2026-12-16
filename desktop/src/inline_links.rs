//! Lay out and hit-test the same glyphs. Only destinations supplied by the
//! reader are interactive. Even an empty link list is authoritative.
use crate::style::*;
use eframe::egui::{epaint::text::LayoutJob, *};
use std::{ops::Range, sync::Arc};
use zitter_api::{
    Post,
    links::{Link, Target},
};

mod disclosure;
pub(super) use disclosure::{Disclosure, clear_expanded};

pub(super) struct Body<'a> {
    pub(super) galley: Arc<Galley>,
    links: Vec<Span<'a>>,
    controls: Option<disclosure::Controls>,
}

struct Span<'a> {
    chars: Range<usize>,
    target: &'a Target,
    id: Id,
}

pub(super) fn body<'a>(
    ui: &Ui,
    post: &'a Post,
    width: f32,
    detail: bool,
    disclosure: Disclosure,
) -> Body<'a> {
    let metrics = if detail {
        (22., 29., usize::MAX)
    } else {
        (16., 21., disclosure.row_limit())
    };
    let scope = ui.make_persistent_id(("post-links", &post.id, detail));
    let mut body = layout(ui, scope, &post.text, &post.links, width, metrics);
    if !detail {
        body.controls = disclosure.controls(ui, post, &body.galley);
    }
    body
}

pub(super) fn bio<'a>(
    ui: &Ui,
    handle: &str,
    text: &'a str,
    links: &'a [Link],
    width: f32,
) -> Body<'a> {
    let scope = ui.make_persistent_id(("bio-links", handle));
    layout(ui, scope, text, links, width, (15., 20., usize::MAX))
}

fn layout<'a>(
    ui: &Ui,
    scope: Id,
    text: &str,
    source: &'a [Link],
    width: f32,
    (size, height, limit): (f32, f32, usize),
) -> Body<'a> {
    let plain = TextFormat {
        font_id: font(size, false),
        line_height: Some(height),
        color: tone(ui, BODY),
        ..Default::default()
    };
    let linked = TextFormat {
        font_id: font(size, true),
        color: tone(ui, INK),
        ..plain.clone()
    };
    let mut job = LayoutJob::default();
    job.wrap.max_width = width.max(1.);
    job.wrap.max_rows = limit;
    let mut links = Vec::with_capacity(source.len());
    let mut byte = 0;
    let mut offset = 0;
    for link in source {
        let Some(label) = text.get(link.range.clone()) else {
            continue;
        };
        if label.is_empty() || link.range.start < byte || label.contains(char::is_whitespace) {
            continue;
        }
        let gap = &text[byte..link.range.start];
        if !gap.is_empty() {
            job.append(gap, 0., plain.clone());
            offset += gap.chars().count();
        }
        job.append(label, 0., linked.clone());
        let end = offset + label.chars().count();
        links.push(Span {
            chars: offset..end,
            target: &link.target,
            id: scope.with((link, label)),
        });
        byte = link.range.end;
        offset = end;
    }
    if byte < text.len() {
        job.append(&text[byte..], 0., plain);
    }
    Body {
        galley: layout_text(ui, job),
        links,
        controls: None,
    }
}

fn description(target: &Target) -> String {
    match target {
        Target::Profile(handle) => format!("View @{handle}"),
        Target::Post(path) => format!("View post · x.com{path}"),
        Target::List(id) => format!("View list · x.com/i/lists/{id}"),
        Target::Search(query) => format!("Search for {query}"),
        Target::Web(url) => format!("Inspect link\n{url}"),
    }
}

impl Body<'_> {
    pub(super) fn draw(&self, ui: &Ui, origin: Pos2) -> Option<Target> {
        let galley = &self.galley;
        let extent = vec2(galley.job.wrap.max_width, galley.size().y);
        let clip = ui
            .clip_rect()
            .intersect(Rect::from_min_size(origin, extent));
        if !clip.is_positive() {
            return None;
        }
        let painter = ui.painter().with_clip_rect(clip);
        painter.galley(origin, galley.clone(), tone(ui, BODY));

        // A row contains one glyph per Unicode scalar, including the invisible
        // continuations of macOS emoji. A hard newline has no corresponding
        // glyph, and the final truncation marker has no source character.
        let mut row_index = 0;
        let mut offset = 0;
        let mut lines = Vec::new();
        let mut action = None;
        for span in &self.links {
            lines.clear();
            while let Some(row) = galley.rows.get(row_index) {
                if offset >= span.chars.end || origin.y + row.pos.y >= clip.bottom() {
                    break;
                }
                let ellipsis = galley.elided && row_index + 1 == galley.rows.len();
                let visible = row.glyphs.len().saturating_sub(usize::from(ellipsis));
                let first = span.chars.start.saturating_sub(offset);
                let end = (span.chars.end - offset).min(visible);
                if first < end {
                    let start = origin + row.pos.to_vec2();
                    let left = row.glyphs[first].pos.x;
                    let mut right = row.glyphs[end - 1].max_x();
                    if let Some(next) = row.glyphs.get(end) {
                        right = right.min(next.pos.x);
                    }
                    let line = rect(start.x + left, start.y, right - left, row.size.y);
                    if line.intersect(clip).is_positive() {
                        lines.push((row_index, line));
                    }
                }
                if offset + row.char_count_including_newline() > span.chars.end {
                    break;
                }
                offset += row.char_count_including_newline();
                row_index += 1;
            }
            if span.interact(ui, &painter, &lines) {
                action = Some(span.target.clone());
            }
        }
        action
    }
}

impl Span<'_> {
    fn interact(&self, ui: &Ui, painter: &Painter, lines: &[(usize, Rect)]) -> bool {
        let mut highlight = false;
        let mut clicked = false;
        for (n, (row, line)) in lines.iter().enumerate() {
            // One tab stop per link, even when it wraps across many rows.
            let sense = if n == 0 { Sense::click() } else { Sense::CLICK };
            let hit = line.intersect(painter.clip_rect());
            let response = ui.interact(hit, self.id.with(row), sense);
            response.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Link, true, description(self.target))
            });
            // Native pointer hit slop mustn't turn punctuation into a link.
            clicked |= response.clicked()
                && response
                    .interact_pointer_pos()
                    .is_none_or(|p| hit.contains(p));
            highlight |= response.has_focus();
            if response.hover_pos().is_some_and(|p| hit.contains(p)) {
                highlight = true;
                response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_ui(|ui| {
                        ui.label(description(self.target));
                    });
            }
        }
        if highlight {
            for (_, line) in lines {
                painter.hline(
                    line.x_range(),
                    line.bottom() - 2.,
                    Stroke::new(1., tone(ui, INK)),
                );
            }
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Pos2 = pos2(40., 32.);

    #[derive(Debug, PartialEq)]
    enum Hit {
        Card,
        Control,
        Toggle,
        Open,
        Link(Target),
    }

    struct Card {
        ctx: Context,
        post: Post,
        width: f32,
        detail: bool,
        account: Option<&'static str>,
        profile: Option<&'static str>,
        clip: Rect,
        control: Option<Rect>,
    }
    impl Card {
        fn new(content: &str, width: f32, labels: &[(&str, Target)]) -> Self {
            let ctx = Context::default();
            configure(&ctx);
            let mut post = zitter_api::account::parse_snapshot(
                &serde_json::json!({
                    "path":"/home", "account":{"handle":"reader","id":"7"},
                    "posts":[{"id":"127","text":content,"author":{"handle":"writer","id":"12"},
                    "created_at":"2026-01-01T00:00:00Z"}]
                })
                .to_string(),
            )
            .unwrap()
            .posts
            .remove(0);
            post.links = labels
                .iter()
                .map(|(label, target)| {
                    let start = content.find(label).unwrap();
                    Link {
                        range: start..start + label.len(),
                        target: target.clone(),
                    }
                })
                .collect();
            Self {
                ctx,
                post,
                width,
                detail: false,
                account: Some("reader"),
                profile: None,
                clip: Rect::EVERYTHING,
                control: None,
            }
        }
        fn draw(&self, events: Vec<Event>) -> (Arc<Galley>, FullOutput, Option<Hit>) {
            let mut galley = None;
            let mut hit = None;
            let input = RawInput {
                screen_rect: Some(rect(0., 0., 800., 1100.)),
                events,
                ..Default::default()
            };
            let output = self.ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let content = match self.profile {
                        Some(handle) => {
                            bio(ui, handle, &self.post.text, &self.post.links, self.width)
                        }
                        None => {
                            let disclosure = Disclosure::for_post(
                                ui,
                                &self.post,
                                self.account.is_some(),
                                self.account,
                            );
                            body(ui, &self.post, self.width, self.detail, disclosure)
                        }
                    };
                    if !self.detail
                        && self.profile.is_none()
                        && ui
                            .interact(ui.max_rect(), Id::new("card"), Sense::click())
                            .clicked()
                    {
                        hit = Some(Hit::Card);
                    }
                    ui.shrink_clip_rect(self.clip);
                    if let Some(target) = content.draw(ui, START) {
                        assert!(hit.is_none(), "card and link both fired");
                        hit = Some(Hit::Link(target));
                    }
                    if let Some(open) = content.disclose(ui, START) {
                        assert!(hit.is_none(), "post and disclosure both fired");
                        hit = Some(if open { Hit::Open } else { Hit::Toggle });
                    }
                    if let Some(r) = self.control
                        && ui.interact(r, Id::new("control"), Sense::click()).clicked()
                    {
                        assert!(hit.is_none(), "an underlying link also fired");
                        hit = Some(Hit::Control);
                    }
                    galley = Some(content.galley);
                });
            });
            (galley.unwrap(), output, hit)
        }
        fn click(&self, pos: Pos2) -> Option<Hit> {
            self.draw(vec![Event::PointerMoved(pos)]);
            self.draw(vec![button(pos, true)]);
            self.draw(vec![button(pos, false)]).2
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
    fn key(key: Key) -> Vec<Event> {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .into()
    }
    fn label_center(frame: &FullOutput, label: &str) -> Option<Pos2> {
        frame.shapes.iter().find_map(|shape| match &shape.shape {
            Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
    }
    fn at(g: &Galley, line: usize, col: usize) -> Pos2 {
        let row = &g.rows[line];
        let glyph = &row.glyphs[col];
        START + row.pos.to_vec2() + vec2(glyph.pos.x + glyph.advance_width * 0.5, row.size.y * 0.5)
    }
    fn find(g: &Galley, c: char) -> Pos2 {
        g.rows
            .iter()
            .enumerate()
            .find_map(|(line, row)| {
                row.glyphs
                    .iter()
                    .position(|glyph| glyph.chr == c)
                    .map(|col| at(g, line, col))
            })
            .unwrap()
    }

    #[test]
    fn exact_glyphs_survive_emoji_wraps_blank_lines_and_punctuation() {
        let content = "👩🏽‍💻 🇦🇺 café (@mira), #東京.\n\n✨ 1️⃣ $TEST";
        let labels = [
            ("@mira", Target::Profile("mira".into())),
            ("#東京", Target::Search("#東京".into())),
            ("$TEST", Target::Search("$TEST".into())),
        ];
        for width in [136., 610.] {
            let card = Card::new(content, width, &labels);
            let g = card.draw(vec![]).0;
            assert_eq!(g.text(), content);
            assert_eq!(g.rows[0].size.y, 21.);
            for (label, target) in &labels {
                assert_eq!(
                    card.click(find(&g, label.chars().next().unwrap())),
                    Some(Hit::Link(target.clone()))
                );
            }
            for c in ['👩', 'é', '(', ')', ',', '.', '✨'] {
                assert_eq!(card.click(find(&g, c)), Some(Hit::Card));
            }
        }
    }

    #[test]
    fn wrapped_links_highlight_together_and_respect_clipping_and_control_priority() {
        let url = "https://example.com/path/to/a/document?view=desktop";
        let target = Target::Web(url.into());
        let mut card = Card::new(url, 140., &[(url, target.clone())]);
        theme(&card.ctx, true);
        let g = card.draw(vec![]).0;
        assert!(g.rows.len() >= 3);
        let first = at(&g, 0, 1);
        let (_, hovered, _) = card.draw(vec![Event::PointerMoved(first)]);
        assert_eq!(
            hovered.platform_output.cursor_icon,
            CursorIcon::PointingHand
        );
        assert_eq!(
            hovered
                .shapes
                .iter()
                .filter(|s| matches!(s.shape, Shape::LineSegment { .. }))
                .count(),
            g.rows.len()
        );
        for i in 0..g.rows.len() {
            assert_eq!(card.click(at(&g, i, 0)), Some(Hit::Link(target.clone())));
        }
        card.clip.min.y = START.y + g.rows[1].pos.y;
        assert_eq!(card.click(first), Some(Hit::Card));
        let second = at(&g, 1, 1);
        assert_eq!(card.click(second), Some(Hit::Link(target)));
        card.control = Some(Rect::from_center_size(second, Vec2::splat(20.)));
        assert_eq!(card.click(second), Some(Hit::Control));
    }

    #[test]
    fn feed_ellipsis_is_inert_and_full_detail_retains_later_links() {
        let url = "https://example.com/12345678901234567890";
        let content = format!("{}{url}\n#hidden", "earlier\n".repeat(14));
        let target = Target::Web(url.into());
        let later = Target::Search("#hidden".into());
        let mut card = Card::new(
            &content,
            148.,
            &[(url, target.clone()), ("#hidden", later.clone())],
        );
        let g = card.draw(vec![]).0;
        assert!(g.elided);
        assert_eq!(g.rows.len(), 15);
        assert_eq!(card.click(at(&g, 14, 0)), Some(Hit::Link(target)));
        assert_eq!(card.click(find(&g, '…')), Some(Hit::Card));
        card.detail = true;
        let full = card.draw(vec![]).0;
        assert!(!full.elided);
        assert_eq!(full.rows[0].size.y, 29.);
        assert_eq!(card.click(find(&full, '#')), Some(Hit::Link(later)));
    }

    #[test]
    fn toggling_keeps_loaded_text_and_links_in_the_same_signed_in_view() {
        let text = format!("{}👩🏽‍💻 @poet", "line\n".repeat(16));
        let target = Target::Profile("poet".into());
        let mut card = Card::new(&text, 390., &[("@poet", target.clone())]);
        let (preview, frame, _) = card.draw(vec![]);
        assert!(preview.elided);
        let more = label_center(&frame, "Show more").unwrap();
        assert_eq!(card.click(more), Some(Hit::Toggle));
        let (full, frame, _) = card.draw(vec![]);
        assert!(!full.elided);
        assert_eq!(full.text(), text);
        assert_eq!(at(&preview, 0, 0), at(&full, 0, 0));
        assert_eq!(card.click(find(&full, '@')), Some(Hit::Link(target)));
        assert!(label_center(&frame, "Open full post").is_none());
        let less = label_center(&frame, "Show less").unwrap();
        card.account = Some("different");
        assert!(card.draw(vec![]).0.elided);
        card.account = Some("reader");
        assert_eq!(card.click(less), Some(Hit::Toggle));
        assert!(card.draw(vec![]).0.elided);
        assert_eq!(card.click(more), Some(Hit::Toggle));
        clear_expanded(&card.ctx);
        assert!(card.draw(vec![]).0.elided);
        card.account = None;
        assert!(label_center(&card.draw(vec![]).1, "Show more").is_none());
    }

    #[test]
    fn remote_previews_open_native_detail_and_do_not_offer_empty_expansion() {
        let mut card = Card::new("This ends in an ellipsis…", 400., &[]);
        assert!(label_center(&card.draw(vec![]).1, "Show more").is_none());
        card.post.truncated = true;
        let more = label_center(&card.draw(vec![]).1, "Show more").unwrap();
        assert_eq!(card.click(more), Some(Hit::Open));
        card.detail = true;
        assert!(label_center(&card.draw(vec![]).1, "Show more").is_none());
    }

    #[test]
    fn expanded_preview_offers_separate_native_detail_and_collapse_at_small_widths() {
        for width in [125., 420.] {
            let mut card = Card::new(&"line\n".repeat(18), width, &[]);
            card.post.truncated = true;
            card.draw(vec![]);
            card.draw(key(Key::Tab));
            card.draw(key(Key::Tab));
            assert_eq!(card.draw(key(Key::Enter)).2, Some(Hit::Toggle));
            let frame = card.draw(vec![]).1;
            let less = label_center(&frame, "Show less").unwrap();
            let open = label_center(&frame, "Open full post").unwrap();
            assert_eq!(open.y > less.y, width < 200.);
            assert_eq!(card.click(open), Some(Hit::Open));
            assert_eq!(card.click(less), Some(Hit::Toggle));
        }
    }

    #[test]
    fn stale_or_clipped_disclosure_cannot_expand_a_different_post() {
        let mut card = Card::new(&"line\n".repeat(16), 300., &[]);
        let more = label_center(&card.draw(vec![]).1, "Show more").unwrap();
        card.draw(vec![Event::PointerMoved(more), button(more, true)]);
        card.post.id = "456".into();
        assert_eq!(card.draw(vec![button(more, false)]).2, None);
        card.clip.max.y = more.y - 18.;
        assert_eq!(card.click(more), Some(Hit::Card));
        assert!(card.draw(vec![]).0.elided);
    }

    #[test]
    fn expansion_keeps_the_scroll_anchor_and_deep_collapse_returns_to_the_post() {
        let card = Card::new(&"line\n".repeat(85), 380., &[]);
        let viewport = rect(0., 0., 420., 480.);
        let draw = |offset: Option<f32>, events| {
            let input = RawInput {
                screen_rect: Some(viewport),
                events,
                ..Default::default()
            };
            let mut post_rect = Rect::NOTHING;
            let output = card.ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let mut scroll = ScrollArea::vertical();
                    if let Some(y) = offset {
                        scroll = scroll.vertical_scroll_offset(y);
                    }
                    scroll.show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        ui.add_space(200.);
                        let state = Disclosure::for_post(ui, &card.post, true, card.account);
                        let content = body(ui, &card.post, card.width, false, state);
                        post_rect = ui.allocate_space(vec2(card.width, content.height())).1;
                        content.draw(ui, post_rect.min);
                        content.disclose(ui, post_rect.min);
                        ui.add_space(1200.);
                    });
                });
            });
            (post_rect, output)
        };
        let toggle = |frame: &FullOutput, post: Rect, label| {
            let p = label_center(frame, label).unwrap();
            assert!(post.contains(p) && viewport.contains(p));
            assert_eq!(draw(None, vec![Event::PointerMoved(p)]).0, post);
            draw(None, vec![button(p, true)]);
            draw(None, vec![button(p, false)]);
            // ScrollArea applies its pending target after computing the
            // content origin, then paints the new origin on the next frame.
            draw(None, vec![]);
            draw(None, vec![]).0
        };
        let (preview, output) = draw(Some(100.), vec![]);
        let expanded = toggle(&output, preview, "Show more");
        assert_eq!(expanded.top(), preview.top());
        assert!(expanded.height() > viewport.height() * 3.);
        let (deep, output) = draw(Some(expanded.height()), vec![]);
        assert!(deep.top() < -viewport.height());
        let collapsed = toggle(&output, deep, "Show less");
        assert_eq!(collapsed.size(), preview.size());
        assert!(viewport.contains_rect(collapsed));
    }

    #[test]
    fn bio_uses_one_tab_stop_per_link_and_keeps_clicks_scoped_to_profile() {
        let url = "https://example.com/path/to/a/document";
        let target = Target::Profile("poet".into());
        let content = format!("{url}\n{}🎨 @poet.", "line\n".repeat(15));
        let mut card = Card::new(
            &content,
            170.,
            &[(url, Target::Web(url.into())), ("@poet", target.clone())],
        );
        card.profile = Some("artist");
        let g = card.draw(vec![]).0;
        assert!(!g.elided && g.rows.len() > 17);
        assert_eq!(g.rows[0].size.y, 20.);
        card.draw(key(Key::Tab));
        card.draw(key(Key::Tab));
        assert_eq!(
            card.draw(key(Key::Enter)).2,
            Some(Hit::Link(target.clone()))
        );
        let last = g.rows.len() - 1;
        let period = at(&g, last, g.rows[last].glyphs.len() - 1);
        assert_eq!(card.click(period), None);
        let pos = find(&g, '@');
        assert_eq!(card.click(pos), Some(Hit::Link(target)));
        card.draw(vec![button(pos, true)]);
        card.profile = Some("another");
        assert_eq!(card.draw(vec![button(pos, false)]).2, None);
    }

    #[test]
    fn only_reader_links_activate_and_a_stale_press_is_cancelled() {
        let label = "x.com/mira/status/123…";
        let text = format!("🙂 @plain {label}");
        let mut card = Card::new(&text, 560., &[]);
        let g = card.draw(vec![]).0;
        assert_eq!(card.click(find(&g, '@')), Some(Hit::Card));
        let target = Target::Post("/mira/status/123".into());
        card.post.links = vec![
            Link {
                range: 1..3,
                target: target.clone(),
            },
            Link {
                range: text.find(label).unwrap()..text.len(),
                target: target.clone(),
            },
            Link {
                range: 4..usize::MAX,
                target: target.clone(),
            },
        ];
        let g = card.draw(vec![]).0;
        assert_eq!(g.text(), text);
        assert_eq!(card.click(find(&g, '@')), Some(Hit::Card));
        let pos = find(&g, '…');
        assert_eq!(card.click(pos), Some(Hit::Link(target)));
        card.draw(vec![button(pos, true)]);
        card.post.links[1].target = Target::Post("/mira/status/1234".into());
        assert_eq!(card.draw(vec![button(pos, false)]).2, None);
    }
}
