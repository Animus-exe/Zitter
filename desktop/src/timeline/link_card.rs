//! Account website previews share the timeline's media cache. All geometry
//! is fixed before requesting artwork, so loading never moves the next row.
use super::*;
use std::sync::Arc;
use zitter_api::link_card::LinkCard;

pub(super) struct Preview<'a> {
    card: &'a LinkCard,
    size: Vec2,
    title: Arc<Galley>,
    artwork: f32,
}

impl<'a> Preview<'a> {
    pub(super) fn new(ui: &Ui, card: &'a LinkCard, width: f32) -> Self {
        let mut job = LayoutJob::simple(
            card.title.clone(),
            font(15.5, true),
            tone(ui, INK),
            (width - 28.).max(1.),
        );
        job.wrap.max_rows = 2;
        job.wrap.break_anywhere = false;
        let title = layout_text(ui, job);
        let artwork = if card.image.is_some() {
            width / 1.91
        } else {
            0.
        };
        Self {
            card,
            size: vec2(width, artwork + 46. + title.size().y),
            title,
            artwork,
        }
    }

    pub(super) fn height(&self) -> f32 {
        self.size.y
    }

    pub(super) fn draw(self, ui: &mut Ui, media: &mut Media, at: Pos2) -> Option<Action> {
        let area = Rect::from_min_size(at, self.size);
        if !ui.is_rect_visible(area) {
            return None;
        }
        let card = self.card;
        let id = ui.make_persistent_id(("website-preview", &card.url));
        let response = ui
            .interact(area, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("View link details");
        response.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                true,
                format!("View link details for {} on {}", card.title, card.domain),
            )
        });
        let active = response.hovered() || response.has_focus();
        box_fill(ui, area, 15, if active { LIGHT } else { WHITE });
        if let Some(source) = &card.image {
            let r = rect(at.x, at.y, self.size.x, self.artwork);
            if ui.is_rect_visible(r) {
                let corners = CornerRadius {
                    nw: 15,
                    ne: 15,
                    sw: 0,
                    se: 0,
                };
                if let Some(texture) = media.get(ui.ctx(), source) {
                    let ratio = r.aspect_ratio() / texture.aspect_ratio();
                    let uv = Rect::from_center_size(
                        pos2(0.5, 0.5),
                        vec2(ratio.min(1.), (1. / ratio).min(1.)),
                    );
                    Image::new(&texture)
                        .uv(uv)
                        .corner_radius(corners)
                        .paint_at(ui, r);
                } else {
                    ui.painter().rect_filled(r, corners, tone(ui, LIGHT));
                    glyph(ui, r.center(), I::Link, 24., GREY);
                }
                line(ui, r.left(), r.bottom(), r.width());
            }
        }
        let center = at.y + self.artwork + 19.;
        glyph(ui, pos2(at.x + 21., center), I::Link, 14., GREY);
        // Keep the real host first even if the label is too long to fit.
        let label = match &card.displayed_domain {
            Some(site) => format!("{} · {site}", card.domain),
            None => card.domain.clone(),
        };
        let label = elide(ui, &label, 13.5, false, self.size.x - 73.);
        text(ui, at.x + 35., center, label, 13.5, false, GREY);
        glyph(
            ui,
            pos2(area.right() - 21., center),
            I::ChevronRight,
            15.,
            if active { INK } else { GREY },
        );
        ui.painter()
            .galley(pos2(at.x + 14., center + 13.), self.title, tone(ui, INK));
        border(ui, area, 15, if response.has_focus() { INK } else { LINE });
        response
            .clicked()
            .then(|| Action::Link(zitter_api::links::Target::Web(card.url.clone())))
    }
}
