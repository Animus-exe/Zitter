//! Offline link confirmation check. The fixture uses an ephemeral WKWebView
//! and the production navigation delegate. No browser handoff is performed.
//! Run with `cargo run --locked --offline -p zitter --example check_links`.
#[cfg(all(target_os = "macos", debug_assertions))]
#[path = "../src/webkit.rs"]
#[allow(dead_code)]
mod webkit;

#[cfg(not(all(target_os = "macos", debug_assertions)))]
fn main() {
    eprintln!("This smoke check needs a debug build on macOS.");
}

#[cfg(all(target_os = "macos", debug_assertions))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::{self, ViewportCommand};
    use std::{
        cell::OnceCell,
        rc::Rc,
        time::{Duration, Instant},
    };

    const STORY: &str = "https://example.org/story?section=1";
    // Activate the fixture's anchor only. Loading the URL directly would
    // exercise a different navigation type and must never queue a prompt.
    const CLICK: &str = r#"(() => {
        const a = document.getElementById('fixture-story');
        if (location.pathname !== '/home' || !a) return '';
        // Exercise a normal link and a new-window citation on the second click.
        if (a.dataset.clicked) a.target = '_blank';
        a.dataset.clicked = '1';
        a.click();
        return a.href;
    })()"#;

    enum Step {
        Load,
        Dismiss,
        Hide,
    }

    struct Check {
        web: webkit::Surface,
        started: Instant,
        step: Step,
        click: Rc<OnceCell<Result<String, String>>>,
        finished: Rc<OnceCell<Result<(), String>>>,
    }

    impl Check {
        fn activate(&mut self, step: Step) {
            self.step = step;
            self.click = Rc::default();
            let click = self.click.clone();
            self.web.evaluate(CLICK, move |result| {
                let _ = click.set(result);
            });
        }

        fn tick(&mut self, ctx: &egui::Context) -> Result<bool, String> {
            if self.started.elapsed() > Duration::from_secs(10) {
                return Err("Timed out waiting for the fixture or link confirmation.".into());
            }
            if matches!(self.step, Step::Load) {
                if !self.web.loading() && self.web.path().as_deref() == Some("/home") {
                    if self.web.external_link().is_some() {
                        return Err("A link was queued before activation.".into());
                    }
                    self.activate(Step::Dismiss);
                }
                return Ok(false);
            }
            let Some(result) = self.click.get() else {
                return Ok(false);
            };
            if result.as_deref().map_err(Clone::clone)? != STORY {
                return Err("Could not activate the local anchor.".into());
            }
            let Some(url) = self.web.external_link() else {
                return Ok(false);
            };
            if url.as_str() != STORY || self.web.external_link().as_ref() != Some(&url) {
                return Err("The prompt did not retain the exact external URL.".into());
            }
            if self.web.path().as_deref() != Some("/home") {
                return Err("The WebKit view left the fixture.".into());
            }
            let hide = matches!(self.step, Step::Hide);
            if hide {
                self.web.hide();
                // Query after showing again. A getter that merely hides a
                // pending link while the view is invisible must not pass.
                self.web.show(ctx.content_rect(), ctx.zoom_factor());
            } else {
                self.web.dismiss_link();
            }
            if self.web.external_link().is_some() {
                return Err("A dismissed or hidden link confirmation survived.".into());
            }
            if !hide {
                self.activate(Step::Hide);
            }
            Ok(hide)
        }
    }

    impl eframe::App for Check {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            if self.finished.get().is_none() {
                self.web.show(ctx.content_rect(), ctx.zoom_factor());
                match self.tick(ctx) {
                    Ok(false) => return ctx.request_repaint_after(Duration::from_millis(40)),
                    result => {
                        let _ = self.finished.set(result.map(|_| ()));
                    }
                }
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    let finished = Rc::new(OnceCell::new());
    let output = finished.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_active(false)
            .with_inner_size([420., 160.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline link check",
        options,
        Box::new(move |cc| {
            let web = webkit::Surface::new(cc)?;
            web.load_fixture(&format!(
                r#"<meta http-equiv="x-dns-prefetch-control" content="off">
                <a id="fixture-story" href="{STORY}" rel="noreferrer">Offline story</a>"#
            ));
            Ok(Box::new(Check {
                web,
                started: Instant::now(),
                step: Step::Load,
                click: Rc::default(),
                finished: output,
            }))
        }),
    )?;
    finished
        .get()
        .ok_or("Check closed before completion.")?
        .clone()?;
    println!("Offline WebKit link confirmation, dismissal and hide checks passed.");
    Ok(())
}
