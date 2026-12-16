//! Offline only. Exercise the per-click reaction guard against an ephemeral
//! WKWebView containing a local, synthetic Home page and fake buttons.
//! Run with `cargo run --locked --offline -p zitter --example check_reaction`.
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
    use zitter_api::manual::like_script;

    const POST: &str = "2006696907371447506";
    const FIXTURE: &str = r#"
      <meta http-equiv="x-dns-prefetch-control" content="off">
      <header role="banner">
        <nav aria-label="Primary">
          <a href="/home">Home</a>
          <a href="/notifications">Notifications</a>
          <a id="profile" href="/reader" aria-label="Profile">Profile</a>
        </nav>
        <div role="button" aria-label="Account menu" aria-haspopup="menu" id="switcher">
          <div>Offline Reader</div><div>@reader</div>
        </div>
      </header>
      <main id="offline-reaction-fixture">
        <div role="article" id="wrapper">
          <a href="/writer/status/2006696907371447506" tabindex="-1"></a>
          <div lang="en"><article role="link">
            <a href="/writer" role="link"><span lang="en">Writer</span></a>
            <a href="/writer/status/2006696907371447506?s=20" role="link"><span>2h</span></a>
            <div dir="auto" lang="en">
              Mock post with a <a href="/writer/status/2006696907371447507">body link</a>
              <span role="group"><button aria-label="Like">Text control</button></span>
            </div>
            <blockquote>
              <article>
                <a href="/quoted">Quoted</a>
                <a href="/quoted/status/2006697662346167509"><span>1h</span></a>
                <div lang="en">Nested post</div>
                <div role="group"><button aria-label="Like" aria-pressed="false">Like</button></div>
              </article>
            </blockquote>
            <div role="group">
              <button aria-label="4 Replies. Reply">4</button>
              <button id="target" aria-label="12 Likes. Like" aria-pressed="false">12</button>
            </div>
          </article></div>
        </div>
      </main>
    "#;

    fn checks() -> Result<String, String> {
        // Evaluate in the same isolated world as production. A single local
        // listener observes every click, including mistaken duplicate/quote
        // dispatches. Only the synthetic target changes its pressed state.
        let script = r#"
        (() => {
          const fixture = document.getElementById('offline-reaction-fixture');
          if (!fixture || location.pathname !== '/home') return 'wrong fixture';
          const target = fixture.querySelector('#target');
          const wrapper = fixture.querySelector('#wrapper');
          let calls = 0, stray = 0;
          document.addEventListener('click', e => {
            e.preventDefault();
            e.stopImmediatePropagation();
            if (e.target !== target) { stray++; return; }
            calls++;
            const on = target.getAttribute('aria-pressed') !== 'true';
            target.setAttribute('aria-pressed', String(on));
            target.setAttribute('aria-label', on ? '13 Likes. Unlike' : '12 Likes. Like');
            target.textContent = on ? '13' : '12';
          }, true);

          const inspect = () => (__INSPECT__);
          const like = () => (__LIKE__);
          const unlike = () => (__UNLIKE__);
          const blocked = result => ['missing', 'ambiguous', 'account'].includes(result);
          if (inspect() !== 'ready' || calls || stray) return 'initial inspection';
          if (unlike() !== 'matched' || calls || stray) return 'initial Unlike';
          if ((__OTHER_ACCOUNT__) !== 'account' || calls || stray) return 'wrong account';
          if (!blocked(__OTHER_AUTHOR__) || calls || stray) return 'wrong author';
          if (!blocked(__BODY_LINK__) || calls || stray) return 'link in post text';
          if (!blocked(__QUOTE__) || calls || stray) return 'nested quote';

          const twin = wrapper.cloneNode(true);
          fixture.append(twin);
          if (like() !== 'ambiguous' || calls || stray) return 'duplicate post';
          twin.hidden = true;
          if (inspect() !== 'ready' || calls || stray) return 'hidden duplicate';
          twin.remove();
          const second = target.cloneNode(true);
          target.after(second);
          if (like() !== 'ambiguous' || calls || stray) return 'duplicate button';
          second.remove();
          target.disabled = true;
          if (!blocked(like()) || calls || stray) return 'disabled control';
          target.disabled = false;
          target.hidden = true;
          if (!blocked(like()) || calls || stray) return 'hidden control';
          target.hidden = false;
          target.setAttribute('aria-label', '12 Replies. Reply');
          if (!blocked(like()) || calls || stray) return 'stale control';
          target.setAttribute('aria-label', '12 Likes. Like');
          target.setAttribute('aria-pressed', 'true');
          if (like() !== 'matched' || inspect() !== 'matched' || calls || stray) return 'stable toggle label';
          for (const value of ['13 Likes. Liked', '13 Likes. Unlike', 'Remove like', 'Undo like']) {
            target.setAttribute('aria-label', value);
            if (like() !== 'matched' || inspect() !== 'matched' || calls || stray) return 'liked label variants';
          }
          target.setAttribute('aria-pressed', 'false');
          if (like() !== 'ambiguous' || calls || stray) return 'conflicting state';
          target.setAttribute('aria-label', '12 Likes. Like');
          target.setAttribute('aria-pressed', 'false');
          target.setAttribute('aria-disabled', 'true');
          if (!blocked(like()) || calls || stray) return 'ARIA disabled';
          target.removeAttribute('aria-disabled');

          const user = document.getElementById('switcher');
          user.insertAdjacentHTML('afterbegin', '<div data-testid="UserId">42</div>');
          if ((__OTHER_ID__) !== 'account' || calls || stray) return 'wrong account ID';
          if ((__MATCH_ID__) !== 'ready' || calls || stray) return 'matching account ID';
          user.firstElementChild.remove();
          if (inspect() !== 'ready' || calls || stray) return 'read-only inspection';
          if (like() !== 'pressed' || calls !== 1 || stray) return 'single Like';
          if (inspect() !== 'matched' || like() !== 'matched' || calls !== 1 || stray)
            return 'repeated Like';
          if (unlike() !== 'pressed' || calls !== 2 || stray) return 'single Unlike';
          if (unlike() !== 'matched' || inspect() !== 'ready' || calls !== 2 || stray)
            return 'repeated Unlike';
          return 'ok';
        })()
        "#;
        let cases = [
            ("__INSPECT__", "reader", "", POST, "writer", true, false),
            ("__LIKE__", "reader", "", POST, "writer", true, true),
            ("__UNLIKE__", "reader", "", POST, "writer", false, true),
            ("__OTHER_ACCOUNT__", "other", "", POST, "writer", true, true),
            ("__OTHER_AUTHOR__", "reader", "", POST, "other", true, true),
            (
                "__BODY_LINK__",
                "reader",
                "",
                "2006696907371447507",
                "writer",
                true,
                true,
            ),
            (
                "__QUOTE__",
                "reader",
                "",
                "2006697662346167509",
                "quoted",
                true,
                true,
            ),
            ("__OTHER_ID__", "reader", "43", POST, "writer", true, true),
            ("__MATCH_ID__", "reader", "42", POST, "writer", true, false),
        ];
        let mut script = script.to_owned();
        for (tag, handle, id, post, author, liked, press) in cases {
            let expression = like_script(handle, id, post, author, liked, press)?;
            script = script.replace(tag, expression.trim().trim_end_matches(';'));
        }
        Ok(script)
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
        "Zitter offline reaction check",
        options,
        Box::new(move |cc| {
            let web = webkit::Surface::new(cc)?;
            web.stage();
            web.load_fixture(FIXTURE);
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
        return Err(format!("Offline reaction guard failed at {status}.").into());
    }
    println!(
        "Offline reaction checks passed for account, target, quote, duplicate and single-press handling."
    );
    Ok(())
}
