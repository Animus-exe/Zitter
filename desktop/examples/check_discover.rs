//! Offline Explore, Search and Lists checks. The only WebKit document is synthetic
//! HTML with a nonpersistent data store and a restrictive content policy.
//! cargo run --locked --offline -p zitter --example check_discover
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
    use zitter_api::{
        actions::SearchTab,
        discover::{Kind, Page, Target},
    };

    const FIXTURE: &str = r#"
      <meta http-equiv="x-dns-prefetch-control" content="off">
      <style>
        body { margin: 0 }
        header, aside { position: fixed; top: 0; width: 210px }
        aside { right: 0; height: 60vh; overflow-y: auto }
        main { margin: 0 230px }
        .tile { height: var(--height); display: flex; align-items: center }
        img, video { width: 50px; height: 50px }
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
      <main><section role="region" aria-label="Search results"></section>
        <div role="complementary"><div data-testid="trend">#Sidebar</div></div>
      </main>
      <aside><div style="height:300vh">Unrelated sidebar</div></aside>
    "#;

    // Only replaceState changes the destination. Never follow a link. The
    // fixture's CSP blocks all remote images before inserting media markup.
    const CASES: &str = r#"
      (() => {
        const pages = {__PAGES__};
        const route = path => history.replaceState(null,'',path);
        const assert = (ok, why) => { if (!ok) throw why; };
        const query = '/search?q=Rust%20%2B%20%26%20%23mac';
        const current = query + '&f=live';
        const main = document.querySelector('main'), feed = main.querySelector('section');
        const user = document.querySelector('[data-testid="UserId"]');
        const side = document.querySelector('aside');
        const post = (i, body) => '<article class="tile"><div>' +
          '<a href="/writer">Writer</a><a href="/writer/status/' + i +
          '"><time datetime="2026-05-01T00:00:00Z">1h</time></a>' +
          '<div lang="en">' + body + '</div></div></article>';
        let clicks = 0;
        document.addEventListener('click', event => { event.preventDefault(); clicks++; },true);
        try {
          const policy = document.querySelector('meta[http-equiv="Content-Security-Policy" i]')?.content;
          assert(policy && /img-src data:(?: blob:)?;/.test(policy), 'fixture policy');
          assert(pages.explore.read() === 'null' && pages.latest.more() === 'null', 'home route');
          const sample = (page, path, html) => {
            route(path);
            feed.innerHTML = html;
            const raw = page.read();
            assert(raw.startsWith('{'), page.name + ' results');
            assert(page.more() === 'end' && !window.scrollY, page.name + ' boundary');
            return raw;
          };
          const trend = '<div data-testid="trend"><div>Trending</div>' +
            '<a href="/search?q=%23Swift">#Swift</a><div>12K posts</div></div>';
          const explore = sample(pages.explore, '/explore', trend + trend +
            '<blockquote><div data-testid="trend">#Quote</div></blockquote>' +
            '<div data-testid="trend" hidden>#Hidden</div>');
          route('/explore/tabs/for-you');
          assert(pages.explore.read().startsWith('{') && pages.trending.read() === 'null', 'explore tabs');
          const trending = sample(pages.trending, '/explore/tabs/trending', trend);
          const person = '<div data-testid="UserCell"><a href="/rae">Rae <img alt="🎨"></a>' +
            '<div>@rae</div><div>Artist <img alt="🇦🇺"><img alt="secret" hidden><img alt="painting"></div><button>Follow</button>' +
            '<img src="https://pbs.twimg.com/profile_images/123/offline.jpg"></div>';
          const people = sample(pages.people, '/i/connect_people', person + person);
          const users = sample(pages.users, query + '&f=user', person +
            '<div data-testid="UserCell"><a href="/other">Wrong</a><div>@different</div></div>');
          const top = sample(pages.top, query, post(40,'First post <img alt="👨‍🚀"><img alt="hidden" hidden><img alt="avatar">') + person + post(40,'Duplicate') +
            post(40,'Different handle case').replaceAll('/writer','/Writer') +
            '<blockquote>' + post(41,'Quote') + '</blockquote><div hidden>' + post(42,'Hidden') + '</div>');
          assert(pages.latest.read() === 'null', 'missing filter');
          const media = sample(pages.media, query + '&f=media',
            '<a href="/art/status/71/photo/1"><img src="https://pbs.twimg.com/media/one?name=thumb"></a>' +
            '<a href="/art/status/71/photo/2"><img src="https://pbs.twimg.com/media/two"></a>' +
            '<a href="/art/status/72/video/1"><video poster="https://pbs.twimg.com/ext_tw_video_thumb/72/poster.jpg"></video></a>');
          const banner = '<a href="/i/lists/77">' +
            '<img src="https://pbs.twimg.com/list_banner_img/123/photo?format=jpg"></a>' +
            '<div>Newsroom</div><div>3 members</div><button>Pin</button>';
          const lists = sample(pages.lists, query + '&f=list',
            '<a href="/i/lists/55"><div>Local artists</div><div>12 members</div></a>' +
            '<a href="/i/lists/55">Duplicate</a><a href="/i/lists/00">Malformed</a>' +
            '<div role="link">' + banner + '</div>' +
            '<div role="link">No permalink</div>' +
            '<div role="link"><a href="/i/lists/81" hidden>Hidden</a><div>Missing target</div></div>');

          const listPath = '/i/lists/55', directoryPath = '/i/lists';
          const entry = (id, name) => '<a class="tile" href="/i/lists/' + id +
            '"><div><div>' + name + '</div><div>12 members</div></div></a>';
          feed.setAttribute('aria-label','Discover new Lists');
          feed.innerHTML = '<div role="listitem">' + entry(86,'Suggested') + '</div>';
          for (const [page, path] of [[pages.lists,query+'&f=list'],[pages.directory,directoryPath]]) {
            route(path);
            assert(page.read() === 'null' && page.more() === 'null', page.name + ' only suggestions');
          }
          feed.insertAdjacentHTML('beforeend','<h2>No lists found</h2>');
          assert(pages.directory.read() === 'null' && pages.directory.more() === 'null',
            'unrelated empty marker');
          feed.setAttribute('aria-label','Your Lists');
          feed.innerHTML = '<div role="status">Loading</div><h2>No lists found</h2>';
          assert(pages.directory.read() === 'null' && pages.directory.more() === 'pending',
            'never settle on a stale empty marker while the directory is still loading');
          feed.innerHTML = '<div role="status" aria-label="Loading…">...</div><h2>No lists found</h2>';
          assert(pages.directory.read() === 'null' && pages.directory.more() === 'pending',
            'accessible loading status');
          feed.insertAdjacentHTML('afterend','<section><h2>Discover new Lists</h2>' +
            entry(86,'Suggested') + entry(86,'Duplicate') +
            '<div hidden>' + entry(90,'Hidden') + '</div>' +
            '<div data-testid="placementTracking">' + entry(91,'Sponsored') + '</div>' +
            '<div role="listitem">' + entry(92,'One') + entry(93,'Two') + '</div></section>');
          const privateEmpty = sample(pages.directory,directoryPath,
            '<p>You haven’t created or followed any Lists. When you do, they’ll show up here.</p>');
          assert(JSON.parse(privateEmpty).empty, 'empty directory with suggestions');
          const heading = feed.nextElementSibling.querySelector('h2');
          heading.textContent = 'Who to follow';
          const otherEmpty = pages.directory.read();
          heading.textContent = 'Discover new Lists';
          const directory = sample(pages.directory, directoryPath,
            '<h2>Your Lists</h2>' + entry(55,'Local artists') + entry(55,'Duplicate') +
            '<div role="listitem">' + banner + '</div>' +
            entry('00','Malformed') + entry('42/members','Subroute') +
            entry('42?source=unknown','Query') + entry('42#fragment','Fragment') +
            '<div role="listitem">' + entry(82,'One') + entry(83,'Two') + '</div>' +
            '<a href="https://example.org/i/lists/44">External</a>' +
            '<div hidden>' + entry(87,'Hidden') + '</div>' +
            '<article>' + entry(88,'Embedded') + '</article>' +
            '<div data-testid="placementTracking">' + entry(89,'Sponsored') + '</div>');
          route('/reader/lists');
          const personal = pages.directory.read();
          assert(personal.startsWith('{') && pages.directory.more() === 'end', 'personal lists');
          feed.nextElementSibling.remove();
          feed.setAttribute('aria-label','Lists');
          feed.innerHTML = '<h2>Pinned Lists</h2>' + entry(55,'Local artists') +
            '<h2>Discover new Lists</h2>' + entry(86,'Suggested') +
            '<h2>Your Lists</h2>' + entry(55,'Duplicate') + entry(77,'Newsroom');
          const mixed = JSON.parse(pages.directory.read());
          assert(mixed?.rows.map(r => r.path).join(',') === '/i/lists/55,/i/lists/77',
            'mixed list sections');
          feed.setAttribute('aria-label','Your Lists');
          const noLists = sample(pages.directory,directoryPath,'<h2>No lists found</h2>');

          feed.setAttribute('aria-label','Timeline: Local artists');
          feed.insertAdjacentHTML('afterend','<section><h2>Who to follow</h2>' +
            post(51,'Suggested') + '</section>');
          const list = sample(pages.list, listPath,
            post(42,'A new piece <img alt="🎨">') + post(42,'Duplicate') +
            '<blockquote>' + post(43,'Quote') + '</blockquote>' +
            '<div hidden>' + post(44,'Hidden') + '</div>' +
            '<div data-testid="placementTracking">' + post(45,'Sponsored') + '</div>' +
            '<div role="complementary">' + post(46,'Sidebar') + '</div>' +
            '<a href="/i/lists/66">Another list</a>' + trend + person);
          feed.nextElementSibling.setAttribute('aria-label','Timeline: Another list');
          assert(pages.list.read() === 'null' && pages.list.more() === 'null',
            'ambiguous list timeline');
          feed.nextElementSibling.remove();
          const noPosts = sample(pages.list,listPath,'<h2>No posts found</h2>');
          main.querySelector('[role="complementary"]').remove();
          side.scrollTop = 100;
          const paging = (nested, page, path, label, rejected) => {
            const {read,more} = page;
            route(path);
            feed.setAttribute('aria-label',label);
            const root = nested ? feed : document.scrollingElement;
            const height = nested ? 800 : innerHeight;
            feed.style.setProperty('--height', height / 8 + 'px');
            if (nested) {
              feed.style.height = height + 'px';
              feed.style.overflowY = 'auto';
              main.style.minHeight = '300vh';
            }
            const row = page === pages.directory ? entry : post;
            feed.innerHTML = Array.from({length:32}, (_,i) => row(1000+i, 'Item '+i)).join('');
            const still = () => !window.scrollY && !feed.scrollTop && side.scrollTop === 100;
            const first = read();
            assert(still() && root.scrollHeight >= height * 3 && first.startsWith('{'), page.name + ' initial results');
            for (const wrong of [...rejected, path + '#fragment']) {
              route(wrong);
              assert(read() === 'null' && more() === 'null' && still(), page.name + ' wrong route');
            }
            route(path);
            assert(pages.top.read() === 'null' && pages.top.more() === 'null' && still(), 'stale top results');
            user.textContent = '8';
            assert(read() === 'mismatch' && more() === 'mismatch' && still(), 'changed account ID');
            user.textContent = '7';
            user.after(user.cloneNode(true));
            assert(read() === 'null' && more() === 'null' && still(), 'ambiguous owner ID');
            user.nextElementSibling.remove();
            user.hidden = true;
            assert(read() === 'null' && more() === 'null' && still(), 'missing account ID');
            user.hidden = false;
            const profile = document.querySelector('nav a[href="/reader"]');
            profile.href = '/other';
            user.nextElementSibling.textContent = '@other';
            assert(read() === 'mismatch' && more() === 'mismatch' && still(), 'changed handle');
            profile.href = '/reader';
            user.nextElementSibling.textContent = '@reader';
            main.insertAdjacentHTML('beforebegin','<div role="dialog">Dialog</div>');
            assert(read() === 'null' && more() === 'null' && still(), 'open dialog');
            main.previousElementSibling.remove();
            feed.insertAdjacentHTML('beforebegin','<div role="alert">Could not refresh</div>');
            assert(read() === 'null' && more() === 'null' && still(), 'error state');
            feed.previousElementSibling.remove();
            feed.setAttribute('aria-busy','true');
            assert(more() === 'pending' && still(), 'busy feed');
            feed.removeAttribute('aria-busy');
            assert(more() === 'moved', 'advance');
            const offset = root.scrollTop;
            const second = read();
            assert(offset >= height / 2 && offset < height && root.scrollTop === offset, 'page stride');
            assert(side.scrollTop === 100 && (nested ? !window.scrollY : !feed.scrollTop), 'wrong scroller');
            root.scrollTop = root.scrollHeight;
            const bottom = root.scrollTop;
            assert(bottom > offset && more() === 'end' && root.scrollTop === bottom, 'end of results');
            const last = read();
            root.scrollTop = 0;
            feed.removeAttribute('style');
            main.removeAttribute('style');
            return [first,second,last];
          };
          const directoryPages = paging(true,pages.directory,directoryPath,'Your Lists',
            ['/other/lists','/reader/lists?x=1',listPath,directoryPath+'?q=other',query+'&f=list']);
          const listPages = paging(false,pages.list,listPath,'Timeline: Local artists',
            [directoryPath,'/i/lists/77',listPath+'/members',listPath+'?f=live','/home',current]);
          const wrongSearch = ['/explore','/search?f=live','/search?q=wrong&f=live',query,
            query + '&f=media',current + '&q=other',current + '&f=live'];
          const documentPages = paging(false,pages.latest,current,'Search results',wrongSearch);
          const nestedPages = paging(true,pages.latest,current,'Search results',wrongSearch);
          const {read,more} = pages.latest;
          feed.innerHTML = '<div role="progressbar">Loading</div>';
          assert(read() === 'null' && more() === 'pending', 'loading state');
          feed.innerHTML = '<h2>No results found</h2>';
          const empty = read();
          assert(!clicks && more() === 'end' && side.scrollTop === 100 && !window.scrollY, 'empty state');
          return JSON.stringify({explore,trending,people,users,top,media,lists,documentPages,nestedPages,empty,
            directory,personal,list,noLists,noPosts,directoryPages,listPages,privateEmpty,otherEmpty});
        } catch (error) {
          return typeof error === 'string' ? error : 'fixture evaluation failed';
        }
      })()
    "#;

    fn search(tab: SearchTab) -> Page {
        Page::Search("Rust + & #mac".into(), tab)
    }
    fn script() -> Result<String, String> {
        let mut entries = Vec::new();
        for (name, page) in [
            ("explore", Page::Explore),
            ("trending", Page::Trending),
            ("people", Page::People),
            ("top", search(SearchTab::Top)),
            ("latest", search(SearchTab::Latest)),
            ("users", search(SearchTab::People)),
            ("media", search(SearchTab::Media)),
            ("lists", search(SearchTab::Lists)),
            ("directory", Page::Lists),
            ("list", Page::List("55".into())),
        ] {
            let read = page.probe_owner("reader", "7")?;
            let more = page.advance_owner("reader", "7")?;
            entries.push(format!(
                "{name}:{{name:'{name}',read:()=>({read}),more:()=>({more})}}"
            ));
        }
        Ok(CASES.replace("__PAGES__", &entries.join(",")))
    }

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Samples {
        explore: String,
        trending: String,
        people: String,
        users: String,
        top: String,
        media: String,
        lists: String,
        directory: String,
        personal: String,
        list: String,
        no_lists: String,
        no_posts: String,
        private_empty: String,
        other_empty: String,
        directory_pages: [String; 3],
        list_pages: [String; 3],
        document_pages: [String; 3],
        nested_pages: [String; 3],
        empty: String,
    }
    fn check(raw: &str) -> Result<(), String> {
        let s: Samples = serde_json::from_str(raw).map_err(|_| {
            if raw.len() <= 40 && raw.chars().all(|c| c.is_ascii_alphabetic() || c == ' ') {
                format!("Explore fixture failed at {raw}.")
            } else {
                "Malformed Explore fixture result.".into()
            }
        })?;
        let cards = |page: Page, raw: &str| {
            page.parse(raw, "reader")?
                .ok_or_else(|| "Missing discovery results.".to_owned())
        };
        for (page, data) in [(Page::Explore, s.explore), (Page::Trending, s.trending)] {
            let rows = cards(page, &data)?;
            if rows.len() != 1
                || rows[0].kind != Kind::Trend
                || rows[0].target != Target::Topic("#Swift".into())
            {
                return Err("Unexpected topic or duplicate trend.".into());
            }
        }
        for (page, data) in [
            (Page::People, s.people),
            (search(SearchTab::People), s.users),
        ] {
            let rows = cards(page, &data)?;
            if rows.len() != 1
                || rows[0].kind != Kind::Person
                || rows[0].target != Target::Local("/rae".into())
                || rows[0].title != "Rae 🎨"
                || rows[0].body != "Artist 🇦🇺"
                || rows[0].author.as_ref().and_then(|a| a.avatar.as_deref())
                    != Some("https://pbs.twimg.com/profile_images/123/offline.jpg")
            {
                return Err("Unexpected profile or avatar.".into());
            }
        }
        let top = cards(search(SearchTab::Top), &s.top)?;
        if top.len() != 2
            || top[0].body != "First post 👨‍🚀"
            || top[1].target != Target::Local("/rae".into())
            || top[0].time.is_none()
            || top[0].target != Target::Local("/writer/status/40".into())
        {
            return Err("Unexpected duplicate, hidden or quoted post.".into());
        }
        let with_suggestions = |data: &str| {
            Page::Lists
                .parse_with_suggestions(data, "reader")?
                .ok_or_else(|| "Missing list directory.".to_owned())
        };
        // A suggestion is not a subscription. Both parser entry points
        // must agree that the signed-in account has no lists of its own.
        let (owned, suggestions) = with_suggestions(&s.private_empty)?;
        if !owned.is_empty()
            || !cards(Page::Lists, &s.private_empty)?.is_empty()
            || suggestions.len() != 1
            || suggestions[0].kind != Kind::List
            || suggestions[0].target != Target::List("86".into())
            || suggestions[0].title != "Suggested"
            || Page::Lists
                .parse_with_suggestions(&s.private_empty, "other")
                .is_ok()
        {
            return Err("Suggested lists were missing or mixed with subscriptions.".into());
        }
        let (owned, suggestions) = with_suggestions(&s.other_empty)?;
        if !owned.is_empty()
            || !suggestions.is_empty()
            || !with_suggestions(&s.directory)?.1.is_empty()
            || !with_suggestions(&s.personal)?.1.is_empty()
        {
            return Err("Suggestions leaked across list sections.".into());
        }
        for (page, directory) in [
            (search(SearchTab::Lists), s.lists),
            (Page::Lists, s.directory),
            (Page::Lists, s.personal),
        ] {
            let rows = cards(page, &directory)?;
            if rows.len() != 2
                || rows[0].kind != Kind::List
                || rows[0].target != Target::List("55".into())
                || rows[0].title != "Local artists"
                || !rows[0].body.contains("12 members")
                || rows[1].kind != Kind::List
                || rows[1].target != Target::List("77".into())
                || rows[1].title != "Newsroom"
                || !rows[1].body.contains("3 members")
                || rows[1].body.contains("Pin")
                || rows[1].preview.as_deref()
                    != Some("https://pbs.twimg.com/list_banner_img/123/photo?format=jpg")
            {
                return Err("Unexpected list directory, suggestion or banner.".into());
            }
        }
        let timeline = Page::List("55".into());
        let rows = cards(timeline.clone(), &s.list)?;
        if rows.len() != 1
            || rows[0].kind != Kind::Post
            || rows[0].target != Target::Local("/writer/status/42".into())
            || rows[0].body != "A new piece 🎨"
            || rows[0].time.is_none()
        {
            return Err("Unexpected list timeline or unrelated post.".into());
        }
        if !cards(Page::Lists, &s.no_lists)?.is_empty()
            || !cards(timeline.clone(), &s.no_posts)?.is_empty()
            || Page::Lists.parse(&s.list, "reader").is_ok()
            || Page::List("77".into()).parse(&s.list, "reader").is_ok()
            || timeline.parse(&s.list, "other").is_ok()
        {
            return Err("Unexpected empty list or wrong list owner or ID.".into());
        }
        let media = cards(search(SearchTab::Media), &s.media)?;
        if media.len() != 2
            || media[0].target != Target::Local("/art/status/71".into())
            || media[0].preview.as_deref() != Some("https://pbs.twimg.com/media/one?name=thumb")
            || media[1].target != Target::Local("/art/status/72".into())
            || media[1].preview.as_deref()
                != Some("https://pbs.twimg.com/ext_tw_video_thumb/72/poster.jpg")
        {
            return Err("Media did not resolve to unique original posts.".into());
        }
        let latest = search(SearchTab::Latest);
        if latest.parse(&s.top, "other").is_ok() || !cards(latest.clone(), &s.empty)?.is_empty() {
            return Err("Wrong account or empty-state handling.".into());
        }
        for (page, pages) in [
            (latest.clone(), s.document_pages),
            (latest, s.nested_pages),
            (timeline, s.list_pages),
            (Page::Lists, s.directory_pages),
        ] {
            for (raw, start) in pages.iter().zip([0, 6, 24]) {
                let rows = cards(page.clone(), raw)?;
                if rows.len() != 8
                    || rows.iter().enumerate().any(|(offset, row)| {
                        let i = start + offset;
                        if page == Page::Lists {
                            return row.kind != Kind::List
                                || row.title != format!("Item {i}")
                                || row.target != Target::List((1000 + i).to_string());
                        }
                        row.kind != Kind::Post
                            || row.body != format!("Item {i}")
                            || row.target != Target::Local(format!("/writer/status/{}", 1000 + i))
                    })
                {
                    return Err(format!(
                        "Unexpected visible rows on {page:?} at offset {start}."
                    ));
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
                let _ = self.result.set(Err("Explore fixture timed out.".into()));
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
    let script = script()?;
    let result = Rc::new(OnceCell::new());
    let output = result.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_active(false)
            .with_inner_size([420., 160.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline Explore check",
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
        .ok_or("Explore fixture was interrupted.")?
        .clone()?;
    println!(
        "Offline WebKit Explore, Lists, search filters, account guards, media and paging passed."
    );
    Ok(())
}
