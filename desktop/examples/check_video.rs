//! Offline video source and explicit play-control checks. No media URLs
//! are loaded. The synthetic player uses isolated-world property getters.
//! Run with `cargo run --locked --offline -p zitter --example check_video`.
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
    use zitter_api::playback::{source_script, start_script};

    const POST: &str = "2006696907371447506";
    const FIXTURE: &str = r#"
      <meta http-equiv="x-dns-prefetch-control" content="off">
      <header role="banner">
        <nav>
          <a href="/home">Home</a>
          <a href="/notifications">Notifications</a>
          <a href="/reader" aria-label="Profile">Profile</a>
        </nav>
        <div role="button" aria-label="Account menu">
          <div data-testid="UserId">42</div><div>@reader</div>
        </div>
      </header>
      <main id="offline-video">
        <div role="article" id="wrapper">
          <a href="/writer/status/2006696907371447506" tabindex="-1"></a>
          <article role="link" id="post">
            <a href="/writer"><span lang="en">Writer</span></a>
            <a href="/writer/status/2006696907371447506"><time datetime="2026-01-01T00:00:00Z">1h</time></a>
            <div lang="en">A local fixture <a href="/writer/status/111">Another link</a></div>
            <blockquote><article>
              <a href="/quoted">Quoted</a>
              <a href="/quoted/status/222"><time datetime="2026-01-01T00:00:00Z">1h</time></a>
              <video preload="none" width="160" height="90"></video>
              <button aria-label="Play video">Play</button>
            </article></blockquote>
            <div id="player">
              <video id="target" preload="none" width="160" height="90"></video>
              <button aria-label="Play video">Play</button>
            </div>
          </article>
        </div>
      </main>
    "#;

    fn checks() -> Result<String, String> {
        let script = r#"
        (() => {
          const fixture = document.getElementById('offline-video');
          if (!fixture || location.pathname !== '/home') return 'fixture';
          const wrapper = fixture.querySelector('#wrapper');
          const post = fixture.querySelector('#post');
          const player = fixture.querySelector('#player');
          const target = fixture.querySelector('#target');
          const play = player.querySelector('button');
          const symbol = Symbol.for('dev.zitter.selectedVideo');
          const direct = 'https://video.twimg.com/ext_tw_video/7/vid/avc1/320x180/fixture.mp4?tag=12';
          const playlist = 'https://video.twimg.com/amplify_video/7/pl/test.m3u8?tag=12&container=fmp4';
          const blob = 'blob:https://x.com/00112233-4455-6677-8899-aabbccddeeff';
          let active = direct, fallback = '', clicks = 0, unexpected = 0;
          Object.defineProperties(target, {
            currentSrc:{get:() => active},
            src:{get:() => fallback}
          });
          document.addEventListener('click', event => {
            event.preventDefault();
            event.stopImmediatePropagation();
            if (event.target === play) clicks++;
            else unexpected++;
          },true);

          const inspect = () => (__INSPECT__);
          const start = () => (__START__);
          const wrong = () => (__OTHER__);
          const at = path => history.replaceState(null, '', path);
          for (const path of ['/home','/writer','/i/bookmarks','/writer/status/2006696907371447506']) {
            at(path);
            if (inspect() !== direct || start() !== direct || globalThis[symbol] || clicks) return 'direct';
          }
          const stamp = post.querySelector('time').parentElement;
          const time = stamp.firstElementChild;
          time.remove();
          stamp.style.display = 'contents';
          stamp.setAttribute('aria-label','1h');
          if (inspect() !== direct) return 'empty permalink';
          stamp.append(time);
          stamp.style.display = '';
          at('/messages');
          if (inspect() !== 'missing') return 'unsupported path';
          at('/home');
          active = ''; fallback = playlist;
          if (inspect() !== playlist) return 'HLS fallback';
          fallback = '';
          if (inspect() !== 'pending') return 'not ready';
          for (const src of ['https://other.invalid/test.mp4','data:video/mp4;base64,AA',
                             'https://video.twimg.com/../test.mp4',direct+'#bad',
                             'https://video.twimg.com/file.mp4.exe','blob:https://other.invalid/test']) {
            active = src;
            if (inspect() !== 'missing' || globalThis[symbol]) return 'unsupported URL';
          }
          active = blob;
          if (inspect() !== 'blob') return 'blob';
          const selection = globalThis[symbol];
          if (selection?.video?.deref() !== target || selection?.row?.deref() !== post ||
              selection.id !== '2006696907371447506' || !selection.sourceHash ||
              Object.values(selection).includes(blob)) return 'weak refs';
          if (wrong() !== 'account' || globalThis[symbol]) return 'account reset';
          if ((__WRONG_ID__) !== 'account') return 'numeric account';
          if ((__AUTHOR__) !== 'missing') return 'author';
          if ((__BODY__) !== 'missing') return 'body link';
          if ((__QUOTE__) !== 'missing') return 'quoted post';
          active = direct;
          const duplicate = wrapper.cloneNode(true);
          fixture.append(duplicate);
          if (inspect() !== 'ambiguous') return 'duplicate posts';
          duplicate.remove();
          const twin = target.cloneNode(true);
          player.append(twin);
          if (inspect() !== 'ambiguous') return 'duplicate players';
          twin.hidden = true;
          if (inspect() !== direct) return 'hidden player';
          twin.remove();
          player.remove();
          if (inspect() !== 'missing' || start() !== 'missing' || unexpected) return 'quote only';
          at('/writer/status/2006696907371447506');
          if (inspect() !== 'pending') return 'lazy status';
          post.append(player);
          target.remove();
          at('/home');
          if (start() !== 'pending' || clicks) return 'no activation on Home';
          at('/writer/status/2006696907371447506');
          const twinButton = play.cloneNode(true);
          player.append(twinButton);
          if (start() !== 'ambiguous' || clicks) return 'ambiguous control';
          twinButton.remove();
          if (inspect() !== 'pending' || clicks || unexpected) return 'read only';
          play.setAttribute('aria-label','Play');
          player.dataset.testid = 'videoPlayerContainer';
          if (inspect() !== 'pending' || clicks) return 'test ID player';
          delete player.dataset.testid;
          player.setAttribute('aria-label','Video player');
          if (start() !== 'pressed' || clicks !== 1 || unexpected) return 'explicit press';
          if (inspect() !== 'pending' || clicks !== 1) return 'read-only followup';
          play.disabled = true;
          if (start() === 'pressed' || clicks !== 1 || unexpected) return 'disabled control';
          at('/home');
          return 'ok';
        })()
        "#;
        let expressions = [
            (
                "__INSPECT__",
                source_script("reader", "42", POST, "writer")?,
            ),
            ("__START__", start_script("reader", "42", POST, "writer")?),
            ("__OTHER__", source_script("other", "42", POST, "writer")?),
            (
                "__WRONG_ID__",
                source_script("reader", "43", POST, "writer")?,
            ),
            ("__AUTHOR__", source_script("reader", "42", POST, "other")?),
            ("__BODY__", source_script("reader", "42", "111", "writer")?),
            ("__QUOTE__", source_script("reader", "42", "222", "quoted")?),
        ];
        Ok(expressions
            .into_iter()
            .fold(script.to_owned(), |s, (tag, expr)| s.replace(tag, &expr)))
    }

    struct Check {
        web: webkit::Surface,
        checks: Option<String>,
        started: Instant,
        result: Rc<OnceCell<Result<String, String>>>,
    }
    impl eframe::App for Check {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            if self.result.get().is_some() || self.started.elapsed() > Duration::from_secs(10) {
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            if !self.web.loading()
                && self.web.path().as_deref() == Some("/home")
                && let Some(checks) = self.checks.take()
            {
                let result = self.result.clone();
                self.web.evaluate(&checks, move |data| {
                    let _ = result.set(data);
                });
            }
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }

    let checks = checks()?;
    let result = Rc::new(OnceCell::new());
    let output = result.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_active(false)
            .with_inner_size([420., 160.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline video check",
        options,
        Box::new(move |cc| {
            let web = webkit::Surface::new(cc)?;
            web.stage();
            web.load_home_fixture(FIXTURE);
            Ok(Box::new(Check {
                web,
                checks: Some(checks),
                started: Instant::now(),
                result: output,
            }))
        }),
    )?;
    let status = result
        .get()
        .ok_or("Fixture closed or timed out.")?
        .clone()?;
    if status != "ok" {
        return Err(format!("Offline video guard failed at {status}.").into());
    }
    println!("Offline video checks passed for direct, blob, identity and explicit play handling.");
    Ok(())
}
