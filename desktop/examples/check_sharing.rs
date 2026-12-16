//! Offline WebKit tests for repost, undo and X bookmark controls. A local
//! listener records each attempted click. No network or signed-in profile.
//! Run with cargo run --locked --offline -p zitter --example check_sharing.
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
    use eframe::egui::{self, ViewportCommand};
    use std::{
        cell::{Cell, OnceCell},
        collections::VecDeque,
        rc::Rc,
        time::{Duration, Instant},
    };
    use zitter_api::manual::{RepostStep::*, bookmark_script, repost_script};

    const POST: &str = "2006696907371447506";
    const FIXTURE: &str = r#"
      <meta http-equiv="x-dns-prefetch-control" content="off">
      <header>
        <nav>
          <a href="/home">Home</a><a href="/notifications">Alerts</a>
          <a href="/reader" aria-label="Profile">Profile</a>
        </nav>
        <div role="button" aria-label="Account menu"><div>Reader</div><div data-testid="UserId">7</div><div>@reader</div></div>
      </header>
      <main id="offline-sharing">
        <div role="article" id="wrapper">
          <a href="/writer/status/2006696907371447506" tabindex="-1"></a>
          <div lang="en"><article role="link">
            <a href="/writer" id="writer">Writer</a>
            <a href="/writer/status/2006696907371447506?s=20" id="byline">2h</a>
            <div lang="en">Example post with a <a href="/writer/status/2006696907371447507">link</a>
              <span role="group"><button aria-label="Repost">Repost</button><button aria-label="Bookmark">Bookmark</button></span>
            </div>
            <blockquote><article>
              <a href="/quoted">Quoted</a>
              <a href="/quoted/status/2006697662346167509">1h</a>
              <div lang="en">Nested post</div>
              <div role="group"><button aria-label="Repost">Repost</button><button aria-label="Bookmark">Bookmark</button></div>
            </article></blockquote>
            <div role="group">
              <button aria-label="Reply">1</button>
              <button id="repost" aria-controls="options" aria-expanded="false">12</button>
              <button id="bookmark">4</button>
            </div>
          </article></div>
        </div>
      </main>
    "#;

    const CHECKS: &str = r#"
    (() => {
      const root = document.getElementById('offline-sharing');
      if (!root || location.pathname !== '/home') return 'wrong fixture';
      const path = '/writer/status/2006696907371447506';
      const route = p => history.replaceState(null,'',p);
      route(path);
      const want = __WANT__;
      const marked = __MARKED__;
      const repost = root.querySelector('#repost'), bookmark = root.querySelector('#bookmark');
      const wrapper = root.querySelector('#wrapper');
      const user = document.querySelector('[data-testid="UserId"]');
      const writer = root.querySelector('#writer');
      const set = (node, on) => {
        const isRepost = node === repost;
        node.setAttribute('aria-pressed',String(on));
        node.setAttribute('aria-label', isRepost ? (on ? '13 reposts. Undo repost' : '12 reposts. Repost') :
          (on ? 'Remove from Bookmarks' : 'Bookmark'));
        if (marked) node.dataset.testid = isRepost ? (on ? 'unretweet' : 'retweet') : (on ? 'removeBookmark' : 'bookmark');
      };
      set(repost,!want);
      set(bookmark,!want);
      let activated = 0, confirmed = 0, bookmarks = 0, stray = 0;
      const menu = document.createElement('div');
      menu.setAttribute('role','menu');
      menu.id = 'options';
      menu.innerHTML = '<button role="menuitem">Quote</button><button role="menuitem"></button>';
      const item = menu.lastElementChild;
      const caption = want ? 'Repost' : 'Undo repost';
      item.innerText = caption;
      const marker = want || __SHARED__ ? 'retweetConfirm' : 'unretweetConfirm';
      if (marked) item.dataset.testid = marker;
      document.addEventListener('click', event => {
        event.preventDefault();
        event.stopImmediatePropagation();
        if (event.target === bookmark) {
          bookmarks++;
          set(bookmark,bookmark.getAttribute('aria-pressed') !== 'true');
        } else if (event.target === repost) {
          activated++;
          repost.setAttribute('aria-expanded','true');
          document.body.append(menu);
        } else if (event.target === item) {
          confirmed++;
          set(repost,want);
          repost.setAttribute('aria-expanded','false');
          menu.remove();
        } else stray++;
      },true);

      const inspect = () => __INSPECT__;
      const activate = () => __ACTIVATE__;
      const check = () => __CHECK__;
      const confirm = () => __CONFIRM__;
      const saved = () => __SAVED__;
      const save = () => __SAVE__;
      const blocked = s => ['account','missing','ambiguous','mismatch','unavailable','pending'].includes(s);
      if (inspect() !== (want ? 'original' : 'reposted') || saved() !== 'ready') return 'initial inspection';
      if (!blocked(confirm()) || !blocked(check())) return 'skipped activation';
      if ((__WRONG_OWNER__) !== 'account' || (__WRONG_BOOKMARK__) !== 'account') return 'wrong owner';
      if (!blocked(__WRONG_AUTHOR__) || !blocked(__WRONG_POST__)) return 'wrong post';
      route('/quoted/status/2006697662346167509');
      if (!blocked(__QUOTED__) || !blocked(__QUOTED_BOOKMARK__)) return 'nested quote';
      route(path + '?s=20');
      if (!blocked(activate()) || !blocked(save())) return 'unexpected query';
      route(path);
      // A media-only detail can use the route, provided its timestamp
      // follows its own media. A reply clock must never inherit that ID.
      const byline = root.querySelector('#byline');
      const body = byline.nextElementSibling;
      const media = document.createElement('div');
      media.dataset.testid = 'tweetPhoto';
      media.innerText = 'Offline photo';
      const stamp = document.createElement('time');
      stamp.dateTime = '2026-01-01T00:00:00Z';
      stamp.innerText = '12:00';
      byline.replaceWith(stamp);
      body.replaceWith(media);
      if (!blocked(activate()) || !blocked(save())) return 'reply without a permalink';
      media.after(stamp);
      if (inspect() !== (want ? 'original' : 'reposted') || saved() !== 'ready') return 'media detail';
      media.replaceWith(byline);
      stamp.replaceWith(body);
      const copy = wrapper.cloneNode(true);
      wrapper.after(copy);
      if (!blocked(activate()) || !blocked(save())) return 'duplicate target';
      copy.remove();
      for (const node of [repost,bookmark]) {
        const press = node === bookmark ? save : activate;
        const twin = node.cloneNode(true);
        node.after(twin);
        if (!blocked(press())) return 'duplicate button';
        twin.remove();
        node.disabled = true;
        if (!blocked(press())) return 'disabled toggle';
        node.disabled = false;
        node.setAttribute('aria-pressed','mixed');
        if (!blocked(press())) return 'contradictory toggle';
        set(node,!want);
      }
      writer.href = '/other';
      if (!blocked(save()) || !blocked(activate())) return 'changed author';
      writer.href = '/writer';
      document.body.append(menu);
      if (!blocked(activate()) || !blocked(confirm())) return 'pre-existing menu';
      menu.remove();
      if (stray || activated || confirmed || bookmarks) return 'early click';
      if (save() !== 'pressed' || saved() !== 'matched' || save() !== 'matched' || bookmarks !== 1) return 'single bookmark change';
      if ((__RESTORE_BOOKMARK__) !== 'pressed' || saved() !== 'ready' || bookmarks !== 2) return 'restore bookmark';

      if (activate() !== 'activated' || activated !== 1 || confirmed) return 'activate once';
      if (!blocked(activate()) || !blocked(confirm())) return 'replayed activation or unchecked item';
      user.innerText = '8';
      if (check() !== 'account' || confirm() !== 'account') return 'account changed';
      user.innerText = '7';
      route('/writer/status/2006696907371447507');
      if (!blocked(check()) || !blocked(confirm())) return 'route changed';
      route(path);
      const replaced = repost.cloneNode(true);
      repost.replaceWith(replaced);
      if (!blocked(check()) || !blocked(confirm())) return 'replaced control';
      replaced.replaceWith(repost);
      const twin = menu.cloneNode(true);
      menu.after(twin);
      if (!blocked(check()) || !blocked(confirm())) return 'two menus';
      twin.remove();
      menu.id = 'unrelated';
      if (!blocked(check()) || !blocked(confirm())) return 'wrong menu';
      menu.id = 'options';
      menu.setAttribute('aria-labelledby','bookmark');
      if (!blocked(check()) || !blocked(confirm())) return 'unrelated trigger';
      menu.setAttribute('aria-labelledby','repost');
      repost.setAttribute('aria-expanded','false');
      if (!blocked(check()) || !blocked(confirm())) return 'collapsed menu';
      repost.setAttribute('aria-expanded','true');
      item.dataset.testid = want ? 'unretweetConfirm' : 'retweetConfirm';
      item.innerText = 'Repost';
      if (!blocked(check()) || !blocked(confirm())) return 'opposite action';
      item.dataset.testid = 'retweetConfirm';
      item.innerText = 'Undo repost';
      if (want && (!blocked(check()) || !blocked(confirm()))) return 'undo when original';
      if (!want) {
        item.innerText = '';
        item.style.minWidth = '48px';
        item.style.minHeight = '24px';
        item.setAttribute('aria-label','Undo repost');
        if (!blocked(check()) || !blocked(confirm())) return 'missing visible undo';
        item.innerText = 'Repost';
        if (!blocked(check()) || !blocked(confirm())) return 'conflicting undo label';
        item.removeAttribute('aria-label');
      }
      item.dataset.testid = marker;
      item.innerText = 'Quote';
      if (!blocked(check()) || !blocked(confirm())) return 'quote label';
      item.innerText = caption;
      if (!marked) item.removeAttribute('data-testid');
      item.setAttribute('aria-label','Quote');
      if (!blocked(check()) || !blocked(confirm())) return 'conflicting item';
      item.removeAttribute('aria-label');
      const second = item.cloneNode(true);
      item.after(second);
      if (!blocked(check()) || !blocked(confirm())) return 'duplicate choice';
      second.removeAttribute('data-testid');
      second.innerText = want ? 'Undo repost' : 'Repost';
      if (!blocked(check()) || !blocked(confirm())) return 'opposite choices in one menu';
      second.remove();
      second.innerText = caption;
      if (marked) second.dataset.testid = marker;
      item.disabled = true;
      if (!blocked(check()) || !blocked(confirm())) return 'disabled item';
      item.disabled = false;
      if (check() !== 'menu' || activated !== 1 || confirmed || stray) return 'read-only menu';
      set(repost,want);
      if (confirm() !== 'matched' || confirmed) return 'already changed before confirm';
      set(repost,!want);
      menu.replaceWith(twin);
      if (!blocked(confirm())) return 'stale menu';
      twin.replaceWith(menu);
      item.replaceWith(second);
      if (!blocked(confirm())) return 'stale item';
      second.replaceWith(item);
      if (check() !== 'menu' || confirmed || stray) return 'selected item';
      if (confirm() !== 'pressed' || confirmed !== 1) return 'one confirmation';
      if (check() !== 'matched' || confirm() !== 'matched' || activate() !== 'matched') return 'already changed';
      return activated === 1 && confirmed === 1 && !stray && bookmarks === 2 ? 'ok' : 'unexpected click';
    })()
    "#;

    type Tests = VecDeque<(String, &'static str)>;
    fn steps(want: bool, marked: bool, shared: bool) -> Result<Tests, String> {
        let repost = |step| repost_script("reader", "7", POST, "writer", want, step);
        let bookmark = |want, press| bookmark_script("reader", "7", POST, "writer", want, press);
        let quoted = "2006697662346167509";
        let script = CHECKS
            .replace("__WANT__", &want.to_string())
            .replace("__MARKED__", &marked.to_string())
            .replace("__SHARED__", &shared.to_string())
            .replace("__INSPECT__", &repost(Inspect)?)
            .replace("__ACTIVATE__", &repost(Activate)?)
            .replace("__CHECK__", &repost(Check)?)
            .replace("__CONFIRM__", &repost(Confirm)?)
            .replace("__SAVED__", &bookmark(want, false)?)
            .replace("__SAVE__", &bookmark(want, true)?)
            .replace("__RESTORE_BOOKMARK__", &bookmark(!want, true)?)
            .replace(
                "__WRONG_OWNER__",
                &repost_script("other", "7", POST, "writer", want, Activate)?,
            )
            .replace(
                "__WRONG_BOOKMARK__",
                &bookmark_script("reader", "8", POST, "writer", want, true)?,
            )
            .replace(
                "__WRONG_AUTHOR__",
                &repost_script("reader", "7", POST, "other", want, Activate)?,
            )
            .replace(
                "__WRONG_POST__",
                &bookmark_script("reader", "7", "2006696907371447507", "writer", want, true)?,
            )
            .replace(
                "__QUOTED__",
                &repost_script("reader", "7", quoted, "quoted", want, Activate)?,
            )
            .replace(
                "__QUOTED_BOOKMARK__",
                &bookmark_script("reader", "7", quoted, "quoted", want, true)?,
            );
        Ok(VecDeque::from([(script, "ok")]))
    }
    struct LocalPage {
        web: webkit::Surface,
        checks: Tests,
        waiting: Option<&'static str>,
        result: Rc<Cell<Option<Result<String, String>>>>,
    }
    impl LocalPage {
        fn poll(&mut self) -> Result<bool, String> {
            if let Some(expected) = self.waiting {
                let Some(data) = self.result.take() else {
                    return Ok(false);
                };
                let value = data?;
                if value != expected {
                    return Err(format!("Expected {expected}, got {value}"));
                }
                self.waiting = None;
            }
            if self.web.loading() || self.web.path().is_none() {
                return Ok(false);
            }
            let Some((script, expected)) = self.checks.pop_front() else {
                return Ok(true);
            };
            self.waiting = Some(expected);
            let result = self.result.clone();
            self.web
                .evaluate(&script, move |data| result.set(Some(data)));
            Ok(false)
        }
    }

    struct Guard {
        pages: Vec<LocalPage>,
        result: Rc<OnceCell<Result<(), String>>>,
        started: Instant,
    }
    impl eframe::App for Guard {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            let outcome = if self.started.elapsed() > Duration::from_secs(10) {
                Err("Sharing fixture timed out.".into())
            } else if let Some(page) = self.pages.last_mut() {
                match page.poll() {
                    Ok(done) => {
                        if done {
                            self.pages.pop();
                        }
                        ctx.request_repaint_after(Duration::from_millis(40));
                        return;
                    }
                    Err(error) => Err(error),
                }
            } else {
                Ok(())
            };
            let _ = self.result.set(outcome);
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    let result = Rc::new(OnceCell::new());
    let output = result.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_active(false)
            .with_inner_size([420., 160.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline sharing check",
        options,
        Box::new(move |frame| {
            let mut pages = vec![];
            for (want, marked, shared) in [
                (true, true, false),
                (true, false, false),
                (false, true, false),
                (false, false, false),
                (false, true, true),
            ] {
                let web = webkit::Surface::new(frame)?;
                web.stage();
                web.load_fixture(FIXTURE);
                pages.push(LocalPage {
                    web,
                    checks: steps(want, marked, shared)?,
                    waiting: None,
                    result: Rc::new(Cell::new(None)),
                });
            }
            Ok(Box::new(Guard {
                pages,
                result: output,
                started: Instant::now(),
            }))
        }),
    )?;
    result
        .get()
        .ok_or("Sharing fixture was interrupted.")?
        .clone()?;
    println!("Offline WebKit repost, undo and bookmark checks passed. No live account was opened.");
    Ok(())
}
