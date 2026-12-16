//! Run the real thread reader and one-step scroll in an ephemeral WebKit
//! world. The fixture uses synthetic data and never requests a live page.
#[cfg(all(target_os = "macos", debug_assertions))]
#[path = "../src/webkit.rs"]
#[allow(dead_code)]
mod webkit;

#[cfg(not(all(target_os = "macos", debug_assertions)))]
fn main() {
    eprintln!("Run this offline check with a debug build on macOS.");
}

#[cfg(all(target_os = "macos", debug_assertions))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::{self, ViewportCommand};
    use std::{
        cell::OnceCell,
        rc::Rc,
        time::{Duration, Instant},
    };
    use zitter_api::{
        account::{SNAPSHOT, parse_snapshot},
        thread_paging,
    };

    const PATH: &str = "/writer/status/100";
    const FIXTURE: &str = r#"
      <meta http-equiv="x-dns-prefetch-control" content="off">
      <style>
        body { margin:0 }
        header, aside { position:fixed; top:0; width:180px }
        aside { right:0; height:40vh; overflow-y:auto }
        main { margin:0 190px }
        [role="dialog"] { position:fixed; inset:40px 200px auto; background:white }
        article { height:var(--row) }
        h2 { height:48px; margin:0 }
      </style>
      <header>
        <nav><a href="/home">Home</a><a href="/notifications">Activity</a>
          <a href="/reader" aria-label="Profile">Profile</a></nav>
        <div role="button" aria-label="Account menu">
          <div>Reader</div><div data-testid="UserId">7</div><div>@reader</div>
        </div>
      </header>
      <main></main>
      <aside><div style="height:300vh">Other list</div></aside>
    "#;
    const CHECKS: &str = r#"
    (() => {
      const read = () => (__SNAPSHOT__), advance = () => (__ADVANCE__);
      const route = path => history.replaceState(null,'',path);
      const assert = (ok,what) => {if (!ok) throw what;};
      const path = '/writer/status/100';
      const id = document.querySelector('[data-testid="UserId"]');
      const main = document.querySelector('main'), side = document.querySelector('aside');
      const row = n => {
        const who = n === 100 ? 'writer' : 'user' + n;
        // X can wrap an article in a list of accessibility IDs much
        // longer than a single label. Preserve the entire list on scroll.
        const refs = Array.from({length:18},(_,i)=>'post-label-' + n + '-' + i).join(' ');
        return '<div aria-labelledby="' + refs + '"><article><a href="/' + who + '">' + who + '</a>' +
          '<a href="/' + who + '/status/' + n + '"><time datetime="2026-01-01T12:00:00Z">Now</time></a>' +
          '<div lang="en">Post ' + n + '</div></article></div>';
      };
      const cards = Array.from({length:13},(_,i)=>row(100+i)).join('');
      const list = () => '<section aria-label="Timeline: Conversation">' + cards + '</section>';
      const samples = [];
      let clicks = 0;
      document.addEventListener('click', e => {e.preventDefault();clicks++}, true);
      try {
        assert(advance() === 'null','unrelated Home route');
        route(path);
        assert(advance() === 'null','missing snapshot');
        side.scrollTop = 120;
        for (const mode of ['page','nested','dialog','dialog list']) {
          const dialog = mode.startsWith('dialog'), page = mode === 'page';
          const height = page ? innerHeight : 720;
          main.style.minHeight = page ? '0' : '350vh';
          main.innerHTML = dialog ? row(500) : list();
          if (dialog) {
            main.insertAdjacentHTML('afterend','<div role="dialog">' + (mode === 'dialog' ? cards : list()) + '</div>');
          }
          const column = dialog ? main.nextElementSibling : main;
          const area = mode === 'dialog' ? column : column.firstElementChild;
          area.style.setProperty('--row',height/4+'px');
          const host = page ? document.scrollingElement : area;
          // At 50% zoom WebKit can round a 1125 CSS pixel scroll down to
          // 1124. A sliver of the preceding row is still in the viewport.
          const record = where => {
            const first = 100 + Math.floor(host.scrollTop / (height/4));
            const raw = read();
            assert(raw && raw.startsWith('{'),where);
            samples.push([first,raw]);
          };
          if (!page) {
            area.style.height = height+'px';
            area.style.overflowY = 'auto';
          }
          assert(!host.scrollTop && !window.scrollY,mode+' initial offset');
          record(mode+' first page');
          for (let i=1;i<=3;i++) {
            const before = host.scrollTop;
            assert(advance() === 'moved',mode+' advance');
            const y = host.scrollTop;
            assert(Math.abs(y-before - height*0.75) <= (page ? 1 : 0) &&
              (page || !window.scrollY) && side.scrollTop===120,mode+' scroll scope');
            assert(advance() === 'null' && host.scrollTop===y,mode+' repeated gesture');
            record(mode+' continuation');
          }
          // Three rounded steps can leave at most three CSS pixels.
          const end = host.scrollTop;
          let edge = advance();
          if (page && edge === 'moved') {
            assert(host.scrollTop > end && host.scrollTop-end <= 3 &&
              side.scrollTop===120 && read()?.startsWith('{'),'rounded page edge');
            edge = advance();
          }
          assert(edge === 'edge' && (page || !window.scrollY),mode+' provisional edge');
          // More replies can appear at a previously stationary edge. The
          // recommendation below them is visible but must never be imported.
          area.insertAdjacentHTML('beforeend',row(113)+row(114)+'<h2>Discover more</h2>'+row(999));
          record(mode+' before boundary');
          assert(advance() === 'moved',mode+' late replies');
          const heading = area.querySelector('h2');
          heading.insertAdjacentHTML('beforebegin','<div role="progressbar">More replies</div>');
          record(mode+' pending boundary');
          heading.previousElementSibling.remove();
          record(mode+' explicit boundary');
          const bottom = host.scrollTop;
          assert(advance() === 'null' && host.scrollTop===bottom && (page || !window.scrollY),mode+' stop at boundary');
          host.scrollTop = 0;
          if (dialog) column.remove();
          main.replaceChildren();
        }
        main.style.minHeight = '350vh';
        main.innerHTML = list();
        const area = main.firstElementChild;
        area.style.cssText='height:720px;overflow-y:auto;--row:180px';
        const prepare = () => assert(read()?.startsWith('{'),'guard snapshot');
        const failed = [];
        const stopped = (name, expected='null') => {
          if (advance()!==expected || window.scrollY || area.scrollTop || side.scrollTop!==120) {
            failed.push(name);
            document.scrollingElement.scrollTop=area.scrollTop=0;
          }
        };
        prepare(); id.textContent='8'; stopped('owner switch','mismatch'); id.textContent='7';
        prepare(); id.after(id.cloneNode(true)); stopped('ambiguous owner'); id.nextElementSibling.remove();
        prepare(); route('/writer/status/101'); stopped('stale route'); route(path);
        prepare();
        const extra = main.cloneNode(true);
        extra.style.cssText='position:fixed;inset:30px';
        main.after(extra); stopped('ambiguous column'); extra.remove();
        prepare(); main.insertAdjacentHTML('afterend','<div role="dialog">Different dialog</div>');
        stopped('different dialog'); main.nextElementSibling.remove();
        prepare(); const copy = main.cloneNode(true); main.replaceWith(copy);
        stopped('replaced column'); assert(!copy.firstElementChild.scrollTop,'replacement moved'); copy.replaceWith(main);
        prepare(); area.innerHTML = cards; stopped('replaced reply rows');
        const wrapper = area.firstElementChild;
        const refs = wrapper.getAttribute('aria-labelledby');
        prepare(); wrapper.setAttribute('aria-labelledby', refs + ' extra');
        stopped('changed long label reference list');
        wrapper.setAttribute('aria-labelledby','x'.repeat(1025));
        prepare(); stopped('oversized reference list');
        wrapper.setAttribute('aria-labelledby',refs);
        prepare(); area.hidden=true; stopped('hidden reply rows'); area.hidden=false;
        prepare(); area.setAttribute('aria-label','Timeline: For you'); stopped('repurposed list');
        area.removeAttribute('aria-label');
        area.insertAdjacentHTML('beforebegin','<h2 id="list-title">Timeline: Conversation</h2>');
        area.setAttribute('aria-labelledby','list-title');
        const title = area.previousElementSibling;
        prepare(); title.textContent='Timeline: For you'; stopped('relabelled heading');
        area.removeAttribute('aria-labelledby'); title.remove();
        area.setAttribute('aria-label','Timeline: Conversation');
        prepare(); area.dataset.conversationId='501'; stopped('changed conversation');
        delete area.dataset.conversationId;
        prepare(); area.setAttribute('role','complementary'); stopped('changed wrapper role');
        area.removeAttribute('role');
        prepare(); area.querySelector('a[href="/user102/status/102"]').href='/other/status/500';
        stopped('recycled article identities');
        // An independently sized list with no overflow cannot borrow
        // the scroll range of a taller background page.
        area.innerHTML = row(100) + row(101) + row(102) + row(103);
        prepare(); stopped('nested viewport edge','edge');
        area.innerHTML = cards;
        assert(clicks===0 && location.pathname===path,'unexpected click or navigation');
        return JSON.stringify([samples,failed]);
      } catch (error) {return typeof error==='string' ? error : 'fixture evaluation failed';}
    })()
    "#;

    fn check(raw: &str) -> Result<(), String> {
        let (samples, failed): (Vec<(usize, String)>, Vec<String>) = serde_json::from_str(raw)
            .map_err(|_| {
                if raw.len() <= 64 && raw.chars().all(|c| c.is_ascii_alphabetic() || c == ' ') {
                    format!("Thread paging fixture failed at {raw}.")
                } else {
                    "Malformed thread paging fixture.".to_owned()
                }
            })?;
        if samples.len() != 28 {
            return Err("Incomplete thread paging results.".into());
        }
        for (i, (first, raw)) in samples.into_iter().enumerate() {
            let start = [100, 103, 106, 109, 109, 112, 112][i % 7];
            // Only the document scroll can round down. Check every ID
            // including any partially visible row, with a fixed last ID.
            if first != start && !(i < 7 && first + 1 == start) {
                return Err(format!("Sample {i} started on an unexpected row."));
            }
            check_page(&raw, first..(start + 4).min(115), i % 7 == 5, i % 7 == 6)
                .map_err(|e| format!("Sample {i} failed. {e}"))?;
        }
        if !failed.is_empty() {
            return Err(format!(
                "Failed thread paging guards for {}.",
                failed.join(", ")
            ));
        }
        Ok(())
    }
    fn check_page(
        raw: &str,
        expected: std::ops::Range<usize>,
        pending: bool,
        ended: bool,
    ) -> Result<(), String> {
        let page = parse_snapshot(raw)?;
        if page.path != PATH
            || page.account.handle != "reader"
            || page.account.id != "7"
            || page.thread_pending != pending
            || page.thread_ended != ended
            || !page.ancestors.is_empty()
            || !page
                .posts
                .iter()
                .map(|post| post.id.parse::<usize>().ok())
                .eq(expected.map(Some))
        {
            return Err("Unexpected replies, account or end marker.".into());
        }
        Ok(())
    }

    // The last case uses separate production evaluations across event-loop
    // turns, the same way the app retains a post while reading another pane.
    enum Op {
        Checks,
        Read(usize),
        Hide,
        Stage,
        Advance(&'static str),
    }
    type Response = Rc<OnceCell<Result<String, String>>>;
    struct Fixture {
        web: webkit::Surface,
        started: Instant,
        steps: std::vec::IntoIter<Op>,
        script: String,
        advance: String,
        pending: Option<(Op, Response)>,
        result: Rc<OnceCell<Result<(), String>>>,
    }
    impl Fixture {
        fn tick(&mut self) -> Result<bool, String> {
            if self.started.elapsed() > Duration::from_secs(12) {
                return Err("Thread paging fixture timed out.".into());
            }
            if self.web.loading() || self.web.path().is_none() {
                return Ok(false);
            }
            if let Some((op, response)) = &self.pending {
                let Some(raw) = response.get() else {
                    return Ok(false);
                };
                let raw = raw.as_deref().map_err(Clone::clone)?;
                match op {
                    Op::Checks => check(raw)?,
                    Op::Read(start) => check_page(raw, *start..*start + 4, false, false)?,
                    Op::Advance(expected) if raw == *expected => (),
                    _ => return Err("Unexpected scroll after restoring the staged thread.".into()),
                }
                self.pending = None;
            }
            let Some(op) = self.steps.next() else {
                return Ok(true);
            };
            if !matches!(op, Op::Checks) && self.web.path().as_deref() != Some(PATH) {
                return Err("Synthetic conversation route changed.".into());
            }
            let script = match op {
                Op::Checks => &self.script,
                Op::Read(_) => SNAPSHOT,
                Op::Hide => {
                    self.web.hide();
                    return Ok(false);
                }
                Op::Stage => {
                    self.web.stage();
                    return Ok(false);
                }
                Op::Advance(_) => &self.advance,
            };
            let reply = Rc::new(OnceCell::new());
            self.pending = Some((op, reply.clone()));
            self.web.evaluate(script, move |raw| {
                let _ = reply.set(raw);
            });
            Ok(false)
        }
    }
    impl eframe::App for Fixture {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            match self.tick() {
                Ok(false) => ctx.request_repaint_after(Duration::from_millis(50)),
                result => {
                    let _ = self.result.set(result.map(|_| ()));
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }

    let advance = thread_paging::advance("reader", "7", PATH).ok_or("Invalid test identity.")?;
    let script = CHECKS
        .replace("__SNAPSHOT__", SNAPSHOT)
        .replace("__ADVANCE__", &advance);
    use Op::*;
    let steps = vec![
        Checks,
        Read(100),
        Hide,
        Stage,
        Advance("moved"),
        Advance("null"),
        Read(103),
        Hide,
        Stage,
        Read(103),
        Advance("moved"),
        Read(106),
    ]
    .into_iter();
    let result = Rc::new(OnceCell::new());
    let output = result.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_active(false)
            .with_inner_size([420., 160.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline thread paging check",
        options,
        Box::new(move |frame| {
            let web = webkit::Surface::new(frame)?;
            web.stage();
            web.load_fixture(FIXTURE);
            Ok(Box::new(Fixture {
                web,
                started: Instant::now(),
                script,
                steps,
                advance,
                pending: None,
                result: output,
            }))
        }),
    )?;
    result
        .get()
        .ok_or("Thread paging fixture was interrupted.")?
        .clone()?;
    println!("Offline WebKit thread paging, overlays, identity and boundaries passed.");
    Ok(())
}
