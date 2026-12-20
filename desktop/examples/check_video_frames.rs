//! Offline macOS smoke test. One synthetic, silent MP4 from ffmpeg is
//! installed as a page-local blob in an ephemeral WebKit document.
//! cargo run --locked --offline -p zitter --example check_video_frames
#[cfg(all(target_os = "macos", debug_assertions))]
#[path = "../src/webkit.rs"]
#[allow(dead_code)]
mod webkit;

#[cfg(not(all(target_os = "macos", debug_assertions)))]
fn main() {
    eprintln!("Run this WebKit check in a debug build on macOS.");
}

#[cfg(all(target_os = "macos", debug_assertions))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use eframe::egui::{self, ViewportCommand};
    use std::{
        cell::{Cell, OnceCell},
        rc::Rc,
        time::{Duration, Instant},
    };
    use zitter_api::{
        playback::source_script,
        video_frames::{Command, frame_script},
    };

    const ID: &str = "2006696907371447506";
    const FIXTURE: &str = r#"
        <meta http-equiv="x-dns-prefetch-control" content="off">
        <header>
          <nav>
            <a href="/home">Home</a><a href="/notifications">Alerts</a>
            <a href="/reader" aria-label="Profile">Profile</a>
          </nav>
          <div role="button" aria-label="Account menu">
            <div>Reader</div><div data-testid="UserId">7</div><div>@reader</div>
          </div>
        </header>
        <main><article>
          <a href="/writer">Writer</a><a href="/writer/status/2006696907371447506">1h</a>
          <div lang="en">Offline test clip</div>
          <video id="offline-clip" playsinline width="460" height="294" preload="auto"></video>
        </article></main>
    "#;

    fn install() -> Result<String, Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!("zitter-wk-video-{}.mp4", std::process::id()));
        let success = std::process::Command::new("ffmpeg")
            .args([
                "-n",
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=800x512:rate=24",
                "-t",
                "5",
                "-g",
                "12",
                "-crf",
                "29",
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
            return Err("ffmpeg could not generate the local test clip.".into());
        }
        let data = std::fs::read(&path);
        std::fs::remove_file(&path)?;
        Ok(r#"(() => {
            const video=document.querySelector('#offline-clip');
            if (!video || location.pathname !== '/home') return 'missing';
            // Deliver one frame notification, then simulate a throttled view.
            // Playback must keep moving with no more callbacks. Check that
            // only one request can be outstanding and stop cancels it.
            const pending = new Set();
            let index = 0, overlap = false, cancelled = 0;
            video.requestVideoFrameCallback = fn => {
                if (pending.size) overlap = true;
                const seq = ++index;
                pending.add(seq);
                if (seq === 1) queueMicrotask(() => { if(pending.delete(seq)) fn(); });
                return seq;
            };
            video.cancelVideoFrameCallback = seq => {
                if(pending.delete(seq)) ++cancelled;
            };
            globalThis.signalCleanup = () => index >= 3 && !overlap && !pending.size && cancelled >= 2;
            const bytes=Uint8Array.from(atob('__DATA__'), c=>c.charCodeAt(0));
            video.src=URL.createObjectURL(new Blob([bytes],{type:'video/mp4'}));
            video.load();
            return 'ok';
        })()"#
            .replace("__DATA__", &STANDARD.encode(data?)))
    }

    #[derive(serde::Deserialize)]
    struct Status {
        time: f64,
        duration: f64,
        muted: bool,
        paused: bool,
        ended: bool,
        image: Option<String>,
    }

    #[derive(Debug, Copy, Clone, PartialEq, Eq)]
    enum Step {
        Install,
        Select,
        Start,
        First,
        Moving,
        Pause,
        Unmute,
        Mute,
        Seek,
        Still,
        Duplicate,
        Play,
        Resumed,
        Stop,
        Cleared,
    }
    use Step::*;
    struct Check {
        web: webkit::Surface,
        install: String,
        step: Step,
        started: Instant,
        previous: Option<(f64, Vec<u8>)>,
        waiting: bool,
        received: Rc<Cell<Option<Result<String, String>>>>,
        result: Rc<OnceCell<Result<(), String>>>,
    }
    impl Check {
        fn script(&mut self) -> Result<String, String> {
            let command = match self.step {
                Install => return Ok(std::mem::take(&mut self.install)),
                Select => return source_script("reader", "7", ID, "writer"),
                Start => Command::Start,
                First | Moving | Still | Duplicate | Resumed => Command::Frame,
                Pause => Command::Pause,
                Unmute => Command::Mute(false),
                Mute => Command::Mute(true),
                Seek => Command::Seek(2.),
                Play => Command::Play,
                Stop => Command::Stop,
                Cleared => {
                    return Ok(r#"(() => {
                    const video=document.querySelector('#offline-clip');
                    const clean=video.paused && globalThis.signalCleanup() && !globalThis[Symbol.for('dev.zitter.selectedVideo')]
                        && !globalThis[Symbol.for('dev.zitter.videoPlayback')];
                    URL.revokeObjectURL(video.src);
                    return clean ? 'ok' : 'failed';
                })()"#
                        .to_owned());
                }
            };
            frame_script("reader", "7", ID, "writer", command)
        }

        fn accept(&mut self, raw: &str) -> Result<bool, String> {
            // Never print a payload or raw page error, even for this synthetic test.
            let failure = || format!("Unexpected result during {:?}.", self.step);
            self.step = match (self.step, raw) {
                (Install, "ok") => Select,
                (Select, "blob") => Start,
                (Cleared, "ok") => return Ok(true),
                (Select | First | Moving | Still | Resumed, "pending") => return Ok(false),
                (_, "account" | "missing" | "unavailable" | "ambiguous") => {
                    return Err(format!("{:?} reported {raw}.", self.step));
                }
                _ => {
                    let status: Status = serde_json::from_str(raw).map_err(|_| failure())?;
                    if status.ended
                        || !status.time.is_finite()
                        || status.muted == (self.step == Unmute)
                    {
                        return Err(failure());
                    }
                    if matches!(self.step, First | Moving | Still | Resumed) {
                        let Some(encoded) = status.image else {
                            return Ok(false);
                        };
                        let jpeg = STANDARD.decode(encoded).map_err(|_| failure())?;
                        let image =
                            image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
                                .map_err(|_| failure())?;
                        if !(702..=704).contains(&image.width())
                            || image.height() != 450
                            || !(4.9..5.1).contains(&status.duration)
                        {
                            return Err(
                                "The synthetic frame bounds or duration were incorrect.".into()
                            );
                        }
                        if self
                            .previous
                            .as_ref()
                            .is_some_and(|(time, data)| *time == status.time || *data == jpeg)
                        {
                            return Ok(false);
                        }
                        self.previous = Some((status.time, jpeg));
                    } else if status.image.is_some() {
                        return Err("Received an unsolicited or duplicate video frame.".into());
                    }
                    match self.step {
                        Start => First,
                        First if !status.paused => Moving,
                        Moving if !status.paused => Pause,
                        Pause if status.paused => Unmute,
                        Unmute if status.paused => Mute,
                        Mute if status.paused => Seek,
                        Seek if status.paused => Still,
                        Still if status.paused && (status.time - 2.).abs() < 0.15 => Duplicate,
                        Duplicate if status.paused => Play,
                        Play => Resumed,
                        Resumed if !status.paused && status.time > 2. => Stop,
                        Stop if status.paused => Cleared,
                        _ => return Err(failure()),
                    }
                }
            };
            Ok(false)
        }
        fn tick(&mut self) -> Result<bool, String> {
            if self.started.elapsed() > Duration::from_secs(18) {
                return Err(format!("Frame fixture timed out during {:?}.", self.step));
            }
            if self.waiting {
                let Some(raw) = self.received.take() else {
                    return Ok(false);
                };
                self.waiting = false;
                return self.accept(&raw?);
            }
            if self.web.loading() || self.web.path().as_deref() != Some("/home") {
                return Ok(false);
            }
            // Simulate repeated idle updates, then resume once. Unbalanced
            // suspensions would leave the clip blocked at Start.
            if self.step == Install {
                self.web.suspend_home_media(true);
                self.web.suspend_home_media(true);
                self.web.park_idle_home();
            } else if self.step == Select {
                self.web.park_idle_home();
                self.web.stage();
                self.web.suspend_home_media(false);
            } else if self.step == Cleared {
                self.web.suspend_home_media(true);
            }
            let script = self.script()?;
            self.waiting = true;
            let received = self.received.clone();
            self.web
                .evaluate(&script, move |data| received.set(Some(data)));
            Ok(false)
        }
    }
    impl eframe::App for Check {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            let outcome = match self.tick() {
                Ok(false) => {
                    ctx.request_repaint_after(Duration::from_millis(30));
                    return;
                }
                Ok(true) => Ok(()),
                Err(error) => Err(error),
            };
            let _ = self.result.set(outcome);
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
    let install = install()?;
    let result = Rc::new(OnceCell::new());
    let output = result.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_active(false)
            .with_inner_size([480., 240.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter local WebKit video test",
        options,
        Box::new(move |frame| {
            let web = webkit::Surface::new(frame)?;
            web.stage();
            web.load_video_fixture(FIXTURE);
            Ok(Box::new(Check {
                web,
                install,
                step: Install,
                started: Instant::now(),
                previous: None,
                waiting: false,
                received: Rc::new(Cell::new(None)),
                result: output,
            }))
        }),
    )?;
    result
        .get()
        .ok_or("Check ended before completion.")?
        .clone()?;
    println!(
        "Verified local blob playback, JPEG frames, throttled playback, pause, mute, seek, resume, and teardown."
    );
    Ok(())
}
