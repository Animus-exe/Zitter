//! Keep native Unicode in post text, cursor indices and accessibility. Egui's
//! glyph atlas is monochrome, so composite CoreText's RGBA glyphs in-place.
use eframe::egui::{
    epaint::{self, text::LayoutJob},
    *,
};
use std::{collections::HashMap, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;
mod raster;

const LIMIT: usize = 256; // 4 MiB at 64 x 64 RGBA8
struct Entry {
    handle: Option<TextureHandle>,
    used: u64,
}
struct Emoji {
    manager: Arc<epaint::mutex::RwLock<epaint::textures::TextureManager>>,
    entries: HashMap<String, Entry>,
    frame: u64,
}
pub(super) fn install(ctx: &Context) {
    ctx.add_plugin(Emoji {
        manager: ctx.tex_manager(),
        entries: HashMap::new(),
        frame: 0,
    });
}

fn possible(c: char) -> bool {
    matches!(c as u32, 0x1f000..=0x1faff | 0x2600..=0x27bf | 0x231a..=0x231b |
        0x23e9..=0x23f3 | 0x23f8..=0x23fa | 0x25fd..=0x25fe | 0x2b1b..=0x2b1c |
        0x2b50 | 0x2b55 | 0xfe0f | 0x20e3)
}
pub(super) fn candidate(s: &str) -> bool {
    s.len() <= 128 && s.chars().any(possible) && !s.contains('\u{fe0e}')
}

impl Emoji {
    fn texture(&mut self, cluster: &str) -> Option<TextureId> {
        if let Some(hit) = self.entries.get_mut(cluster) {
            hit.used = self.frame;
            return hit.handle.as_ref().map(TextureHandle::id);
        }
        if self.entries.len() >= LIMIT {
            // Never evict a glyph that another visible row uses this frame.
            let oldest = self
                .entries
                .iter()
                .filter(|(_, v)| v.used != self.frame)
                .min_by_key(|(_, v)| v.used)?
                .0
                .clone();
            self.entries.remove(&oldest);
        }
        let handle = raster::render(cluster).map(|image| {
            let id =
                self.manager
                    .write()
                    .alloc("Emoji".into(), image.into(), TextureOptions::LINEAR);
            TextureHandle::new(self.manager.clone(), id)
        });
        let id = handle.as_ref().map(TextureHandle::id);
        self.entries.insert(
            cluster.to_owned(),
            Entry {
                handle,
                used: self.frame,
            },
        );
        id
    }

    fn paint(&mut self, shape: &mut Shape, clip: Rect) {
        let text = match shape {
            Shape::Vec(group) => {
                for item in group {
                    self.paint(item, clip);
                }
                return;
            }
            Shape::Text(text)
                if text.angle == 0.
                    && text.opacity_factor > 0.
                    && clip.intersects(text.galley.rect.translate(text.pos.to_vec2()))
                    && text.galley.text().chars().any(possible) =>
            {
                text
            }
            _ => return,
        };
        let mut images = Vec::new();
        let tint = Color32::WHITE.gamma_multiply(text.opacity_factor);
        for placed in &mut Arc::make_mut(&mut text.galley).rows {
            let origin = text.pos + placed.pos.to_vec2();
            if !clip.intersects(Rect::from_min_size(origin, placed.size))
                || !placed.glyphs.iter().any(|g| possible(g.chr))
            {
                continue;
            }
            let row = Arc::make_mut(&mut placed.row);
            let mut start = 0;
            for cluster in row.text().graphemes(true) {
                let end = start + cluster.chars().count();
                let glyphs = &row.glyphs[start..end];
                start = end;
                if !candidate(cluster) {
                    continue;
                }
                let first = glyphs[0];
                let width = glyphs.last().unwrap().max_x() - first.pos.x;
                let center = origin
                    + vec2(
                        first.pos.x + width * 0.5,
                        first.pos.y - first.font_ascent + first.font_height * 0.5,
                    );
                let size = (first.font_height * 1.04).min(width * 1.18);
                let rect = Rect::from_center_size(center, Vec2::splat(size));
                if !rect.intersects(clip) {
                    continue;
                }
                let Some(id) = self.texture(cluster) else {
                    continue;
                };
                // Only suppress the glyph quads. Keep underlines, cursor,
                // background and selected text untouched, even with overrides.
                for glyph in glyphs {
                    if glyph.uv_rect.is_nothing() {
                        continue;
                    }
                    let i = glyph.first_vertex as usize;
                    if let Some(quad) = row.visuals.mesh.vertices.get_mut(i..i + 4) {
                        for v in quad {
                            v.pos = Pos2::ZERO;
                        }
                    }
                }
                images.push(Shape::image(
                    id,
                    rect,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    tint,
                ));
            }
        }
        if !images.is_empty() {
            images.insert(0, std::mem::replace(shape, Shape::Noop));
            *shape = Shape::Vec(images);
        }
    }
}

impl Plugin for Emoji {
    fn debug_name(&self) -> &'static str {
        "Apple Color Emoji"
    }

    fn output_hook(&mut self, output: &mut FullOutput) {
        for item in &mut output.shapes {
            self.paint(&mut item.shape, item.clip_rect);
        }
        // Ordinary egui labels can request glyphs after the layout pass.
        output
            .textures_delta
            .append(self.manager.write().take_delta());
        self.frame = self.frame.wrapping_add(1);
    }
}

/// Reserve one wide glyph per supported cluster. Zero-width continuations
/// preserve character offsets for native selections, editing and copy/paste.
/// Layout only sees the temporary metrics string. Both the job and each
/// visible row recover the original Unicode before reaching the widget.
pub(super) fn layout(ui: &Ui, job: LayoutJob) -> Arc<Galley> {
    if !job.text.chars().any(possible) {
        return ui.painter().layout_job(job);
    }
    let shaped = ui.ctx().with_plugin::<Emoji, _>(|cache| {
        let mut metrics = job.clone();
        metrics.text.clear();
        for section in &mut metrics.sections {
            let source = &job.text[section.byte_range.clone()];
            section.byte_range.start = metrics.text.len();
            for cluster in source.graphemes(true) {
                if candidate(cluster) && cache.texture(cluster).is_some() {
                    metrics.text.push('W');
                    metrics
                        .text
                        .extend(cluster.chars().skip(1).map(|_| '\u{200d}'));
                } else {
                    metrics.text.push_str(cluster);
                }
            }
            section.byte_range.end = metrics.text.len();
        }
        metrics
    });
    let Some(shaped) = shaped.filter(|s| s.text != job.text) else {
        return ui.painter().layout_job(job);
    };
    let mut result = ui.painter().layout_job(shaped);
    let galley = Arc::make_mut(&mut result);
    let mut original = job.text.chars();
    for row in &mut galley.rows {
        let row = Arc::make_mut(&mut row.row);
        for glyph in &mut row.glyphs {
            let Some(chr) = original.next() else {
                break;
            };
            if !(galley.elided && job.wrap.overflow_character == Some(glyph.chr)) {
                glyph.chr = chr;
            }
        }
        if row.ends_with_newline {
            original.next();
        }
    }
    galley.job = Arc::new(job);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::*;

    #[test]
    fn unicode_survives_layout_and_each_sequence_paints_once() {
        let ctx = Context::default();
        configure(&ctx);
        let clusters = ["👩🏽‍💻", "🇦🇺", "1️⃣", "❤️", "✅", "😂", "👨‍👩‍👧‍👦"];
        let input = format!(
            "A {} @name\n#{}",
            clusters[..4].join(" "),
            clusters[4..].join("")
        );
        for frame in 0..2 {
            let out = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let g = crate::timeline::wrapped(ui, &input, 17., 23., 480., 10, INK);
                    assert_eq!(g.text(), input);
                    assert_eq!(
                        g.rows
                            .iter()
                            .map(|row| row.text())
                            .collect::<Vec<_>>()
                            .join("\n"),
                        input
                    );
                    assert!(supports_name(ui, "Writer 👩🏽‍💻"));
                    ui.painter().galley(pos2(20., 20.), g, Color32::BLACK);
                });
            });
            let mut count = 0;
            for (id, delta) in out.textures_delta.set.iter() {
                if *id == TextureId::default() {
                    continue;
                }
                let ImageData::Color(image) = &delta.image;
                assert_eq!(image.size, [64, 64]);
                assert!(image.pixels.iter().any(|p| p.a() > 0 && p.r() != p.b()));
                count += 1;
            }
            assert_eq!(count, if frame == 0 { clusters.len() } else { 0 });
            let meshes = ctx.tessellate(out.shapes, out.pixels_per_point);
            let painted=meshes.iter().filter(|p|matches!(&p.primitive,epaint::Primitive::Mesh(m) if m.texture_id!=TextureId::default())).count();
            assert_eq!(painted, clusters.len());
        }
    }

    #[test]
    fn one_glyph_cell_per_cluster_with_wrapping_and_elision() {
        let ctx = Context::default();
        configure(&ctx);
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let family = "👨‍👩‍👧‍👦";
                let s = family.repeat(4);
                let g = edit_layout(18.)(ui, &s, 44.);
                assert_eq!(g.rows.len(), 2);
                for row in &g.rows {
                    assert_eq!(row.text(), family.repeat(2));
                }
                assert_eq!(clip(&format!("{family}AB"), 2), format!("{family}…"));
                assert_eq!(elide(ui, &s, 18., true, 43.), format!("{family}…"));
                assert!(!candidate("❤\u{fe0e}"));
                assert!(!candidate("Z"));
            });
        });
    }
}
