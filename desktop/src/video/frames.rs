//! Native controls for a clip that only exists in the signed-in session.
use super::transport::Pipeline;
use super::*;
pub(super) struct Stream {
    pub(super) pipeline: Pipeline,
    pub(super) command: Option<Command>,
}
impl Stream {
    pub(super) fn new(ctx: &Context) -> Result<Self, String> {
        Ok(Self {
            pipeline: Pipeline::new(ctx)?,
            command: Some(Command::Start),
        })
    }
    pub(super) fn paint(&mut self, ui: &mut Ui, r: Rect) {
        let white = Color32::WHITE;
        let p = ui.painter();
        p.rect_filled(r, 14, Color32::BLACK);
        if let Some(tex) = &self.pipeline.texture {
            let size = tex.size_vec2();
            let ratio = (r.width() / size.x).min(r.height() / size.y);
            p.image(
                tex.id(),
                Rect::from_center_size(r.center(), size * ratio),
                rect(0., 0., 1., 1.),
                white,
            );
        } else {
            Spinner::new()
                .color(white)
                .paint_at(ui, Rect::from_center_size(r.center(), Vec2::splat(24.)));
        }
        let b = r.bottom() - 19.;
        let bar = rect(r.left(), b - 20., r.width(), 39.);
        let body = Rect::from_min_max(r.min, pos2(r.right(), bar.top()));
        ui.painter()
            .rect_filled(bar, 10, Color32::from_black_alpha(195));
        let paused = self.pipeline.status.paused || self.pipeline.status.ended;
        let press = |ui: &mut Ui, center: Pos2, glyph: I, tip: &str| {
            ui.painter().text(
                center,
                Align2::CENTER_CENTER,
                char::from(glyph),
                FontId::new(18., FontFamily::Name("icon".into())),
                white,
            );
            hit(ui, Rect::from_center_size(center, Vec2::splat(31.)))
                .on_hover_text(tip)
                .clicked()
        };
        let play = press(
            ui,
            pos2(r.left() + 20., b),
            if paused { I::Play } else { I::Pause },
            if paused { "Play" } else { "Pause" },
        );
        if play || hit(ui, body).clicked() {
            self.command = Some(if paused {
                Command::Play
            } else {
                Command::Pause
            });
        }
        if press(
            ui,
            pos2(r.right() - 51., b),
            if self.pipeline.status.muted {
                I::VolumeX
            } else {
                I::Volume2
            },
            if self.pipeline.status.muted {
                "Unmute"
            } else {
                "Mute"
            },
        ) {
            self.command = Some(Command::Mute(!self.pipeline.status.muted));
        }
        if press(ui, pos2(r.right() - 18., b), I::X, "Close video") {
            self.command = Some(Command::Stop);
        }
        let duration = self.pipeline.status.duration;
        let now = self.pipeline.status.time as u64;
        let label = format!("{}:{:02}", now / 60, now % 60);
        ui.painter().text(
            pos2(r.left() + 38., b),
            Align2::LEFT_CENTER,
            label,
            font(12., true),
            white,
        );
        if duration > 0.0 {
            let range = rect(r.left() + 88., b - 12., (r.width() - 160.).max(10.), 24.);
            let head = range.left()
                + range.width() * (self.pipeline.status.time / duration).clamp(0., 1.) as f32;
            ui.painter().hline(
                range.x_range(),
                b,
                Stroke::new(3., Color32::from_white_alpha(105)),
            );
            ui.painter()
                .hline(range.left()..=head, b, Stroke::new(3., white));
            ui.painter().circle_filled(pos2(head, b), 4., white);
            let response = hit(ui, range).on_hover_text("Seek");
            if response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
            {
                self.command = Some(Command::Seek(
                    (((pos.x - range.left()) / range.width()).clamp(0., 1.) as f64) * duration,
                ));
            }
        }
    }
}
