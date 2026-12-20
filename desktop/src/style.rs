use crate::media::Media;
use eframe::egui::epaint::text::LayoutJob;
use eframe::egui::*;
pub use lucide_icons::Icon as I;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;
use zitter_api::Author;

// Daylight colors double as semantic tokens. All interface painting (including
// glyphs and text) uses the inverse palette in lights-out mode. Media is untouched.
pub const WHITE: Color32 = Color32::WHITE;
pub const SIDE: Color32 = rgb(0xf9f9f9);
pub const LIGHT: Color32 = rgb(0xf1f1f1);
pub const LINE: Color32 = rgb(0xe6e6e6);
pub const STROKE: Color32 = rgb(0xcfcfcf);
pub const INK: Color32 = Color32::BLACK;
pub const BODY: Color32 = rgb(0x101010);
pub const GREY: Color32 = rgb(0x606060);
pub const DIM: Color32 = rgb(0x737373);
pub const PRESSED: Color32 = rgb(0x282828);
pub const fn rgb(n: u32) -> Color32 {
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

#[cfg(target_os = "macos")]
fn symbol_fonts() -> &'static [(&'static str, Vec<u8>)] {
    // Share the same bytes between egui's font definitions and its rasterizer.
    static FONTS: std::sync::OnceLock<Vec<(&str, Vec<u8>)>> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        ["Apple Symbols.ttf", "Supplemental/STIXGeneral.otf"]
            .into_iter()
            .filter_map(|name| {
                let bytes = std::fs::read(format!("/System/Library/Fonts/{name}")).ok()?;
                ab_glyph::FontRef::try_from_slice(&bytes).ok()?;
                Some((name, bytes))
            })
            .collect()
    })
}

pub fn configure(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    for (name, data) in [
        (
            "Inter",
            include_bytes!("../assets/Inter-Regular.ttf").as_slice(),
        ),
        (
            "Semibold",
            include_bytes!("../assets/Inter-SemiBold.ttf").as_slice(),
        ),
        ("Lucide", lucide_icons::LUCIDE_FONT_BYTES),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(data).into());
    }
    fonts
        .families
        .get_mut(&FontFamily::Proportional)
        .unwrap()
        .insert(0, "Inter".into());
    // Use local math/symbol faces when present. They cover stylized display names.
    #[cfg(target_os = "macos")]
    for &(name, ref bytes) in symbol_fonts() {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(bytes).into());
        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .push(name.into());
    }
    let mut bold = fonts.families[&FontFamily::Proportional].clone();
    bold[0] = "Semibold".into();
    fonts.families.insert(FontFamily::Name("bold".into()), bold);
    fonts
        .families
        .insert(FontFamily::Name("icon".into()), vec!["Lucide".into()]);
    ctx.set_fonts(fonts);
    #[cfg(target_os = "macos")]
    crate::emoji::install(ctx);
    theme(ctx, false);
}

fn palette(dark: bool, c: Color32) -> Color32 {
    if !dark {
        return c;
    }
    match c {
        WHITE => Color32::BLACK,
        INK => Color32::WHITE,
        BODY => rgb(0xe7e7e7),
        GREY => rgb(0x999999),
        DIM => rgb(0x8b8b8b),
        LIGHT => rgb(0x191919),
        SIDE => rgb(0x0c0c0c),
        LINE => rgb(0x292929),
        STROKE => rgb(0x454545),
        PRESSED => rgb(0xd9d9d9),
        _ => c,
    }
}
pub fn tone(ui: &Ui, c: Color32) -> Color32 {
    palette(ui.visuals().dark_mode, c)
}
pub fn theme(ctx: &Context, dark: bool) {
    let color = |c| palette(dark, c);
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.override_text_color = Some(color(BODY));
    v.weak_text_color = Some(color(DIM));
    v.panel_fill = color(WHITE);
    v.window_fill = color(WHITE);
    v.window_stroke = Stroke::new(1., color(LINE));
    v.extreme_bg_color = color(SIDE);
    v.faint_bg_color = color(LIGHT);
    v.selection.bg_fill = if dark { rgb(0x484848) } else { rgb(0xdcdcdc) };
    v.selection.stroke = Stroke::new(1., color(INK));
    v.hyperlink_color = color(INK);
    v.text_cursor.stroke = Stroke::new(1.7, color(INK));
    v.window_corner_radius = CornerRadius::same(20);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1., color(LINE));
    v.widgets.noninteractive.weak_bg_fill = color(SIDE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1., color(BODY));
    for (state, fill, stroke) in [
        (&mut v.widgets.inactive, SIDE, LINE),
        (&mut v.widgets.hovered, LIGHT, STROKE),
        (&mut v.widgets.active, LIGHT, INK),
        (&mut v.widgets.open, LIGHT, STROKE),
    ] {
        state.weak_bg_fill = color(fill);
        state.bg_fill = color(fill);
        state.bg_stroke = Stroke::new(1., color(stroke));
        state.fg_stroke = Stroke::new(1.4, color(INK));
        state.corner_radius = CornerRadius::same(10);
    }
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.text_styles.insert(TextStyle::Body, font(15., false));
        s.text_styles.insert(TextStyle::Button, font(15., true));
        s.spacing.interact_size.y = 26.;
        s.spacing.item_spacing = vec2(6., 6.);
        s.spacing.tooltip_width = 270.;
    });
}
/// The angular Z from the app icon without the icon's rounded square.
pub fn brand(ui: &Ui, center: Pos2, size: f32) {
    brand_color(ui, center, size, INK);
}

pub fn brand_color(ui: &Ui, center: Pos2, size: f32, color: Color32) {
    let p = |x: f32, y: f32| center + vec2(x - 16., y - 16.) * (size / 32.);
    let ink = tone(ui, color);
    for points in [
        [p(5., 3.), p(31., 3.), p(26., 9.), p(0., 9.)],
        [p(22., 8.), p(27., 8.), p(10., 24.), p(4., 24.)],
        [p(5., 23.), p(32., 23.), p(27., 29.), p(0., 29.)],
    ] {
        ui.painter()
            .add(Shape::convex_polygon(points.to_vec(), ink, Stroke::NONE));
    }
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
pub fn font(size: f32, bold: bool) -> FontId {
    if bold {
        FontId::new(size, FontFamily::Name("bold".into()))
    } else {
        FontId::proportional(size)
    }
}
pub fn layout_text(ui: &Ui, job: LayoutJob) -> Arc<Galley> {
    #[cfg(target_os = "macos")]
    {
        crate::emoji::layout(ui, job)
    }
    #[cfg(not(target_os = "macos"))]
    {
        ui.painter().layout_job(job)
    }
}

pub fn edit_layout(size: f32) -> impl FnMut(&Ui, &dyn TextBuffer, f32) -> Arc<Galley> {
    move |ui, buffer, width| {
        layout_text(
            ui,
            LayoutJob::simple(
                buffer.as_str().into(),
                font(size, false),
                tone(ui, BODY),
                width,
            ),
        )
    }
}

pub fn supports_name(ui: &Ui, name: &str) -> bool {
    let id = font(15.5, true);
    ui.fonts_mut(|f| {
        name.graphemes(true).all(|cluster| {
            #[cfg(target_os = "macos")]
            if crate::emoji::candidate(cluster) {
                return true;
            }
            f.has_glyphs(&id, cluster)
        })
    })
}

pub fn text(
    ui: &Ui,
    x: f32,
    y: f32,
    s: impl ToString,
    size: f32,
    bold: bool,
    color: Color32,
) -> Rect {
    let color = tone(ui, color);
    let galley = layout_text(
        ui,
        LayoutJob::simple(s.to_string(), font(size, bold), color, f32::INFINITY),
    );
    let area = Align2::LEFT_CENTER.anchor_size(pos2(x, y), galley.size());
    ui.painter().galley(area.min, galley, color);
    area
}
pub fn centered(ui: &Ui, p: Pos2, s: impl ToString, size: f32, bold: bool, color: Color32) {
    let color = tone(ui, color);
    let galley = layout_text(
        ui,
        LayoutJob::simple(s.to_string(), font(size, bold), color, f32::INFINITY),
    );
    let area = Align2::CENTER_CENTER.anchor_size(p, galley.size());
    ui.painter().galley(area.min, galley, color);
}
pub fn glyph(ui: &Ui, p: Pos2, i: I, size: f32, color: Color32) {
    ui.painter().text(
        p,
        Align2::CENTER_CENTER,
        char::from(i),
        FontId::new(size, FontFamily::Name("icon".into())),
        tone(ui, color),
    );
}
pub fn line(ui: &Ui, x: f32, y: f32, w: f32) {
    ui.painter()
        .hline(x..=x + w, y, Stroke::new(1., tone(ui, LINE)));
}
pub fn box_fill(ui: &Ui, r: Rect, radius: u8, color: Color32) {
    ui.painter().rect_filled(r, radius, tone(ui, color));
}
pub fn border(ui: &Ui, r: Rect, radius: u8, color: Color32) {
    ui.painter().rect_stroke(
        r,
        radius,
        Stroke::new(1., tone(ui, color)),
        StrokeKind::Inside,
    );
}
pub fn hit(ui: &mut Ui, r: Rect) -> Response {
    let id = ui.next_auto_id();
    ui.skip_ahead_auto_ids(1);
    ui.interact(r, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}
pub fn icon_button(ui: &mut Ui, p: Pos2, i: I, tip: &str) -> bool {
    let r = Rect::from_center_size(p, Vec2::splat(32.));
    let resp = hit(ui, r);
    if resp.hovered() {
        box_fill(ui, r, 16, LIGHT);
    }
    glyph(ui, p, i, 18., if resp.hovered() { INK } else { GREY });
    resp.on_hover_text(tip).clicked()
}
pub fn pill(ui: &mut Ui, r: Rect, label: &str, primary: bool) -> bool {
    let resp = hit(ui, r);
    let radius = (r.height() / 2.).ceil() as u8;
    if primary {
        box_fill(ui, r, radius, if resp.hovered() { PRESSED } else { INK });
    } else {
        if resp.hovered() {
            box_fill(ui, r, radius, LIGHT);
        }
        border(ui, r, radius, if resp.has_focus() { INK } else { STROKE });
    }
    centered(
        ui,
        r.center(),
        label,
        if r.height() <= 35. { 14. } else { 15. },
        true,
        if primary { WHITE } else { INK },
    );
    resp.clicked()
}
pub fn toggle(ui: &mut Ui, r: Rect, label: &str, i: I, on: &mut bool) -> bool {
    let resp = hit(ui, r);
    if resp.clicked() {
        *on = !*on;
    }
    let cy = r.center().y;
    glyph(ui, pos2(r.left() + 9., cy), i, 17., GREY);
    text(ui, r.left() + 28., cy, label, 15., false, BODY);
    let track = rect(r.right() - 36., cy - 10., 36., 20.);
    let track_color = match (*on, resp.hovered()) {
        (true, false) => INK,
        (true, true) => PRESSED,
        (false, true) => DIM,
        (false, false) => STROKE,
    };
    box_fill(ui, track, 10, track_color);
    ui.painter().circle_filled(
        pos2(track.left() + if *on { 26. } else { 10. }, cy),
        7.,
        if *on { tone(ui, WHITE) } else { Color32::WHITE },
    );
    resp.clicked()
}
pub fn image_at(ui: &Ui, t: &TextureHandle, r: Rect, radius: u8, crop: bool) {
    let mut img = Image::new(t).corner_radius(radius);
    if crop {
        let ratio = r.aspect_ratio() / (t.aspect_ratio());
        let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(ratio.min(1.), (1. / ratio).min(1.)));
        img = img.uv(uv);
    }
    img.paint_at(ui, r);
}
pub fn avatar(ui: &Ui, media: &mut Media, who: &Author, p: Pos2, size: f32) {
    let r = Rect::from_center_size(p, Vec2::splat(size));
    if !ui.is_rect_visible(r) {
        return;
    }
    if let Some(t) = who.avatar.as_ref().and_then(|s| media.get(ui.ctx(), s)) {
        image_at(ui, &t, r, (size / 2.) as u8, true);
    } else {
        ui.painter().circle_filled(p, size / 2., tone(ui, LIGHT));
        centered(
            ui,
            p,
            who.name.graphemes(true).next().unwrap_or("?"),
            size * 0.51,
            true,
            INK,
        );
    }
}
pub fn verify(ui: &Ui, p: Pos2) {
    let poly = (0..24)
        .map(|n| {
            p + Vec2::angled(n as f32 * std::f32::consts::TAU / 24.)
                * if n % 2 == 0 { 8.1 } else { 7.1 }
        })
        .collect();
    ui.painter()
        .add(Shape::convex_polygon(poly, tone(ui, INK), Stroke::NONE));
    glyph(ui, p, I::Check, 10., WHITE);
}
pub fn clip(s: &str, n: usize) -> String {
    let clean = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.graphemes(true).count() > n {
        format!(
            "{}…",
            clean
                .graphemes(true)
                .take(n.saturating_sub(1))
                .collect::<String>()
        )
    } else {
        clean
    }
}
pub fn elide(ui: &Ui, s: &str, size: f32, bold: bool, w: f32) -> String {
    let mut job =
        epaint::text::LayoutJob::simple_singleline(s.replace('\n', " "), font(size, bold), INK);
    job.wrap = epaint::text::TextWrapping::truncate_at_width(w.max(10.));
    let galley = layout_text(ui, job);
    if galley.elided {
        galley.rows[0].text()
    } else {
        s.replace('\n', " ")
    }
}
pub fn field(
    ui: &mut Ui,
    r: Rect,
    id: &str,
    value: &mut String,
    hint: &str,
    rows: usize,
) -> Response {
    let area_id = ui.make_persistent_id(id);
    let active = ui.memory(|mem| mem.has_focus(area_id));
    box_fill(ui, r, 12, WHITE);
    border(ui, r, 12, if active { INK } else { STROKE });
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(r.shrink2(vec2(12., 9.)))
            .id_salt(id),
    );
    child.set_clip_rect(r.intersect(ui.clip_rect()));
    let edit = if rows > 1 {
        TextEdit::multiline(value)
    } else {
        TextEdit::singleline(value)
    };
    let mut layout = edit_layout(16.);
    let edit = edit
        .layouter(&mut layout)
        .id(area_id)
        .font(font(16., false))
        .hint_text(RichText::new(hint).color(tone(ui, DIM)))
        .frame(false)
        .margin(0)
        .desired_rows(rows)
        .desired_width(f32::INFINITY);
    if rows > 1 {
        ScrollArea::vertical()
            .id_salt(id)
            .show(&mut child, |ui| ui.add(edit))
            .inner
    } else {
        child.add(edit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controls_and_text_remain_neutral_and_legible_in_either_theme() {
        for dark in [false, true] {
            for role in [
                WHITE, INK, BODY, GREY, DIM, SIDE, LIGHT, LINE, STROKE, PRESSED,
            ] {
                let color = palette(dark, role);
                assert!(color.r() == color.g() && color.g() == color.b());
            }
            let luminance = |role| Rgba::from(palette(dark, role)).r();
            for role in [INK, BODY, GREY, DIM] {
                let text = luminance(role);
                let bg = luminance(WHITE);
                assert!((text.max(bg) + 0.05) / (text.min(bg) + 0.05) >= 4.5);
            }
        }
    }
}
