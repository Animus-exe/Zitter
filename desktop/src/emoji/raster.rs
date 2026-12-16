//! CoreText shapes one complete cluster. Drawing individual Unicode scalars
//! would split flags, skin tones, keycaps and joined family emoji.
use eframe::egui::ColorImage;
use objc2_foundation::{NSPoint, NSRect};
use std::{ffi::c_void, ptr};

const EDGE: usize = 64;
const FONT_SIZE: f64 = 54.0;
type Ref = *const c_void;

#[repr(C)]
struct Range {
    start: isize,
    length: isize,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: Ref);
    fn CFEqual(a: Ref, b: Ref) -> u8;
    fn CFStringCreateWithBytes(
        alloc: Ref,
        bytes: *const u8,
        count: isize,
        encoding: u32,
        external: u8,
    ) -> Ref;
    fn CFAttributedStringCreateMutable(alloc: Ref, capacity: isize) -> Ref;
    fn CFAttributedStringReplaceString(s: Ref, range: Range, replacement: Ref);
    fn CFAttributedStringSetAttribute(s: Ref, range: Range, key: Ref, value: Ref);
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
}

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    static kCTFontAttributeName: Ref;
    fn CTFontCreateWithName(name: Ref, size: f64, matrix: Ref) -> Ref;
    fn CTFontCopyPostScriptName(font: Ref) -> Ref;
    fn CTLineCreateWithAttributedString(text: Ref) -> Ref;
    fn CTLineGetGlyphRuns(line: Ref) -> Ref;
    fn CTRunGetGlyphCount(run: Ref) -> isize;
    fn CTRunGetGlyphs(run: Ref, range: Range, glyphs: *mut u16);
    fn CTRunGetAttributes(run: Ref) -> Ref;
    fn CTFontGetBoundingRectsForGlyphs(
        font: Ref,
        orientation: u32,
        glyphs: *const u16,
        boxes: *mut NSRect,
        count: isize,
    ) -> NSRect;
    fn CTFontDrawGlyphs(
        font: Ref,
        glyphs: *const u16,
        positions: *const NSPoint,
        count: usize,
        context: Ref,
    );
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: Ref;
    fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
    fn CGBitmapContextCreate(
        data: *mut u8,
        width: usize,
        height: usize,
        depth: usize,
        stride: usize,
        space: Ref,
        format: u32,
    ) -> Ref;
    fn CGContextFlush(context: Ref);
}

// All Create/Copy results here follow the CF ownership rule, including
// CGColorSpace and CGContext. Get results stay borrowed from their owner.
struct Owned(Ref);

impl Owned {
    unsafe fn take(value: Ref) -> Option<Self> {
        (!value.is_null()).then(|| Self(value))
    }

    fn string(s: &str) -> Option<Self> {
        const UTF8: u32 = 0x0800_0100;
        // SAFETY: CFString copies exactly this many UTF-8 bytes.
        unsafe {
            Self::take(CFStringCreateWithBytes(
                ptr::null(),
                s.as_ptr(),
                s.len() as isize,
                UTF8,
                0,
            ))
        }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: a non-null +1 Create/Copy result, released exactly once.
        unsafe { CFRelease(self.0) }
    }
}

pub(super) fn render(cluster: &str) -> Option<ColorImage> {
    if cluster.is_empty() || cluster.len() > 128 || cluster.chars().any(char::is_control) {
        return None;
    }
    let name = Owned::string("AppleColorEmoji")?;
    let text = Owned::string(cluster)?;
    let mut pixels = vec![0_u8; EDGE * EDGE * 4];
    // SAFETY: CF ranges count UTF-16 code units. The line owns its single
    // borrowed run and run font until after drawing. The bitmap borrows the
    // exact RGBA buffer below and is released before Rust reads the pixels.
    unsafe {
        let font = Owned::take(CTFontCreateWithName(name.0, FONT_SIZE, ptr::null()))?;
        let attributed = Owned::take(CFAttributedStringCreateMutable(ptr::null(), 0))?;
        CFAttributedStringReplaceString(
            attributed.0,
            Range {
                start: 0,
                length: 0,
            },
            text.0,
        );
        CFAttributedStringSetAttribute(
            attributed.0,
            Range {
                start: 0,
                length: cluster.encode_utf16().count() as isize,
            },
            kCTFontAttributeName,
            font.0,
        );
        let line = Owned::take(CTLineCreateWithAttributedString(attributed.0))?;
        let runs = CTLineGetGlyphRuns(line.0);
        if CFArrayGetCount(runs) != 1 {
            return None;
        }
        let run = CFArrayGetValueAtIndex(runs, 0);
        if CTRunGetGlyphCount(run) != 1 {
            return None;
        }
        // CoreText can silently substitute a text font for missing glyphs.
        // Reject both substitutions and the .notdef glyph.
        let actual = CFDictionaryGetValue(CTRunGetAttributes(run), kCTFontAttributeName);
        if actual.is_null()
            || CFEqual(Owned::take(CTFontCopyPostScriptName(actual))?.0, name.0) == 0
        {
            return None;
        }
        let mut glyph = 0;
        CTRunGetGlyphs(
            run,
            Range {
                start: 0,
                length: 1,
            },
            &mut glyph,
        );
        if glyph == 0 {
            return None;
        }
        let bounds = CTFontGetBoundingRectsForGlyphs(actual, 0, &glyph, ptr::null_mut(), 1);
        let center = EDGE as f64 / 2.;
        let point = NSPoint::new(
            (center - bounds.origin.x - bounds.size.width / 2.).round(),
            (center - bounds.origin.y - bounds.size.height / 2.).round(),
        );
        let srgb = Owned::take(CGColorSpaceCreateWithName(kCGColorSpaceSRGB))?;
        // kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast.
        let bitmap = Owned::take(CGBitmapContextCreate(
            pixels.as_mut_ptr(),
            EDGE,
            EDGE,
            8,
            EDGE * 4,
            srgb.0,
            (4 << 12) | 1,
        ))?;
        CTFontDrawGlyphs(actual, &glyph, &point, 1, bitmap.0);
        CGContextFlush(bitmap.0);
    }
    pixels
        .chunks_exact(4)
        .any(|p| p[3] != 0)
        .then(|| ColorImage::from_rgba_premultiplied([EDGE, EDGE], &pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_emoji_are_centered_on_a_transparent_premultiplied_bitmap() {
        for cluster in [
            "😀",
            "👨‍👩‍👧‍👦",
            "👩🏽‍💻",
            "👍🏻",
            "🇦🇺",
            "🇯🇵",
            "1️⃣",
            "#️⃣",
            "❤",
            "❤️",
            "❤️‍🔥",
            "🏳️‍🌈",
            "✈️",
        ] {
            let image = render(cluster).unwrap_or_else(|| panic!("missing {cluster}"));
            assert_eq!(image.size, [EDGE, EDGE]);
            let mut solid = 0;
            let mut colored = 0;
            let mut partial = 0;
            for (i, pixel) in image.pixels.iter().enumerate() {
                let [r, g, b, a] = pixel.to_array();
                let (x, y) = (i % EDGE, i / EDGE);
                if x == 0 || y == 0 || x == EDGE - 1 || y == EDGE - 1 {
                    assert_eq!(a, 0, "clipped {cluster}");
                }
                assert!(r <= a && g <= a && b <= a);
                solid += usize::from(a > 200);
                colored += usize::from(a > 128 && (r.abs_diff(g) > 15 || g.abs_diff(b) > 15));
                partial += usize::from(a > 0 && a < 255);
            }
            assert!(
                solid > 400 && colored > 25 && partial > 5,
                "empty or monochrome {cluster}"
            );
        }
    }

    #[test]
    fn preserves_skin_tones_flags_and_variation_selectors() {
        let pixels = |s| render(s).unwrap_or_else(|| panic!("missing {s}")).pixels;
        assert!(pixels("👍🏻") != pixels("👍🏿"));
        assert!(pixels("🇦🇺") != pixels("🇺🇸"));
        assert!(pixels("👩‍💻") != pixels("👩"));
        assert!(pixels("❤") == pixels("❤️"));
        assert!(pixels("1\u{20e3}") == pixels("1️⃣"));
    }

    #[test]
    fn red_heart_has_correct_channel_order_and_upright_orientation() {
        let image = render("❤️").unwrap();
        let center = image[(EDGE / 2, EDGE / 2)];
        assert!(center.r() > center.b() && center.r() > center.g());
        let width = |y| (0..EDGE).filter(|x| image[(*x, y)].a() > 128).count();
        // An upright heart has broad shoulders above a narrow point.
        assert!(width(EDGE / 3) > width(EDGE * 2 / 3));
    }

    #[test]
    fn unsupported_or_multiple_glyphs_do_not_render_as_tofu() {
        for text in [
            "",
            "a",
            "\n",
            "😀😀",
            "\u{10ffff}",
            "\u{fe0f}",
            "\u{200d}",
            "\u{fffd}",
        ] {
            assert!(render(text).is_none());
        }
        assert!(render(&"😀".repeat(100)).is_none());
    }
}
