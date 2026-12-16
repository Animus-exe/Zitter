//! Offline synthetic AVKit check on macOS. Requires ffmpeg on PATH.
//! Open only on request with cargo run --offline -p zitter --example check_player.
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("The native video check needs macOS.");
}

#[cfg(target_os = "macos")]
#[allow(dead_code)]
mod fixture {
    // Keep local file input private to this fixture. The desktop binary can
    // only construct players for URLs accepted by the production validator.
    include!("../src/native_player.rs");

    use std::{path::PathBuf, process::Command, rc::Rc};

    struct Clip(PathBuf);
    impl Drop for Clip {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    struct Check {
        clip: Rc<Clip>,
        player: Option<Player>,
        started: Instant,
        ready: Option<Instant>,
        looping: bool,
        passed: Rc<Cell<bool>>,
    }

    // Retain the underlying objects solely to verify teardown after the Rust
    // owner goes away. Both the regular and looping paths must pass.
    fn verify_detached(player: Player) {
        let view = player.view.clone();
        let clip = player.clip.clone();
        let playback = player.player.clone();
        // SAFETY: The fixture owns the objects until the end of the check
        // and runs on the AppKit main thread.
        unsafe {
            assert!(clip.superview().is_some() && view.superview().is_some());
            drop(player);
            assert!(clip.superview().is_none() && view.superview().is_none());
            let source: Option<Retained<AnyObject>> = msg_send![&*view, player];
            let rate: f32 = msg_send![&*playback, rate];
            assert!(source.is_none() && clip.isHidden());
            assert_eq!(rate, 0.);
        }
    }

    impl eframe::App for Check {
        fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
            if self.passed.get() || self.started.elapsed() > Duration::from_secs(16) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            let player = self.player.get_or_insert_with(|| {
                let path =
                    NSString::from_str(self.clip.0.to_str().expect("UTF-8 temporary directory"));
                let url = NSURL::fileURLWithPath(&path);
                Player::mount(frame, &url, self.looping).expect("Mount synthetic video")
            });
            let tile = egui::Rect::from_min_size(egui::pos2(30., 30.), egui::vec2(480., 270.));
            if self.looping {
                player.show_clipped(tile, tile.shrink2(egui::vec2(0., 25.)), ctx.zoom_factor());
            } else {
                player.show(tile, ctx.zoom_factor());
            }
            assert!(!player.failed(), "Local playback failed");
            if player.displayed() {
                let elapsed = self.ready.get_or_insert_with(Instant::now).elapsed();
                if elapsed > Duration::from_millis(if self.looping { 2600 } else { 1200 }) {
                    if let Some(looper) = &player.looper {
                        // SAFETY: AVPlayerLooper.loopCount is NSInteger.
                        let count: isize = unsafe { msg_send![&**looper, loopCount] };
                        if count > 0 {
                            verify_detached(self.player.take().unwrap());
                            self.passed.set(true);
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    } else {
                        verify_detached(self.player.take().unwrap());
                        self.looping = true;
                        self.ready = None;
                    }
                }
            }
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let path =
            std::env::temp_dir().join(format!("zitter-video-check-{}.mp4", std::process::id()));
        let success = Command::new("ffmpeg")
            .args([
                "-n",
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=24",
                "-t",
                "2",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
            ])
            .arg(&path)
            .status()?
            .success();
        if !success {
            return Err("ffmpeg could not create the synthetic clip.".into());
        }
        let clip = Rc::new(Clip(path));
        let keep = clip.clone();
        let passed = Rc::new(Cell::new(false));
        let result = passed.clone();
        eframe::run_native(
            "Zitter offline video check",
            eframe::NativeOptions {
                viewport: egui::ViewportBuilder::default()
                    .with_active(false)
                    .with_inner_size([540., 330.]),
                ..Default::default()
            },
            Box::new(move |_| {
                Ok(Box::new(Check {
                    clip: keep,
                    player: None,
                    started: Instant::now(),
                    ready: None,
                    looping: false,
                    passed: result,
                }))
            }),
        )?;
        if !passed.get() {
            return Err("Video check ended before native playback and looping completed.".into());
        }
        println!("Native playback, clipping, teardown and looping passed with a local MP4.");
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    fixture::run()
}
