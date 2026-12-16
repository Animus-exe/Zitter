//! Local, deterministic artwork for the card composer. No text leaves this renderer.
use ab_glyph::{Font, FontRef, GlyphId, ScaleFont, point};
use image::{Rgba, RgbaImage, imageops};
use std::sync::Mutex;

pub const THEMES: [&str; 3] = ["Dusk", "Midnight", "Paper"];
const W: u32 = 1600;
const H: u32 = 900;

type Color = [u8; 3];

fn blend(pixel: &mut Rgba<u8>, color: Color, alpha: f32) {
    for (v, c) in pixel.0.iter_mut().zip(color) {
        *v = (*v as f32 + (c as f32 - *v as f32) * alpha.clamp(0., 1.)) as u8;
    }
}

fn dusk() -> Result<RgbaImage, String> {
    let photo =
        image::load_from_memory(include_bytes!("../assets/dusk.jpg")).map_err(|e| e.to_string())?;
    let mut bg = photo
        .resize_to_fill(W, H, imageops::FilterType::Triangle)
        .into_rgba8();
    // Keep the lake luminous between the headline and the signature.
    for (y, row) in bg.rows_mut().enumerate() {
        let tint = 0.1 + 0.46 * ((y as f32 - 661.).abs() / 130.).min(1.);
        for pixel in row {
            blend(pixel, [12, 10, 47], tint);
        }
    }
    Ok(bg)
}

fn midnight() -> RgbaImage {
    let mut bg = RgbaImage::from_fn(W, H, |x, y| {
        let t = (x as f32 / W as f32).powi(2) * (1. - y as f32 / 1200.);
        Rgba([
            12 + (48. * t) as u8,
            12 + (31. * t) as u8,
            28 + (115. * t) as u8,
            255,
        ])
    });
    // Offset each curve's phase a little to create a twisted ribbon of fine lines.
    for i in 0..82 {
        let t = i as f32 / 81.;
        for y in 0..H {
            let v = y as f32 / H as f32;
            let x = 1160. + t * 520. + 270. * (v * 6. - 3.2 * t).sin() + 175. * (t - v);
            let opacity = (0.15 + 0.8 * t) * ((x - 800.) / 490.).clamp(0.15, 1.);
            for dx in -2..=2 {
                let u = x as i32 + dx;
                if let Some(p) = bg.get_pixel_mut_checked(u as u32, y) {
                    blend(
                        p,
                        [183, 163, 255],
                        opacity * (1.65 - (u as f32 - x).abs()).clamp(0., 1.),
                    );
                }
            }
        }
    }
    bg
}

fn paper() -> RgbaImage {
    let mut seed = 11_u32;
    RgbaImage::from_fn(W, H, |x, y| {
        let mut p = Rgba([250, 246, 234, 255]);
        let radius = (x as f32 - 1374.).hypot(y as f32 - 178.);
        if y < 178 || y % 11 < 7 {
            blend(&mut p, [237, 77, 36], 95.5 - radius);
        }
        if (124..1476).contains(&x) && (792..795).contains(&y) {
            p = Rgba([38, 33, 28, 255]);
        }
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        for channel in &mut p.0[..3] {
            *channel -= (seed >> 29) as u8;
        }
        p
    })
}

// Cache just the last background, never a user's words or their identity.
fn background(theme: usize) -> Result<RgbaImage, String> {
    static CACHE: Mutex<Option<(usize, RgbaImage)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((key, img)) = &*cache
        && *key == theme
    {
        return Ok(img.clone());
    }
    let img = match theme {
        0 => dusk()?,
        1 => midnight(),
        2 => paper(),
        _ => return Err("Choose a card style.".into()),
    };
    *cache = Some((theme, img.clone()));
    Ok(img)
}

// Measure once at unit scale. Layout can then try different sizes without rasterizing.
struct Mark {
    id: GlyphId,
    x: f32,
    end: f32,
    space: bool,
}

fn measure(font: &FontRef<'_>, text: &str) -> Result<Vec<Mark>, String> {
    let face = font.as_scaled(1.);
    let mut pen = 0.;
    let mut prev = None;
    let mut row = Vec::new();
    for c in text.trim().chars() {
        let space = c.is_whitespace();
        let id = face.glyph_id(if space { ' ' } else { c });
        if id.0 == 0 {
            return Err(format!(
                "The card font doesn’t support “{c}”. Try another character."
            ));
        }
        if let Some(last) = prev {
            pen += face.kern(last, id);
        }
        let x = pen;
        pen += face.h_advance(id);
        row.push(Mark {
            id,
            x,
            end: pen,
            space,
        });
        prev = Some(id);
    }
    Ok(row)
}

fn width(row: &[Mark]) -> f32 {
    row.last().map_or(0., |last| last.end - row[0].x)
}

fn wrap(mut rest: &[Mark], limit: f32) -> Vec<&[Mark]> {
    let mut rows = Vec::new();
    while width(rest) > limit {
        let end = rest.partition_point(|g| g.end - rest[0].x <= limit).max(1);
        // Oversized unbroken strings can still fit by splitting between glyphs.
        let cut = rest[..=end].iter().rposition(|g| g.space).unwrap_or(end);
        rows.push(&rest[..cut]);
        rest = &rest[cut..];
        rest = &rest[rest.iter().take_while(|g| g.space).count()..];
    }
    rows.push(rest);
    rows
}

fn layout(paragraphs: &[Vec<Mark>], w: f32, h: f32) -> Result<(f32, Vec<&[Mark]>), String> {
    let longest = paragraphs
        .iter()
        .flat_map(|p| p.split(|g| g.space))
        .map(width)
        .fold(0., f32::max);
    for size in (32..=128).rev().step_by(2) {
        let px = size as f32;
        let limit = w / px;
        if longest > limit && px > 64. {
            continue;
        }
        let lines: usize = paragraphs.iter().map(|p| wrap(p, limit).len()).sum();
        if lines as f32 * px * 1.08 > h {
            continue;
        }
        // Balance each paragraph independently to avoid a single word on a final line.
        let mut rows = Vec::with_capacity(lines);
        for p in paragraphs {
            let mut balanced = wrap(p, limit);
            for pct in (60..100).rev().step_by(2) {
                let narrower = limit * pct as f32 / 100.;
                if narrower < longest {
                    break;
                }
                let candidate = wrap(p, narrower);
                if candidate.len() > balanced.len() {
                    break;
                }
                balanced = candidate;
            }
            rows.extend(balanced);
        }
        return Ok((px, rows));
    }
    Err("Too many lines for one card. Remove some line breaks.".into())
}

fn draw(
    img: &mut RgbaImage,
    font: &FontRef<'_>,
    row: &[Mark],
    x: f32,
    y: f32,
    px: f32,
    ink: Color,
) {
    let baseline = (y + font.as_scaled(px).ascent()).round();
    for m in row {
        let pos = point(x + (m.x - row[0].x) * px, baseline);
        if let Some(g) = font.outline_glyph(m.id.with_scale_and_position(px, pos)) {
            let at = g.px_bounds().min;
            g.draw(|u, v, alpha| {
                let (x, y) = (at.x as i32 + u as i32, at.y as i32 + v as i32);
                if let Some(p) = img.get_pixel_mut_checked(x as u32, y as u32) {
                    blend(p, ink, alpha);
                }
            });
        }
    }
}

pub fn render(text: &str, brand: &str, theme: usize) -> Result<RgbaImage, String> {
    if text.trim().is_empty() || text.chars().count() > 280 {
        return Err("Use 1–280 characters for your card.".into());
    }
    let body = FontRef::try_from_slice(include_bytes!("../assets/Inter-SemiBold.ttf"))
        .map_err(|e| e.to_string())?;
    let small = FontRef::try_from_slice(include_bytes!("../assets/Inter-Regular.ttf"))
        .map_err(|e| e.to_string())?;
    let paragraphs = text
        .trim()
        .lines()
        .map(|s| measure(&body, s))
        .collect::<Result<Vec<_>, _>>()?;
    let signature = measure(&small, brand)?;
    let brand_size = (1040. / width(&signature)).min(42.);
    if brand_size < 25. {
        return Err("Shorten the signature to fit the card.".into());
    }
    let (w, h, center, ink) = match theme {
        0 => (1290., 520., 338., [255, 251, 241]),
        1 => (1080., 600., 380., [248, 247, 255]),
        _ => (1352., 462., 521., [34, 31, 26]),
    };
    let (px, rows) = layout(&paragraphs, w, h)?;
    let mut img = background(theme)?;
    let mut y = center - rows.len() as f32 * px * 0.54;
    for row in rows {
        let x = if theme == 0 {
            800. - width(row) * px / 2.
        } else {
            124.
        };
        draw(&mut img, &body, row, x, y, px, ink);
        y += px * 1.08;
    }
    let (x, y, color) = match theme {
        0 => (800. - width(&signature) * brand_size / 2., 776., ink),
        1 => (124., 762., [190, 177, 255]),
        _ => (124., 150., ink),
    };
    draw(&mut img, &small, &signature, x, y, brand_size, color);
    Ok(img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_full_length_cards_in_each_style() {
        for theme in 0..THEMES.len() {
            let img = render(&"W".repeat(280), "@workspace", theme).unwrap();
            assert_eq!(img.dimensions(), (1600, 900));
        }
    }

    #[test]
    fn wrapping_keeps_paragraph_breaks_and_fits_the_available_width() {
        let font = FontRef::try_from_slice(include_bytes!("../assets/Inter-SemiBold.ttf")).unwrap();
        let paragraphs = ["It's the sound of trees in a storm.", "", "A few words."]
            .map(|s| measure(&font, s).unwrap());
        let (px, rows) = layout(&paragraphs, 1080., 600.).unwrap();
        assert_eq!(rows.iter().filter(|r| r.is_empty()).count(), 1);
        assert!(rows.iter().all(|row| width(row) * px <= 1080.));
        assert!(rows.len() as f32 * px * 1.08 <= 600.);
    }

    #[test]
    fn rejects_unprintable_or_overflowing_input() {
        for text in [" ".into(), "a".repeat(281), "a\n".repeat(30), "🐛".into()] {
            assert!(render(&text, "", 0).is_err());
        }
        assert!(render("A", "🐛", 0).is_err());
        assert!(render("A", "", THEMES.len()).is_err());
    }
}
