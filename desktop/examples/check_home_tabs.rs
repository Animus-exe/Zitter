//! Verify Home tabs, update signals and quoted cards against an ephemeral, CSP-restricted offline document.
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

    use zitter_api::{account::SNAPSHOT, home::Tab};
    const FIXTURE: &str = r#"
    <header><nav>
        <a href="/home">Home</a><a href="/notifications">Notifications</a>
        <a href="/reader" aria-label="Profile">Profile</a></nav>
        <button aria-label="Account menu"><span>Reader</span><div data-testid="UserId">7</div><div>@reader</div></button>
    </header>
    <main>
        <nav role="tablist"><a href="/home" role="tab" aria-selected="true" id="you">For You</a>
          <button role="tab" aria-selected="false" id="following">Following</button></nav>
        <article>
            <div data-testid="User-Name"><a href="/source">Source</a><a href="/source/status/101"><time datetime="2026-01-01T12:00:00Z">2h</time></a></div>
            <div data-testid="tweetText">Outer only</div>
            <button role="tab" aria-selected="false">Following</button>
            <div role="link">
                <div data-testid="User-Name"><a href="/original">Original</a><a href="/original/status/203"><time datetime="2026-01-01T10:00:00Z">4h</time></a></div>
                <div data-testid="tweetText">Embedded only</div>
                <div aria-label="Video player">Quoted video</div>
                <button data-testid="unlike" aria-label="42 likes">42</button>
            </div>
            <button data-testid="like" aria-label="8 likes">8</button>
        </article>
    </main>
    "#;
    fn checks() -> Result<String, String> {
        let code = r#"
        (() => {
            let presses=0;
            const you=document.querySelector('#you'),following=document.querySelector('#following');
            const old=document.querySelector('article');
            const snap=()=>JSON.parse(__SNAPSHOT__);
            const other=()=>__OTHER__;
            const select=()=>__SELECT__;
            const reverse=()=>__REVERSE__;
            const reveal=()=>__REVEAL__;
            let reveals=0;
            document.addEventListener('click',event=>{
                event.preventDefault();event.stopImmediatePropagation();
                if(event.target===update) { reveals++; return; }
                presses++;
                for (const node of [you,following]) node.setAttribute('aria-selected',String(node===event.target));
            },true);
            const observe=()=>__OBSERVE__;
            const update=document.createElement('button');
            update.textContent='Show posts';
            old.append(update);
            if (observe()!=='unchanged') return 'post content mistaken for an update';
            old.before(update);
            update.textContent='Show more';
            if (observe()!=='unchanged') return 'unrelated header button';
            for (const [label,expected] of [
                ['Show posts','available:0'],['Show new posts','available:0'],
                ['Show 1 post','available:1'],['Show 24 new posts','available:24']
            ]) {
                update.textContent=label;
                const result=observe();
                if (result!==expected || presses || reveals) return 'update signal: '+label+' ('+result+')';
            }
            const wrapper=document.createElement('div');
            wrapper.setAttribute('role','article');
            old.before(wrapper);
            wrapper.append(old);
            update.textContent='Show 35 posts';
            if(observe()!=='available:35'||reveals) return 'real byline inside a layout wrapper';
            if(reveal()!=='revealed'||reveals!==1||presses) return 'reveal with wrapped post';
            if(reveal()!=='mismatch'||reveals!==1) return 'replayed reveal';
            if(observe()!=='available:35') return 'recheck wrapped post';
            const replacement=old.cloneNode(true);
            old.replaceWith(replacement);
            if(reveal()!=='mismatch'||reveals!==1) return 'replaced post inherited a reveal';
            replacement.replaceWith(old);
            update.remove();
            if (observe()!=='unchanged') return 'stale update signal';
            wrapper.replaceWith(old);
            const initial=snap();
            if(initial?.home_tab!=='For you'||initial?.posts?.length!==1) return 'initial timeline';
            const first=initial.posts[0];
            if(first.text!=='Outer only' || first.liked!==false || first.quote?.id!=='203' ||
              first.quote?.author?.handle!=='original'||first.quote?.text!=='Embedded only') return 'quote isolation';
            if(first.video) return 'quoted video leaked';
            const media=document.createElement('div');
            media.innerHTML='<video style="display:none"></video><div aria-label="Video player">Play</div>';
            old.append(media);
            if(!snap()?.posts?.[0]?.video) return 'lazy player after hidden placeholder';
            media.innerHTML='<img style="display:block;width:80px;height:40px" src="https://pbs.twimg.com/tweet_video_thumb/123/a.jpg">';
            const gif=snap()?.posts?.[0];
            if(!gif?.video?.gif || !gif.video.poster || gif.photos.length) return 'poster only';
            media.remove();
            if(other()!=='account' ||reverse()!=='selected'||presses) return 'owner or duplicate';
            const duplicate=following.cloneNode(true);
            following.after(duplicate);
            if(select()!=='waiting'||presses) return 'ambiguous control';
            duplicate.remove();
            if(select()!=='changed'||presses!==1) return 'single select';
            if(snap()?.posts?.length!==0) return 'stale outgoing rows';
            const fresh=old.cloneNode(true);
            fresh.querySelector('a[href*="/status/"]').href='/source/status/102';
            old.replaceWith(fresh);
            const next=snap();
            if(next?.home_tab!=='Following'||next?.posts?.[0]?.id!=='102') return 'following content';
            if(select()!=='selected'||presses!==1) return 'duplicate select';
            if(reverse()!=='changed'||presses!==2) return 'return to For you';
            fresh.replaceWith(old);
            if(snap()?.posts?.[0]?.id!=='101') return 'return content';
            return 'ok';
        })()
        "#;
        Ok(code
            .replace(
                "__OBSERVE__",
                &Tab::ForYou.updates_since("reader", "7", Some(("101", "source")))?,
            )
            .replace("__REVEAL__", &Tab::ForYou.updates("reader", "7", Some(35))?)
            .replace("__SNAPSHOT__", SNAPSHOT)
            .replace("__OTHER__", &Tab::Following.selection("reader", "8")?)
            .replace("__SELECT__", &Tab::Following.selection("reader", "7")?)
            .replace("__REVERSE__", &Tab::ForYou.selection("reader", "7")?))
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
        "Zitter offline timeline check",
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
        return Err(format!("Offline timeline guard failed at {status}.").into());
    }
    println!(
        "Home selection, new-post signals, stale-list rejection and isolated quote cards passed offline."
    );
    Ok(())
}
