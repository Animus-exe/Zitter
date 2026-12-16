//! Session-only photos for the native composer. Paths stay in the picker and
//! worker. The only bytes handed to the composer are freshly encoded JPEGs.
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, Limits,
    codecs::{
        jpeg::{JpegDecoder, JpegEncoder},
        png::PngDecoder,
        webp::WebPDecoder,
    },
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponseCancel, NSModalResponseOK, NSOpenPanel};
use objc2_foundation::{NSArray, NSString};
use std::{
    fs::{self, OpenOptions},
    io::{Cursor, Read},
    mem::MaybeUninit,
    os::{fd::AsRawFd, macos::fs::MetadataExt, unix::fs::OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc::TryRecvError},
};

const MIB: usize = 1024 * 1024;
const COUNT: usize = 4;
const INPUT: usize = 24 * MIB;
const EACH: usize = 4 * MIB;
const TOTAL: usize = 12 * MIB;
const EDGE: u32 = 2048;
const PREVIEW: u32 = 512;
const TOO_MANY: &str = "You can add up to four photos.";
const LOCAL: &str = "Choose a regular photo file saved on this Mac.";
const INVALID: &str = "Choose a readable, still JPEG, PNG or WebP photo.";
const TOO_BIG: &str = "Choose a photo up to 24 MiB, 25 megapixels and 8192 pixels per side.";
const OUTPUT_LIMIT: &str =
    "Try smaller photos. Each JPEG can be up to 4 MiB and the total is 12 MiB.";
const FAILED: &str = "Couldn’t prepare the photos. Try again.";

static DECODING: Mutex<()> = Mutex::new(());

struct Prepared {
    jpeg: Arc<[u8]>,
    preview: ColorImage,
}

struct Pending {
    result: crate::ResultRx<Vec<Prepared>>,
    // Dropping the composer abandons the whole batch, including unstarted files.
    _owner: Arc<()>,
}

#[derive(Default)]
pub(super) struct Photos {
    selected: Vec<(Arc<[u8]>, TextureHandle)>,
    pending: Option<Pending>,
    error: Option<&'static str>,
}

impl Photos {
    pub(super) fn choose(&mut self, ctx: &Context) {
        if self.busy() || self.len() == COUNT {
            return;
        }
        match pick(COUNT - self.len()) {
            Ok(paths) => self.add_paths(ctx, paths),
            Err(error) => {
                self.error = Some(error);
                ctx.request_repaint();
            }
        }
    }

    pub(super) fn attach_card(&mut self, ctx: &Context, png: Vec<u8>) {
        if self.busy() || !self.selected.is_empty() {
            return;
        }
        let owner = Arc::new(());
        let active = Arc::downgrade(&owner);
        let result = crate::worker(ctx, move || {
            let _guard = DECODING.lock().unwrap_or_else(|e| e.into_inner());
            if active.strong_count() == 0 {
                return Ok(Vec::new());
            }
            Ok(vec![sanitize(&png, TOTAL)?])
        });
        self.pending = Some(Pending {
            result,
            _owner: owner,
        });
        ctx.request_repaint();
    }

    pub(super) fn add_paths(&mut self, ctx: &Context, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        ctx.request_repaint();
        if self.busy() {
            self.error = Some("Wait for the current photos to finish, then add more.");
            return;
        }
        if paths.len() > COUNT - self.len() {
            self.error = Some(TOO_MANY);
            return;
        }

        let mut remaining = TOTAL
            - self
                .selected
                .iter()
                .map(|(data, _)| data.len())
                .sum::<usize>();
        let owner = Arc::new(());
        let active = Arc::downgrade(&owner);
        let result = crate::worker(ctx, move || {
            // Bound peak memory even if another draft opens during a decode.
            let _guard = DECODING.lock().unwrap_or_else(|e| e.into_inner());
            let mut batch = Vec::new();
            for path in paths {
                if active.strong_count() == 0 {
                    return Ok(Vec::new());
                }
                let prepared = sanitize(&read_local(&path)?, remaining)?;
                remaining -= prepared.jpeg.len();
                batch.push(prepared);
            }
            Ok(batch)
        });
        self.pending = Some(Pending {
            result,
            _owner: owner,
        });
    }

    pub(super) fn poll(&mut self, ctx: &Context) -> Option<String> {
        if let Some(message) = self.error.take() {
            ctx.request_repaint();
            return Some(message.into());
        }
        let result = self.pending.as_ref()?.result.try_recv();
        if matches!(result, Err(TryRecvError::Empty)) {
            return None;
        }
        self.pending = None;
        match result {
            Ok(Ok(batch)) => {
                // Commit a selection atomically. An invalid file never leaves a
                // partial set of new attachments on a post.
                for Prepared { jpeg, preview } in batch {
                    let texture =
                        ctx.load_texture("photo preview", preview, TextureOptions::LINEAR);
                    self.selected.push((jpeg, texture));
                }
                None
            }
            Ok(Err(error)) => Some(error),
            Err(_) => Some(FAILED.into()),
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn len(&self) -> usize {
        self.selected.len()
    }

    pub(super) fn remove(&mut self, index: usize) {
        if index < self.len() {
            drop(self.selected.remove(index));
        }
    }

    pub(super) fn textures(&self) -> impl Iterator<Item = &TextureHandle> {
        self.selected.iter().map(|(_, texture)| texture)
    }

    pub(super) fn bytes(&self) -> Vec<Arc<[u8]>> {
        self.selected.iter().map(|(jpeg, _)| jpeg.clone()).collect()
    }
}

fn pick(remaining: usize) -> Result<Vec<PathBuf>, &'static str> {
    let panel = NSOpenPanel::openPanel(MainThreadMarker::new().ok_or(FAILED)?);
    panel.setMessage(Some(&NSString::from_str(
        "Choose still JPEG, PNG or WebP photos.",
    )));
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(false);
    panel.setCanCreateDirectories(false);
    panel.setAllowsMultipleSelection(remaining > 1);
    panel.setResolvesAliases(false);
    panel.setCanDownloadUbiquitousContents(false);
    // Use AppKit's extension filter with the existing bindings. The worker
    // independently validates actual file contents, including for drops.
    let extensions = ["jpg", "jpeg", "png", "webp"].map(NSString::from_str);
    #[allow(deprecated)]
    panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&extensions)));
    let result = panel.runModal();
    if result == NSModalResponseCancel {
        return Ok(Vec::new());
    }
    if result != NSModalResponseOK {
        return Err(FAILED);
    }
    let urls = panel.URLs();
    if urls.count() > remaining {
        return Err(TOO_MANY);
    }
    (0..urls.count())
        .map(|i| {
            let url = urls.objectAtIndex(i);
            if !url.isFileURL()
                || url.hasDirectoryPath()
                || url
                    .host()
                    .is_some_and(|h| !matches!(h.to_string().as_str(), "" | "localhost"))
            {
                return Err(LOCAL);
            }
            url.to_file_path().ok_or(LOCAL)
        })
        .collect()
}

fn read_local(path: &Path) -> Result<Vec<u8>, &'static str> {
    // Darwin <sys/stat.h>. A dataless file can trigger a cloud download on open.
    const SF_DATALESS: u32 = 0x4000_0000;
    if !path.is_absolute() || path.as_os_str().as_encoded_bytes().starts_with(b"//") {
        return Err(LOCAL);
    }
    let before = fs::symlink_metadata(path).map_err(|_| LOCAL)?;
    if !before.is_file() || before.st_flags() & SF_DATALESS != 0 {
        return Err(LOCAL);
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| LOCAL)?;
    let info = file.metadata().map_err(|_| LOCAL)?;
    if !info.is_file()
        || info.st_dev() != before.st_dev()
        || info.st_ino() != before.st_ino()
        || info.st_flags() & SF_DATALESS != 0
    {
        return Err(LOCAL);
    }
    let mut volume = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: The file owns the open descriptor. fstatfs initializes volume
    // on success. Check that exact file's mount before reading any content.
    if unsafe {
        libc::fstatfs(file.as_raw_fd(), volume.as_mut_ptr()) != 0
            || volume.assume_init().f_flags & libc::MNT_LOCAL as u32 == 0
    } {
        return Err(LOCAL);
    }
    if info.len() > INPUT as u64 {
        return Err(TOO_BIG);
    }
    let mut bytes = Vec::with_capacity(info.len() as usize);
    file.take(info.len() + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| LOCAL)?;
    if bytes.len() as u64 != info.len() {
        return Err(LOCAL);
    }
    Ok(bytes)
}

// WebP EXIF lengths and lossy frame dimensions are independent of the canvas
// header. Bound both before asking the decoder to allocate for either one.
fn check_webp(bytes: &[u8]) -> Result<(), &'static str> {
    let mut rest = bytes.get(12..).ok_or(INVALID)?;
    if u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize != bytes.len() - 8 {
        return Err(INVALID);
    }
    while !rest.is_empty() {
        let head = rest.get(..8).ok_or(INVALID)?;
        let len = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
        rest = &rest[8..];
        let chunk = rest.get(..len).ok_or(INVALID)?;
        match &head[..4] {
            b"ANIM" | b"ANMF" => return Err(INVALID),
            b"VP8 " => {
                let wh = chunk.get(6..10).ok_or(INVALID)?;
                let w = u16::from_le_bytes([wh[0], wh[1]]) & 0x3fff;
                let h = u16::from_le_bytes([wh[2], wh[3]]) & 0x3fff;
                dimensions(w.into(), h.into())?;
            }
            _ => {}
        }
        rest = rest.get(len + len % 2..).ok_or(INVALID)?;
    }
    Ok(())
}

fn dimensions(w: u32, h: u32) -> Result<(), &'static str> {
    if w == 0 || h == 0 {
        return Err(INVALID);
    }
    if w.max(h) > 8192 || w * h > 25_000_000 {
        return Err(TOO_BIG);
    }
    Ok(())
}

fn decode(bytes: &[u8]) -> Result<DynamicImage, &'static str> {
    if bytes.len() > INPUT {
        return Err(TOO_BIG);
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(100 * MIB as u64);
    let source = Cursor::new(bytes);
    let mut decoder: Box<dyn ImageDecoder + '_> = match image::guess_format(bytes) {
        Ok(ImageFormat::Jpeg) => Box::new(JpegDecoder::new(source).map_err(|_| INVALID)?),
        Ok(ImageFormat::Png) => {
            let png = PngDecoder::with_limits(source, limits.clone()).map_err(|_| INVALID)?;
            if png.is_apng().map_err(|_| INVALID)? {
                return Err(INVALID);
            }
            Box::new(png)
        }
        Ok(ImageFormat::WebP) => {
            check_webp(bytes)?;
            Box::new(WebPDecoder::new(source).map_err(|_| INVALID)?)
        }
        _ => return Err(INVALID),
    };
    let (w, h) = decoder.dimensions();
    dimensions(w, h)?;
    limits.reserve(decoder.total_bytes()).map_err(|_| TOO_BIG)?;
    decoder.set_limits(limits).map_err(|_| TOO_BIG)?;
    let orientation = decoder.orientation().map_err(|_| INVALID)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| INVALID)?;
    if image.color().has_alpha() {
        // Composite before resizing so hidden RGB cannot bleed through edges.
        let mut rgba = image.into_rgba8();
        for pixel in rgba.chunks_exact_mut(4) {
            let alpha = u16::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = 255 - (((255 - u16::from(*channel)) * alpha + 127) / 255) as u8;
            }
            pixel[3] = 255;
        }
        image = DynamicImage::ImageRgba8(rgba);
    }
    if w.max(h) > EDGE {
        image = image.thumbnail(EDGE, EDGE);
    }
    image.apply_orientation(orientation);
    Ok(image)
}

fn sanitize(bytes: &[u8], remaining: usize) -> Result<Prepared, &'static str> {
    let pixels = decode(bytes)?.into_rgb8();
    // Fixed-size output prevents even high-entropy input exceeding the budget.
    let mut output = vec![0; EACH.min(remaining)];
    for quality in [90, 80, 70] {
        let mut sink = Cursor::new(output.as_mut_slice());
        if JpegEncoder::new_with_quality(&mut sink, quality)
            .encode_image(&pixels)
            .is_err()
        {
            continue;
        }
        let used = sink.position() as usize;
        let jpeg = &output[..used];
        let mut image =
            image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg).map_err(|_| FAILED)?;
        if image.width().max(image.height()) > PREVIEW {
            image = image.thumbnail(PREVIEW, PREVIEW);
        }
        let size = [image.width() as usize, image.height() as usize];
        let preview = ColorImage::from_rgb(size, &image.into_rgb8());
        return Ok(Prepared {
            jpeg: Arc::from(jpeg),
            preview,
        });
    }
    Err(OUTPUT_LIMIT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder, Rgb, RgbImage, Rgba, RgbaImage};
    use std::sync::mpsc;

    fn encoded(image: DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn jpeg_rotates_once_and_strips_original_metadata() {
        let source = RgbImage::from_fn(32, 16, |x, _| {
            if x < 16 {
                Rgb([255, 0, 0])
            } else {
                Rgb([0, 0, 255])
            }
        });
        let mut bytes = Vec::new();
        let mut encoder = JpegEncoder::new(&mut bytes);
        // TIFF orientation tag 6, clockwise quarter turn.
        encoder
            .set_exif_metadata(
                b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0private.jpg"
                    .to_vec(),
            )
            .unwrap();
        encoder
            .set_icc_profile(b"private profile".to_vec())
            .unwrap();
        encoder.encode_image(&source).unwrap();
        let prepared = sanitize(&bytes, TOTAL).unwrap();
        assert!(!prepared.jpeg.windows(7).any(|s| s == b"private"));
        let mut jpeg = JpegDecoder::new(Cursor::new(&prepared.jpeg)).unwrap();
        assert!(jpeg.exif_metadata().unwrap().is_none());
        assert!(jpeg.icc_profile().unwrap().is_none());
        assert_eq!(jpeg.dimensions(), (16, 32));
        let rgb = DynamicImage::from_decoder(jpeg).unwrap().into_rgb8();
        assert!(rgb.get_pixel(4, 4)[0] > 220 && rgb.get_pixel(4, 28)[2] > 220);
        // A preview is decoded from the exact sanitized JPEG, including losses.
        assert_eq!(prepared.preview, ColorImage::from_rgb([16, 32], &rgb));
    }

    #[test]
    fn transparent_png_and_webp_pixels_are_composited_on_white() {
        for format in [ImageFormat::Png, ImageFormat::WebP] {
            let pixels = RgbaImage::from_fn(32, 16, |x, _| {
                if x < 16 {
                    Rgba([0, 50, 80, 0])
                } else {
                    Rgba([0, 0, 0, 128])
                }
            });
            let prepared = sanitize(&encoded(pixels.into(), format), TOTAL).unwrap();
            let rgb = image::load_from_memory_with_format(&prepared.jpeg, ImageFormat::Jpeg)
                .unwrap()
                .into_rgb8();
            assert!(rgb.get_pixel(4, 4).0.into_iter().all(|v| v >= 250));
            assert!(
                rgb.get_pixel(28, 4)
                    .0
                    .into_iter()
                    .all(|v| (124..=130).contains(&v))
            );
        }
    }

    #[test]
    fn bounds_dimensions_output_and_preview() {
        assert!(dimensions(8192, 1).is_ok());
        assert!(dimensions(1, 8193).is_err());
        assert!(dimensions(5001, 5000).is_err());
        assert!(dimensions(u32::MAX, u32::MAX).is_err());
        let input = encoded(DynamicImage::new_rgb8(4096, 32), ImageFormat::Png);
        let prepared = sanitize(&input, TOTAL).unwrap();
        assert_eq!(
            JpegDecoder::new(Cursor::new(&prepared.jpeg))
                .unwrap()
                .dimensions(),
            (2048, 16)
        );
        assert_eq!(prepared.preview.size, [512, 4]);
        assert!(prepared.jpeg.len() <= EACH);
        assert!(matches!(sanitize(&input, 32), Err(OUTPUT_LIMIT)));
    }

    #[test]
    fn regular_bundled_asset_can_be_read_from_a_local_volume() {
        let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon.png");
        // Cover the real file checks with a bundled asset, without writing a
        // test file or printing a path or byte array on failure.
        let bytes = read_local(&icon).unwrap();
        assert!(bytes.as_slice() == include_bytes!("../assets/icon.png"));
    }

    #[test]
    fn rejects_external_files_invalid_or_animated_content_and_oversize_chunks() {
        for file in [
            "https://example.invalid/file.jpg",
            "//host/p.png",
            "/dev/null",
            "/",
        ] {
            assert!(read_local(Path::new(file)).is_err());
        }
        for bad in [
            b"GIF89a".as_slice(),
            b"<svg><image href='file:///local'/></svg>",
            b"\x89PNG\r\n\x1a\n",
            b"\xff\xd8\xff\xe0",
            b"RIFF\x0c\0\0\0WEBPEXIF\xff\xff\xff\xff",
            b"RIFF\x0c\0\0\0WEBPANIM\0\0\0\0",
        ] {
            assert!(sanitize(bad, TOTAL).is_err());
        }
        assert!(decode(&vec![0; INPUT + 1]).is_err());
    }

    #[test]
    fn commit_and_remove_keep_preview_and_bytes_together_and_cap_drops() {
        let ctx = Context::default();
        let (tx, result) = mpsc::channel();
        let mut photos = Photos {
            pending: Some(Pending {
                result,
                _owner: Arc::new(()),
            }),
            ..Photos::default()
        };
        assert!(photos.busy());
        assert!(photos.poll(&ctx).is_none());
        let batch: Vec<_> = (1..=4)
            .map(|width| {
                let bytes = encoded(DynamicImage::new_rgb8(width, 2), ImageFormat::Png);
                sanitize(&bytes, TOTAL).unwrap()
            })
            .collect();
        let third = Arc::downgrade(&batch[2].jpeg);
        let second = Arc::downgrade(&batch[1].jpeg);
        assert!(tx.send(Ok(batch)).is_ok());
        assert!(photos.poll(&ctx).is_none());
        assert!(!photos.busy());
        assert_eq!(photos.len(), COUNT);
        photos.add_paths(&ctx, vec!["unused.png".into()]);
        assert_eq!(photos.poll(&ctx).as_deref(), Some(TOO_MANY));
        photos.remove(usize::MAX);
        photos.remove(1);
        assert_eq!(photos.len(), 3);
        assert_eq!(photos.textures().nth(1).unwrap().size(), [3, 2]);
        assert!(Arc::ptr_eq(&photos.bytes()[1], &third.upgrade().unwrap()));
        assert!(second.upgrade().is_none());
        drop(photos);
        assert!(third.upgrade().is_none());
    }

    #[test]
    fn invalid_drops_do_not_attach_files_or_leak_the_path_to_the_ui() {
        let ctx = Context::default();
        let mut photos = Photos::default();
        photos.add_paths(&ctx, vec!["private-name.jpg".into()]);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(message) = photos.poll(&ctx) {
                assert_eq!(message, LOCAL);
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!photos.busy());
        assert_eq!(photos.len(), 0);
    }
}
