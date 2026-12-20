//! Bundled images are decoded on first use. Each session shares one on-demand
//! loader. Remote images and cooldowns are never written to disk.
mod cache;
mod loader;

use cache::{Backoff, Failure, Textures};
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::{ImageReader, Limits};
use loader::Loader;
use reqwest::Url;
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
    time::{Duration, Instant},
};

const MIB: usize = 1024 * 1024;
const CONCURRENCY: usize = 3;
const AVATARS: &str = "https://pbs.twimg.com/profile_images/";
const CARD_PATHS: [&str; 3] = ["/card_img/", "/card/", "/semantic_core_img/"];

// Keep demo artwork compressed until a view actually asks for it. Returning
// embedded bytes also lets a preview resolve a local key without a network fetch.
fn bundled_bytes(key: &str) -> Option<&'static [u8]> {
    Some(match key {
        "terrain" => include_bytes!("../assets/avatar-0.jpg"),
        "eliparker" => include_bytes!("../assets/avatar-1.jpg"),
        "noralin" => include_bytes!("../assets/avatar-2.jpg"),
        "marcusbuilds" => include_bytes!("../assets/avatar-3.jpg"),
        "offlinehours" => include_bytes!("../assets/avatar-4.jpg"),
        "ashashah" => include_bytes!("../assets/avatar-5.jpg"),
        "byteclub" => include_bytes!("../assets/avatar-6.jpg"),
        "studio" => include_bytes!("../assets/avatar-7.jpg"),
        "me" => include_bytes!("../assets/avatar-8.jpg"),
        "dusk" => include_bytes!("../assets/dusk.jpg"),
        "walk" => include_bytes!("../assets/walk.jpg"),
        _ => return None,
    })
}

#[derive(Default)]
pub struct Media {
    bundled: HashMap<String, TextureHandle>,
    avatars: Textures<192, { 8 * MIB }>,
    remote: Textures<96, { 24 * MIB }>,
    pending: HashSet<String>,
    backoff: Backoff,
    loader: Option<Loader>,
    last_frame: Option<u64>,
    // Only enabled for local checks. Keep counts across texture evictions
    // without keeping the textures, URLs or account identifiers alive.
    checked_avatars: Option<HashSet<eframe::egui::Id>>,
    avatars_changed: bool,
}

impl Media {
    pub(super) fn check_avatars(&mut self) {
        self.checked_avatars = Some(HashSet::new());
    }

    pub(super) fn decoded_avatar(&self, source: &str) -> bool {
        self.checked_avatars
            .as_ref()
            .is_some_and(|seen| seen.contains(&eframe::egui::Id::new(cache_key(source))))
    }

    pub(super) fn take_avatar_changes(&mut self) -> bool {
        std::mem::take(&mut self.avatars_changed)
    }

    pub fn clear_session(&mut self) {
        self.avatars_changed = false;
        // Dropping both channels cancels outstanding transfers. No previous
        // results can enter the new session, even for an identical URL.
        self.loader = None;
        self.pending.clear();
        self.bundled.clear();
        self.remote = Default::default();
        self.avatars = Default::default();
        self.backoff.clear_session();
        self.last_frame = None;
        if let Some(seen) = &mut self.checked_avatars {
            seen.clear();
        }
    }

    pub fn keep(&mut self, key: &str, texture: TextureHandle) {
        self.remote.insert(key.to_owned(), texture);
    }

    pub fn insert(&mut self, ctx: &Context, key: &str, bytes: &[u8]) {
        if let Some(image) = decode(bytes, 2048) {
            let texture = ctx.load_texture(key, image, TextureOptions::LINEAR);
            self.bundled.insert(key.to_owned(), texture);
        }
    }

    // Limit large GPU uploads to one per frame. Small avatars can arrive
    // together, and are independent of the photo eviction budget.
    fn collect(&mut self, ctx: &Context) {
        if self.loader.is_none() {
            return;
        }
        let frame = ctx.cumulative_frame_nr();
        if self.last_frame == Some(frame) {
            return;
        }
        self.last_frame = Some(frame);
        while let Some(loader) = &mut self.loader {
            use tokio::sync::mpsc::error::TryRecvError;
            let (key, result) = match loader.results.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.unavailable(ctx);
                    break;
                }
            };
            self.pending.remove(&key);
            match result {
                Ok(image) => {
                    self.backoff.succeeded(&key);
                    let large = image.pixels.len() >= MIB / 4;
                    let texture = ctx.load_texture("X media", image, TextureOptions::LINEAR);
                    if key.starts_with(AVATARS) {
                        if let Some(seen) = &mut self.checked_avatars
                            && seen.len() < 2048
                            && seen.insert(eframe::egui::Id::new(&key))
                        {
                            self.avatars_changed = true;
                            eprintln!("Zitter check | Avatar textures decoded {}", seen.len());
                        }
                        self.avatars.insert(key, texture);
                    } else {
                        self.remote.insert(key, texture);
                    }
                    if large {
                        if !loader.results.is_empty() {
                            ctx.request_repaint();
                        }
                        break;
                    }
                }
                Err(reason) => {
                    if self.checked_avatars.is_some() && key.starts_with(AVATARS) {
                        eprintln!("Zitter check | Avatar transfer failed: {reason:?}");
                    }
                    self.backoff.failed(key, reason, Instant::now());
                }
            }
        }
    }

    fn unavailable(&mut self, ctx: &Context) {
        let cooldown = Duration::from_secs(60);
        self.loader = None;
        self.pending.clear();
        self.backoff.pause(Instant::now(), cooldown);
        ctx.request_repaint_after(cooldown);
    }

    /// Reuse a loaded image or collect an existing transfer. A miss never
    /// starts a request, including while previewing a post as replies load.
    pub(super) fn cached(&mut self, ctx: &Context, source: &str) -> Option<TextureHandle> {
        self.collect(ctx);
        if let Some(texture) = self.bundled.get(source) {
            return Some(texture.clone());
        }
        if let Some(bytes) = bundled_bytes(source) {
            self.insert(ctx, source, bytes);
            return self.bundled.get(source).cloned();
        }
        if source.len() > 2048 {
            return None;
        }
        let key = cache_key(source);
        if key.starts_with(AVATARS) {
            self.avatars.get(key)
        } else {
            self.remote.get(key)
        }
    }

    /// Use a spare slot for a nearby byline. Never queue past the current
    /// viewport or take the last slot needed by a visible image.
    pub(super) fn prepare_avatar(&mut self, ctx: &Context, source: Option<&str>) {
        if let Some(url) = source.filter(|url| url.starts_with(AVATARS))
            && self.pending.len() < CONCURRENCY - 1
        {
            self.get(ctx, url);
        }
    }

    /// Called for visible items. Never build a backlog for rows that may
    /// already be offscreen by the time a network slot becomes available.
    pub fn get(&mut self, ctx: &Context, source: &str) -> Option<TextureHandle> {
        let texture = self.cached(ctx, source);
        if texture.is_some() || source.len() > 2048 || self.pending.len() >= CONCURRENCY {
            return texture;
        }
        let key = cache_key(source);
        if self.pending.contains(key) {
            return None;
        }
        if let Some(wait) = self.backoff.wait(key, Instant::now()) {
            ctx.request_repaint_after(wait);
            return None;
        }
        let url = media_url(source)?;
        if self.loader.is_none() {
            self.loader = Loader::start(ctx.clone());
        }
        if let Some(loader) = &self.loader
            && loader.requests.try_send((key.to_owned(), url)).is_ok()
        {
            self.pending.insert(key.to_owned());
        } else {
            // The request channel has exactly as many slots as the pending
            // set, so a failure here means the worker is unavailable.
            self.unavailable(ctx);
        }
        None
    }
}

// The numeric image identifier and file stem identify a profile photo.
// Share its texture and in-flight request across X size variants. The first
// actual URL is always fetched unmodified; never synthesize a larger one.
fn cache_key(source: &str) -> &str {
    let Some(raw) = source.strip_prefix(AVATARS) else {
        return source;
    };
    let path = raw.split_once('?').map_or(raw, |(path, _)| path);
    let Some((id, file)) = path.split_once('/') else {
        return source;
    };
    if id.is_empty()
        || id.len() > 20
        || !id.bytes().all(|b| b.is_ascii_digit())
        || !file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    {
        return source;
    }
    let Some((stem, "jpg" | "jpeg" | "png" | "webp")) = file.rsplit_once('.') else {
        return source;
    };
    let base = ["_normal", "_mini", "_bigger", "_200x200", "_400x400"]
        .into_iter()
        .find_map(|suffix| stem.strip_suffix(suffix))
        .unwrap_or(stem);
    if base.is_empty() {
        return source;
    }
    &source[..AVATARS.len() + id.len() + 1 + base.len()]
}

fn card_path(path: &str) -> bool {
    CARD_PATHS.iter().any(|prefix| path.starts_with(prefix))
}

fn media_url(source: &str) -> Option<Url> {
    if source.len() > 2048 {
        return None;
    }
    // Validate the original path before URL normalization. A malformed
    // card path must never fall through to a different image family.
    if source
        .strip_prefix("https://pbs.twimg.com")
        .is_some_and(card_path)
    {
        return zitter_api::link_card::image_url(source);
    }
    let url = Url::parse(source).ok()?;
    if source != url.as_str() {
        return None;
    }
    if url.path().starts_with("/profile_banners/") {
        return zitter_api::account::banner_owner(source).map(|_| url);
    }
    if url.path().starts_with("/list_banner_img/") {
        return zitter_api::discover::list_banner(source);
    }
    (url.scheme() == "https"
        && url.host_str() == Some("pbs.twimg.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && [
            "/media/",
            "/profile_images/",
            "/amplify_video_thumb/",
            "/ext_tw_video_thumb/",
            "/tweet_video_thumb/",
        ]
        .iter()
        .any(|prefix| url.path().starts_with(prefix)))
    .then_some(url)
}

fn decode(bytes: &[u8], edge: u32) -> Option<ColorImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(40 * 1024 * 1024);
    reader.limits(limits);
    let mut image = reader.decode().ok()?;
    // Leave space for a complete four-photo gallery in the 24 MiB cache.
    // A wide photo can still use the full 1440-pixel edge.
    let long = image.width().max(image.height());
    let short = image.width().min(image.height());
    if short == 0 {
        return None;
    }
    let edge = if edge == 1440 {
        edge.min((1_440_000.0 * f64::from(long) / f64::from(short)).sqrt() as u32)
    } else {
        edge
    };
    if image.width().max(image.height()) > edge {
        image = image.thumbnail(edge, edge);
    }
    let size = [image.width() as usize, image.height() as usize];
    // JPEGs are usually RGB already. Avoid a second full-size conversion
    // buffer between the decoded pixels and egui's opaque texture.
    if let Some(rgb) = image.as_rgb8() {
        return Some(ColorImage::from_rgb(size, rgb.as_raw()));
    }
    Some(ColorImage::from_rgba_unmultiplied(
        size,
        &image.into_rgba8(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut output = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(width, height)
            .write_to(&mut output, image::ImageFormat::Png)
            .unwrap();
        output.into_inner()
    }

    #[test]
    fn only_x_media_origins_and_paths() {
        assert!(media_url("https://pbs.twimg.com/media/123?format=jpg").is_some());
        assert!(media_url("https://pbs.twimg.com/profile_images/123/a.jpg").is_some());
        assert!(media_url("https://pbs.twimg.com/profile_banners/123/234/1500x500").is_some());
        for invalid in [
            "https://pbs.twimg.com/profile_banners/123/234/1500x500?tracker=yes",
            "https://pbs.twimg.com/profile_banners/123/../123/234/1500x500",
            "https://pbs.twimg.com/profile_banners/123/234/custom",
            "http://pbs.twimg.com/media/123",
            "https://pbs.twimg.com.example.org/media/123",
            "https://pbs.twimg.com@localhost/media/123",
            "https://pbs.twimg.com:8443/media/123",
            "https://pbs.twimg.com/media/../other/123",
        ] {
            assert!(media_url(invalid).is_none());
        }
    }

    #[test]
    fn link_card_loading_uses_the_reader_allowlist() {
        for prefix in CARD_PATHS {
            let base = format!("https://pbs.twimg.com{prefix}1234567890/Abc-d_ef");
            let valid = format!("{base}?format=jpg&name=small");
            assert_eq!(
                media_url(&valid).as_ref().map(Url::as_str),
                Some(valid.as_str())
            );
            for suffix in [
                "?format=jpg&name=small&token=private",
                "?redirect=https://example.org/",
                "?format=svg",
                "?format=gif",
                "#fragment",
                "%2Fescaped",
                "/../../../media/file",
                "/%2e%2e/%2e%2e/%2e%2e/media/file",
            ] {
                assert!(media_url(&format!("{base}{suffix}")).is_none());
            }
            for host in [
                "http://pbs.twimg.com",
                "https://pbs.twimg.com.example.org",
                "https://pbs.twimg.com:8443",
                "https://user:secret@pbs.twimg.com",
                "https://example.org",
            ] {
                assert!(media_url(&format!("{host}{prefix}1234567890/a.png")).is_none());
            }
        }
    }

    #[test]
    fn dimensions_are_limited_before_resizing() {
        assert!(decode(b"invalid", 160).is_none());
        assert!(decode(&png(4097, 1), 160).is_none());
        assert_eq!(decode(&png(320, 100), 160).unwrap().size, [160, 50]);
    }

    use tokio::sync::mpsc;

    type Requests = mpsc::Receiver<(String, Url)>;
    type Responses = mpsc::Sender<(String, Result<ColorImage, Failure>)>;

    fn fake() -> (Media, Requests, Responses) {
        let (requests, incoming) = mpsc::channel(CONCURRENCY);
        let (out, results) = mpsc::channel(CONCURRENCY);
        let media = Media {
            loader: Some(Loader { requests, results }),
            ..Default::default()
        };
        (media, incoming, out)
    }

    #[test]
    fn bundled_textures_load_once_on_demand_and_leave_with_the_session() {
        let mut media = Media::default();
        let ctx = Context::default();
        assert!(
            media
                .cached(&ctx, "https://pbs.twimg.com/media/123")
                .is_none()
        );
        assert!(media.bundled.is_empty());
        let photo = media.cached(&ctx, "dusk").unwrap();
        assert_eq!(photo.size(), [1440, 614]);
        assert_eq!(media.get(&ctx, "dusk").unwrap().id(), photo.id());
        assert_eq!(media.bundled.len(), 1);
        assert_eq!(media.get(&ctx, "terrain").unwrap().size(), [128, 128]);
        assert_eq!(media.bundled.len(), 2);
        assert!(media.loader.is_none() && media.pending.is_empty());
        media.clear_session();
        assert!(media.bundled.is_empty());
        assert_ne!(media.cached(&ctx, "dusk").unwrap().id(), photo.id());
        assert!(media.loader.is_none());
    }

    #[test]
    fn demo_and_failed_lookups_do_not_start_network_work() {
        let mut media = Media::default();
        let ctx = Context::default();
        media.insert(&ctx, "avatar", &png(20, 20));
        assert_eq!(media.get(&ctx, "avatar").unwrap().size(), [20, 20]);
        let failed = "https://pbs.twimg.com/media/123";
        media
            .backoff
            .failed(failed.into(), Failure::Temporary, Instant::now());
        assert!(media.get(&ctx, failed).is_none());
        assert!(media.get(&ctx, "unknown").is_none());
        assert!(media.loader.is_none());
    }

    #[test]
    fn link_card_repaint_and_scroll_reuse_one_image_request() {
        let (mut media, mut incoming, out) = fake();
        let ctx = Context::default();
        let image = "https://pbs.twimg.com/card_img/1234567890/Abc-d_ef?format=jpg&name=small";
        assert!(media.cached(&ctx, image).is_none() && incoming.is_empty());
        for _ in 0..6 {
            assert!(media.get(&ctx, image).is_none());
        }
        let (key, url) = incoming.try_recv().unwrap();
        assert_eq!(url.as_str(), image);
        assert!(incoming.is_empty());
        out.try_send((key, Ok(decode(&png(200, 100), 960).unwrap())))
            .unwrap();
        let _ = ctx.run(Default::default(), |_| {});
        assert_eq!(media.get(&ctx, image).unwrap().size(), [200, 100]);
        assert!(incoming.is_empty());
        media.clear_session();
        assert!(media.cached(&ctx, image).is_none());
    }

    #[test]
    fn cached_previews_collect_existing_images_without_requesting_another() {
        let (mut media, mut incoming, out) = fake();
        let ctx = Context::default();
        let photo = "https://pbs.twimg.com/media/123";
        let avatar = "https://pbs.twimg.com/profile_images/123/test_normal.png";
        assert!(media.cached(&ctx, photo).is_none());
        assert!(media.cached(&ctx, avatar).is_none());
        assert!(media.pending.is_empty() && incoming.try_recv().is_err());
        assert!(media.get(&ctx, avatar).is_none());
        let (key, _) = incoming.try_recv().unwrap();
        out.try_send((key, Ok(decode(&png(20, 20), 160).unwrap())))
            .unwrap();
        let _ = ctx.run(Default::default(), |_| {});
        let large = "https://pbs.twimg.com/profile_images/123/test_400x400.png";
        assert_eq!(media.cached(&ctx, large).unwrap().size(), [20, 20]);
        assert!(media.pending.is_empty() && incoming.try_recv().is_err());
    }

    #[test]
    fn preparing_byline_photos_reserves_capacity_for_visible_media() {
        let (mut media, mut incoming, out) = fake();
        let ctx = Context::default();
        media.check_avatars();
        let first = "https://pbs.twimg.com/profile_images/1/a.jpg";
        for source in [
            first,
            first,
            "https://pbs.twimg.com/profile_images/2/b.jpg",
            "https://pbs.twimg.com/profile_images/3/c.jpg",
        ] {
            media.prepare_avatar(&ctx, Some(source));
        }
        assert_eq!(media.pending.len(), CONCURRENCY - 1);
        media.get(&ctx, "https://pbs.twimg.com/media/photo");
        assert_eq!(media.pending.len(), CONCURRENCY);
        let (key, _) = incoming.try_recv().unwrap();
        assert!(!media.decoded_avatar(first));
        out.try_send((key, Ok(decode(&png(20, 20), 160).unwrap())))
            .unwrap();
        let _ = ctx.run(Default::default(), |_| {});
        assert!(media.get(&ctx, first).is_some());
        assert!(media.decoded_avatar(first));
        media.clear_session();
        assert!(!media.decoded_avatar(first));
    }

    #[test]
    fn repeated_avatar_sizes_and_frames_issue_only_one_request() {
        let (mut media, mut incoming, out) = fake();
        let ctx = Context::default();
        let original = "https://pbs.twimg.com/profile_images/123/abc_normal.jpg";
        let large = "https://pbs.twimg.com/profile_images/123/abc_400x400.jpg?name=large";
        let avatar = "https://pbs.twimg.com/profile_images/123/abc.jpg";
        for _ in 0..20 {
            let _ = ctx.run(Default::default(), |ctx| {
                for variant in [original, large, avatar] {
                    assert!(media.get(ctx, variant).is_none());
                }
            });
        }
        let (key, url) = incoming.try_recv().unwrap();
        assert_eq!(url.as_str(), original);
        assert!(incoming.try_recv().is_err());
        out.try_send((key, Ok(decode(&png(20, 20), 160).unwrap())))
            .unwrap();
        assert!(media.get(&ctx, large).is_some());
        for i in 0..200 {
            let image = ColorImage::filled([4, 4], eframe::egui::Color32::BLACK);
            media.keep(
                &i.to_string(),
                ctx.load_texture("local", image, TextureOptions::LINEAR),
            );
        }
        assert!(media.get(&ctx, original).is_some() && incoming.try_recv().is_err());
        assert_ne!(
            cache_key(original),
            cache_key("https://pbs.twimg.com/profile_images/124/abc_normal.jpg")
        );
        assert_ne!(
            cache_key(original),
            cache_key("https://pbs.twimg.com/profile_images/123/other.jpg")
        );
    }

    #[test]
    fn no_scrolling_backlog_and_a_session_change_drops_late_work() {
        let (mut media, mut incoming, out) = fake();
        let ctx = Context::default();
        for i in 0..100 {
            let _ = ctx.run(Default::default(), |ctx| {
                media.get(ctx, &format!("https://pbs.twimg.com/media/{i}"));
            });
        }
        assert_eq!(media.pending.len(), CONCURRENCY);
        assert_eq!(incoming.len(), CONCURRENCY);
        let (key, _) = incoming.try_recv().unwrap();
        media.clear_session();
        assert!(out.try_send((key, Err(Failure::Temporary))).is_err());
        assert!(media.pending.is_empty() && media.loader.is_none());
    }

    #[test]
    fn a_frame_uploads_one_large_picture_and_leaves_the_next_for_later() {
        let (mut media, mut incoming, out) = fake();
        let ctx = Context::default();
        let first = "https://pbs.twimg.com/media/101";
        let second = "https://pbs.twimg.com/media/102";
        for source in [first, second] {
            assert!(media.get(&ctx, source).is_none());
            let (key, _) = incoming.try_recv().unwrap();
            out.try_send((
                key,
                Ok(ColorImage::filled([512, 512], eframe::egui::Color32::BLACK)),
            ))
            .unwrap();
        }
        let _ = ctx.run(Default::default(), |_| {});
        assert!(media.get(&ctx, first).is_some());
        assert!(media.get(&ctx, second).is_none());
        assert_eq!(media.pending.len(), 1);
        let _ = ctx.run(Default::default(), |_| {});
        assert!(media.get(&ctx, second).is_some());
        assert!(media.pending.is_empty() && incoming.try_recv().is_err());
    }

    #[test]
    fn a_missing_avatar_is_not_requested_again_under_a_different_size() {
        let (mut media, mut incoming, out) = fake();
        let ctx = Context::default();
        let small = "https://pbs.twimg.com/profile_images/123/abc_normal.jpg";
        let large = "https://pbs.twimg.com/profile_images/123/abc_400x400.jpg";
        assert!(media.get(&ctx, small).is_none());
        let (key, _) = incoming.try_recv().unwrap();
        out.try_send((key, Err(Failure::Unavailable))).unwrap();
        for _ in 0..30 {
            let _ = ctx.run(Default::default(), |ctx| {
                media.get(ctx, large);
            });
        }
        assert!(media.pending.is_empty() && incoming.try_recv().is_err());
    }

    #[test]
    fn a_failed_worker_does_not_wedge_pending_requests() {
        let (mut media, mut requests, out) = fake();
        let ctx = Context::default();
        let source = "https://pbs.twimg.com/media/123";
        media.get(&ctx, source);
        assert!(requests.try_recv().is_ok());
        drop(out);
        let _ = ctx.run(Default::default(), |_| {});
        media.get(&ctx, source);
        assert!(media.pending.is_empty() && media.loader.is_none());
        assert!(media.backoff.wait(source, Instant::now()).is_some());
    }
}
