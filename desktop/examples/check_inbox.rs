//! Offline notification reading and one-step paging on macOS. The only page
//! is local HTML in a nonpersistent WebKit view with network access blocked.
//! cargo run --locked --offline -p zitter --example check_inbox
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
    use zitter_api::inbox::{Kind, advance_owner, parse_snapshot, probe_owner};

    const FIXTURE: &str = r#"
      <meta http-equiv="x-dns-prefetch-control" content="off">
      <style>
        body { margin: 0 }
        header, aside { position: fixed; top: 0; width: 210px }
        aside { right: 0; height: 60vh; overflow-y: auto }
        main { margin: 0 230px }
        .entry { display: flex; align-items: center; height: var(--row) }
        img, svg { display:inline-block; width:18px; height:18px }
      </style>
      <header>
        <nav>
          <a href="/home">Home</a><a href="/notifications">Alerts</a>
          <a href="/reader" aria-label="Profile">Profile</a>
        </nav>
        <div role="button" aria-label="Account menu">
          <div>Reader</div><div data-testid="UserId">7</div><div>@reader</div>
        </div>
      </header>
      <main>
        <section role="region" aria-label="Timeline: Notifications">
          <div role="list"><div role="listitem"><a href="/sam">Sam</a> followed you</div></div>
          <article data-testid="notification">
            <a href="/lee">Lee</a> liked your post
            <a href="/reader/status/91"><div lang="en">A new project</div></a>
            <button>Options</button><span hidden>Private</span>
          </article>
          <article>
            <a href="/jo">Jo</a> reposted your post
            <a href="/reader/status/92"><div lang="en">Design</div></a>
          </article>
          <article>
            <div role="link" tabindex="0">
              <a href="/wrong/status/11"><time datetime="2026-05-01T03:00:00Z">Quoted</time></a>
              <div lang="en">Unrelated quote</div>
            </div>
            <a href="/jane">Jane</a>
            <a href="/jane/status/57"><time datetime="2026-05-01T00:00:00Z">1h</time></a>
            <div lang="en">Hello <a href="/reader">@reader</a></div>
          </article>
          <article>
            <a href="/rowan">Rowan</a>
            <a href="/rowan/status/58"><time datetime="2026-05-01T02:00:00Z">2h</time></a>
            <div data-testid="replyingTo">Replying to @reader</div>
            <div lang="en">Thanks</div>
          </article>
          <article>
            <a href="/rae">Rae</a>
            <a href="/rae/status/59"><time datetime="2026-05-01T01:00:00Z">2h</time></a>
            <div lang="en">News for @reader2</div>
          </article>
          <!-- Keep a clipped card with visible text, but ignore a sliver
               of padding when the entire text is outside the scrollport. -->
          <div style="height:32px;overflow:hidden">
            <article style="height:80px">Activity <blockquote><a href="/wrong">Quote</a></blockquote></article>
          </div>
          <div style="height:1px;overflow:hidden">
            <article style="height:80px;padding-top:32px">Clipped notification</article>
          </div>
          <!-- A clipped reaction title must not promote its embedded post. -->
          <div style="height:32px;overflow:hidden">
            <div data-testid="notification" style="margin-top:-40px">
              <div style="height:40px">Someone liked your post</div>
              <article><a href="/wrong">Wrong</a><a href="/wrong/status/99">Embedded post</a></article>
            </div>
          </div>
          <article hidden>Hidden</article>
          <article style="opacity:0">Invisible</article>
        </section>
        <div role="complementary"><article>Suggestion</article></div>
      </main>
      <aside><article>Sidebar</article><div style="height:350vh">Unrelated list</div></aside>
    "#;

    // All actions run in the isolated client world. Route changes use only
    // local history. Check actual offsets independently of the return codes.
    const CASES: &str = r#"
      (() => {
        const probe = () => __PROBE__;
        const advance = () => __ADVANCE__;
        const main = document.querySelector('main'), feed = main.querySelector('section');
        const user = document.querySelector('[data-testid="UserId"]');
        const aside = document.querySelector('aside');
        const assert = (ok, label) => { if (!ok) throw label; };
        let clicks = 0;
        document.addEventListener('click', e => { e.preventDefault(); clicks++; }, true);
        try {
          assert(location.pathname === '/notifications', 'initial route');
          const labels = probe();
          main.querySelector('[role="complementary"]').remove();
          feed.setAttribute('aria-label','Cronología: Notificaciones');
          feed.innerHTML = `
            <article aria-label="Unread notification">
              <span><svg><title>Follow</title></svg></span>
              <a href="/sam"><img src="https://pbs.twimg.com/profile_images/23/sam_normal.jpg">Sam</a>
              <button aria-label="Like">Ignore control</button>
            </article>
            <div role="link" tabindex="0" data-read="true">
              <span><svg data-testid="notificationIconLike"></svg></span>
              <a href="/ada"><img src="https://pbs.twimg.com/profile_images/7/photo.jpg">Ada</a> and
              <a href="/sam">Sam</a> liked your post
              <a href="/reader/status/91/photo/1?ref=timeline"><div lang="en">Shared project</div></a>
            </div>
            <article><span role="img" aria-label="リポスト"><svg aria-hidden="true"></svg></span>
              <span role="img" aria-label="未読"><svg aria-hidden="true"></svg></span>
              <span data-testid="UserAvatar-Container-rae"><img src="https://pbs.twimg.com/profile_images/18/rae.jpg"></span>
              <a href="/rae">Rae</a><a href="/i/web/status/92"><div lang="ja">新しい投稿</div></a>
            </article>
            <div role="article"><span data-testid="unreadIndicator"><svg></svg></span><article>
              <a href="/jane"><img src="https://pbs.twimg.com/profile_images/9/user.jpg?name=small"></a>
              <a href="/jane">Jane</a><a href="/jane/status/2006696907371447506">2h</a>
              <div lang="en">Hello <a href="/reader">@reader</a></div>
              <blockquote><a href="/wrong/status/1">Quote</a><span data-testid="icon-heart">Wrong</span></blockquote>
            </article></div>
            <article data-testid="notification">
              <a href="/rowan">Rowan</a><a href="/rowan/status/95"><time datetime="2026-01-01T12:00:00Z">Hoy</time></a>
              <div dir="auto">En respuesta a <a href="/reader">@reader</a></div>
              <div lang="es">Gracias</div>
            </article>
            <article data-read="false"><a href="/mina">Mina</a> te ha seguido</article>
          `;
          const events = probe();
          feed.innerHTML = `
            <article><a href="/someone">Pat liked your post</a>
              <button><svg aria-label="Follow"></svg><span aria-label="Unread"></span></button>
              <div hidden data-unread="true"><svg aria-label="Repost"></svg></div>
              <aside><img src="https://pbs.twimg.com/profile_images/11/ignore.jpg"></aside>
            </article>
            <article data-read="true" data-unread="true">
              <span role="img" aria-label="Follow"><svg></svg></span>
              <a href="/name"><img src="https://pbs.twimg.com/profile_images/12/actor.jpg?secret=unsafe">Name</a> liked your post
              <a href="/reader/status/1">First</a><a href="/reader/status/2">Conflict</a>
            </article>
            <article style="background:rgb(29,155,240)">
              <a href="/writer">Writer</a><a href="/writer/status/93"><time datetime="2026-01-01T12:00:00Z">Now</time></a>
              <div lang="en">Email help@reader.dev <span aria-label="Unread"><svg aria-label="Like"></svg></span></div>
              <div role="group"><button><svg aria-label="Reply"></svg></button></div>
            </article>
            <article><a href="/ada">Ada</a> and <a href="/sam">Sam</a> followed you</article>
            <article><a href="/writer">Writer</a><a href="/other/status/97"><time datetime="2026-01-01T12:00:00Z">Now</time></a>
              <div lang="en">Conflicting byline</div></article>
          `;
          const ambiguous = probe();
          feed.setAttribute('aria-label','Timeline: Following');
          assert(probe() === 'null' && advance() === 'null', 'stale Home timeline');
          feed.setAttribute('aria-label','Timeline: Notifications');
          aside.scrollTop = 100;
          assert(aside.scrollTop === 100, 'sidebar not scrollable');
          const pages = nested => {
            const height = nested ? 800 : innerHeight;
            const root = nested ? feed : document.scrollingElement;
            feed.style.setProperty('--row', height / 8 + 'px');
            if (nested) {
              feed.style.height = height + 'px';
              feed.style.overflowY = 'auto';
              main.style.minHeight = '300vh';
            }
            feed.innerHTML = Array.from({length:32}, (_,i) =>
              '<article class="entry" data-testid="notification"><div>' +
              '<a href="/actor'+i+'">Actor '+i+'</a> liked your post' +
              '<a href="/reader/status/'+(1000+i)+'"><div lang="en">Item '+i+'</div></a>' +
              '</div></article>').join('');
            const stationary = () => !window.scrollY && !feed.scrollTop && aside.scrollTop === 100;
            assert(root.scrollHeight >= height * 3 && stationary(), 'initial position');
            const before = probe();
            assert(stationary(), 'reading scrolled');
            assert((__OTHER__) === 'mismatch' && stationary(), 'wrong handle');
            user.textContent = '8';
            assert(probe() === 'mismatch' && advance() === 'mismatch' && stationary(), 'wrong owner ID');
            user.textContent = '7';
            user.hidden = true;
            assert(advance() === 'null' && stationary(), 'missing ID');
            user.hidden = false;
            user.after(user.cloneNode(true));
            assert(probe() === 'null' && advance() === 'null' && stationary(), 'duplicate owner ID');
            user.nextElementSibling.remove();
            history.replaceState(null,'','/notifications/mentions');
            assert(probe() === 'null' && advance() === 'null' && stationary(), 'wrong route');
            history.replaceState(null,'','/notifications?tab=other');
            assert(probe() === 'null' && advance() === 'null' && stationary(), 'unverified query');
            history.replaceState(null,'','/notifications');
            main.insertAdjacentHTML('beforebegin','<div role="dialog">Not now</div>');
            assert(probe() === 'null' && advance() === 'null' && stationary(), 'active dialog');
            main.previousElementSibling.remove();
            feed.insertAdjacentHTML('beforebegin','<section aria-label="Notifications">Second list</section>');
            assert(probe() === 'null' && advance() === 'null' && stationary(), 'ambiguous lists');
            feed.previousElementSibling.remove();
            feed.setAttribute('aria-busy','true');
            assert(advance() === 'pending' && stationary(), 'refresh in progress');
            feed.removeAttribute('aria-busy');
            assert(advance() === 'moved', 'advance refused');
            const offset = root.scrollTop;
            assert(offset >= height * .5 && offset < height, 'skipped viewport');
            const after = probe();
            assert(root.scrollTop === offset && aside.scrollTop === 100 &&
              (nested ? !window.scrollY : !feed.scrollTop), 'unrelated scroller');
            root.scrollTop = root.scrollHeight;
            const bottom = root.scrollTop;
            assert(bottom > offset && advance() === 'end' && root.scrollTop === bottom, 'end of list');
            const last = probe();
            root.scrollTop = 0;
            return [before,after,last];
          };
          const documentPages = pages(false), nestedPages = pages(true);
          feed.removeAttribute('style');
          main.removeAttribute('style');
          feed.innerHTML = '<div role="progressbar">Loading</div>';
          assert(probe() === 'null' && advance() === 'pending', 'loading state');
          feed.innerHTML = '<h2>No notifications yet</h2>';
          const empty = probe();
          assert(advance() === 'end', 'empty state');
          assert(!clicks && aside.scrollTop === 100 && !window.scrollY, 'unexpected action');
          return JSON.stringify({labels, events, ambiguous, documentPages, nestedPages, empty});
        } catch (error) {
          return typeof error === 'string' ? error : 'fixture evaluation failed';
        }
      })()
    "#;

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Samples {
        labels: String,
        events: String,
        ambiguous: String,
        document_pages: [String; 3],
        nested_pages: [String; 3],
        empty: String,
    }
    fn check(raw: &str) -> Result<(), String> {
        let samples: Samples = serde_json::from_str(raw).map_err(|_| {
            if raw.len() <= 40 && raw.chars().all(|c| c.is_ascii_alphabetic() || c == ' ') {
                format!("Notification fixture failed at {raw}.")
            } else {
                "Malformed notification fixture result.".into()
            }
        })?;
        let snapshot = |data: &str| {
            parse_snapshot(data, "reader")?
                .ok_or_else(|| "Missing verified notifications.".to_owned())
        };
        if parse_snapshot(&samples.labels, "other").is_ok()
            || !snapshot(&samples.empty)?.rows.is_empty()
        {
            return Err("Account mismatch or empty inbox was accepted incorrectly.".into());
        }
        let labels = snapshot(&samples.labels)?.rows;
        let events = snapshot(&samples.events)?.rows;
        if events
            .iter()
            .map(|r| (r.kind, r.actor.as_deref(), r.target.as_deref(), r.unread))
            .ne([
                (Kind::Follow, Some("sam"), Some("/sam"), Some(true)),
                (Kind::Like, None, Some("/reader/status/91"), Some(false)),
                (Kind::Repost, Some("rae"), Some("/i/status/92"), Some(true)),
                (
                    Kind::Mention,
                    Some("jane"),
                    Some("/jane/status/2006696907371447506"),
                    Some(true),
                ),
                (Kind::Reply, Some("rowan"), Some("/rowan/status/95"), None),
                (Kind::Follow, Some("mina"), Some("/mina"), Some(true)),
            ])
        {
            return Err(
                "Grouped events, read markers, or translated labels were misidentified.".into(),
            );
        }
        if events[0].avatar.as_deref()
            != Some("https://pbs.twimg.com/profile_images/23/sam_normal.jpg")
            || events[1].avatar.is_some()
            || events[1].body != "Shared project"
            || events[2].avatar.as_deref()
                != Some("https://pbs.twimg.com/profile_images/18/rae.jpg")
            || events[3].avatar.as_deref()
                != Some("https://pbs.twimg.com/profile_images/9/user.jpg?name=small")
            || events[3].time.is_none()
        {
            return Err("The event did not retain its verified avatar, preview or time.".into());
        }
        let ambiguous = snapshot(&samples.ambiguous)?.rows;
        if ambiguous.iter().map(|row| row.kind).ne([
            Kind::Other,
            Kind::Other,
            Kind::Post,
            Kind::Follow,
            Kind::Other,
        ]) || ambiguous
            .iter()
            .any(|r| r.avatar.is_some() || r.unread.is_some())
            || ambiguous[1].target.is_some()
            || ambiguous[3].target.is_some()
            || ambiguous[3].actor.is_some()
            || ambiguous[4].actor.is_some()
            || ambiguous[4].target.is_some()
        {
            return Err(
                "An ambiguous event, icon, unread state or destination was trusted.".into(),
            );
        }
        let expected = [
            (Kind::Follow, Some("sam"), Some("/sam")),
            (Kind::Like, Some("lee"), Some("/reader/status/91")),
            (Kind::Repost, Some("jo"), Some("/reader/status/92")),
            (Kind::Mention, Some("jane"), Some("/jane/status/57")),
            (Kind::Reply, Some("rowan"), Some("/rowan/status/58")),
            (Kind::Post, Some("rae"), Some("/rae/status/59")),
            (Kind::Other, None, None),
        ];
        if labels
            .iter()
            .map(|r| (r.kind, r.actor.as_deref(), r.target.as_deref()))
            .ne(expected)
            || labels[1].title != "Lee liked your post"
            || labels[1].body != "A new project"
            || labels[3].body != "Hello @reader"
            || labels[3].time != "2026-05-01T00:00:00Z".parse().ok()
            || labels[6].title != "Activity"
        {
            return Err("Incorrect notification category, actor, target, text or time.".into());
        }
        for pages in [samples.document_pages, samples.nested_pages] {
            let mut previous = Vec::new();
            for (page, data) in pages.iter().enumerate() {
                let mut ids = Vec::new();
                for row in snapshot(data)?.rows {
                    let i = row
                        .body
                        .strip_prefix("Item ")
                        .and_then(|n| n.parse::<usize>().ok())
                        .ok_or("Unexpected notification content.")?;
                    if row.kind != Kind::Like
                        || row.actor.as_deref() != Some(&format!("actor{i}"))
                        || row.target.as_deref() != Some(&format!("/reader/status/{}", 1000 + i))
                    {
                        return Err("Notification no longer matches its target.".into());
                    }
                    ids.push(i);
                }
                if ids.len() != 8
                    || !ids.windows(2).all(|pair| pair[0] + 1 == pair[1])
                    || page == 0 && ids[0] != 0
                    || page == 1 && !(ids[0] > previous[0] && previous.contains(&ids[0]))
                    || page == 2 && ids.last() != Some(&31)
                {
                    return Err(format!("Unexpected visible rows on page {page}: {ids:?}"));
                }
                previous = ids;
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
                let _ = self
                    .result
                    .set(Err("Notification fixture timed out.".into()));
            }
            if self.result.get().is_some() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            if !self.web.loading()
                && self.web.path().as_deref() == Some("/notifications")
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

    let script = CASES
        .replace("__PROBE__", &probe_owner("reader", "7"))
        .replace("__ADVANCE__", &advance_owner("reader", "7"))
        .replace("__OTHER__", &advance_owner("other", "7"));
    let result = Rc::new(OnceCell::new());
    let output = result.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_active(false)
            .with_inner_size([420., 160.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline notification check",
        options,
        Box::new(move |frame| {
            let web = webkit::Surface::new(frame)?;
            web.stage();
            web.load_inbox_fixture(FIXTURE);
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
        .ok_or("Notification fixture was interrupted.")?
        .clone()?;
    println!("Offline WebKit notification categories, targets, account guards and paging passed.");
    Ok(())
}
