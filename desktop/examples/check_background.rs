//! Offline macOS check for delayed Glow updates and hidden WebKit callbacks.
//! Run with `cargo run --offline --locked -p zitter --example check_background`.
//! The test minimizes its own window, waits about 30 seconds, then quits.
#[cfg(all(target_os = "macos", debug_assertions))]
#[path = "../src/webkit.rs"]
#[allow(dead_code)]
mod webkit;

#[cfg(not(all(target_os = "macos", debug_assertions)))]
fn main() {
    eprintln!("This smoke check requires a debug build on macOS.");
}

#[cfg(all(target_os = "macos", debug_assertions))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::{self, ViewportCommand};
    use objc2::rc::Retained;
    use objc2_app_kit::{NSView, NSWindow, NSWindowOcclusionState};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{
        cell::{Cell, OnceCell},
        rc::Rc,
        time::{Duration, Instant},
    };
    use zitter_api::alerts::{self, Badge};

    const HOME: &str = r#"
        <nav>
          <a data-testid="AppTabBar_Profile_Link" href="/reader">Profile</a>
          <a href="/notifications" id="badge" aria-label="Notifications">Alerts</a>
          <a href="/i/chat" aria-label="Chat">Chat</a>
        </nav>"#;
    // The changes originate inside the fixture, independently of eframe.
    const ARM: &str = r#"
        (() => {
          const link = document.getElementById('badge');
          setTimeout(() => link.setAttribute('aria-label', 'Notifications (1)'), 1000);
          setTimeout(() => link.setAttribute('aria-label', 'Notifications (2)'), 18000);
          return 'armed';
        })()"#;

    enum Step {
        Load,
        Baseline,
        Minimize,
        Arm,
        Wait(u32, Instant),
        Read(u32, Instant),
    }

    struct Probe {
        _source: webkit::Surface,
        hidden: webkit::Surface,
        window: Retained<NSWindow>,
        step: Step,
        started: Instant,
        result: Rc<Cell<Option<Result<String, String>>>>,
        finished: Rc<OnceCell<Result<(), String>>>,
    }

    impl Probe {
        fn tick(&mut self, ctx: &egui::Context) -> Result<bool, String> {
            let minimized = self.window.isMiniaturized();
            let occluded = !self
                .window
                .occlusionState()
                .contains(NSWindowOcclusionState::Visible);
            if matches!(self.step, Step::Arm | Step::Wait(..) | Step::Read(..)) && !minimized {
                return Err("The test window was restored before the final callback.".into());
            }
            let callback = {
                let result = self.result.clone();
                let ctx = ctx.clone();
                move |data| {
                    result.set(Some(data));
                    ctx.request_repaint();
                }
            };
            match self.step {
                Step::Load
                    if !self.hidden.loading() && self.hidden.path().as_deref() == Some("/home") =>
                {
                    self.step = Step::Baseline;
                    self.hidden.evaluate_badge(alerts::SNAPSHOT, callback);
                }
                Step::Load | Step::Minimize if !minimized => {
                    ctx.request_repaint_after(Duration::from_millis(60));
                }
                Step::Load => return Err("Minimized before the baseline.".into()),
                Step::Minimize => {
                    self.started = Instant::now();
                    self.step = Step::Arm;
                    self.hidden.evaluate(ARM, callback);
                }
                Step::Arm => {
                    let Some(reply) = self.result.take() else {
                        return Ok(false);
                    };
                    if reply? != "armed" {
                        return Err("Failed to schedule offline badge changes.".into());
                    }
                    eprintln!("Minimized. Waiting for a delayed eframe update.");
                    self.wait(ctx, 1, 4);
                }
                Step::Wait(count, due) => {
                    let now = Instant::now();
                    if now < due {
                        ctx.request_repaint_after(due - now);
                    } else {
                        eprintln!(
                            "update after {:.3}s, minimized={minimized}, occluded={occluded}",
                            self.started.elapsed().as_secs_f64()
                        );
                        self.step = Step::Read(count, now);
                        self.hidden.evaluate_badge(alerts::SNAPSHOT, callback);
                    }
                }
                Step::Baseline | Step::Read(..) => {
                    let Some(reply) = self.result.take() else {
                        return Ok(false);
                    };
                    let snapshot = alerts::parse_snapshot(&reply?)?;
                    let expected = if let Step::Read(count, sent) = self.step {
                        eprintln!(
                            "callback in {:?}, minimized={minimized}, occluded={occluded}",
                            sent.elapsed()
                        );
                        if !occluded {
                            return Err("Window was still visible during the check.".into());
                        }
                        count
                    } else {
                        0
                    };
                    eprintln!("offline notification badge = {:?}", snapshot.notifications);
                    if snapshot.handle != "reader"
                        || snapshot.notifications != Some(Badge::Count(expected))
                    {
                        return Err(format!("Expected the fixture to show {expected} unread."));
                    }
                    if expected == 0 {
                        self.step = Step::Minimize;
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        ctx.request_repaint_after(Duration::from_millis(60));
                    } else if expected == 1 {
                        self.wait(ctx, 2, 25);
                    } else {
                        return Ok(true);
                    }
                }
            }
            Ok(false)
        }

        fn wait(&mut self, ctx: &egui::Context, count: u32, seconds: u64) {
            let delay = Duration::from_secs(seconds);
            self.step = Step::Wait(count, Instant::now() + delay);
            ctx.request_repaint_after(delay);
        }
    }

    impl eframe::App for Probe {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label("Offline background check. This window closes automatically.");
            });
            if self.finished.get().is_none() {
                let status = match self.tick(ctx) {
                    Ok(false) => return,
                    Ok(true) => Ok(()),
                    Err(e) => Err(e),
                };
                let _ = self.finished.set(status);
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    // Keep failure bounded even if the event loop stops delivering all paints.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(55));
        eprintln!("Timed out waiting for background callbacks.");
        std::process::exit(1);
    });
    let finished = Rc::new(OnceCell::new());
    let output = finished.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_active(false)
            .with_inner_size([560., 200.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline background check",
        options,
        Box::new(move |cc| {
            let handle = cc.window_handle()?;
            let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
                return Err("Expected an AppKit window.".into());
            };
            // SAFETY: The creation context holds the view alive on the main thread.
            let window = unsafe { raw.ns_view.cast::<NSView>().as_ref() }
                .window()
                .ok_or("Missing AppKit window.")?;
            let source = webkit::Surface::new(cc)?;
            let hidden = source.companion(cc)?;
            hidden.load_fixture(HOME);
            Ok(Box::new(Probe {
                _source: source,
                hidden,
                window,
                step: Step::Load,
                started: Instant::now(),
                result: Rc::new(Cell::new(None)),
                finished,
            }))
        }),
    )?;
    output
        .get()
        .ok_or("Check closed before completion.")?
        .clone()?;
    eprintln!("Passed both delayed checks without restoring the window.");
    Ok(())
}
