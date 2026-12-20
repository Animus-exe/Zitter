//! Run explicitly on macOS 14+ with
//! `cargo run --locked --offline -p zitter --example check_persistence`.
//! Each pass uses a fresh process. The only network traffic is a request to
//! an in-process loopback fixture in a reserved test profile.
#[cfg(all(target_os = "macos", debug_assertions))]
#[path = "../src/webkit.rs"]
#[allow(dead_code)]
mod webkit;

// The production Surface rejects every loopback URL. Use a test-only native
// view on the same reserved profile, without changing its navigation policy.
#[cfg(all(target_os = "macos", debug_assertions))]
mod cookie_fixture {
    use objc2::{AnyThread, MainThreadOnly, rc::Retained};
    use objc2_foundation::{MainThreadMarker, NSRect, NSString, NSURL, NSURLRequest, NSUUID};
    use objc2_web_kit::{WKWebView, WKWebViewConfiguration, WKWebsiteDataStore};
    use std::{
        io::{self, Read, Write},
        net::{Ipv4Addr, TcpListener, TcpStream},
        time::Duration,
    };

    pub struct Probe(Retained<WKWebView>);

    impl Probe {
        pub fn start(
            profile: &str,
            phase: &str,
        ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
            let suffix = profile
                .strip_prefix("decaf000-0000-8000-b000-")
                .ok_or("Invalid test profile.")?;
            let mtm = MainThreadMarker::new().ok_or("WebKit needs the main thread.")?;
            let id = NSUUID::initWithUUIDString(NSUUID::alloc(), &NSString::from_str(profile))
                .ok_or("Invalid test profile.")?;
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
            let addr = listener.local_addr()?;
            let save = phase == "save";
            let expect = phase != "disconnected";
            let route = if save { "set" } else { "check" };
            let url = NSURL::URLWithString(&NSString::from_str(&format!(
                "http://{addr}/{suffix}/{route}"
            )))
            .ok_or("Invalid loopback URL.")?;
            let suffix = suffix.to_owned();
            // The listener owns its random port until this short-lived child
            // exits. No URL, port or redirect target comes from the caller.
            std::thread::spawn(move || {
                for socket in listener.incoming().map_while(Result::ok) {
                    let _ = serve(socket, &suffix, save, expect);
                }
            });
            // SAFETY: Only called on macOS 14+, using a dedicated test UUID.
            unsafe {
                let config = WKWebViewConfiguration::new(mtm);
                config.setWebsiteDataStore(&WKWebsiteDataStore::dataStoreForIdentifier(&id, mtm));
                let view = WKWebView::initWithFrame_configuration(
                    WKWebView::alloc(mtm),
                    NSRect::default(),
                    &config,
                );
                view.loadRequest(&NSURLRequest::requestWithURL(&url))
                    .ok_or("Could not start the loopback check.")?;
                Ok(Self(view))
            }
        }

        pub fn passed(&self) -> Option<bool> {
            // Only the fixture's pass/fail title crosses into the app. Never
            // access WebKit's cookie store or run JS to read cookies.
            unsafe {
                if self.0.isLoading() {
                    return None;
                }
                self.0.title().map(|title| title.to_string() == "pass")
            }
        }
    }

    fn serve(mut socket: TcpStream, suffix: &str, save: bool, expect: bool) -> io::Result<()> {
        socket.set_read_timeout(Some(Duration::from_secs(1)))?;
        socket.set_write_timeout(Some(Duration::from_secs(1)))?;
        let mut buf = [0; 8192];
        let mut n = 0;
        while !buf[..n].ends_with(b"\r\n\r\n") {
            let len = socket.read(&mut buf[n..])?;
            if len == 0 {
                return Ok(());
            }
            n += len;
        }
        let Ok(request) = std::str::from_utf8(&buf[..n]) else {
            return Ok(());
        };
        let host = format!("Host: {}", socket.local_addr()?);
        if !request.lines().any(|line| line.eq_ignore_ascii_case(&host)) {
            return Ok(());
        }
        let path = format!("/{suffix}/");
        let common = "Cache-Control: no-store\r\nConnection: close\r\nContent-Security-Policy: default-src 'none'\r\n";
        let setting = save && request.starts_with(&format!("GET {path}set HTTP/1.1\r\n"));
        if setting && matches_fixture(request, false) {
            return write!(
                socket,
                "HTTP/1.1 303 See Other\r\n{common}Location: {path}check\r\nSet-Cookie: zitter_fixture=demo; Path={path}; Max-Age=600; HttpOnly; SameSite=Lax\r\nContent-Length: 0\r\n\r\n"
            );
        }
        if !setting && !request.starts_with(&format!("GET {path}check HTTP/1.1\r\n")) {
            return Ok(());
        }
        let verdict = if !setting && matches_fixture(request, expect) {
            "pass"
        } else {
            "fail"
        };
        let page = format!("<!doctype html><title>{verdict}</title>");
        write!(
            socket,
            "HTTP/1.1 200 OK\r\n{common}Content-Type: text/html\r\nContent-Length: {}\r\n\r\n{page}",
            page.len()
        )
    }

    // Match only the dummy cookie. A malformed or duplicate value must never
    // pass as either a valid saved session or a successful disconnect.
    fn matches_fixture(request: &str, expect: bool) -> bool {
        let mut values = request
            .lines()
            .filter_map(|line| line.split_once(':'))
            .filter(|(key, _)| key.eq_ignore_ascii_case("Cookie"))
            .flat_map(|(_, value)| value.split(';'))
            .filter_map(|pair| pair.trim().strip_prefix("zitter_fixture="));
        values.next() == expect.then_some("demo") && values.next().is_none()
    }

    #[test]
    fn only_the_expected_dummy_cookie_counts() {
        assert!(matches_fixture(
            "Cookie: other=demo; zitter_fixture=demo",
            true
        ));
        assert!(matches_fixture("cookie: other=demo", false));
        assert!(!matches_fixture("Cookie: other=demo", true));
        assert!(!matches_fixture("Cookie: zitter_fixture=demo", false));
        for expect in [false, true] {
            assert!(!matches_fixture("Cookie: zitter_fixture=bad", expect));
            assert!(!matches_fixture(
                "Cookie: zitter_fixture=demo; zitter_fixture=demo",
                expect
            ));
        }
    }
}

#[cfg(not(all(target_os = "macos", debug_assertions)))]
fn main() {
    eprintln!("This smoke check needs a debug build on macOS 14 or later.");
}

#[cfg(all(target_os = "macos", debug_assertions))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui;
    use std::{
        cell::{Cell, OnceCell},
        process::Command,
        rc::Rc,
        time::{Duration, Instant},
    };
    use webkit::Surface;

    // Never touch the app's single default store on older systems. Only allow
    // a generated suffix within the test's own UUID namespace (version 8).
    if !objc2::available!(macos = 14.0) {
        return Err("The offline profile check requires macOS 14 or later.".into());
    }
    let mut args = std::env::args().skip(1);
    let Some(phase) = args.next() else {
        let nonce = Surface::new_profile();
        for step in [
            "save",
            "restore",
            "cold-remove",
            "cold-retry",
            "disconnected",
        ] {
            let status = Command::new(std::env::current_exe()?)
                .args([step, &nonce[24..]])
                .status()?;
            if !status.success() {
                return Err(format!("Offline WebKit check failed during {step}.").into());
            }
        }
        println!(
            "Offline WebKit store sharing, HttpOnly cookie and localStorage persistence, cold-start removal and repeated removal passed."
        );
        return Ok(());
    };
    let suffix = args.next().ok_or("Missing fixture ID.")?;
    if !matches!(
        phase.as_str(),
        "save" | "restore" | "cold-remove" | "cold-retry" | "disconnected"
    ) || suffix.len() != 12
        || !suffix.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Invalid offline fixture arguments.".into());
    }
    let profile = format!("decaf000-0000-8000-b000-{suffix}");
    const HTML: &str = "<main id='local-fixture'>Zitter offline storage check</main>";
    const SAVE: &str = r#"
        document.getElementById('local-fixture') &&
        (localStorage.setItem('zitter-offline-check', 'demo'), 'saved')
    "#;
    const CHECK: &str = r#"
        document.getElementById('local-fixture') &&
        (localStorage.getItem('zitter-offline-check') === null ? 'empty' :
         localStorage.getItem('zitter-offline-check') === 'demo' ? 'present' : 'unexpected')
    "#;
    type ResultCell = Rc<OnceCell<Result<(), String>>>;
    struct Probe {
        web: Option<Surface>,
        peer: Option<Surface>,
        cookie: Option<cookie_fixture::Probe>,
        profile: String,
        phase: String,
        started: Instant,
        requested: bool,
        reply: Rc<Cell<Option<Result<String, String>>>>,
        flush_until: Option<Instant>,
        done: ResultCell,
    }
    impl eframe::App for Probe {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            if self.started.elapsed() > Duration::from_secs(15) {
                let _ = self
                    .done
                    .set(Err("WebKit did not complete the offline check.".into()));
            }
            if self.done.get().is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            if let Some(until) = self.flush_until {
                if let Some(delay) = until.checked_duration_since(Instant::now()) {
                    ctx.request_repaint_after(delay);
                    return;
                }
                let _ = self.done.set(Ok(()));
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            ctx.request_repaint_after(Duration::from_millis(40));
            let Some(web) = &self.web else { return };
            web.show(ctx.content_rect(), ctx.zoom_factor());
            if let Some(cookie) = &self.cookie {
                let Some(passed) = cookie.passed() else {
                    return;
                };
                self.cookie = None;
                if !passed {
                    self.reply.set(Some(Err(
                        "The loopback HttpOnly cookie check failed.".into()
                    )));
                }
            }
            if let Some(reply) = self.reply.take() {
                if reply.as_deref() == Ok("saved") && self.peer.is_some() {
                    // The cache release must preserve the marker in the peer
                    // as well as the cookie and storage on cold launch.
                    web.release_memory_cache();
                    // Read the dummy marker from the other, still-hidden view.
                    self.web = self.peer.take();
                    self.requested = false;
                    return;
                }
                let expected = if self.phase == "disconnected" {
                    "empty"
                } else {
                    "present"
                };
                let result = reply.and_then(|actual| {
                    if actual == expected {
                        Ok(())
                    } else {
                        Err(format!("Expected {expected} fixture state."))
                    }
                });
                if self.phase == "save" && result.is_ok() {
                    // Cookie writes lag behind localStorage. A 1.5 s exit
                    // lost a new cookie on macOS even after closing all views.
                    self.flush_until = Some(Instant::now() + Duration::from_secs(6));
                } else if self.phase == "restore" && result.is_ok() {
                    // Leave the data intact for the next process to remove
                    // before any page or cookie fixture has been opened.
                    let _ = self.done.set(Ok(()));
                } else {
                    self.web = None;
                    self.peer = None;
                    let done = self.done.clone();
                    let profile = self.profile.clone();
                    Surface::forget(&self.profile, move |removed| {
                        if let Err(error) = result.and(removed) {
                            let _ = done.set(Err(error));
                            return;
                        }
                        // The app can quit after WebKit's deletion but before
                        // clearing the local pending-disconnect record.
                        Surface::forget(&profile, move |retry| {
                            let _ = done.set(retry);
                        });
                    });
                }
            } else if !self.requested && !web.loading() && web.path().as_deref() == Some("/home") {
                self.requested = true;
                let reply = self.reply.clone();
                let script = if self.phase == "save" && self.peer.is_some() {
                    SAVE
                } else {
                    CHECK
                };
                web.evaluate(script, move |value| reply.set(Some(value)));
            }
        }
    }

    let done = ResultCell::default();
    let result = done.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_active(false)
            .with_inner_size([380., 140.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline persistence check",
        options,
        Box::new(move |cc| {
            if matches!(phase.as_str(), "cold-remove" | "cold-retry") {
                let completion = done.clone();
                Surface::forget(&profile, move |result| {
                    let _ = completion.set(result);
                });
                return Ok(Box::new(Probe {
                    web: None,
                    peer: None,
                    cookie: None,
                    profile,
                    phase,
                    started: Instant::now(),
                    requested: false,
                    reply: Rc::default(),
                    flush_until: None,
                    done,
                }));
            }
            let web = Surface::persistent(cc, &profile)?;
            web.load_fixture(HTML);
            // Restore with a second live view just as Home can have a hidden
            // notification view when the user disconnects.
            let peer = if phase == "save" || phase == "restore" {
                let peer = web.companion(cc)?;
                peer.load_fixture(HTML);
                Some(peer)
            } else {
                None
            };
            Ok(Box::new(Probe {
                web: Some(web),
                peer,
                cookie: Some(cookie_fixture::Probe::start(&profile, &phase)?),
                profile,
                phase,
                started: Instant::now(),
                requested: false,
                reply: Rc::default(),
                flush_until: None,
                done,
            }))
        }),
    )?;
    result
        .get()
        .ok_or("The offline check closed early.")?
        .clone()?;
    Ok(())
}
