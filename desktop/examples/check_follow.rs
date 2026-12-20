//! Offline synthetic DOM only. The nonpersistent fixture blocks all requests.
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
    use zitter_api::{
        follow::{Control, State, Step, script},
        reader,
    };

    const FIXTURE: &str = r#"
      <a data-testid="AppTabBar_Profile_Link" href="/reader">My profile</a>
      <div data-testid="SideNav_AccountSwitcher_Button">
        <div>Reader</div><span data-testid="UserId" id="owner">42</span><div>@reader</div>
      </div>
      <main data-testid="primaryColumn" id="follow-fixture">
        <button aria-label="Follow @writer" data-testid="37-follow" id="target">Follow</button>
        <div data-testid="UserName" id="title"><div id="name">Offline Artist</div><div>@writer</div></div>
        <article><button aria-label="Follow @writer">Follow</button></article>
        <div data-testid="UserCell"><button aria-label="Follow @other">Follow</button></div>
      </main>
    "#;

    fn checks() -> Result<String, String> {
        let mut reader = reader::public_profile("reader");
        reader.id = "42".into();
        let mut author = reader::public_profile("writer");
        author.id.clear();
        author.name = "Offline Artist".into();
        let call = |state, step| {
            script(
                &reader,
                &author,
                &Control {
                    state,
                    protected: false,
                    id: Some("37".into()),
                },
                step,
            )
        };
        let mut code = r#"
        (() => {
          const fixture = document.getElementById('follow-fixture');
          if (!fixture || location.pathname !== '/home') return 'invalid fixture';
          history.replaceState(null, '', '/writer');
          const target = fixture.querySelector('#target');
          const owner = document.getElementById('owner');
          const name = fixture.querySelector('#name');
          const inspect = () => __INSPECT__;
          const activate = () => __ACTIVATE__;
          const read = () => __READ__;
          const inspectUndo = () => __INSPECT_UNDO__;
          const activateUndo = () => __ACTIVATE_UNDO__;
          const confirmUndo = () => __CONFIRM_UNDO__;
          const readUndo = () => __READ_UNDO__;
          const reset = () => delete globalThis[Symbol.for('dev.zitter.follow-review')];
          let calls = 0, stray = 0, modal;
          const status = on => {
            target.innerText = on ? 'Following' : 'Follow';
            target.dataset.testid = on ? '37-unfollow' : '37-follow';
            target.setAttribute('aria-label', target.innerText + ' @writer');
          };
          document.addEventListener('click', event => {
            event.preventDefault();
            event.stopImmediatePropagation();
            if (event.target === target) {
              calls++;
              if (target.innerText === 'Follow') status(true);
              else {
                modal = document.createElement('div');
                modal.setAttribute('role','dialog');
                modal.innerHTML = '<div>Unfollow @writer?</div><button>Unfollow</button>';
                document.body.append(modal);
              }
            } else if (event.target === modal?.querySelector('button')) {
              calls++;
              status(false);
              modal.remove();
            } else stray++;
          }, true);
          if (activate() === 'pressed') return 'must inspect';
          const duplicate = target.cloneNode(true);
          target.after(duplicate);
          if (inspect() === 'ready') return 'ambiguous controls';
          duplicate.remove();
          target.setAttribute('aria-label','Follow @other');
          if (inspect() === 'ready') return 'wrong account label';
          status(false);
          name.setAttribute('aria-label','Protected account');
          if (inspect() !== 'protected') return 'protected profile';
          name.removeAttribute('aria-label');
          if (inspect() !== 'ready') return 'inspection';
          owner.innerText = '41';
          if (activate() !== 'account') return 'owner mismatch';
          owner.innerText = '42';
          name.innerText = 'Other Artist';
          if (activate() !== 'mismatch') return 'display name mismatch';
          name.innerText = 'Offline Artist';
          status(true);
          if (activate() === 'pressed') return 'stale state';
          status(false);
          if (calls || stray || activate() !== 'pressed' || calls !== 1) return 'individual press';
          if (read() !== 'matched' || activate() === 'pressed' || calls !== 1) return 'replay';
          reset();
          if (inspectUndo() !== 'ready' || activateUndo() !== 'pressed' || calls !== 2) return 'unfollow review';
          modal.firstElementChild.innerText='Unfollow @other?';
          if (readUndo() === 'prompt' || confirmUndo() === 'pressed') return 'other account sheet';
          modal.firstElementChild.innerText='Unfollow @writer?';
          if (readUndo() !== 'prompt' || calls !== 2) return 'confirmation required';
          if (confirmUndo() !== 'pressed' || readUndo() !== 'matched') return 'confirmation';
          if (confirmUndo() === 'pressed' || calls !== 3 || stray) return 'duplicate';

          // A profile without testing attributes places its actions after
          // the handle and counts. Suggestions can repeat the exact label.
          document.body.innerHTML = `
            <nav><a href="/home">Home</a><a href="/notifications">Notifications</a>
              <a href="/reader">Profile</a></nav><main></main>`;
          const column = document.querySelector('main');
          const inspectProfile = () => __INSPECT_UNMARKED__;
          const follow = '<button aria-label="Follow @writer">Follow</button>';
          const following = '<a href="/writer/following">12 Following</a>';
          const followers = '<a href="/writer/verified_followers">34 Followers</a>';
          const tabs = '<div role="tablist"><a role="tab" href="/writer" aria-selected="true">Posts</a></div>';
          const render = ({
            title = '<h1>Offline Artist</h1>', handle = '<span>@writer</span>', bio = '', counts = following + followers,
            action = follow, tablist = tabs, suggestions = '<button aria-label="Follow @other">Follow</button>'
          }) => {
            reset();
            column.innerHTML = `
              <div>${title}${handle}${bio}${counts}
                <button aria-label="Message">Message</button>${action}</div>
              ${tablist}<section><h2>Who to follow</h2>${suggestions}</section>`;
            return inspectProfile();
          };
          if (render({}) !== 'ready') return 'unmarked profile';
          const mention = '<div dir="auto"><a href="/agency">@agency</a></div>';
          if (render({bio:mention}) !== 'ready') return 'linked handle inside bio';
          if (render({handle:'<div>@writer</div>', bio:'CEO - ' + mention}) !== 'ready')
            return 'standalone handle before bio';
          if (render({title:'<div role="heading" aria-level="1">Offline Artist</div>',
                      suggestions:follow}) !== 'ready') return 'unmarked level-one heading';
          for (const [reason, change] of [
            ['suggestion after tabs', {action:'', suggestions:follow}],
            ['no tab boundary', {tablist:''}],
            ['between counts', {counts:following + follow + followers, action:''}],
            ['missing count links', {counts:''}],
            ['missing following link', {counts:followers}],
            ['missing followers link', {counts:following}],
            ['mismatched count link', {counts:following + followers.replace('/writer/', '/other/')}],
            ['wrong profile handle', {handle:'<span>@other</span>'}],
            ['linked mention as identity', {handle:'', bio:mention.replaceAll('agency','writer')}],
            ['two conflicting handles', {bio:'<div>@other</div>'}],
            ['wrong profile name', {title:'<h1>Other Artist</h1>'}],
            ['protected heading', {title:'<h1>Offline Artist<span aria-label="Protected account"></span></h1>'}],
            ['protected before tabs', {action:'<span aria-label="Protected posts"></span>' + follow}],
            ['wrong follow label', {action:follow.replace('@writer', '@other')}],
            ['duplicate header controls', {action:follow + follow}],
          ]) {
            if (render(change) === 'ready') return reason;
          }
          if (calls !== 3 || stray) return 'inspection clicked a control';
          return 'ok';
        })()"#.to_owned();
        for (tag, state, step) in [
            ("__INSPECT__", State::Available, Step::Inspect),
            ("__ACTIVATE__", State::Available, Step::Activate),
            ("__READ__", State::Available, Step::Check),
            ("__INSPECT_UNDO__", State::Following, Step::Inspect),
            ("__ACTIVATE_UNDO__", State::Following, Step::Activate),
            ("__CONFIRM_UNDO__", State::Following, Step::Confirm),
            ("__READ_UNDO__", State::Following, Step::Check),
        ] {
            code = code.replace(tag, &call(state, step)?);
        }
        reader.id.clear();
        let inspect = script(
            &reader,
            &author,
            &Control {
                state: State::Available,
                protected: false,
                id: None,
            },
            Step::Inspect,
        )?;
        code = code.replace("__INSPECT_UNMARKED__", &inspect);
        Ok(code)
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
        "Zitter offline follow check",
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
        return Err(format!("Offline profile guard failed at {status}.").into());
    }
    println!("Offline profile controls passed.");
    Ok(())
}
