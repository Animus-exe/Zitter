//! Offline macOS measurement of the WebKit-to-egui video path. Requires ffmpeg.
//! cargo run --release --locked --offline --config profile.release.package.zitter.debug-assertions=true -p zitter --example check_video_rate
#[cfg(all(target_os = "macos", debug_assertions))]
#[path = "../src/video/transport.rs"]
#[allow(dead_code)]
mod transport;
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
        let path = std::env::temp_dir().join(format!("zitter-wk-rate-{}.mp4", std::process::id()));
        let success = std::process::Command::new("ffmpeg")
            .args([
                "-n",
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=800x512:rate=30",
                "-t",
                "6",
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
            // Keep the selected post in a populated document. Everything in
            // this fixture stays offline, including the extra timeline rows.
            const feed=document.querySelector('main');
            for(let i=1;i<=48;++i) {
                const row=document.createElement('article');
                row.innerHTML='<a href="/author'+i+'">Someone</a><a href="/author'+i+'/status/'+i+'">2h</a>'+
                    '<div lang="en">A local timeline post '+i+'</div><div><button>Reply</button><button>Share</button></div>';
                feed.appendChild(row);
            }
            globalThis.encodeCount=0;
            const original=HTMLCanvasElement.prototype.toDataURL;
            HTMLCanvasElement.prototype.toDataURL=function(...args) {
                ++globalThis.encodeCount;
                return original.apply(this, args);
            };
            const bytes=Uint8Array.from(atob('__DATA__'), c=>c.charCodeAt(0));
            video.src=URL.createObjectURL(new Blob([bytes],{type:'video/mp4'}));
            video.load();
            return 'ok';
        })()"#
            .replace("__DATA__", &STANDARD.encode(data?)))
    }

    const SAMPLE: Duration = Duration::from_secs(3);

    #[derive(Debug, Copy, Clone, PartialEq, Eq)]
    enum Step {
        Install,
        Select,
        Start,
        Paint,
        Stop,
    }

    struct Check {
        web: webkit::Surface,
        pipeline: transport::Pipeline,
        install: String,
        frame_script: String,
        step: Step,
        started: Instant,
        painted: Vec<Instant>,
        waiting: bool,
        received: Rc<Cell<Option<Result<String, String>>>>,
        result: Rc<OnceCell<Result<(), String>>>,
    }

    impl Check {
        fn report(&self) -> Result<(), String> {
            // Count distinct texture updates, not egui repaints of an older image.
            let mut gaps: Vec<_> = self.painted.windows(2).map(|w| w[1] - w[0]).collect();
            if gaps.is_empty() {
                return Err("Too few frames to measure playback.".into());
            }
            gaps.sort_unstable();
            let ms = |p: usize| gaps[(gaps.len() * p).div_ceil(100) - 1].as_secs_f64() * 1000.;
            println!(
                "3 s playback, {} frames ({:.1} fps), frame intervals p95 {:.1} ms, p99 {:.1} ms, max {:.1} ms",
                self.painted.len(),
                self.painted.len() as f64 / SAMPLE.as_secs_f64(),
                ms(95),
                ms(99),
                ms(100),
            );
            if self.painted.len() < 72 || ms(95) > 100. {
                return Err("Video dropped below 24 fps or had prolonged frame stalls.".into());
            }
            Ok(())
        }

        fn tick(&mut self, ctx: &egui::Context) -> Result<bool, String> {
            let now = Instant::now();
            if now.duration_since(self.started) > Duration::from_secs(18) {
                return Err(format!(
                    "Local video test timed out during {:?}.",
                    self.step
                ));
            }
            if self.step == Step::Paint {
                if self
                    .painted
                    .first()
                    .is_some_and(|first| now.duration_since(*first) >= SAMPLE)
                {
                    self.step = Step::Stop;
                } else {
                    self.pipeline
                        .capture(&self.web, &self.frame_script, ctx, now)
                        .map_err(|_| "Video capture failed.")?;
                    let fresh = self
                        .pipeline
                        .present(ctx, now)
                        .map_err(|_| "Video presentation failed.")?;
                    if let Some(texture) = &self.pipeline.texture {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.add(egui::Image::new(texture));
                        });
                        if fresh {
                            self.painted.push(Instant::now());
                        }
                    }
                    if let Some(first) = self.painted.first() {
                        // Deadline only. The pipeline controls all frame scheduling.
                        ctx.request_repaint_after(SAMPLE.saturating_sub(first.elapsed()));
                    }
                    return Ok(false);
                }
            }

            ctx.request_repaint_after(Duration::from_millis(15));
            if self.waiting {
                let Some(raw) = self.received.take() else {
                    return Ok(false);
                };
                self.waiting = false;
                let raw = raw.map_err(|_| "Local script evaluation failed.")?;
                self.step = match (self.step, raw.as_str()) {
                    (Step::Install, "ok") => Step::Select,
                    (Step::Select, "pending") => return Ok(false),
                    (Step::Select, "blob") => Step::Start,
                    (Step::Start | Step::Stop, _) => {
                        self.pipeline.control(&raw)?;
                        let status = &self.pipeline.status;
                        if self.step == Step::Stop && status.paused {
                            let data: serde_json::Value =
                                serde_json::from_str(&raw).map_err(|_| "Missing encoder count")?;
                            let encodes =
                                data["encodes"].as_u64().ok_or("Missing encoder count")?;
                            println!("{encodes} frame encodes in the loaded timeline");
                            if encodes < self.painted.len() as u64 {
                                return Err("The fixture missed some frame encodes.".into());
                            }
                            self.report()?;
                            return Ok(true);
                        }
                        if self.step != Step::Start || !status.muted || status.ended {
                            return Err("Unexpected playback state.".into());
                        }
                        ctx.request_repaint();
                        Step::Paint
                    }
                    _ => return Err(format!("Unexpected response during {:?}.", self.step)),
                };
                return Ok(false);
            }
            if self.web.loading() || self.web.path().as_deref() != Some("/home") {
                return Ok(false);
            }
            let script = match self.step {
                Step::Install => std::mem::take(&mut self.install),
                Step::Select => source_script("reader", "7", ID, "writer")?,
                Step::Start => frame_script("reader", "7", ID, "writer", Command::Start)?,
                Step::Stop => format!(
                    "((raw) => JSON.stringify({{...JSON.parse(raw),encodes:globalThis.encodeCount}}))({})",
                    frame_script("reader", "7", ID, "writer", Command::Stop)?
                ),
                Step::Paint => unreachable!(),
            };
            self.waiting = true;
            let received = self.received.clone();
            self.web
                .evaluate(&script, move |data| received.set(Some(data)));
            Ok(false)
        }
    }

    impl eframe::App for Check {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            let outcome = match self.tick(ctx) {
                Ok(false) => return,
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
            .with_inner_size([760., 500.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline video rate",
        options,
        Box::new(move |frame| {
            let web = webkit::Surface::new(frame)?;
            web.stage();
            web.load_video_fixture(FIXTURE);
            Ok(Box::new(Check {
                web,
                pipeline: transport::Pipeline::new(&frame.egui_ctx)?,
                install,
                // This fixture changes every frame. Count distinct JPEGs so
                // duplicate renders of a frozen image cannot inflate the rate.
                frame_script: format!(
                    r#"((raw) => {{
                    if (!raw.startsWith('{{')) return raw;
                    const state=JSON.parse(raw);
                    if (!state.image) return raw;
                    if (globalThis.lastSample === state.image) {{
                        state.image=null;
                        return JSON.stringify(state);
                    }}
                    globalThis.lastSample=state.image;
                    return raw;
                }})({})"#,
                    frame_script("reader", "7", ID, "writer", Command::Frame)?
                ),
                step: Step::Install,
                started: Instant::now(),
                painted: Vec::with_capacity(100),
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
    Ok(())
}
