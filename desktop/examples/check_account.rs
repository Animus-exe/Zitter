//! Exercise the account, notification and badge readers using offline
//! fixtures in an ephemeral WKWebView store. No view requests a page.
//! Run on macOS with `cargo run --locked --offline -p zitter --example check_account`.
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
    use eframe::egui;
    use std::{
        cell::OnceCell,
        rc::Rc,
        time::{Duration, Instant},
    };
    use zitter_api::{
        account::{SNAPSHOT, parse_snapshot},
        actions::SearchTab,
        alerts::{self, Badge},
        discover::Page as SearchPage,
        inbox::{self, Kind},
        links::Target,
    };

    const FIXTURE: &str = r#"
        <style>body { font: 17px system-ui; padding: 24px; }</style>
        <a data-testid="AppTabBar_Profile_Link" href="/other" hidden>Hidden profile</a>
        <a data-testid="AppTabBar_Profile_Link" href="/reader">My profile</a>
        <div data-testid="SideNav_AccountSwitcher_Button"><span>Offline Reader</span></div>
        <main data-testid="primaryColumn" hidden>Previous page</main>
        <main data-testid="primaryColumn">
          <header><div role="tablist">
            <span role="tab" aria-selected="false">For You</span>
            <span role="tab" aria-selected="true">Following</span>
          </div></header>
          <article data-testid="tweet">
            <div data-testid="User-Name">
              <a href="/writer"><span>Offline Writer </span><img alt="🇦🇺" width="20" height="20"></a>
              <a href="/writer/status/17"><time datetime="2026-01-01T12:00:00Z">12:00</time></a>
            </div>
            <div data-testid="tweetText">A local test post. <img alt="🌊"><img width="20" height="20" alt="👩🏿‍💻" src="https://abs-0.twimg.com/emoji/v2/svg/1f469-1f3ff-200d-1f4bb.svg"><img alt="1️⃣"><img alt="ordinary image"><img hidden alt="🌵"><img alt="🛑" src="https://example.org/untrusted"><img alt="😶" src="https://abs.twimg.com/emoji/v2/svg/1f4bb.svg"><span style="opacity:0"><img alt="‼️"></span></div>
            <div role="link">
              <div data-testid="User-Name"><a href="/quoted">Another writer</a></div>
              <div data-testid="tweetText">Quoted text</div>
              <div data-testid="videoPlayer">Quoted video must not transfer</div>
              <button data-testid="like" aria-label="45 likes">45</button>
              <a href="/writer/status/17/analytics">888</a>
            </div>
            <button data-testid="reply" aria-label="12 replies">12</button>
            <button data-testid="unlike" aria-label="1,234 likes">1.2K</button>
            <button data-testid="unretweet">4</button>
            <a href="/writer/status/17/analytics" hidden>999</a>
            <a href="/writer/status/18/analytics">100</a>
            <a href="/other/status/17/analytics">200</a>
            <a href="https://example.org/writer/status/17/analytics">300</a>
            <a href="/writer/status/17/analytics" aria-label="14,321 views. View post analytics">14.3K</a>
          </article>
          <article data-testid="tweet">
            <div data-testid="User-Name">
              <a href="/bob">Bob</a>
              <a href="/bob/status/21"><time datetime="2026-01-01T12:01:00Z">12:01</time></a>
            </div>
            <div data-testid="videoPlayer"><span data-testid="gifBadge">GIF</span></div>
            <a href="/bob/status/21/analytics" style="opacity:0">321</a>
            <a href="/bob/status/22/analytics">456</a>
          </article>
          <article data-testid="tweet">
            <div data-testid="User-Name">
              <a href="/bob">Bob</a>
              <a href="/bob/status/19"><time datetime="2026-01-01T12:01:00Z">12:01</time></a>
            </div>
            <blockquote>
              <div data-testid="tweetText">Text only in the quote</div>
              <button data-testid="unlike">1</button>
            </blockquote>
          </article>
          <article data-testid="tweet" style="position:absolute;top:2000px">
            <div data-testid="User-Name">
              <a href="/other">Off screen</a>
              <a href="/other/status/20"><time datetime="2026-01-01T12:02:00Z">12:02</time></a>
            </div>
            <div data-testid="tweetText">Below the current screen</div>
          </article>
          <article hidden data-testid="tweet">
            <div data-testid="User-Name">
              <a href="/writer">Writer</a>
              <a href="/writer/status/18"><time datetime="2026-01-01T12:05:00Z">12:05</time></a>
            </div>
            <div data-testid="tweetText">Hidden posts must be skipped.</div>
          </article>
        </main>"#;

    // Exercise the actual isolated-world readers while switching between
    // local sidebar layouts. There is no signed-in page or network request.
    fn compact_layouts() -> String {
        format!(
            r#"
            (() => {{
              const account = () => JSON.parse({SNAPSHOT})?.account?.handle;
              const badge = () => JSON.parse({})?.handle;
              document.body.innerHTML = `
                <nav>
                  <a href="/home" data-testid="AppTabBar_Home_Link">Home</a>
                  <a href="/notifications">Alerts</a>
                </nav>
                <div data-testid="SideNav_AccountSwitcher_Button"></div>
                <main><article>
                  <a data-testid="AppTabBar_Profile_Link" href="/wrong">Author</a>
                </article></main>`;
              const user = document.querySelector('[data-testid="SideNav_AccountSwitcher_Button"]');
              const nav = document.querySelector('nav');
              const check = name => account() === name && badge() === name;
              user.innerHTML = '<span data-testid="UserAvatar-Container-reader">Avatar</span>';
              if (!check('reader')) return 'icon-only switcher';
              user.innerHTML = '<div>Reader</div><div>@reader</div>';
              if (!check('reader')) return 'expanded switcher';
              nav.insertAdjacentHTML('beforeend', '<a href="/reader/"><span data-testid="AppTabBar_Profile_Link">Profile</span></a>');
              if (!check('reader')) return 'wrapped Profile tab';
              user.innerHTML = '<div>Second account</div><div>@other</div>';
              if (!check(undefined)) return 'account switch in progress';
              nav.lastElementChild.remove();
              user.textContent = '@ambiguous';
              if (!check(undefined)) return 'display name alone';
              user.innerHTML = '<div>Fake</div><div>@messages</div>';
              if (!check(undefined)) return 'reserved route';
              user.innerHTML = '<div>Reader</div><div>@reader</div>';
              nav.firstElementChild.href = 'https://example.org/home';
              if (!check(undefined)) return 'external Home';
              return 'ok';
            }})()"#,
            alerts::SNAPSHOT
        )
    }

    // Production markup need not expose any testing attributes. Exercise
    // the same navigation on Home and Notifications in a hidden local view.
    // load_fixture's CSP blocks network loads for all image/poster URLs.
    fn latest() -> SearchPage {
        SearchPage::Search("rust".into(), SearchTab::Latest)
    }

    // Run inside the same isolated synthetic document as the status
    // fixtures below. All scroll offsets are set on local mock elements.
    const THREAD_VARIANTS: &str = r#"
    {
      const read = () => JSON.parse(home());
      const names = () => read()?.posts.map(row => row.text).join('/') || '';
      const root = '<article style="height:80px"><a href="/writer">Writer</a>' +
        '<a href="/writer/status/2006696907371447506">Now</a><div lang="en">Root</div></article>';
      const reply = (n, label, extra = '', prefix = '') =>
        '<article style="height:80px" ' + extra + '><a href="/sam">Sam</a>' +
        '<a href="/sam/status/20066976623461675' + n + '">Now</a>' + prefix +
        '<div lang="en">' + label + '</div></article>';
      for (const [locale, ad, recommendations] of [
        ['Cronología: Conversación','Anuncio','Descubre más'],
        ['Fil : Conversation','Publicité','Découvrez plus'],
        ['Timeline: Unterhaltung','Anzeige','Mehr entdecken'],
        ['タイムライン：会話','広告','もっと見つける'],
        ['الخط الزمني: المحادثة','إعلان','اكتشف المزيد']
      ]) {
        column.innerHTML = '<div aria-label="' + locale + '"><div role="feed">' + root + reply(21,'Response') +
          reply(22,'Advert','','<span>' + ad + '</span>') +
          reply(23,'Stale','','<div dir="auto">En respuesta a @elsewhere</div>') +
          '<h2>' + recommendations + '</h2>' + reply(24,'Suggestion') + '</div></div>';
        if (names() !== 'Root/Response') errors.push('translated timeline');
      }
      // A localized status and a separately labelled reply list. A control
      // group supplies a reply count even when the button itself is empty.
      column.innerHTML = '<section aria-label="タイムライン: ポスト"><article>' +
        '<a href="/writer">Writer</a><div lang="ja">本体</div>' +
        '<footer><span>午前１１：００</span> · <span>２０２６年１月１日</span></footer>' +
        '<div role="group" aria-label="１２ 件の返信"><button aria-label="返信"></button></div>' +
        '</article></section><h2 id="antworten">Antworten</h2>' +
        '<section role="feed" aria-labelledby="antworten" aria-busy="true">' +
        '<progress></progress></section><section aria-label="Timeline: For you">' +
        reply(25,'Unrelated') + '</section>';
      const feed = column.querySelector('[role="feed"]');
      if (!read()?.thread_pending || names() !== '本体') errors.push('split thread loader');
      feed.removeAttribute('aria-busy');
      feed.innerHTML = reply(26,'Arrived') +
        '<article><a href="/media_user">Media</a><a href="/media_user/status/2006697662346167527/photo/1">' +
        '<img width="60" height="40" src="https://pbs.twimg.com/media/inline.jpg"></a></article>';
      const split = read();
      if (split?.posts.length !== 3 || split.thread_pending || String(split.posts[0].replies) !== '12' ||
          split.posts[1].text !== 'Arrived' || split.posts[2].id !== '2006697662346167527' ||
          split.posts[2].photos.length !== 1) errors.push('split translated conversation');
      feed.innerHTML = '<div aria-label="Timeline: Replies">' + reply(29,'Nested') + '</div>';
      if (names() !== '本体/Nested') errors.push('nested labelled list');
      const stale = column.cloneNode(true);
      column.after(stale);
      if (home() !== 'null') errors.push('multiple primary columns');
      stale.remove();
      column.innerHTML = '<div role="feed" aria-label="Unknown" data-conversation-id="2006696907371447506">' +
        root + reply(28,'Identified') + '</div>';
      if (names() !== 'Root/Identified') errors.push('conversation ID without label');
      column.firstElementChild.removeAttribute('data-conversation-id');
      if (names() !== 'Root') errors.push('unverified local feed');

      const reset = () => {
        column.innerHTML = '<div aria-label="Timeline: Conversation" style="overflow-y:auto;height:160px">' +
          root + reply(30,'First') + '</div>';
        if (names() !== 'Root/First') errors.push('virtual first page');
        return column.firstElementChild;
      };
      const mount = (list, html) => {
        list.innerHTML = '<div style="height:320px"></div>' + html + '<div style="height:320px"></div>';
        list.scrollTop = 320;
      };
      const mention = who => '<div dir="auto">Replying to <a href="/'+who+'">@'+who+'</a></div>';
      const reader = () => globalThis[Symbol.for('dev.zitter.thread-reader')];
      const named = reset();
      if (!Array.from(named.querySelectorAll('article')).every(row => reader()?.anchors?.has(row)))
        errors.push('missing scroll anchors');
      mount(named,reply(31,'By name','',mention('Sam'))+
        reply(32,'By ID','data-reply-to-id="2006697662346167530"',mention('sam')));
      result.paged_names = home();
      const again = read();
      if (again?.posts[0]?.reply_to !== '2006697662346167530') errors.push('repeat sample lost parent');
      mount(named,reply(33,'Ambiguous','',mention('sam')) + reply(34,'Original','',mention('writer')));
      const many = read();
      if (many?.posts.length !== 2 || many.posts[0].reply_to ||
          many.posts[1].reply_to !== '2006696907371447506' || many.thread_ended)
        errors.push('ambiguous older author');
      mount(named,reply(35,'Wrong name','data-reply-to-id="2006697662346167530"',mention('writer')) +
        reply(36,'Wrong ID','data-reply-to-id="2006697662346167511"',mention('sam')));
      if (names()) errors.push('unverified paged parent');
      mount(named,reply(37,'Stale','',mention('sam')));
      named.dataset.conversationId = '998';
      if (home() !== 'null') errors.push('changed conversation identity');
      column.innerHTML = '<section aria-label="Timeline: Post">'+root+'</section>' +
        '<section aria-label="Timeline: Replies">'+reply(30,'Prior')+'</section>';
      if (names() !== 'Root/Prior') errors.push('before replacing separate list');
      const priorList = column.lastElementChild;
      const nextList = priorList.cloneNode(false);
      priorList.replaceWith(nextList);
      nextList.innerHTML = reply(39,'Stale parent','',mention('sam'));
      if (names() !== 'Root' || names() !== 'Root') errors.push('remembered stale list author');
      route('/i/status/2006696907371447506');
      const canonical = reset();
      mount(canonical,reply(38,'Generic route','',mention('writer')));
      if (read()?.posts[0]?.reply_to !== '2006696907371447506') errors.push('lost generic focal identity');
      route('/writer/status/2006696907371447506');

      const ending = reset();
      ending.insertAdjacentHTML('beforeend','<h2>Discover more</h2>');
      if (read()?.thread_ended !== false) errors.push('offscreen recommendation ended conversation');
      mount(ending,'<h2>Replies</h2><button><span>Discover more</span></button>' +
        '<aside><h3>Suggested posts</h3></aside><span>Show more replies</span>' +
        '<section aria-label="Timeline: For you"><h2>Discover more</h2></section>');
      if (read()?.thread_ended !== false) errors.push('reply or control counted as boundary');
      mount(ending,'<div role="progressbar">Loading</div><h2>Discover more</h2>');
      const waiting = read();
      if (!waiting?.thread_pending || waiting.thread_ended) errors.push('end while pending');
      ending.querySelector('[role="progressbar"]').remove();
      result.thread_end = home();
      mount(ending,reply(39,'Recycled'));
      const past = read();
      if (!past?.thread_ended || past.posts.length) errors.push('recycled boundary');
      const terminal = reset();
      mount(terminal,'<div role="status">End of conversation</div>');
      if (read()?.thread_ended !== true) errors.push('missing terminal marker');

      const modal = document.createElement('div');
      modal.setAttribute('role','dialog');
      modal.innerHTML = '<div style="height:160px;overflow-y:auto">'+root+reply(30,'First')+'</div>';
      column.before(modal);
      if (names() !== 'Root/First') errors.push('overlay origin');
      const viewport = modal.firstElementChild;
      mount(viewport,reply(31,'Overlay continuation','',mention('sam')));
      const continued = read();
      if (continued?.posts[0]?.reply_to !== '2006697662346167530' ||
          !reader()?.anchors?.has(viewport.querySelector('article'))) errors.push('overlay continuation');
      const replacement = viewport.cloneNode(false);
      viewport.replaceWith(replacement);
      mount(replacement,reply(32,'Other overlay'));
      if (home() !== 'null') errors.push('replacement overlay list');
      modal.remove();
      const list = reset();
      mount(list,'<div role="progressbar">Loading</div>');
      const pending = read();
      if (!pending?.thread_pending || pending.posts.length) errors.push('virtual loading gap');
      mount(list,reply(31,'Second','data-reply-to-id="2006697662346167530"') + reply(32,'Third'));
      if (names() !== 'Second/Third') errors.push('virtual second page');
      mount(list,reply(33,'Fourth') + reply(34,'Fifth'));
      if (names() !== 'Fourth/Fifth' || names() !== 'Fourth/Fifth') errors.push('virtual third page');
      mount(list,reply(35,'Last') + '<h2>Discover more</h2>' + reply(36,'Recommendation'));
      if (names() !== 'Last' || !read()?.thread_ended ||
          reader()?.anchors?.has(list.querySelectorAll('article')[1])) errors.push('virtual recommendations');
      mount(list,reply(37,'Recycled recommendation'));
      if (names()) errors.push('lost recommendations marker');
      const replaced = reset().cloneNode(false);
      column.replaceChildren(replaced);
      mount(replaced,reply(38,'Different timeline'));
      if (home() !== 'null') errors.push('unverified replacement timeline');
      const switched = reset();
      mount(switched,reply(39,'Wrong route'));
      route('/writer/status/2006696907371447507');
      if (home() !== 'null') errors.push('paged route changed');
      route('/writer/status/2006696907371447506');
      const menu = document.createElement('button');
      menu.dataset.testid = 'SideNav_AccountSwitcher_Button';
      column.before(menu);
      const uid = document.createElement('div');
      uid.dataset.testid = 'UserId';
      uid.textContent = '7';
      menu.prepend(uid);
      const previous = reset();
      mount(previous,reply(40,'Wrong owner'));
      uid.textContent = '8';
      if (home() !== 'null') errors.push('paged account changed');
      menu.remove();
    }
    "#;

    const ANCESTOR_VARIANTS: &str = r#"
    {
      route('/writer/status/50');
      const item = (who, id, data='', marker='') => '<article style="height:23px" '+data+'>' +
        '<a href="/'+who+'">'+who+'</a> <a href="/'+who+'/status/'+id+'">' +
        '<time datetime="2026-01-01T12:00:00Z">Now</time></a> '+marker+
        '<span lang="en">Entry '+id+'</span></article>';
      const show = (html, name='Timeline: Conversation') => {
        column.innerHTML = '<section aria-label="'+name+'">'+html+'</section>';
        return JSON.parse(home());
      };
      const noContext = (html, why, name) => {
        const page = show(html,name);
        if (!page || page.posts[0]?.id !== '50' || page.ancestors.length || page.posts[0].reply_to)
          errors.push(why);
      };
      const replyTo = name => '<span>Replying to <a href="/'+name+'">@'+name+'</a></span> ';
      const writer = item('writer',50);
      const first = item('writer',10);
      const anne = item('anne',20);
      show(item('other',6) + item('al',7) +
        item('anne',20,'data-in-reply-to-status-id="7"','<button aria-label="4 Likes. Unlike">4</button>') +
        item('writer',50,'','<span data-testid="replyingTo">Replying to <a href="/anne/status/20">@anne</a></span>') +
        item('jo',61,'',replyTo('Writer')) + item('sam',62,'data-reply-to-id="61"') +
        item('other',63,'data-reply-to-id="20"'));
      result.ancestry = home();
      const context = globalThis[Symbol.for('dev.zitter.thread-reader')];
      const anchored = Array.from(column.querySelectorAll('article')).filter(el => context?.anchors?.has(el));
      if (anchored.length !== 3 || !anchored[0].querySelector('a[href="/writer/status/50"]'))
        errors.push('ancestor or unrelated scroll anchor');
      const self = show(item('other',6)+first+item('writer',21)+writer);
      if (self?.ancestors.map(p => p.id).join('/') !== '10/21' || self.posts.length !== 1 ||
          self.posts[0].reply_to !== '21' || self.ancestors[1].reply_to !== '10') errors.push('named self-thread');
      const long = show(Array.from({length:10},(_,n) => item('writer',n+1)).join('')+writer);
      if (long?.ancestors.length !== 8 || long.ancestors[0].id !== '3') errors.push('bounded ancestors');
      const matched = show(anne + item('writer',50,'',replyTo('anne')));
      if (matched?.posts[0].reply_to !== '20' || matched.ancestors.length !== 1) errors.push('named parent');
      const outside = show(item('writer',50,'data-reply-to-id="19"'));
      if (outside?.ancestors.length || outside?.posts[0].reply_to !== '19') errors.push('offscreen explicit parent');
      noContext(anne+writer,'unrelated prior author');
      noContext(first+writer,'unverified timeline','Timeline: For you');
      noContext(first+'<h2>More posts</h2>'+writer,'section boundary');
      noContext(first+'<article>Post unavailable</article>'+writer,'missing intermediate status');
      noContext(first+first+writer,'ambiguous parent ID');
      noContext(item('writer',51)+writer,'newer preceding post');
      noContext(item('writer',10,'data-conversation-id="8"')+writer,'different group');
      noContext('<blockquote>'+first+'</blockquote><aside>'+first+'</aside>'+
        item('writer',11,'','<span>Ad</span>')+writer,'ad or quote as parent');
      noContext(anne+item('writer',50,'data-reply-to-id="20" data-in-reply-to-status-id="10"'),
        'conflicting parent IDs');
      noContext(anne+item('writer',50,'data-reply-to-id="20"',replyTo('other')),'conflicting marker author');
      noContext(anne+item('writer',50,'','<span data-testid="replyingTo">'+
        '<a href="/anne/status/20">@someone</a></span>'),'conflicting marker label');
      noContext(anne+item('writer',50,'','<span data-testid="replyingTo">'+
        '<a href="https://example.org/anne/status/20">@anne</a></span>'),'foreign parent link');
      noContext(anne+item('writer',50,'','<blockquote><span data-testid="replyingTo">'+
        '<a href="/anne/status/20">@anne</a></span></blockquote>'),'marker inside a quote');
      const ambiguous = show(writer+item('sam',51)+item('sam',52)+item('jon',53,'',replyTo('sam')));
      if (ambiguous?.posts.length !== 4 || ambiguous.posts[3].reply_to) errors.push('ambiguous reply recipient');
      const selfReply = show(first+writer+item('jon',53,'',replyTo('writer')));
      if (selfReply?.posts.length !== 2 || selfReply.posts[1].reply_to) errors.push('repeated ancestor name');
    }
    "#;

    const PROFILE_TABS: &str = r#"
    {
      const show = (name, tab, content) => {
        route('/' + name + '/' + tab);
        column.innerHTML = '<div id="header"><div><div>Artist</div><div dir="ltr"><span>@'+name+'</span></div></div>' +
          '<a href="/'+name+'/following">1 Following</a> <a href="/'+name+'/followers">3 Followers</a></div>' +
          '<div role="tablist"><a role="tab" aria-selected="false" href="/'+name+'">Posts</a>' +
          '<a role="tab" aria-selected="true" href="/'+name+'/'+tab+'">Selected</a></div>' +
          '<section role="region" aria-label="Timeline: Profile" style="height:200px;overflow-y:auto">'+content+'</section>';
        return column.querySelector('section');
      };
      const post = (handle, id, extra='') => '<article><a href="/'+handle+'">Author</a> ' +
        '<a href="/'+handle+'/status/'+id+'"><time datetime="2026-01-01T12:00:00Z">Now</time></a>' +
        '<div lang="en">Entry '+id+'</div>'+extra+'</article>';
      const invalid = name => { if (home() !== 'null') errors.push(name); };
      const list = show('Writer','with_replies',post('other',21) + post('writer',22,
        '<div data-testid="replyingTo"><a href="/other/status/21">Replying to @other</a></div>') +
        post('writer',23,'<span>Ad</span>'));
      result.replies_tab = home();
      column.querySelector('#header').remove();
      column.querySelector('[role="tablist"]').remove();
      list.innerHTML = '<div style="height:300px"></div>' + post('writer',24) + '<div style="height:300px"></div>';
      list.scrollTop = 300;
      result.more_replies = home();
      profile.href = '/other';
      invalid('changed owner during profile paging');
      profile.href = '/reader';
      invalid('missing initial profile after stale read');

      const liked = post('other',31,'<button aria-label="1 Like. Unlike">1</button>');
      show('Reader','likes',liked + post('sam',32,'<button aria-label="Like">Like</button>') +
        '<aside>'+liked+'</aside><h2>Discover more</h2>'+post('reader',33));
      result.likes_tab = home();
      const selected = column.querySelector('[aria-selected="true"]');
      selected.href = '/reader/with_replies';
      invalid('stale selection on likes');
      selected.href = '/reader/likes';
      column.querySelector('#header span').textContent = '@someone';
      invalid('wrong profile on likes');
      show('writer','likes',liked);
      invalid('another profile likes');
      show('reader','likes',liked);
      route('/reader/likes?query=x');
      invalid('extra profile query');
      route('/reader/likes#anchor');
      invalid('extra profile fragment');
      show('writer','media','<div role="progressbar">Loading</div>');
      invalid('unsettled media');
      show('writer','media','<div data-testid="emptyState">No media</div>');
      result.empty_media = home();
      const image = (src, alt) => '<img width="44" height="40" src="https://pbs.twimg.com/'+src+'" alt="'+alt+'">';
      const photo = image('media/card.jpg?name=small','Sunrise');
      const clip = image('ext_tw_video_thumb/77/pu/img/preview.jpg','Video');
      show('writer','media','<div role="grid">' +
        '<a href="/writer/status/2006696907371447506/photo/1">'+photo+'</a>' +
        '<a href="/Writer/status/2006696907371447506/photo/2">'+image('media/second.jpg','Image')+'</a>' +
        '<div role="gridcell">'+clip+'<a title="Clip" href="/writer/status/2006697159029687507/video/1">Play</a></div>' +
        '<a href="/wrong/status/2006697662346167510/photo/1">'+photo+'</a>' +
        '<a href="/i/status/2006697662346167511/photo/1">'+photo+'</a>' +
        '<a href="https://example.org/writer/status/2006697662346167512/photo/1">'+photo+'</a>' +
        '<blockquote><a href="/writer/status/2006697662346167513">'+photo+'</a></blockquote>' +
        '<div role="gridcell">'+photo+'<a href="/writer/status/2006697662346167514">A</a>' +
          '<a href="/writer/status/2006697662346167515">B</a></div></div>');
      result.media_tab = home();
    }
    "#;

    // These cards share the signed-in Home document. Their targets may only
    // become a search for the displayed text or a matching profile.
    const HOME_SIDEBAR_VARIANTS: &str = r#"
    {
      const rail = document.createElement('div');
      rail.style.cssText = 'position:fixed;top:4px;right:8px;width:245px;font:11px system-ui';
      document.body.append(rail);
      const read = () => JSON.parse(home())?.sidebar;
      const person = '<div role="button"><a href="/sam">' +
        '<img width="16" height="16" src="https://pbs.twimg.com/profile_images/22/a.jpg"></a>' +
        '<a href="/Sam"><span>Sam</span><svg aria-label="Verified account" width="14" height="14"></svg></a>' +
        '<a href="/sam"><span>@sam</span></a><button>Follow</button></div>';
      const topic = '<div role="link"><div>Science · Trending</div><div>#Rust</div>' +
        '<div>12.3K posts</div><button>More</button></div>';
      rail.innerHTML = '<section role="region" aria-label="Timeline: Trending now">' +
        '<h2>What’s happening</h2>' + topic +
        '<a href="/search?q=Melbourne&amp;src=trend_click">Melbourne</a>' +
        '<a href="/search?q=secret">Display mismatch</a>' +
        '<a href="https://example.org/search?q=External">External</a>' +
        '<a href="/search?q=Hidden" style="opacity:0">Hidden</a>' +
        '<a href="/search?q=Ambiguous&amp;q=other">Ambiguous</a>' +
        '<div data-promoted="true">' + topic.replace('#Rust','Advert') + '</div>' +
        '<div style="height:0;overflow:hidden">' + topic.replace('#Rust','Clipped') + '</div>' +
        '<article>' + topic.replace('#Rust','Embedded') + '</article>' +
        '<form>' + topic.replace('#Rust','Input') + '</form></section>' +
        '<aside><h2>Who to follow</h2>' + person +
        person.replaceAll('sam','other').replace('@other','@sam') +
        '<div role="button"><a href="/reader">Reader</a> <span>@reader</span></div>' +
        '<div role="button"><a href="/bob">Bob</a> <span>@bob</span><span>Ad</span></div>' +
        '<div role="button"><a href="/jan">Jan</a> <span>@jan</span><button>Following</button></div>' +
        '</aside>';
      result.sidebar = home();
      const original = rail.innerHTML;
      rail.innerHTML = '<aside><section><h2>Who to follow</h2>' +
        person.replace('role="button"', 'role="link"') +
        '<div role="link"><a href="/jen">Jen</a> <span>@lee</span></div></section></aside>';
      const linked = read();
      if (linked?.suggestions.length !== 1 || linked.suggestions[0].handle !== 'sam') errors.push('linked profile cards');
      Object.defineProperty(rail.querySelector('aside'),'querySelectorAll',{
        value: () => { throw new Error('Unavailable module'); }
      });
      const isolated = JSON.parse(home());
      if (!isolated?.account || isolated.sidebar) errors.push('optional module failure');
      rail.dataset.testid = 'sidebarColumn';
      rail.innerHTML = '<div data-testid="trend"><div>Tech · Trending</div><div>#Swift</div></div>' +
        person.replace('role="button"','data-testid="UserCell"') +
        '<div data-testid="placementTracking"><div data-testid="trend">Sponsored</div></div>';
      const marked = read();
      if (marked?.trends.length !== 1 || marked.trends[0].title !== '#Swift' ||
          marked.suggestions.length !== 1 || marked.suggestions[0].handle !== 'sam') errors.push('marked recommendations');
      const extra = rail.cloneNode(true);
      rail.after(extra);
      if (read()) errors.push('duplicated sidebar');
      extra.remove();
      rail.innerHTML = original;
      rail.setAttribute('aria-hidden','true');
      const stale = read();
      if (stale?.trends.length || stale?.suggestions.length) errors.push('hidden recommendations');
      rail.removeAttribute('aria-hidden');
      const dialog = document.createElement('div');
      dialog.setAttribute('role','dialog');
      dialog.style.cssText = 'position:fixed;top:5px;left:10px';
      dialog.textContent = 'Dialog';
      rail.after(dialog);
      if (read()) errors.push('overlay hides recommendations');
      dialog.remove();
      route('/i/bookmarks');
      if (read()) errors.push('recommendations outside Home');
      route('/home');
      rail.remove();
    }
    "#;

    // A missing avatar must never turn the next post, a menu item, or a
    // suggested account into the signed-in user's picture.
    const OWN_AVATAR_VARIANTS: &str = r#"
    {
      const read = () => JSON.parse(home());
      const src = 'https://pbs.twimg.com/profile_images/2/reader.jpg';
      const face = '<img width="18" height="18" src="' + src + '">';
      const other = face.replace('reader.jpg','other.jpg');
      const badge = '<svg width="16" height="16" aria-label="Verified account"></svg>';
      const check = (name,expected = null) => {
        const account = read()?.account;
        if (account?.handle !== 'reader' || account.avatar !== expected || account.id)
          errors.push('owner image ' + name);
      };
      check('article excluded');
      const icons = document.createElement('span');
      menu.prepend(icons);
      icons.innerHTML = '<span style="opacity:0">' + other + '</span>' +
        '<span role="menu">' + other + '</span>' + face + badge;
      check('active switcher',src);
      if (!read().account.verified || read().posts[0].author.verified) errors.push('account badge scope');
      icons.insertAdjacentHTML('beforeend',other);
      check('ambiguous switcher');
      icons.innerHTML = '<a href="/other">' + other + badge + '</a>';
      check('foreign switcher link');
      if (read().account.verified) errors.push('foreign switcher badge');
      icons.remove();
      const byline = document.querySelectorAll('article a[href="/writer"]')[1];
      byline.insertAdjacentHTML('beforeend',badge);
      if (!read().posts[0].author.verified || read().account.verified) errors.push('semantic byline badge');
      byline.lastElementChild.style.opacity = '0';
      if (read().posts[0].author.verified) errors.push('transparent badge');
      byline.lastElementChild.remove();
      profile.insertAdjacentHTML('afterbegin',face);
      check('profile navigation',src);
      profile.firstElementChild.remove();
      const form = document.createElement('form');
      document.querySelector('main').prepend(form);
      const text = '<div role="textbox" aria-label="Post text" contenteditable="true">Offline</div>';
      form.innerHTML = '<a href="/Reader/">' + face + '</a>' + text;
      check('linked composer',src);
      result.owner_portrait = home();
      form.firstElementChild.href = '/other';
      check('foreign profile');
      form.firstElementChild.href = 'https://example.com/reader';
      check('foreign domain');
      form.innerHTML = face + text;
      check('unattributed image');
      form.innerHTML = '<span data-testid="UserAvatar-Container-reader">' + face + '</span>' + text;
      check('named composer',src);
      form.firstElementChild.style.cssText = 'display:block;overflow:hidden;height:0';
      check('clipped image');
      form.firstElementChild.style.cssText = '';
      form.firstElementChild.dataset.testid = 'UserAvatar-Container-previous';
      check('previous account');
      form.firstElementChild.dataset.testid = 'UserAvatar-Container-reader';
      form.lastElementChild.setAttribute('aria-label','Search');
      check('other editor');
      form.lastElementChild.setAttribute('aria-label','Post text');
      form.insertAdjacentHTML('beforeend',text);
      check('ambiguous composers');
      form.lastElementChild.remove();
      route('/i/bookmarks');
      check('outside Home');
      route('/home');
      form.remove();
    }
    "#;

    fn semantic_layouts() -> String {
        format!(
            r#"
            (() => {{
              const home = () => {SNAPSHOT};
              const badges = () => {badges};
              const inbox = () => {inbox};
              const search = () => {search};
              const route = path => history.replaceState(null, '', path);
              route('/home');
              document.body.innerHTML = `
                <header role="banner">
                  <nav aria-label="Primary">
                    <a role="link" href="/home" aria-label="Home">Home</a>
                    <a role="link" href="/notifications" aria-label="Notifications (3 unread notifications)">
                      <span>3</span><span hidden>90</span>
                    </a>
                    <a role="link" href="/i/chat" aria-label="Chat">Chat</a>
                    <a role="link" href="/reader" aria-label="Profile"><span>Profile</span></a>
                    <a role="link" href="/stale" aria-label="Profile" hidden>Previous</a>
                  </nav>
                  <div role="button" aria-label="Account menu" aria-haspopup="menu">
                    <div><span>Offline Reader </span><img alt="💡"></div><div>@Reader</div>
                  </div>
                </header>
                <main>
                  <div role="tablist"><span role="tab" aria-selected="true">Following</span></div>
                  <section aria-label="Timeline: Following">
                    <article role="article" tabindex="0">
                      <a role="link" href="/writer"><img width="18" height="18" src="https://pbs.twimg.com/profile_images/1/writer.jpg"></a>
                      <a role="link" href="/writer"><span>Writer</span></a>
                      <a role="link" href="/writer/status/12"><time datetime="2026-01-01T12:00:00Z">1h</time></a>
                      <div dir="auto" lang="en"><span>No test IDs</span> <a role="link" href="/writer/status/12/analytics">999</a></div>
                      <a role="link" href="/writer/status/12/photo/1"><img width="40" height="24" src="https://pbs.twimg.com/media/photo.jpg?name=small"></a>
                      <div role="link" tabindex="0">
                        <a role="link" href="/quoted">Quoted author <img alt="🍊"></a>
                        <a role="link" href="/quoted/status/33"><time datetime="2025-12-31T12:00:00Z">Dec 31</time></a>
                        <div lang="en">Quoted text <img alt="🏳️‍🌈"><img alt="diagram"></div>
                        <img width="18" height="18" src="https://pbs.twimg.com/media/quoted.jpg">
                        <video width="18" height="18" preload="none"></video>
                        <button aria-label="89 Likes. Unlike">89</button>
                      </div>
                      <div role="group">
                        <button aria-label="4 Replies. Reply">4</button>
                        <button aria-label="12 Likes. Like">12</button>
                        <div role="button" aria-label="2 Reposts. Undo repost">2</div>
                        <a role="link" href="/writer/status/12/analytics" aria-label="342 views. View post analytics">342</a>
                      </div>
                    </article>
                    <div role="article">
                      <a role="link" href="/bob"><span lang="en">Bob</span></a>
                      <a role="link" href="/bob/status/14"><time datetime="2026-01-01T10:00:00Z">2h</time></a>
                      <video width="40" height="24" preload="none" poster="https://pbs.twimg.com/ext_tw_video_thumb/2/frame.jpg"></video>
                      <blockquote><article><div lang="en">From another post</div></article></blockquote>
                    </div>
                    <article>
                      <a href="/other">Other</a>
                      <a href="/writer/status/15"><time datetime="2026-01-01T09:00:00Z">3h</time></a>
                      <div lang="en">A mention of <a href="/writer">@writer</a> is not a byline.</div>
                    </article>
                  </section>
                </main>`;
              const result = {{home: home(), badges: badges()}};
              const menu = document.querySelector('[aria-label="Account menu"]');
              const nav = document.querySelector('nav');
              const profile = nav.querySelector('[href="/reader"]');
              const errors = [];
              {OWN_AVATAR_VARIANTS}
              {HOME_SIDEBAR_VARIANTS}
              const recycling = document.querySelector('article');
              recycling.querySelectorAll = () => {{ throw new Error('recycled card'); }};
              const neighbors = JSON.parse(home())?.posts;
              delete recycling.querySelectorAll;
              if (!neighbors?.some(p => p.id === '14') || neighbors.some(p => p.id === '12'))
                errors.push('recycled Home card broke adjacent posts');
              const reject = reason => {{
                if (home() !== 'null' || badges() !== 'null') errors.push(reason);
              }};
              const paintBehind = img => {{
                const layer = document.createElement('span');
                const box = document.createElement('span');
                box.style.cssText = 'display:inline-block;position:relative;width:' +
                  img.width + 'px;height:' + img.height + 'px';
                img.replaceWith(box);
                box.append(layer, img);
                layer.style.cssText = img.style.cssText = 'position:absolute;inset:0';
                layer.style.backgroundImage = 'url("' + img.src + '")';
                img.style.opacity = '0';
                return layer;
              }};
              const writerImage = document.querySelector('article img');
              const writerLayer = paintBehind(writerImage);
              menu.insertAdjacentHTML('afterbegin',
                '<img width="16" height="16" src="https://pbs.twimg.com/profile_images/2/reader.jpg">');
              const readerImage = menu.firstElementChild;
              paintBehind(readerImage);
              const painted = JSON.parse(home());
              if (painted?.account?.avatar !== readerImage.src ||
                  painted?.posts[0]?.author?.avatar !== writerImage.src) errors.push('painted Home avatars');
              const writerAvatar = () => JSON.parse(home()).posts[0].author.avatar;
              const writerAnchor = writerImage.closest('a');
              writerImage.parentElement.setAttribute('aria-hidden','true');
              if (writerAvatar() !== writerImage.src) errors.push('decorative linked avatar');
              const writerRow = writerAnchor.closest('article');
              writerRow.style.transform = 'translateY(-' + (writerImage.getBoundingClientRect().bottom + 4) + 'px)';
              if (writerImage.getBoundingClientRect().bottom > 0 || writerAvatar() !== writerImage.src)
                errors.push('partly visible post lost linked avatar');
              writerImage.parentElement.style.transform = 'translateY(-500px)';
              if (writerAvatar()) errors.push('avatar outside its post');
              writerImage.parentElement.style.transform = '';
              writerAnchor.href = '/someone_else';
              if (writerAvatar()) errors.push('clipped avatar from another account');
              writerRow.style.transform = '';
              if (writerAvatar()) errors.push('different linked avatar');
              writerAnchor.href = '/writer';
              writerAnchor.hidden = true;
              if (writerAvatar()) errors.push('unpainted linked avatar');
              writerAnchor.hidden = false;
              writerImage.parentElement.removeAttribute('aria-hidden');
              writerLayer.style.left = '5px';
              if (writerAvatar()) errors.push('misaligned avatar');
              writerLayer.style.left = '0';
              writerLayer.style.visibility = 'hidden';
              if (writerAvatar()) errors.push('hidden avatar');
              writerLayer.style.visibility = '';
              writerLayer.style.backgroundImage = 'url("' + readerImage.src + '")';
              if (writerAvatar()) errors.push('mismatched avatar');
              writerImage.src = 'https://example.org/profile_images/1/writer.jpg';
              writerLayer.style.backgroundImage = 'url("' + writerImage.src + '")';
              if (writerAvatar()) errors.push('off-site painted avatar');
              readerImage.parentElement.remove();
              menu.lastElementChild.textContent = '@other';
              reject('profile and account menu disagree');
              menu.remove();
              if (JSON.parse(home())?.account?.handle !== 'reader') errors.push('compact Profile link');
              profile.href = 'https://example.org/reader';
              reject('off-site Profile link');
              profile.href = '/reader';
              const alerts = nav.querySelector('[href="/notifications"]');
              nav.after(alerts);
              reject('Notifications outside the primary navigation');
              nav.append(alerts);
              profile.remove();
              reject('post author alone');
              nav.append(profile);
              // In the production layout the timestamp is a plain span.
              // An outer ARIA container groups a semantic article. A real
              // ARIA post can itself contain a quoted semantic article.
              document.querySelector('main').innerHTML = `
                <div role="article"><a href="/writer/status/2006696907371447506" tabindex="-1"></a>
                  <div lang="en"><article role="link">
                  <a role="link" href="/writer"><span lang="en">Writer</span></a>
                  <a role="link" href="/writer/status/2006696907371447506?s=20"><span>2h</span></a>
                  <div dir="auto" lang="en">A link to <a href="/writer/status/2006697662346167509">another post</a></div>
                </article></div></div>
                <div role="article">
                  <a href="/bob">Bob</a><a href="/i/web/status/2006697159029687507"><span>1h</span></a>
                  <div lang="en">Another post</div>
                  <article><a href="/quoted">Quoted</a><a href="/quoted/status/2006697662346167509">Now</a>
                    <div lang="en">Quote text</div><button aria-label="Unlike">3</button></article>
                </div>
                <article>
                  <a href="/pat">Pat</a><div lang="en">No byline timestamp</div>
                  <div role="group"><a href="/pat/status/2006697410687927508/analytics">23</a></div>
                </article>
                <article>
                  <a href="/lee">Lee</a><a href="/wrong/status/2006697662346167509"><span>Now</span></a>
                  <div lang="en">Byline mismatch</div>
                </article>
                <article>
                  <a href="/sam">Sam</a>
                  <div lang="en"><a href="/sam/status/2006697662346167509">A body link is not a timestamp</a></div>
                </article>`;
              result.wrapped = home();
              route('/search?q=rust&f=live');
              result.search = search();
              route('/search?q=other&f=live');
              if (search() !== 'null') errors.push('stale search query');
              route('/writer/status/2006696907371447506');
              document.body.insertAdjacentHTML('beforeend', `
                <div role="dialog" style="position:fixed;top:50px;left:12px">
                  <div role="article"><article>
                    <a href="/writer">Writer</a><a href="/writer/status/2006696907371447506"><span>January 1</span></a>
                    <div lang="en">Full post inside the dialog</div>
                  </article></div>
                  <article><a href="/sam">Sam</a><a href="/sam/status/2006697662346167509">1h</a>
                    <div lang="en">A reply</div></article>
                </div>`);
              result.thread = home();
              route('/bob/status/2006697159029687507');
              if (home() !== 'null') errors.push('stale thread overlay');
              route('/writer/status/2006696907371447506');
              nav.hidden = true;
              if (home() !== 'null') errors.push('unverified overlay owner');
              nav.hidden = false;
              document.querySelector('[role="dialog"]').remove();
              const column = document.querySelector('main');
              // A focused status need not have a link or a <time>. A selected
              // conversation can contain ancestors, ads and a second timeline.
              column.innerHTML = `
                <section aria-label="Timeline: Conversation">
                  <article><a href="/older">Older</a><a href="/older/status/2006696807371447506">1h</a>
                    <div lang="en">This was the parent</div></article>
                  <div role="article"><article>
                    <a href="/Writer">Writer</a>
                    <div lang="en">The selected post <a href="/Writer/status/2006697410687927508">another link</a></div>
                    <div dir="auto"><span>11:00 AM</span> · <span>Jan 1, 2026</span></div>
                    <div role="group" aria-label="1,201 replies, 19 reposts"><button aria-label="Reply">1K</button></div>
                  </article></div>
                  <div role="progressbar">Loading replies</div>
                </section>`;
              result.loading = home();
              const conversation = column.querySelector('section');
              conversation.querySelector('[role="progressbar"]').remove();
              conversation.insertAdjacentHTML('beforeend',`
                <article><a href="/sam">Sam</a><a href="/sam/status/2006697662346167509">Now</a>
                  <div lang="en">First actual reply</div><button aria-label="Replies: 4">4</button></article>
                <article data-reply-to-id="2006697662346167509"><a href="/kai">Kai</a>
                  <a href="/kai/status/2006697662346167510">Now</a>
                  <img width="50" height="32" src="https://pbs.twimg.com/media/response.jpg"></article>
                <article><a href="/ad1">Brand</a><a href="/ad1/status/2006697662346167511">Now</a>
                  <span>Ad</span><div lang="en">Promoted post</div></article>
                <article data-in-reply-to-status-id="777"><a href="/other">Other</a>
                  <a href="/other/status/2006697662346167512">Now</a><div lang="en">Unrelated reply</div></article>
                <article><a href="/other">Other</a><a href="/other/status/2006697662346167513">Now</a>
                  <div dir="auto">Replying to <a href="/unrelated">@unrelated</a></div><div lang="en">Different thread</div></article>
                <article data-conversation-id="777"><a href="/other">Other</a>
                  <a href="/other/status/2006697662346167514">Now</a><div lang="en">Other conversation</div></article>
                <h2>Discover more</h2>
                <article><a href="/more">More</a><a href="/more/status/2006697662346167515">Now</a>
                  <div lang="en">Recommendation</div></article>
                <div role="progressbar">Loading unrelated recommendations</div>`);
              result.conversation = home();
              column.innerHTML = `
                <article><a href="/writer">Writer</a>
                  <img width="50" height="36" src="https://pbs.twimg.com/media/original.jpg">
                  <time datetime="2026-01-01T12:00:00Z">Jan 1</time>
                  <button aria-label="2 replies">Reply</button></article>
                <article><a href="/alex">Alex</a><a href="/alex/status/2006697662346167510">Now</a>
                  <div data-testid="replyingTo">Replying to <a href="/writer/status/2006696907371447506">@writer</a></div>
                  <div lang="en">Explicit reply</div></article>
                <article><a href="/other">Other</a><a href="/other/status/2006697662346167512">Now</a>
                  <div lang="en">No thread evidence</div></article>`;
              result.photo_thread = home();
              // WebKit uses either a labelled region or a plain labelled
              // wrapper. The status can be above a scrolled, clipped pane.
              for (const markup of ['role="region" aria-label="Timeline: Conversation"',
                  'aria-label="Timeline: Conversation"', 'aria-label="Timeline: Post"']) {{
                column.innerHTML = '<div style="height:150px;overflow-y:auto" ' + markup + '>' +
                  '<article style="height:75px"><a href="/writer">Writer</a>' +
                  '<a href="/writer/status/2006696907371447506">Now</a><div lang="en">Original</div></article>' +
                  Array.from({{length:5}},(_,i) => '<article style="height:75px"><a href="/sam">Sam</a>' +
                    '<a href="/sam/status/200669766234616752'+i+'">Now</a><div lang="en">Reply '+i+'</div></article>').join('') +
                  '<div style="height:75px"><span>Discover more</span></div>' +
                  '<article style="height:180px"><a href="/ad4">Account</a>' +
                  '<a href="/ad4/status/2006697662346167528">Now</a><div lang="en">Recommendation</div></article></div>';
                const scroller = column.firstElementChild;
                const texts = () => JSON.parse(home())?.posts?.map(p => p.text).join('/') || '';
                if (texts() !== 'Original/Reply 0') errors.push('initial thread clipping');
                scroller.scrollTop = 150;
                if (texts() !== 'Reply 1/Reply 2') errors.push('paged thread replies');
                scroller.scrollTop = scroller.scrollHeight;
                if (texts()) errors.push('paged recommendations');
              }}
              {THREAD_VARIANTS}
              {ANCESTOR_VARIANTS}
              route('/Writer');
              column.innerHTML = `
                <div><h2><span>River Park </span><img alt="🎶"></h2><div>23.4K posts</div></div>
                <a href="/writer/header_photo"><img width="120" height="40" src="https://pbs.twimg.com/profile_banners/37/22/1500x500"></a>
                <a href="/WRITER/photo"><img width="36" height="36" src="https://pbs.twimg.com/profile_images/123/artist_400x400.jpg"></a>
                <div data-testid="UserName" hidden><span>Hidden</span><div>@stale</div></div>
                <div id="identity" data-testid="UserName">
                  <div><span>River Park </span><img alt="🎶"><svg width="14" height="14" data-testid="icon-verified"></svg></div>
                  <div>@writer</div>
                  <span data-testid="userFollowIndicator">Follows you</span>
                </div>
                <div data-testid="UserDescription"><span>Open studio</span> <img alt="🎹"><img alt="Sheet music"><img alt="🤫" aria-hidden="true"></div>
                <div><span data-testid="UserLocation">Sydney</span> <span data-testid="UserJoinDate">Joined May 2020</span></div>
                <a data-testid="UserUrl" href="https://t.co/Example" title="https://example.org/music">example.org/mu…</a>
                <a data-testid="UserUrl" hidden href="https://hidden.example.org/">hidden.example.org</a>
                <a href="/writer/following">0 Following</a>
                <a href="/Writer/verified_followers"><span>4.7K</span> Followers</a>
                <a href="https://example.org/writer/followers">9999 Followers</a>
                <article><div data-testid="UserName">Other user<div>@other</div></div>
                  <div data-testid="UserDescription">Unrelated bio</div>
                  <a data-testid="UserUrl" href="https://wrong.example.org/">wrong.example.org</a>
                  <a href="/writer/following">88 Following</a>
                </article>`;
              result.artist = home();
              const portrait = column.querySelector('img[src*="/profile_images/"]');
              const banner = column.querySelector('img[src*="/profile_banners/"]');
              paintBehind(portrait);
              paintBehind(banner);
              const artwork = JSON.parse(home()).profile;
              if (artwork.avatar !== portrait.src || artwork.banner !== banner.src)
                errors.push('painted profile artwork');
              portrait.parentElement.style.opacity = '0';
              banner.hidden = true;
              const hiddenArt = JSON.parse(home()).profile;
              if (hiddenArt.avatar || hiddenArt.banner) errors.push('hidden profile artwork');
              column.querySelector('h2').textContent = 'Stale profile';
              if (JSON.parse(home()).profile.post_count) errors.push('stale profile total');
              column.querySelector('a[data-testid="UserUrl"]').insertAdjacentHTML('afterend',
                  '<a data-testid="UserUrl" href="https://other.example.org/">other.example.org</a>');
              if (JSON.parse(home()).profile.website) errors.push('ambiguous profile URL');
              const identity = document.getElementById('identity');
              identity.innerHTML = '<div>@writer</div><div>@wrong</div>';
              if (home() !== 'null') errors.push('misleading profile display name');
              identity.innerHTML = '<div>Right</div><div>@writer</div>';
              column.append(identity.cloneNode(true));
              if (home() !== 'null') errors.push('ambiguous profile header');
              column.innerHTML = `
                <div><div><span>Independent Artist</span></div><div dir="ltr"><span>@WRITER</span></div></div>
                <div dir="auto" lang="en">New music</div>
                <div><span>Joined January 2024</span></div>
                <a href="/writer/following">3 Following</a>
                <a href="/writer/followers">11 Followers</a>`;
              result.semantic_artist = home();
              {PROFILE_TABS}
              route('/home');
              column.innerHTML = `
                <article><a href="/writer">Writer</a>
                  <a href="/writer/status/81"><time datetime="2026-01-01T12:00:00Z">Now</time></a>
                  <div lang="en"><img width="20" height="20" alt="👩🏿‍💻"> Café @plain
                    <a href="https://example.org/reading"><span>example.org/</span>re…</a>
                    <a href="https://t.co/X9" title="https://example.org/recipe">example.org/re…</a><br>
                    <a href="/sam"><span>@</span>sam</a>
                    <a href="https://t.co/Post12" title="https://x.com/lee/status/123">x.com/lee/status/12…</a>
                    <a href="/hashtag/Rust">#Rust</a>
                    <button><a href="/hiddencontrol">@hiddencontrol</a></button>
                    <span style="opacity:0"><a href="/invisible">@invisible</a></span>
                    <blockquote><a href="/quoted">@quoted</a></blockquote>
                    <span role="link"><a href="/nested">@nested</a></span>
                    <a href="/mismatch">@other</a>
                    <a href="https://example.org/wrong">https://example.com</a>
                    <a href="javascript:void(0)">@unsafe</a>
                    <span style="display:block;height:0;overflow:hidden"><a href="/clipped">@clipped</a></span>
                    <a href="https://t.co/Card" title="https://name:synthetic@example.com/card">example.com/card</a>
                    <a href="/real">@real</a></div>
                </article>
                <article><a href="/writer">Writer</a>
                  <a href="/writer/status/82"><time datetime="2026-01-02T12:00:00Z">Now</time></a>
                  <div data-testid="tweetText" style="display:none">@hiddenroot</div>
                </article>`;
              result.post_links = home();
              if (result.post_links.includes('hiddencontrol') || result.post_links.includes('invisible') ||
                  result.post_links.includes('javascript:') || result.post_links.includes('/clipped') ||
                  result.post_links.includes('synthetic') || result.post_links.includes('hiddenroot'))
                errors.push('hidden or unsupported anchor escaped the local reader');
              route('/i/bookmarks');
              column.innerHTML = `
                <article><a href="/writer">Artist</a>
                  <a href="/writer/status/57"><time datetime="2026-01-01T12:00:00Z">1h</time></a>
                  <div lang="en">Saved post</div>
                  <blockquote><button aria-label="Bookmark">Quoted button</button></blockquote>
                  <button id="mark" aria-label="Bookmark" aria-pressed="true">Toggle</button>
                </article>`;
              result.bookmarks = home();
              const mark = document.getElementById('mark');
              const saved = () => JSON.parse(home())?.posts?.[0]?.bookmarked;
              mark.setAttribute('aria-pressed', 'false');
              if (saved() !== false) errors.push('removed bookmark');
              mark.setAttribute('data-testid', 'removeBookmark');
              if (saved() !== null) errors.push('conflicting bookmark');
              mark.removeAttribute('aria-pressed');
              mark.setAttribute('aria-label', 'Remove Bookmark');
              if (saved() !== true) errors.push('remove bookmark');
              mark.after(mark.cloneNode(true));
              if (saved() !== null) errors.push('ambiguous bookmark');
              route('/notifications');
              // The route can change before the previous column unmounts.
              // Only trust semantic articles once the inbox is identifiable.
              if (inbox() !== 'null') errors.push('stale bookmark rows in notifications');
              document.querySelector('main').innerHTML = `
                <h1>Notifications</h1>
                <article role="article"><a role="link" href="/sam">Sam</a> followed you</article>
                <article>
                  <a role="link" href="/jane">Jane</a>
                  <a role="link" href="/jane/status/57"><time datetime="2026-01-01T12:00:00Z">1h</time></a>
                  <div lang="en">Hello @reader <img alt="👨‍👩‍👧‍👦"><img alt="caption"></div>
                  <blockquote><article>Quoted author</article></blockquote>
                </article>`;
              result.inbox = inbox();
              profile.href = '/other';
              if (inbox() !== 'mismatch') errors.push('wrong inbox owner');
              // A later WebKit evaluation must be able to page this same
              // list after all of its individual cards have been recycled.
              profile.href = '/reader';
              route('/writer/status/2006696907371447506');
              column.innerHTML = '<div role="region" aria-label="Timeline: Conversation" style="height:160px;overflow-y:auto">' +
                '<article><a href="/writer">Writer</a><a href="/writer/status/2006696907371447506">Now</a>' +
                '<div lang="en">Original</div></article></div>';
              if (JSON.parse(home())?.posts?.[0]?.text !== 'Original') errors.push('separate sample seed');
              result.errors = errors;
              return JSON.stringify(result);
            }})()"#,
            badges = alerts::SNAPSHOT,
            inbox = inbox::probe("reader"),
            search = latest().probe("reader").unwrap(),
        )
    }

    fn check_semantic(raw: &str) -> Result<(), Box<dyn std::error::Error>> {
        #[derive(serde::Deserialize)]
        struct Readings {
            home: String,
            owner_portrait: String,
            sidebar: String,
            badges: String,
            inbox: String,
            wrapped: String,
            artist: String,
            semantic_artist: String,
            replies_tab: String,
            more_replies: String,
            likes_tab: String,
            empty_media: String,
            media_tab: String,
            post_links: String,
            bookmarks: String,
            search: String,
            thread: String,
            paged_names: String,
            thread_end: String,
            ancestry: String,
            loading: String,
            conversation: String,
            photo_thread: String,
            errors: Vec<String>,
        }
        let cases: Readings = serde_json::from_str(raw)?;
        assert!(cases.errors.is_empty(), "{:?}", cases.errors);
        let portrait = parse_snapshot(&cases.owner_portrait)?;
        assert_eq!(portrait.account.handle, "reader");
        assert_eq!(portrait.account.id, "");
        assert_eq!(
            portrait.account.avatar.as_deref(),
            Some("https://pbs.twimg.com/profile_images/2/reader.jpg")
        );
        let recommendations = parse_snapshot(&cases.sidebar)?;
        assert_eq!(
            recommendations.posts.len(),
            parse_snapshot(&cases.home)?.posts.len()
        );
        let sidebar = recommendations.sidebar;
        assert_eq!(
            sidebar
                .trends
                .iter()
                .map(|t| t.query.as_str())
                .collect::<Vec<_>>(),
            ["#Rust", "Melbourne"]
        );
        assert_eq!(
            sidebar.trends[0].category.as_deref(),
            Some("Science · Trending")
        );
        assert_eq!(sidebar.trends[0].posts.as_deref(), Some("12.3K posts"));
        assert_eq!(sidebar.suggestions.len(), 1);
        let person = &sidebar.suggestions[0];
        assert_eq!(
            (person.name.as_str(), person.handle.as_str()),
            ("Sam", "sam")
        );
        assert!(person.verified && person.avatar.is_some());
        let linked = parse_snapshot(&cases.post_links)?.posts.remove(0);
        assert!(linked.text.starts_with("👩🏿‍💻 Café @plain"));
        assert!(linked.text.contains("example.org/re…\n@sam"));
        let anchors: Vec<_> = linked
            .links
            .iter()
            .map(|link| (&linked.text[link.range.clone()], link.target.clone()))
            .collect();
        assert_eq!(
            anchors,
            [
                ("@plain", Target::Profile("plain".into())),
                (
                    "example.org/re…",
                    Target::Web("https://example.org/reading".into())
                ),
                (
                    "example.org/re…",
                    Target::Web("https://example.org/recipe".into())
                ),
                ("@sam", Target::Profile("sam".into())),
                (
                    "x.com/lee/status/12…",
                    Target::Post("/lee/status/123".into())
                ),
                ("#Rust", Target::Search("#Rust".into())),
                ("example.com/card", Target::Web("https://t.co/Card".into())),
                ("@real", Target::Profile("real".into())),
            ]
        );
        let artist = parse_snapshot(&cases.artist)?;
        assert!(artist.posts.is_empty());
        assert_eq!(artist.account.handle, "reader");
        let profile = artist.profile.ok_or("No recognized profile header.")?;
        assert_eq!(profile.author.handle, "writer");
        assert_eq!(profile.author.name, "River Park 🎶");
        assert!(profile.author.verified && profile.author.avatar.is_some());
        assert_eq!(
            profile.banner.as_deref(),
            Some("https://pbs.twimg.com/profile_banners/37/22/1500x500")
        );
        assert_eq!(profile.bio.as_deref(), Some("Open studio 🎹"));
        assert_eq!(profile.post_count.as_deref(), Some("23.4K"));
        assert!(profile.follows_you);
        let website = profile.website.ok_or("No recognized profile website.")?;
        assert_eq!(website.label, "example.org/mu…");
        assert_eq!(
            website.target,
            Target::Web("https://example.org/music".into())
        );
        assert_eq!(profile.location.as_deref(), Some("Sydney"));
        assert_eq!(profile.joined.as_deref(), Some("Joined May 2020"));
        assert_eq!(profile.followers.as_deref(), Some("4.7K"));
        assert_eq!(profile.following.as_deref(), Some("0"));
        let semantic = parse_snapshot(&cases.semantic_artist)?
            .profile
            .ok_or("Missing semantic profile.")?;
        assert_eq!(semantic.author.name, "Independent Artist");
        assert_eq!(semantic.bio.as_deref(), Some("New music"));
        assert_eq!(semantic.joined.as_deref(), Some("Joined January 2024"));
        let replies = parse_snapshot(&cases.replies_tab)?;
        assert_eq!(replies.posts.len(), 1);
        assert_eq!(replies.posts[0].id, "22");
        assert_eq!(replies.posts[0].reply_to.as_deref(), Some("21"));
        let more = parse_snapshot(&cases.more_replies)?;
        assert!(more.profile.is_none());
        assert_eq!(more.posts[0].id, "24");
        let likes = parse_snapshot(&cases.likes_tab)?;
        assert_eq!(likes.posts.len(), 1);
        assert_eq!(likes.liked, ["31"]);
        let empty = parse_snapshot(&cases.empty_media)?;
        assert!(empty.profile.is_some() && empty.posts.is_empty());
        let media = parse_snapshot(&cases.media_tab)?;
        assert_eq!(media.posts.len(), 2);
        assert_eq!(media.media_tiles.len(), 2);
        assert_eq!(media.posts[0].photos.len(), 2);
        assert_eq!(media.posts[0].text, "Sunrise");
        assert_eq!(media.posts[1].text, "Clip");
        assert_eq!(
            media.posts[1]
                .video
                .as_ref()
                .and_then(|v| v.poster.as_deref()),
            Some("https://pbs.twimg.com/ext_tw_video_thumb/77/pu/img/preview.jpg")
        );
        let marks = parse_snapshot(&cases.bookmarks)?;
        assert_eq!(marks.bookmarked, ["57"]);
        assert_eq!(marks.bookmark_known, ["57"]);
        assert!(marks.profile.is_none());
        let page = parse_snapshot(&cases.home)?;
        assert_eq!(page.account.handle, "reader");
        assert_eq!(page.account.name, "Offline Reader 💡");
        assert_eq!(page.home_tab.as_deref(), Some("Following"));
        assert_eq!(page.posts.len(), 2);
        let photo = &page.posts[0];
        assert_eq!(photo.id, "12");
        assert_eq!(photo.text, "No test IDs 999");
        assert_eq!(photo.author.handle, "writer");
        let quote = photo.quote.as_ref().ok_or("Missing quoted author.")?;
        assert_eq!(quote.author.name, "Quoted author 🍊");
        assert_eq!(quote.text, "Quoted text 🏳️‍🌈");
        assert_eq!(
            photo.author.avatar.as_deref(),
            Some("https://pbs.twimg.com/profile_images/1/writer.jpg")
        );
        assert_eq!(
            photo.photos,
            ["https://pbs.twimg.com/media/photo.jpg?name=small"]
        );
        assert!(photo.video.is_none());
        assert_eq!((photo.replies, photo.likes, photo.reposts), (4, 12, 2));
        assert_eq!(photo.views, Some(342));
        assert_eq!(page.like_known, ["12"]);
        assert!(page.liked.is_empty());
        assert_eq!(page.reposted, ["12"]);
        let clip = &page.posts[1];
        assert_eq!(clip.id, "14");
        assert!(clip.text.is_empty());
        assert_eq!(
            clip.video.as_ref().and_then(|v| v.poster.as_deref()),
            Some("https://pbs.twimg.com/ext_tw_video_thumb/2/frame.jpg")
        );
        let badges = alerts::parse_snapshot(&cases.badges)?;
        assert_eq!(badges.handle, "reader");
        assert_eq!(badges.notifications, Some(Badge::Count(3)));
        assert_eq!(badges.chat, Some(Badge::Count(0)));
        let inbox = inbox::parse_snapshot(&cases.inbox, "reader")?
            .ok_or("Missing semantic notifications.")?;
        assert_eq!(inbox.rows.len(), 2);
        assert_eq!(inbox.rows[0].kind, Kind::Follow);
        assert_eq!(inbox.rows[1].kind, Kind::Mention);
        assert_eq!(inbox.rows[1].target.as_deref(), Some("/jane/status/57"));
        assert_eq!(inbox.rows[1].body, "Hello @reader 👨‍👩‍👧‍👦");
        let wrapped = parse_snapshot(&cases.wrapped)?;
        let ids: Vec<_> = wrapped.posts.iter().map(|post| post.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "2006696907371447506",
                "2006697159029687507",
                "2006697410687927508"
            ]
        );
        assert_eq!(
            wrapped.posts[0].created_at.to_rfc3339(),
            "2026-01-01T12:00:00+00:00"
        );
        assert_eq!(wrapped.posts[0].text, "A link to another post");
        assert_eq!(wrapped.posts[1].text, "Another post");
        assert!(wrapped.like_known.is_empty());
        assert_eq!(wrapped.posts[2].views, Some(23));
        let search = latest()
            .parse(&cases.search, "reader")?
            .ok_or("Missing search rows.")?;
        assert_eq!(search.len(), wrapped.posts.len());
        for (row, post) in search.iter().zip(&wrapped.posts) {
            assert_eq!(row.body, post.text);
            assert_eq!(row.time, Some(post.created_at));
        }
        let thread = parse_snapshot(&cases.thread)?;
        assert_eq!(thread.path, "/writer/status/2006696907371447506");
        assert_eq!(thread.posts.len(), 2);
        assert_eq!(thread.posts[0].text, "Full post inside the dialog");
        assert_eq!(thread.posts[1].text, "A reply");
        let paged = parse_snapshot(&cases.paged_names)?;
        assert!(!paged.thread_ended && paged.ancestors.is_empty());
        assert_eq!(paged.posts.len(), 2);
        for reply in paged.posts {
            assert_eq!(reply.reply_to.as_deref(), Some("2006697662346167530"));
        }
        let end = parse_snapshot(&cases.thread_end)?;
        assert!(end.thread_ended && !end.thread_pending && end.posts.is_empty());
        let chain = parse_snapshot(&cases.ancestry)?;
        assert_eq!(chain.ancestors.len(), 2);
        assert_eq!(chain.ancestors[0].id, "7");
        assert_eq!(chain.ancestors[1].reply_to.as_deref(), Some("7"));
        assert_eq!(chain.ancestors[1].likes, 4);
        assert_eq!(chain.liked, ["20"]);
        assert_eq!(chain.posts.len(), 3);
        assert_eq!(chain.posts[0].id, "50");
        assert_eq!(chain.posts[0].reply_to.as_deref(), Some("20"));
        assert_eq!(chain.posts[1].reply_to.as_deref(), Some("50"));
        assert_eq!(chain.posts[2].reply_to.as_deref(), Some("61"));
        let pending = parse_snapshot(&cases.loading)?;
        assert!(pending.thread_pending);
        assert!(pending.ancestors.is_empty());
        assert_eq!(pending.posts.len(), 1);
        assert_eq!(pending.posts[0].replies, 1_201);
        let replies = parse_snapshot(&cases.conversation)?;
        assert!(!replies.thread_pending);
        assert_eq!(replies.posts.len(), 3);
        assert_eq!(replies.posts[0].id, "2006696907371447506");
        assert_eq!(replies.posts[0].text, "The selected post another link");
        assert_eq!(replies.posts[1].text, "First actual reply");
        assert_eq!(replies.posts[1].replies, 4);
        assert_eq!(
            replies.posts[2].reply_to.as_deref(),
            Some("2006697662346167509")
        );
        assert_eq!(replies.posts[2].photos.len(), 1);
        let photo = parse_snapshot(&cases.photo_thread)?;
        assert_eq!(photo.posts.len(), 2);
        assert_eq!(photo.posts[0].id, "2006696907371447506");
        assert_eq!(photo.posts[0].replies, 2);
        assert_eq!(photo.posts[0].photos.len(), 1);
        assert_eq!(photo.posts[1].text, "Explicit reply");
        assert_eq!(
            photo.posts[1].reply_to.as_deref(),
            Some(photo.posts[0].id.as_str())
        );

        Ok(())
    }

    #[derive(Default)]
    struct Results {
        account: OnceCell<Result<String, String>>,
        badges: OnceCell<Result<String, String>>,
        compact: OnceCell<Result<String, String>>,
        semantic: OnceCell<Result<String, String>>,
        continuation: OnceCell<Result<String, String>>,
        inbox: OnceCell<Result<String, String>>,
        mismatch: OnceCell<Result<String, String>>,
        path: OnceCell<Result<String, String>>,
        rejected: OnceCell<Result<String, String>>,
    }

    enum Step {
        ReadHome,
        ChangeRoute,
        CheckGuard,
        ReadReplies,
        Finish,
    }

    struct Check {
        web: webkit::Surface,
        companion: webkit::Surface,
        notifications: webkit::Surface,
        started: Instant,
        step: Step,
        results: Rc<Results>,
    }

    impl eframe::App for Check {
        fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
            self.web.show(ctx.content_rect(), ctx.zoom_factor());
            if self.started.elapsed() > Duration::from_secs(10) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            let ready = |web: &webkit::Surface, path: &str| {
                !web.loading() && web.path().as_deref() == Some(path)
            };
            match self.step {
                Step::ReadHome
                    if ready(&self.web, "/home")
                        && ready(&self.companion, "/home")
                        && ready(&self.notifications, "/home") =>
                {
                    self.step = Step::ChangeRoute;
                    let results = self.results.clone();
                    self.web.evaluate(SNAPSHOT, move |data| {
                        let _ = results.account.set(data);
                    });
                    let results = self.results.clone();
                    self.companion
                        .evaluate_badge(alerts::SNAPSHOT, move |data| {
                            let _ = results.badges.set(data);
                        });
                    self.notifications.evaluate(
                        "history.replaceState(null, '', '/notifications'); location.pathname",
                        |_| {},
                    );
                }
                Step::ChangeRoute
                    if self.results.badges.get().is_some()
                        && self.results.account.get().is_some()
                        && ready(&self.notifications, "/notifications") =>
                {
                    self.step = Step::CheckGuard;
                    let results = self.results.clone();
                    self.web.evaluate(&compact_layouts(), move |data| {
                        let _ = results.compact.set(data);
                    });
                    let results = self.results.clone();
                    self.notifications
                        .evaluate(&inbox::probe("reader"), move |data| {
                            let _ = results.inbox.set(data);
                        });
                    let results = self.results.clone();
                    self.notifications
                        .evaluate(&inbox::probe("another"), move |data| {
                            let _ = results.mismatch.set(data);
                        });
                    // Simulate an in-page route change on the local fixture.
                    // replaceState changes only the URL, without fetching it.
                    let results = self.results.clone();
                    self.companion.evaluate(
                        "history.replaceState(null, '', '/reader'); location.pathname",
                        move |data| {
                            let _ = results.path.set(data);
                        },
                    );
                }
                Step::CheckGuard
                    if self.results.path.get().is_some()
                        && ready(&self.companion, "/reader")
                        && self.results.inbox.get().is_some()
                        && self.results.mismatch.get().is_some() =>
                {
                    self.step = Step::ReadReplies;
                    let results = self.results.clone();
                    self.notifications
                        .evaluate(&semantic_layouts(), move |data| {
                            let _ = results.semantic.set(data);
                        });
                    let results = self.results.clone();
                    self.companion
                        .evaluate_badge(alerts::SNAPSHOT, move |data| {
                            let _ = results.rejected.set(data);
                        });
                }
                Step::ReadReplies if self.results.semantic.get().is_some() => {
                    self.step = Step::Finish;
                    let results = self.results.clone();
                    let script = format!(
                        r#"(() => {{
                            const list = document.querySelector('main [role="region"]');
                            list.innerHTML = '<div style="height:320px"></div>' +
                              '<article><a href="/sam">Sam</a><a href="/sam/status/2006697662346167541">Now</a>' +
                              '<div lang="en">Later reply</div></article><div style="height:320px"></div>';
                            list.scrollTop = 320;
                            return ({SNAPSHOT});
                        }})()"#
                    );
                    self.notifications.evaluate(&script, move |data| {
                        let _ = results.continuation.set(data);
                    });
                }
                Step::Finish
                    if self.results.rejected.get().is_some()
                        && self.results.compact.get().is_some()
                        && self.results.continuation.get().is_some()
                        && self.results.semantic.get().is_some() =>
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
                _ => {}
            }
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    let results = Rc::new(Results::default());
    let output = results.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_active(false)
            .with_inner_size([640., 420.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline account check",
        options,
        Box::new(move |cc| {
            let web = webkit::Surface::new(cc)?;
            let companion = web.companion(cc)?;
            let notifications = web.companion(cc)?;
            web.load_fixture(FIXTURE);
            notifications.load_fixture(inbox::FIXTURE);
            // A companion starts hidden. Never show or focus it in this check.
            companion.load_fixture(alerts::FIXTURE);
            Ok(Box::new(Check {
                web,
                companion,
                notifications,
                started: Instant::now(),
                step: Step::ReadHome,
                results: output,
            }))
        }),
    )?;
    let text = results
        .account
        .get()
        .ok_or("The offline page did not finish before the window closed.")?
        .clone()?;
    let snapshot = parse_snapshot(&text)?;
    assert_eq!(snapshot.path, "/home");
    assert_eq!(snapshot.account.handle, "reader");
    assert_eq!(snapshot.account.name, "Offline Reader");
    assert_eq!(snapshot.home_tab.as_deref(), Some("Following"));
    assert_eq!(snapshot.posts.len(), 2);
    let post = &snapshot.posts[0];
    assert_eq!(post.id, "17");
    assert_eq!(post.author.handle, "writer");
    assert_eq!(post.author.name, "Offline Writer 🇦🇺");
    assert_eq!(post.text, "A local test post. 🌊👩🏿‍💻1️⃣");
    assert_eq!((post.replies, post.likes, post.reposts), (12, 1234, 4));
    assert_eq!(post.views, Some(14_321));
    assert_eq!(snapshot.posts[1].id, "21");
    assert!(post.video.is_none());
    assert_eq!(snapshot.posts[1].views, None);
    assert!(snapshot.posts[1].text.is_empty());
    assert!(
        snapshot.posts[1]
            .video
            .as_ref()
            .is_some_and(|v| v.gif && v.poster.is_none())
    );
    assert_eq!(snapshot.liked, ["17"]);
    assert_eq!(snapshot.reposted, ["17"]);
    assert_eq!(snapshot.like_known, ["17"]);
    assert_eq!(snapshot.repost_known, ["17"]);
    let badges = results
        .badges
        .get()
        .ok_or("Hidden badge fixture timed out.")?
        .clone()?;
    let observed = alerts::parse_snapshot(&badges)?;
    assert_eq!(observed.handle, "reader");
    assert_eq!(observed.notifications, Some(Badge::Count(12)));
    assert_eq!(observed.chat, Some(Badge::AtLeast(9)));
    let route = results
        .path
        .get()
        .ok_or("Local route change timed out.")?
        .clone()?;
    assert_eq!(route, "/reader");
    let rejected = results
        .rejected
        .get()
        .ok_or("Non-Home gate check timed out.")?;
    assert!(
        rejected.is_err(),
        "Badges must be unavailable outside Home."
    );
    let compact = results
        .compact
        .get()
        .ok_or("Sidebar fixtures timed out.")?
        .clone()?;
    assert_eq!(compact, "ok");
    check_semantic(
        &results
            .semantic
            .get()
            .ok_or("Semantic markup checks timed out.")?
            .clone()?,
    )?;
    let page = parse_snapshot(
        &results
            .continuation
            .get()
            .ok_or("Thread paging timed out.")?
            .clone()?,
    )?;
    assert_eq!(page.posts.len(), 1);
    assert_eq!(page.posts[0].text, "Later reply");
    let raw = results
        .inbox
        .get()
        .ok_or("Notifications fixture timed out.")?
        .clone()?;
    let snapshot = inbox::parse_snapshot(&raw, "reader")?.ok_or("Missing notification rows.")?;
    let kinds: Vec<_> = snapshot.rows.iter().map(|row| row.kind).collect();
    assert_eq!(
        kinds,
        [Kind::Follow, Kind::Like, Kind::Repost, Kind::Mention]
    );
    assert_eq!(snapshot.rows[3].target.as_deref(), Some("/jane/status/57"));
    assert_eq!(
        results
            .mismatch
            .get()
            .ok_or("Wrong-account check timed out.")?
            .clone()?,
        "mismatch"
    );
    println!(
        "Offline WebKit sign-in, profile tabs, posts, links, search, ancestors, translated threads, paging, reactions and notifications passed."
    );
    Ok(())
}
