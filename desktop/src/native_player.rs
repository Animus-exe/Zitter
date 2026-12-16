// A single main-thread AppKit child. AVKit draws video and provides its own
// transport, scrubber, play/pause and volume controls inside a clipping view.
use eframe::egui;
use objc2::{
    MainThreadOnly, available, class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
};
use objc2_app_kit::NSView;
use objc2_foundation::{
    MainThreadMarker, NSArray, NSDictionary, NSNumber, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

#[link(name = "AVKit", kind = "framework")]
unsafe extern "C" {}
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVURLAssetReferenceRestrictionsKey: &'static NSString;
    static AVURLAssetHTTPCookiesKey: &'static NSString;
}

const UNAVAILABLE: &str = "Native video playback is unavailable.";
const INVALID: &str = "X didn’t provide a supported video URL.";
const FAILED: isize = 2; // AVPlayer, AVPlayerItem and AVPlayerLooper status.

pub(crate) struct Player {
    clip: Retained<NSView>,
    view: Retained<NSView>,
    player: Retained<AnyObject>,
    looper: Option<Retained<AnyObject>>,
    started: Cell<Option<Instant>>,
    displayed: Cell<bool>,
}

fn validated(raw: &str) -> Option<Retained<NSURL>> {
    if !zitter_api::playback::trusted_url(raw) {
        return None;
    }
    let url = NSURL::URLWithString(&NSString::from_str(raw))?;
    (url.scheme()?.to_string() == "https"
        && url.host()?.to_string() == "video.twimg.com"
        && url.user().is_none()
        && url.password().is_none()
        && url.port().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

fn asset_preferences(url: &NSURL) -> (usize, Option<NSSize>) {
    let playlist = url
        .path()
        .is_some_and(|path| path.to_string().to_ascii_lowercase().ends_with(".m3u8"));
    if playlist {
        // Permit same-site segments. Keep 1080p variants in either orientation.
        (0x0f, Some(NSSize::new(1920., 1920.)))
    } else {
        // Fixed MP4s need no external references or resolution preference.
        (0xffff, None)
    }
}

impl Player {
    pub(crate) fn new(frame: &impl HasWindowHandle, url: &str, gif: bool) -> Result<Self, String> {
        let url = validated(url).ok_or(INVALID)?;
        Self::mount(frame, &url, gif)
    }

    fn mount(frame: &impl HasWindowHandle, url: &NSURL, gif: bool) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or(UNAVAILABLE)?;
        let handle = frame.window_handle().map_err(|_| UNAVAILABLE)?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return Err(UNAVAILABLE.into());
        };
        let av_view = AnyClass::get(c"AVPlayerView").ok_or(UNAVAILABLE)?;
        // SAFETY: The raw-window-handle borrow protects the host NSView for
        // this call. All operations are on the main thread, as required by
        // AppKit. AVPlayerView is an NSView subclass. The typed selectors
        // below are the public AVKit and AVFoundation APIs for macOS 11+.
        unsafe {
            let host = appkit.ns_view.cast::<NSView>().as_ref();
            // Do not forward credentials, session headers or browser cookies.
            let (restrictions, resolution) = asset_preferences(url);
            let restrictions = NSNumber::numberWithUnsignedInteger(restrictions);
            let cookies = NSArray::<AnyObject>::new();
            let options = NSDictionary::<NSString, AnyObject>::from_slices(
                &[AVURLAssetReferenceRestrictionsKey, AVURLAssetHTTPCookiesKey],
                &[&restrictions, &cookies],
            );
            let asset: Option<Retained<AnyObject>> =
                msg_send![class!(AVURLAsset), URLAssetWithURL:url, options:&*options];
            let asset = asset.ok_or(UNAVAILABLE)?;
            let item: Option<Retained<AnyObject>> =
                msg_send![class!(AVPlayerItem), playerItemWithAsset:&*asset];
            let item = item.ok_or(UNAVAILABLE)?;
            if let Some(size) = resolution {
                // AVPlayerLooper copies the template item at initialization.
                let _: () = msg_send![&*item, setPreferredMaximumResolution: size];
            }
            let player: Retained<AnyObject> = if gif {
                let empty = NSArray::<AnyObject>::new();
                msg_send![class!(AVQueuePlayer), queuePlayerWithItems:&*empty]
            } else {
                msg_send![class!(AVPlayer), playerWithPlayerItem:&*item]
            };
            let _: () = msg_send![&*player,setAllowsExternalPlayback:false];
            let _: () = msg_send![&*player,setMuted:gif];
            let looper = if gif {
                let looping: Option<Retained<AnyObject>> = msg_send![class!(AVPlayerLooper), playerLooperWithPlayer:&*player, templateItem:&*item];
                Some(looping.ok_or(UNAVAILABLE)?)
            } else {
                None
            };
            let initial = NSRect::new(NSPoint::new(0., 0.), NSSize::new(320., 180.));
            let clip = NSView::initWithFrame(NSView::alloc(mtm), initial);
            clip.setHidden(true);
            clip.setWantsLayer(true);
            clip.setClipsToBounds(true);
            let alloc: Allocated<NSView> = msg_send![av_view, alloc];
            let view = NSView::initWithFrame(alloc, initial);
            let _: () = msg_send![&*view,setControlsStyle:1isize]; // AVPlayerViewControlsStyleInline
            let _: () = msg_send![&*view,setShowsSharingServiceButton:false];
            let _: () = msg_send![&*view,setShowsFullScreenToggleButton:false];
            let _: () = msg_send![&*view,setAllowsPictureInPicturePlayback:false];
            let _: () = msg_send![&*view,setUpdatesNowPlayingInfoCenter:false];
            if available!(macos = 13.0) {
                let _: () = msg_send![&*view,setAllowsVideoFrameAnalysis:false];
            }
            let _: () = msg_send![&*view,setPlayer:&*player];
            clip.addSubview(&view);
            host.addSubview(&clip);
            Ok(Self {
                clip,
                view,
                player,
                looper,
                started: Cell::default(),
                displayed: Cell::default(),
            })
        }
    }

    pub(crate) fn show(&self, rect: egui::Rect, scale: f32) {
        self.show_clipped(rect, rect, scale);
    }

    pub(crate) fn show_clipped(&self, tile: egui::Rect, visible: egui::Rect, scale: f32) {
        // SAFETY: The retained, main-thread NSView may have been detached.
        let Some(host) = (unsafe { self.clip.superview() }) else {
            self.hide();
            return;
        };
        let Some((outer, inner)) = frames(
            tile,
            visible,
            scale,
            host.bounds(),
            host.isFlipped(),
            self.clip.isFlipped(),
        ) else {
            self.hide();
            return;
        };
        if self.clip.frame() != outer {
            self.clip.setFrame(outer);
        }
        if self.view.frame() != inner {
            self.view.setFrame(inner);
        }
        if self.clip.isHidden() {
            self.clip.setHidden(false);
        }
        // A redraw must never undo a pause or seek made with native controls.
        if self.started.get().is_none() {
            self.started.set(Some(Instant::now()));
            // SAFETY: Both AVPlayer and AVQueuePlayer implement play.
            let _: () = unsafe { msg_send![&*self.player, play] };
        }
    }

    fn hide(&self) {
        self.clip.setHidden(true);
        // SAFETY: self.player is a retained AVPlayer or AVQueuePlayer.
        let _: () = unsafe { msg_send![&*self.player, pause] };
    }

    /// True once the native view has reported a displayable video frame.
    pub(crate) fn displayed(&self) -> bool {
        self.displayed.get()
    }

    pub(crate) fn paused(&self) -> bool {
        // A stalled player can have rate zero while it waits for data.
        // SAFETY: AVPlayer.timeControlStatus returns NSInteger on macOS.
        let status: isize = unsafe { msg_send![&*self.player, timeControlStatus] };
        self.started.get().is_some() && status == 0 // AVPlayerTimeControlStatusPaused
    }

    pub(crate) fn failed(&self) -> bool {
        // SAFETY: All status getters return NSInteger. No media URL or
        // underlying NSError leaves AVFoundation.
        unsafe {
            let status = |object: &AnyObject| -> isize { msg_send![object, status] };
            let current: Option<Retained<AnyObject>> = msg_send![&*self.player, currentItem];
            if status(&self.player) == FAILED
                || current.as_ref().is_some_and(|item| status(item) == FAILED)
                || self
                    .looper
                    .as_ref()
                    .is_some_and(|looper| status(looper) == FAILED)
            {
                return true;
            }
            if !self.displayed() {
                let ready: bool = msg_send![&*self.view, isReadyForDisplay];
                self.displayed.set(ready);
                return !ready
                    && self
                        .started
                        .get()
                        .is_some_and(|start| start.elapsed() > Duration::from_secs(25));
            }
            false
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.hide();
        // SAFETY: Revoke the view's player before releasing its items. A
        // looper exists only for AVQueuePlayer. All retained objects and the
        // child hierarchy are still alive for this main-thread teardown.
        unsafe {
            let none: Option<&AnyObject> = None;
            let _: () = msg_send![&*self.view,setPlayer:none];
            if let Some(looper) = &self.looper {
                let _: () = msg_send![&**looper, disableLooping];
                let _: () = msg_send![&*self.player, removeAllItems];
            } else {
                let _: () = msg_send![&*self.player,replaceCurrentItemWithPlayerItem:none];
            }
        }
        self.view.removeFromSuperview();
        self.clip.removeFromSuperview();
    }
}

fn frames(
    tile: egui::Rect,
    visible: egui::Rect,
    scale: f32,
    bounds: NSRect,
    flipped: bool,
    clip_flipped: bool,
) -> Option<(NSRect, NSRect)> {
    if !tile.is_finite()
        || !tile.is_positive()
        || !tile.width().is_finite()
        || !tile.height().is_finite()
        || !bounds.size.width.is_finite()
        || !bounds.size.height.is_finite()
        || bounds.size.width <= 0.
        || bounds.size.height <= 0.
        || !visible.is_finite()
        || !visible.is_positive()
        || !scale.is_finite()
        || scale <= 0.
    {
        return None;
    }
    let host = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(bounds.size.width as f32, bounds.size.height as f32) / scale,
    );
    let crop = visible.intersect(tile).intersect(host);
    if !crop.is_positive() {
        return None;
    }
    let px = |x: f32| f64::from(x) * f64::from(scale);
    let y = if flipped {
        px(crop.top())
    } else {
        bounds.size.height - px(crop.bottom())
    };
    let outer = NSRect::new(
        NSPoint::new(bounds.origin.x + px(crop.left()), bounds.origin.y + y),
        NSSize::new(px(crop.width()), px(crop.height())),
    );
    let dy = if clip_flipped {
        tile.top() - crop.top()
    } else {
        crop.bottom() - tile.bottom()
    };
    let inner = NSRect::new(
        NSPoint::new(px(tile.left() - crop.left()), px(dy)),
        NSSize::new(px(tile.width()), px(tile.height())),
    );
    Some((outer, inner))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, pos2, vec2};

    #[test]
    fn only_hls_paths_prefer_inline_resolution() {
        let hls = validated("https://video.twimg.com/video/main.M3U8?tag=1").unwrap();
        let mp4 = validated("https://video.twimg.com/video/clip.mp4?tag=main.m3u8").unwrap();
        assert_eq!(
            asset_preferences(&hls),
            (0x0f, Some(NSSize::new(1920., 1920.)))
        );
        assert_eq!(asset_preferences(&mp4), (0xffff, None));
    }

    #[test]
    fn invalid_urls_stop_before_creating_a_player_or_accessing_the_network() {
        for bad in [
            "https://x.com/name/status/123",
            "https://video.twimg.com.example.org/sample.mp4",
            "https://video.twimg.com@other.test/sample.mp4",
            "file:///tmp/fixture.mp4",
            "blob:https://x.com/video",
            "http://video.twimg.com/clip.mp4",
            "https://video.twimg.com:444/clip.mp4",
            "https://video.twimg.com/clip.webm",
            "https://video.twimg.com/clip.mp4#fragment",
        ] {
            assert!(validated(bad).is_none());
        }
        // Only parse these synthetic URLs. No AVAsset, AVPlayer, or view.
        for good in [
            "https://video.twimg.com/example/clip.mp4?tag=1",
            "https://video.twimg.com/example/master.m3u8",
        ] {
            assert!(validated(good).is_some());
        }
    }

    #[test]
    fn partial_visibility_clips_without_resizing_video_or_overlapping_native_toolbar() {
        let bounds = NSRect::new(NSPoint::new(10., 20.), NSSize::new(600., 400.));
        let tile = Rect::from_min_size(pos2(-10., 30.), vec2(260., 180.));
        let visible = Rect::from_min_max(pos2(20., 50.), pos2(300., 240.));
        let (clip, player) = frames(tile, visible, 2., bounds, false, false).unwrap();
        assert_eq!(
            clip,
            NSRect::new(NSPoint::new(50., 20.), NSSize::new(460., 300.))
        );
        assert_eq!(
            player,
            NSRect::new(NSPoint::new(-60., -20.), NSSize::new(520., 360.))
        );
        let (flipped, video) = frames(tile, visible, 2., bounds, true, true).unwrap();
        assert_eq!(flipped.origin, NSPoint::new(50., 120.));
        assert_eq!(video.origin, NSPoint::new(-60., -40.));
        assert_eq!(video.size, player.size);
    }

    #[test]
    fn scrolling_offscreen_and_invalid_sizes_never_leave_an_overlay() {
        let bounds = NSRect::new(NSPoint::new(0., 0.), NSSize::new(700., 600.));
        let tile = Rect::from_min_size(pos2(30., 40.), vec2(400., 240.));
        for scale in [0., -1., f32::INFINITY, f32::NAN] {
            assert!(frames(tile, tile, scale, bounds, false, false).is_none());
        }
        let offscreen = tile.translate(vec2(0., -800.));
        assert!(frames(offscreen, offscreen, 1., bounds, false, false).is_none());
        assert!(frames(tile, Rect::NOTHING, 1., bounds, false, false).is_none());
        let (_, video) = frames(tile, tile, 1., bounds, false, false).unwrap();
        assert_eq!(
            video,
            NSRect::new(NSPoint::new(0., 0.), NSSize::new(400., 240.))
        );
    }
}
