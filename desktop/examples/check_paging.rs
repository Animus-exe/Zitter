//! Run `cargo run --locked --offline -p zitter --example check_paging`.
//! Check native page-down before and after parking a WebKit reader. The page
//! is local and contains no scripts or external resources.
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

    const FIXTURE: &str = r#"
        <style>body { margin: 0; } article { height: 100vh; }</style>
        <article data-page="0">First</article>
        <article data-page="1">Second</article>
        <article data-page="2">Third</article>
        <article data-page="3">Fourth</article>
        <article data-page="4">Fifth</article>
        <article data-page="5">Sixth</article>
    "#;
    // Only AppKit moves the viewport. Measure the offset and the article
    // now under the center independently to catch a no-op scroll command.
    const READ: &str = r#"JSON.stringify({
      width: innerWidth, height: innerHeight, y: window.scrollY,
      total: document.scrollingElement.scrollHeight,
      page: Number(document.elementFromPoint(innerWidth / 2, innerHeight / 2)?.dataset.page)
    })"#;
    #[derive(Debug, serde::Deserialize)]
    struct Sample {
        width: f64,
        height: f64,
        y: f64,
        total: f64,
        page: usize,
    }
    enum Expect {
        Start,
        Expanded(webkit::HomeBatchFrame),
        Smaller(webkit::HomeBatchFrame),
        Recovered(webkit::HomeBatchFrame),
        Restored,
        Advance(Sample, Instant),
        Resume(Sample),
    }
    struct Check {
        web: webkit::Surface,
        started: Instant,
        expected: Expect,
        next: Instant,
        pending: Option<Rc<OnceCell<Result<String, String>>>>,
        finished: Rc<OnceCell<Result<(), String>>>,
    }
    impl Check {
        fn tick(&mut self) -> Result<bool, String> {
            let now = Instant::now();
            if now.duration_since(self.started) > Duration::from_secs(12) {
                return Err("Timed out waiting for offline WebKit paging.".into());
            }
            if self.web.loading() || self.web.path().as_deref() != Some("/home") {
                if !matches!(self.expected, Expect::Start) {
                    return Err("Paging unexpectedly navigated away from the fixture.".into());
                }
                return Ok(false);
            }
            if now < self.next {
                return Ok(false);
            }
            let Some(pending) = &self.pending else {
                let result = Rc::new(OnceCell::new());
                self.pending = Some(result.clone());
                self.web.evaluate(READ, move |raw| {
                    let _ = result.set(raw);
                });
                return Ok(false);
            };
            let Some(result) = pending.get() else {
                return Ok(false);
            };
            let sample: Sample = serde_json::from_str(result.as_deref().map_err(Clone::clone)?)
                .map_err(|_| "The fixture has no visible article at the viewport center.")?;
            self.pending = None;
            if matches!(
                self.expected,
                Expect::Expanded(_) | Expect::Smaller(_) | Expect::Recovered(_)
            ) {
                let height = if matches!(self.expected, Expect::Smaller(_)) {
                    3000.
                } else {
                    4500.
                };
                if sample.width != 1220. || sample.height != height || sample.y != 0. {
                    return Err(format!("Unexpected Home viewport: {sample:?}"));
                }
                match std::mem::replace(&mut self.expected, Expect::Restored) {
                    Expect::Expanded(frame) => {
                        drop(frame);
                        self.expected = Expect::Smaller(
                            self.web.expand_home_page().ok_or("Home did not resize")?,
                        );
                    }
                    Expect::Smaller(mut frame) => {
                        if !frame.widen_sample() || frame.widen_sample() {
                            return Err("Home must recover the viewport exactly once".into());
                        }
                        self.expected = Expect::Recovered(frame);
                    }
                    Expect::Recovered(mut frame) => {
                        if !frame.restore_sample() || frame.restore_sample() || frame.widen_sample()
                        {
                            return Err("Home must return to normal size only once".into());
                        }
                    }
                    _ => unreachable!(),
                }
                self.next = now + Duration::from_millis(250);
                return Ok(false);
            }
            if sample.width != 1220. || sample.height != 1500. || sample.total < 5. * sample.height
            {
                return Err(format!("Expected a tall staged viewport, got {sample:?}."));
            }
            if let Expect::Advance(previous, requested) = &self.expected {
                let delta = sample.y - previous.y;
                if delta < previous.height * 0.5 || sample.page == previous.page {
                    if requested.elapsed() < Duration::from_secs(3) {
                        self.next = now + Duration::from_millis(150);
                        return Ok(false);
                    }
                    return Err(format!(
                        "Page down did not advance. Before {previous:?}, after {sample:?}."
                    ));
                }
                if sample.page != previous.page + 1 || delta > previous.height * 1.25 {
                    return Err(format!(
                        "Page down skipped content. Before {previous:?}, after {sample:?}."
                    ));
                }
            } else if let Expect::Resume(previous) = &self.expected {
                if !self.web.window_visible() {
                    return Err("The read did not wake the parked Home reader.".into());
                }
                if sample.page != previous.page || (sample.y - previous.y).abs() > 1. {
                    return Err(format!(
                        "Parking changed the scroll position. Before {previous:?}, after {sample:?}."
                    ));
                }
            } else if sample.page != 0 || sample.y != 0. {
                return Err(format!("Fixture did not start at the top. Got {sample:?}."));
            }
            if matches!(self.expected, Expect::Start) {
                self.expected =
                    Expect::Expanded(self.web.expand_home_batch().ok_or("Home did not expand")?);
                self.next = now + Duration::from_millis(250);
                return Ok(false);
            }
            println!(
                "Fixture page {} at y={} of {}",
                sample.page, sample.y, sample.total
            );
            if sample.page == 2 {
                return Ok(true);
            }
            // Leave the reader hidden across AppKit turns at a nonzero offset.
            if sample.page == 1 && matches!(self.expected, Expect::Advance(..)) {
                self.web.park_idle_home();
                if self.web.window_visible() {
                    return Err("The parked reader is still visible.".into());
                }
                self.expected = Expect::Resume(sample);
                self.next = now + Duration::from_millis(250);
                return Ok(false);
            }
            self.web.stage();
            if !self.web.page_down() {
                return Err("The fixture rejected native page down.".into());
            }
            self.expected = Expect::Advance(sample, now);
            self.next = now + Duration::from_millis(500);
            Ok(false)
        }
    }
    impl eframe::App for Check {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            if self.finished.get().is_none() {
                match self.tick() {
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
            // The wake assertion needs an unoccluded window, even when the
            // terminal running the check occupies the whole display.
            .with_always_on_top()
            .with_inner_size([420., 160.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline paging check",
        options,
        Box::new(move |cc| {
            let web = webkit::Surface::new(cc)?;
            web.stage();
            web.load_home_fixture(FIXTURE);
            let started = Instant::now();
            Ok(Box::new(Check {
                web,
                started,
                expected: Expect::Start,
                next: started + Duration::from_millis(250),
                pending: None,
                finished: output,
            }))
        }),
    )?;
    finished
        .get()
        .ok_or("Check closed before completion.")?
        .clone()?;
    println!("Offline staged WebKit paging passed.");
    Ok(())
}
