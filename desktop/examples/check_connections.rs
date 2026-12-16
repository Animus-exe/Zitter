//! Exercise the account-bound relationship reader on synthetic, offline
//! WebKit documents. No links are followed, including the profile tabs.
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
        cell::OnceCell,
        rc::Rc,
        time::{Duration, Instant},
    };
    use zitter_api::connections::{Kind, OWNER_CHANGED, Page};

    const FIXTURE: &str = r#"
      <meta http-equiv="x-dns-prefetch-control" content="off">
      <style>
        body { margin:0 }
        body > header, aside { position:fixed; top:0; width:200px }
        main > header { position:fixed; top:170px; left:0; width:210px }
        aside { right:0; height:60vh; overflow-y:auto }
        main { margin:0 215px }
        .entry { display:flex; align-items:center; height:var(--h); }
        img, svg { width:20px; height:20px }
      </style>
      <header>
        <nav><a href="/home">Home</a><a href="/notifications">Activity</a>
          <a href="/reader" aria-label="Profile">Profile</a></nav>
        <div role="button" aria-label="Account menu">
          <div>Reader</div><div data-testid="UserId">7</div><div>@reader</div>
        </div>
      </header>
      <main>
        <header>
          <h2>Writer</h2><div dir="ltr">@Writer</div>
          <nav role="tablist">
            <a role="tab" aria-selected="false" href="/writer/verified_followers">Verified</a>
            <a role="tab" aria-selected="true" href="/writer/followers">Followers</a>
            <a role="tab" aria-selected="false" href="/writer/following">Following</a>
          </nav>
        </header>
        <section role="region" aria-label="Timeline: Followers"></section>
      </main>
      <aside><div style="height:300vh">Other list</div></aside>
    "#;
    const CHECKS: &str = r#"
    (() => {
      const read = () => (__READ__), more = () => (__MORE__), following = () => (__FOLLOWING__);
      const route = value => history.replaceState(null,'',value);
      const main = document.querySelector('main'), list = main.querySelector('section');
      const id = document.querySelector('[data-testid="UserId"]'), sidebar = document.querySelector('aside');
      const [verified,followers,other] = main.querySelectorAll('[role="tab"]');
      const assert = (condition,where) => {if (!condition) throw where;};
      let clicks = 0;
      document.addEventListener('click',event => {clicks++;event.preventDefault()},true);
      const person = (name,handle) => '<div role="listitem"><a href="/' + handle + '">' +
        name + '</a><div>@' + handle + '</div></div>';
      try {
        assert(read() === 'null' && more() === 'null', 'Home route');
        const policy = document.querySelector('meta[http-equiv="Content-Security-Policy" i]')?.content;
        assert(policy && /img-src data:(?: blob:)?;/.test(policy), 'network policy');
        route('/Writer/followers');
        list.innerHTML = '<div data-testid="UserCell">' +
          '<a href="/Artist"><img src="https://pbs.twimg.com/profile_images/7/test.jpg"></a>' +
          '<a href="/artist">Artist <img alt="🎨"><svg aria-label="Verified account"></svg></a>' +
          '<div dir="ltr">@Artist</div><span data-testid="userFollowIndicator">Follows you</span>' +
          '<button>Following</button><div lang="en">Open <a href="/studio">studio</a><span hidden>private</span></div></div>' +
          person('Duplicate','artist') + '<li><a href="/rae"><div>Rae</div><div>@rae</div></a>' +
          '<div role="button"><svg aria-label="Verified account"></svg><span>Follows you</span>' +
          '<a href="/nested">Nested</a><div>@nested</div></div>' +
          '<button><svg aria-label="Verified account"></svg>Follows you</button><p>Photographer</p></li>' +
          '<div data-testid="UserCell"><a href="/incorrect">Wrong</a><div>@somebody</div></div>' +
          '<li><a href="/wrong">Changed</a><div>@somebody</div><div>@wrong</div></li>' +
          '<li><a href="https://other.invalid/evil">Remote</a><div>@evil</div></li>' +
          '<li><a href="/fake">Fake</a><div lang="en">@fake</div></li>' +
          '<div aria-hidden="true">' + person('Hidden','hidden') + '</div>' +
          '<div data-testid="placementTracking">' + person('Sponsored','ad') + '</div>' +
          '<article>' + person('Post','post') + '</article>' +
          '<section aria-label="Who to follow">' + person('Outside','outside') + '</section>' +
          '<h2>Who to follow</h2>' + person('Suggestion','suggestion');
        const initial = read();
        assert(initial.startsWith('{') && more() === 'end' && following() === 'null','initial list');
        assert((__WRONG_OWNER__) === 'mismatch', 'wrong owner');
        id.textContent = '8';
        assert(read() === 'mismatch' && more() === 'mismatch','changed account');
        id.textContent = '7'; id.hidden=true;
        assert(read() === 'null' && more() === 'null','missing identity');
        id.hidden=false;
        id.after(id.cloneNode(true));
        assert(read() === 'null' && more() === 'null','duplicate identity');
        id.nextElementSibling.remove();
        for (const stale of ['/writer/verified_followers','/writer/following','/other/followers',
          '/writer/followers?tab=other','/writer/followers#stale','/i/flow/login']) {
          route(stale);
          assert(read() === 'null' && more() === 'null','stale route');
        }
        route('/writer/followers');
        main.querySelector('[dir="ltr"]').textContent='@wrong';
        assert(read() === 'null' && more() === 'null','stale header');
        main.querySelector('[dir="ltr"]').textContent='@writer';
        followers.removeAttribute('aria-selected');
        assert(JSON.stringify(JSON.parse(read())?.rows) === JSON.stringify(JSON.parse(initial).rows),'header and matching list');
        followers.insertAdjacentHTML('afterend','<button role="tab" aria-selected="true">Other</button>');
        assert(read() === 'null' && more() === 'null','unrelated active tab');
        followers.nextElementSibling.remove();
        followers.setAttribute('aria-selected','false');
        verified.setAttribute('aria-selected','true');
        assert(read() === 'null' && more() === 'null','verified tab');
        verified.setAttribute('aria-selected','false');
        other.setAttribute('aria-selected','true');
        route('/writer/following');
        assert(following() === 'null','old tab list');
        list.setAttribute('aria-label','Cronología: Siguiendo');
        list.innerHTML = '<div role="button"><a href="/sam">Sam</a><div>@sam</div>' +
          '<span>Te sigue</span><div dir="auto">Writes Rust</div></div>';
        const second = following();
        assert(second.startsWith('{'),'translated following');
        route('/writer/followers');
        other.setAttribute('aria-selected','false');
        followers.setAttribute('aria-selected','true');
        list.setAttribute('aria-label','Timeline: Followers');
        list.after(list.cloneNode(true));
        assert(read() === 'null' && more() === 'null','second list');
        list.nextElementSibling.remove();
        main.insertAdjacentHTML('beforebegin','<div role="dialog">Sign in</div>');
        assert(read() === 'null' && more() === 'null','dialog');
        main.previousElementSibling.remove();
        list.innerHTML = '<div role="progressbar">Loading</div>';
        assert(read() === 'null' && more() === 'pending','loading');
        list.innerHTML = '<h2>No followers yet</h2>';
        const empty = read();
        assert(empty.startsWith('{') && more() === 'end','empty list');
        list.innerHTML = '<div role="alert">Try again</div>';
        assert(read() === 'null' && more() === 'null','page error');
        list.innerHTML = '<h2>Who to follow</h2>' + person('Suggestion','suggestion');
        assert(read() === 'null' && more() === 'null','suggestions only');
        sidebar.scrollTop=100;
        const pages = nested => {
          const height = nested ? 720 : innerHeight;
          if (nested) {
            list.style.height=height+'px'; list.style.overflowY='auto';
            main.style.minHeight='300vh';
          }
          list.style.setProperty('--h',height/8+'px');
          list.innerHTML=Array.from({length:32},(_,i)=>'<div class="entry" data-testid="UserCell"><div>' +
            '<a href="/person'+i+'">Person '+i+'</a><div>@person'+i+'</div></div></div>').join('');
          const root=nested ? list : document.scrollingElement;
          const before=read();
          assert(!window.scrollY && !list.scrollTop && more() === 'moved','advance');
          const y=root.scrollTop, middle=read();
          assert(y>=height/2 && y<height && root.scrollTop===y && sidebar.scrollTop===100 &&
            (!nested || !window.scrollY),'scroll scope');
          root.scrollTop=root.scrollHeight;
          const after=read();
          assert(more() === 'end','list boundary');
          root.scrollTop=0;
          return [before,middle,after];
        };
        const documentPages=pages(false), nestedPages=pages(true);
        assert(clicks===0 && !window.scrollY && sidebar.scrollTop===100,'unexpected action');
        return JSON.stringify({initial,second,empty,documentPages,nestedPages});
      } catch(err) {return typeof err === 'string' ? err : 'fixture evaluation failed';}
    })()
    "#;

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Samples {
        initial: String,
        second: String,
        empty: String,
        document_pages: [String; 3],
        nested_pages: [String; 3],
    }

    fn check(raw: &str) -> Result<(), String> {
        let samples: Samples = serde_json::from_str(raw).map_err(|_| {
            if raw.len() <= 48 && raw.chars().all(|c| c.is_ascii_alphabetic() || c == ' ') {
                format!("Connection fixture failed at {raw}.")
            } else {
                "Malformed connection fixture.".to_owned()
            }
        })?;
        let page = Page::new("writer", Kind::Followers)?;
        let list = |raw: &str| {
            page.parse(raw, "reader")?
                .ok_or_else(|| "Missing connection list.".to_owned())
        };
        let initial = list(&samples.initial)?;
        if initial.len() != 2
            || initial[0].author.handle != "Artist"
            || initial[0].author.name != "Artist 🎨"
            || !initial[0].author.verified
            || !initial[0].follows_you
            || initial[0].bio.as_deref() != Some("Open studio")
            || initial[0].author.avatar.as_deref()
                != Some("https://pbs.twimg.com/profile_images/7/test.jpg")
            || initial[1].author.handle != "rae"
            || initial[1].author.verified
            || initial[1].follows_you
            || initial[1].bio.as_deref() != Some("Photographer")
        {
            return Err("Wrong connections or profile metadata.".into());
        }
        if page.parse(&samples.initial, "someone").unwrap_err() != OWNER_CHANGED
            || !list(&samples.empty)?.is_empty()
        {
            return Err("Wrong empty result or ownership.".into());
        }
        let following = Page::new("writer", Kind::Following)?
            .parse(&samples.second, "reader")?
            .ok_or("Missing following.")?;
        if following.len() != 1
            || following[0].author.handle != "sam"
            || !following[0].follows_you
            || following[0].bio.as_deref() != Some("Writes Rust")
        {
            return Err("Incorrect following list.".into());
        }
        for sample in [samples.document_pages, samples.nested_pages] {
            for (raw, start) in sample.iter().zip([0, 6, 24]) {
                let rows = list(raw)?;
                if rows.len() != 8
                    || rows
                        .iter()
                        .enumerate()
                        .any(|(i, row)| row.author.handle != format!("person{}", i + start))
                {
                    return Err(format!("Unexpected connection rows at {start}."));
                }
            }
        }
        Ok(())
    }
    struct Fixture {
        web: webkit::Surface,
        started: Instant,
        script: Option<String>,
        result: Rc<OnceCell<Result<(), String>>>,
    }
    impl eframe::App for Fixture {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            if self.started.elapsed() > Duration::from_secs(12) {
                let _ = self.result.set(Err("Connection fixture timed out.".into()));
            }
            if self.result.get().is_some() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            if !self.web.loading()
                && self.web.path().as_deref() == Some("/home")
                && let Some(script) = self.script.take()
            {
                let result = self.result.clone();
                self.web.evaluate(&script, move |response| {
                    let _ = result.set(response.and_then(|raw| check(&raw)));
                });
            }
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }

    let followers = Page::new("writer", Kind::Followers)?;
    let following = Page::new("writer", Kind::Following)?;
    let script = CHECKS
        .replace("__READ__", &followers.probe_owner("reader", "7")?)
        .replace("__MORE__", &followers.advance_owner("reader", "7")?)
        .replace("__WRONG_OWNER__", &followers.probe_owner("someone", "7")?)
        .replace("__FOLLOWING__", &following.probe_owner("reader", "7")?);
    let result = Rc::new(OnceCell::new());
    let output = result.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_active(false)
            .with_inner_size([420., 160.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline connections check",
        options,
        Box::new(move |frame| {
            let web = webkit::Surface::new(frame)?;
            web.stage();
            web.load_fixture(FIXTURE);
            Ok(Box::new(Fixture {
                web,
                started: Instant::now(),
                script: Some(script),
                result: output,
            }))
        }),
    )?;
    result
        .get()
        .ok_or("Connection fixture was interrupted.")?
        .clone()?;
    println!("Offline WebKit followers, following, profile metadata and paging passed.");
    Ok(())
}
