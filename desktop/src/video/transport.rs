//! Pipeline for one foreground, session-only video. WebKit delivers a frame
//! directly to the decoder. Never wait for a second UI tick to start decoding.
use crate::webkit::Surface;
use base64::{Engine, engine::general_purpose::STANDARD};
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::ImageDecoder;
use serde::Deserialize;
use std::{
    cell::Cell,
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

pub(super) const UNAVAILABLE: &str = "This video couldn’t play. Try again from the post.";
pub(super) const CHANGED: &str = "The video or account changed. Select the video again.";
// Probe locally at most once per refresh at 60 Hz. Duplicate video frames
// stay in WebKit. No media request or navigation is made by a probe.
const INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 60);
const SLACK: Duration = Duration::from_millis(2);

#[derive(Default, Deserialize)]
pub(super) struct Status {
    image: Option<String>,
    pub time: f64,
    pub duration: f64,
    pub paused: bool,
    pub muted: bool,
    pub ended: bool,
}

fn status(raw: &str) -> Result<Option<Status>, String> {
    if raw == "pending" {
        return Ok(None);
    }
    if matches!(raw, "account" | "missing" | "ambiguous") {
        return Err(CHANGED.into());
    }
    let state: Status = serde_json::from_str(raw).map_err(|_| UNAVAILABLE)?;
    if !state.time.is_finite()
        || !state.duration.is_finite()
        || state.time < 0.
        || state.duration < 0.
    {
        return Err(UNAVAILABLE.into());
    }
    Ok(Some(state))
}

fn decode(encoded: String) -> Option<ColorImage> {
    if encoded.len() > 1_050_000 {
        return None;
    }
    let bytes = STANDARD.decode(encoded.as_bytes()).ok()?;
    let decoder = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(&bytes)).ok()?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || w > 720 || h > 450 {
        return None;
    }
    let rgb = image::DynamicImage::from_decoder(decoder).ok()?.into_rgb8();
    Some(ColorImage::from_rgb([w as usize, h as usize], rgb.as_raw()))
}

type Sample = Option<(Status, Option<ColorImage>)>;
fn unpack(raw: Result<String, String>) -> Result<Sample, String> {
    let Some(mut state) = status(&raw.map_err(|_| UNAVAILABLE)?)? else {
        return Ok(None);
    };
    let image = match state.image.take() {
        Some(jpeg) => Some(decode(jpeg).ok_or(UNAVAILABLE)?),
        None => None,
    };
    Ok(Some((state, image)))
}

fn next_slot(due: Instant, now: Instant) -> Instant {
    // Keep the original cadence on a late wake. Skip missed ticks, never
    // queue a burst of requests to make up for them.
    let late = (now + SLACK).saturating_duration_since(due);
    let skip = late.as_nanos() % INTERVAL.as_nanos();
    now + SLACK + INTERVAL - Duration::from_nanos(skip as u64)
}

pub(super) struct Pipeline {
    pub(super) status: Status,
    pub(super) texture: Option<TextureHandle>,
    last_progress: Instant,
    input: mpsc::SyncSender<(u64, Result<String, String>)>,
    output: mpsc::Receiver<(u64, Result<Sample, String>)>,
    busy: Rc<Cell<bool>>,
    outstanding: usize,
    generation: u64,
    must_sample: bool,
    due: Instant,
}

impl Pipeline {
    pub(super) fn new(ctx: &Context) -> Result<Self, String> {
        let (input, read) = mpsc::sync_channel(2);
        let (tx, output) = mpsc::sync_channel(2);
        let context = ctx.clone();
        std::thread::Builder::new()
            .name("Zitter video".into())
            .spawn(move || {
                while let Ok((generation, response)) = read.recv() {
                    if tx.send((generation, unpack(response))).is_err() {
                        break;
                    }
                    context.request_repaint();
                }
            })
            .map_err(|_| UNAVAILABLE)?;
        let now = Instant::now();
        Ok(Self {
            status: Status {
                muted: true,
                ..Default::default()
            },
            texture: None,
            last_progress: now,
            input,
            output,
            busy: Rc::new(Cell::new(false)),
            outstanding: 0,
            generation: 0,
            must_sample: true,
            due: now,
        })
    }

    pub(super) fn control(&mut self, raw: &str) -> Result<(), String> {
        if let Some(state) = status(raw)? {
            self.status = state;
        }
        // Drop outstanding frames from before a seek / pause. Request the
        // new playhead even when paused until WebKit finishes seeking.
        self.generation += 1;
        self.must_sample = true;
        self.last_progress = Instant::now();
        self.due = self.last_progress;
        Ok(())
    }

    pub(super) fn present(&mut self, ctx: &Context, now: Instant) -> Result<bool, String> {
        let mut newest = None;
        while let Ok((generation, reply)) = self.output.try_recv() {
            self.outstanding -= 1;
            if generation != self.generation {
                continue;
            }
            let Some((state, image)) = reply? else {
                continue;
            };
            // Stationary scenes can legitimately contain no new pixels for
            // many seconds. The source clock distinguishes this from a stall.
            if state.time != self.status.time && self.texture.is_some() {
                self.last_progress = now;
            }
            self.status = state;
            self.must_sample = false;
            if let Some(image) = image {
                newest = Some(image);
            }
        }
        let Some(image) = newest else {
            return Ok(false);
        };
        if let Some(tex) = &mut self.texture {
            // Reuse GPU storage for steady playback. A stream can still
            // change resolution, in which case it needs a full allocation.
            if image.size == tex.size() {
                tex.set_partial([0, 0], image, TextureOptions::LINEAR);
            } else {
                tex.set(image, TextureOptions::LINEAR);
            }
        } else {
            self.texture = Some(ctx.load_texture("playing-video", image, TextureOptions::LINEAR));
        }
        self.last_progress = now;
        Ok(true)
    }

    fn waiting(&self) -> bool {
        !self.must_sample && self.texture.is_some() && (self.status.paused || self.status.ended)
    }

    pub(super) fn capture(
        &mut self,
        web: &Surface,
        script: &str,
        ctx: &Context,
        now: Instant,
    ) -> Result<(), String> {
        if self.waiting() {
            return Ok(());
        }
        if now.saturating_duration_since(self.last_progress) > Duration::from_secs(12) {
            return Err(UNAVAILABLE.into());
        }
        if now + SLACK < self.due {
            ctx.request_repaint_after(self.due - now - SLACK);
            return Ok(());
        }
        // At most one callback in WebKit, and at most two frames total
        // (one decoding and one being captured). Presentation is independent.
        if self.outstanding >= 2 || self.busy.get() {
            // The decoder wakes egui when a frame is ready. Don't spin
            // the whole timeline on a zero-delay timer while waiting.
            ctx.request_repaint_after(INTERVAL);
            return Ok(());
        }
        let generation = self.generation;
        let input = self.input.clone();
        let busy = self.busy.clone();
        busy.set(true);
        self.outstanding += 1;
        self.due = next_slot(self.due, now);
        web.evaluate(script, move |response| {
            busy.set(false);
            // A disconnected channel means the player was closed.
            let _ = input.try_send((generation, response));
        });
        // Keep the next slot scheduled even if a worker notification was
        // coalesced into the current redraw by the macOS event loop.
        ctx.request_repaint_after(self.due.saturating_duration_since(now).min(INTERVAL));
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;
    #[test]
    fn accepts_only_bounded_jpeg_frames() {
        let jpeg = |w: u32| {
            let mut buf = Vec::new();
            image::codecs::jpeg::JpegEncoder::new(&mut buf)
                .write_image(
                    &vec![90; w as usize * 12],
                    w,
                    4,
                    image::ExtendedColorType::Rgb8,
                )
                .unwrap();
            STANDARD.encode(buf)
        };
        assert_eq!(decode(jpeg(720)).unwrap().size, [720, 4]);
        assert!(decode(jpeg(721)).is_none());
        assert!(decode("not a frame".into()).is_none());
    }
    #[test]
    fn paused_texture_does_not_request_a_stream_of_frames() {
        let ctx = Context::default();
        let mut player = Pipeline::new(&ctx).unwrap();
        player.texture = Some(ctx.load_texture(
            "sample",
            ColorImage::filled([3, 3], eframe::egui::Color32::WHITE),
            TextureOptions::LINEAR,
        ));
        player.status.paused = true;
        player.must_sample = false;
        assert!(player.waiting());
        player.control("pending").unwrap();
        assert!(!player.waiting());
        assert!(player.control("{}").is_err());
        assert_eq!(player.control("missing").unwrap_err(), CHANGED);
    }

    #[test]
    fn playback_keeps_phase_and_skips_missed_ticks() {
        let start = Instant::now();
        assert_eq!(next_slot(start, start), start + INTERVAL);
        assert_eq!(
            next_slot(start, start + Duration::from_millis(4)),
            start + INTERVAL
        );
        assert_eq!(next_slot(start, start + 5 * INTERVAL), start + 6 * INTERVAL);
        assert_eq!(next_slot(start, start - SLACK), start + INTERVAL);
    }

    #[test]
    fn a_seek_discards_old_frames_and_presents_only_the_latest_decode() {
        let ctx = Context::default();
        let mut player = Pipeline::new(&ctx).unwrap();
        let (tx, rx) = mpsc::sync_channel(2);
        player.output = rx;
        let sample = |n| {
            Ok(Some((
                Status::default(),
                Some(ColorImage::filled([n, 2], eframe::egui::Color32::WHITE)),
            )))
        };
        tx.try_send((0, sample(3))).unwrap();
        player.outstanding = 1;
        player.control("pending").unwrap();
        assert!(!player.present(&ctx, Instant::now()).unwrap());
        tx.try_send((1, sample(4))).unwrap();
        tx.try_send((1, sample(5))).unwrap();
        player.outstanding = 2;
        assert!(player.present(&ctx, Instant::now()).unwrap());
        assert_eq!(player.texture.as_ref().unwrap().size(), [5, 2]);
        let manager = ctx.tex_manager();
        let _ = manager.write().take_delta();
        for (width, offset) in [(5, Some([0, 0])), (6, None)] {
            tx.try_send((1, sample(width))).unwrap();
            player.outstanding = 1;
            assert!(player.present(&ctx, Instant::now()).unwrap());
            let delta = manager.write().take_delta();
            assert_eq!(delta.set.len(), 1);
            assert_eq!(delta.set[0].1.pos, offset);
            assert_eq!(player.texture.as_ref().unwrap().size(), [width, 2]);
        }
    }
}
