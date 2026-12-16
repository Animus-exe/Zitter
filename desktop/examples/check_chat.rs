//! Run `cargo run --locked --offline -p zitter --example check_chat`.
//! Verify the two read-only chat observers against synthetic markup only.
//! History changes the local fixture path. There is no request to X.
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

    use zitter_api::chat::{
        FIXTURE, conversation_probe, inbox_probe, parse_conversation, parse_snapshot,
    };

    // Keep all route changes and mock mutations inside this isolated fixture.
    // Only the actual observers read the synthetic messages.
    const PROBE: &str = r#"
      (() => {
        const inbox = () => (__LIST__);
        const conversation = () => (__THREAD__);
        const at = route => history.replaceState(null, '', route);
        const route = '/i/chat/100-200';
        if (inbox() !== 'null') return 'home route';
        at('/i/chat');
        const first = document.querySelector('main a');
        first.children[0].innerHTML += ' <img alt="👩🏼‍🎨">';
        first.children[1].innerHTML += ' <img alt="🇦🇺"><img alt="other"><img alt="🙈" hidden>';
        const list = inbox();
        if (conversation() !== 'changed') return 'inbox conversation';
        const main = document.querySelector('main');
        const log = main.querySelector('[role="log"]');
        const selected = main.querySelector('a');
        log.innerHTML = '<article data-message-id="1"><strong data-message-sender>Rae <img alt="👩🏼‍🎨"><button>Actions</button></strong>' +
           '<div lang="en">Hello <span hidden>hidden</span><span>there</span>' +
           ' <img alt="👍🏻"><img alt="🔑" aria-hidden="true"><img alt="a caption"><img alt="👩‍👩‍👦‍👦">' +
           '<button>control</button><blockquote>quoted</blockquote><textarea>draft</textarea></div>' +
           '<time datetime="2026-05-01T01:02:03Z">01:02</time></article>' +
           '<article data-message-id="1"><p>duplicate</p></article>' +
           '<div role="listitem" data-direction="outgoing"><p>Good morning</p></div>' +
           '<div role="listitem" aria-hidden="true"><p>private</p></div>' +
           '<div role="listitem" style="opacity:0"><p>invisible</p></div>' +
           '<div role="listitem" style="position:absolute;top:6000px"><p>offscreen</p></div>' +
           '<div style="height:1px;overflow:hidden"><div style="height:10px"></div>' +
           '<div role="listitem"><p>clipped</p></div></div>' +
           '<form><article><p>form</p></article></form>' +
           '<div contenteditable="true"><article><p>composer</p></article></div>';
        at(route);
        if (inbox() !== 'null') return 'thread list';
        selected.setAttribute('aria-current','page');
        if (conversation() !== 'null') return 'missing evidence';
        const title = document.createElement('h2');
        title.innerHTML = 'Rae <img alt="👩🏼‍🎨">';
        log.before(title);
        const thread = conversation();
        if (!thread.startsWith('{')) return 'semantic pane';
        title.textContent = 'Studio';
        if (conversation() !== 'null') return 'stale heading';
        title.remove();
        log.dataset.conversationId = '202';
        if (conversation() !== 'changed') return 'stale transcript';
        log.dataset.conversationId = '100-200';
        if (conversation() !== thread) return 'identified pane';
        selected.removeAttribute('aria-current');
        const other = main.querySelector('a[href="/messages/202"]');
        other.setAttribute('aria-selected','true');
        if (conversation() !== 'changed') return 'stale selection';
        other.removeAttribute('aria-selected');
        at('/messages/202');
        if (conversation() !== 'changed') return 'route switch';
        at(route);
        const profile = document.querySelector('nav a[aria-label="Profile"]');
        profile.href = '/someoneelse';
        if (conversation() !== 'mismatch') return 'owner mismatch';
        profile.href = '/reader';
        if ((__WITH_ID__) !== 'null') return 'missing owner ID';
        const menu = document.createElement('button');
        menu.dataset.testid = 'SideNav_AccountSwitcher_Button';
        menu.innerHTML = '<span data-testid="UserId">123</span>';
        main.before(menu);
        if ((__WITH_ID__) !== thread) return 'owner ID verification';
        menu.querySelector('span').textContent = '998';
        if ((__WITH_ID__) !== 'mismatch') return 'wrong owner ID';
        menu.remove();
        const pin = document.createElement('input');
        pin.type = 'password';
        main.prepend(pin);
        if (conversation() !== 'locked') return 'locked';
        pin.remove();
        const second = log.cloneNode(true);
        log.after(second);
        if (conversation() !== 'null') return 'ambiguous';
        second.remove();
        log.innerHTML = '<div role="status">No messages yet</div>';
        const empty = conversation();
        // A protected inbox can replace the account controls and main pane.
        // The observers must identify the prompt without touching its field.
        const nav = document.querySelector('nav');
        nav.hidden = true;
        main.hidden = true;
        const verification = document.createElement('section');
        verification.innerHTML = '<div><span>Enter your PIN</span></div><input type="text">';
        Object.defineProperty(verification.querySelector('input'), 'value', {
          get() { throw new Error('Unexpected field access'); },
          set() { throw new Error('Unexpected field change'); }
        });
        document.body.append(verification);
        if (conversation() !== 'locked') return 'protected thread without account shell';
        at('/i/chat');
        for (const hint of ['Create a PIN','Enter your PIN','Set up your PIN','Confirm PIN','Verify your passcode']) {
          verification.querySelector('span').textContent = hint;
          if (inbox() !== 'locked') return 'plain text verification screen';
        }
        at('/home');
        if (inbox() !== 'null') return 'prompt on wrong page';
        at('/messages');
        verification.hidden = true;
        if (inbox() !== 'null') return 'invisible prompt';
        verification.hidden = false;
        verification.innerHTML = '<span>Enter your PIN</span><button>Forgot your PIN?</button>';
        if (inbox() !== 'locked') return 'masked verification';
        verification.querySelector('span').remove();
        if (inbox() !== 'null') return 'recovery button alone';
        verification.innerHTML = '<div role="dialog"><h2>Preferences</h2></div>';
        if (inbox() !== 'blocked') return 'unrelated prompt';
        verification.innerHTML = '<input aria-label="PIN" inputmode="numeric">';
        if (inbox() !== 'locked') return 'labelled PIN';
        verification.remove();
        nav.hidden = false;
        main.hidden = false;
        main.innerHTML = '<input type="text" placeholder="Search">' +
          '<section role="list" aria-label="Messages">' +
          '<div role="listitem" data-testid="conversation" data-conversation-id="100-200">' +
            '<div role="link" data-href="/i/chat/100-200" aria-current="page" aria-label="2 unread messages">' +
            '<div>Rae</div><div>Enter your PIN</div></div></div>' +
          '<div data-testid="conversation" data-conversation-id="222">' +
            '<a href="/messages/999">Wrong conversation</a></div>' +
          '<a href="/messages/333">No card evidence</a>' +
          '</section><a role="button" href="/messages/404"><div>Studio</div></a>' +
          '<div role="link" data-href="https://example.org/messages/444">External</div>' +
          '<div role="link" data-href="/messages/7" href="/messages/55">Conflicting routes</div>' +
          '<div role="link" data-href="/i/chat/requests">Requests</div>' +
          '<div data-is-request="true"><a href="/messages/8">Request</a></div>' +
          '<div data-message-id="17"><a href="/messages/19">Body link</a></div>' +
          '<h2>Rae</h2><div role="log"><article><p>Actual message</p></article></div>';
        const split = JSON.parse(inbox());
        if (split?.rows.length !== 2 || split.rows[0].name !== 'Rae' || !split.rows[0].unread ||
            split.rows[0].route !== route || split.rows[0].preview !== 'Enter your PIN' ||
            split.rows[1].route !== '/messages/404') return 'split inbox';
        at(route);
        const splitThread = JSON.parse(conversation());
        if (splitThread?.rows.length !== 1 || splitThread.rows[0].text !== 'Actual message')
          return 'split transcript';
        main.querySelector('h2').remove();
        const inboxCard = main.querySelector('[role="link"]');
        main.prepend(inboxCard);
        inboxCard.firstElementChild.setAttribute('role','heading');
        if (conversation() !== 'null') return 'card heading is not pane title';
        main.querySelector('[data-testid="conversation"]').append(inboxCard);
        main.querySelector('[role="link"]').dataset.href = '/i/chat/100-201';
        if (conversation() !== 'changed') return 'conflicting recipient in split view';
        at('/i/chat');
        main.innerHTML = '<div role="list" aria-label="Messages">' +
          '<div data-message-id="56"><div data-testid="conversation">' +
          '<a href="/i/chat/777">Transcript link</a></div></div></div>';
        if (inbox() !== 'null') return 'transcript as inbox';
        at('/home');
        return JSON.stringify([list, thread, empty]);
      })()
    "#;
    const ROUTE: &str = "/i/chat/100-200";
    fn check(raw: &str) -> Result<(), String> {
        let [preview, transcript, empty]: [String; 3] =
            serde_json::from_str(raw).map_err(|_| format!("Chat fixture failed at {raw}."))?;
        let list = parse_snapshot(&preview, "reader")?.ok_or("Missing list")?;
        if list.rows.len() != 2
            || list.rows[0].route != ROUTE
            || list.rows[0].name != "Rae 👩🏼‍🎨"
            || list.rows[0].preview != "Test preview 🇦🇺"
        {
            return Err("Incorrect chat list".into());
        }
        let rows = parse_conversation(&transcript, "reader", ROUTE)?
            .ok_or("Missing conversation")?
            .rows;
        if rows.len() != 2
            || rows[0].text != "Hello there 👍🏻👩‍👩‍👦‍👦"
            || rows[0].sender != "Rae 👩🏼‍🎨"
            || rows[0].mine
            || rows[0].time.is_none()
            || rows[1].text != "Good morning"
            || !rows[1].mine
        {
            return Err("Unexpected message content".into());
        }
        if !parse_conversation(&empty, "reader", ROUTE)?
            .ok_or("Missing empty view")?
            .rows
            .is_empty()
        {
            return Err("Unexpected empty state".into());
        }
        Ok(())
    }
    struct Check {
        web: webkit::Surface,
        started: Instant,
        pending: Option<Rc<OnceCell<Result<String, String>>>>,
        finished: Rc<OnceCell<Result<(), String>>>,
    }
    impl Check {
        fn tick(&mut self) -> Result<bool, String> {
            if self.started.elapsed() > Duration::from_secs(12) {
                return Err("Timed out waiting for offline chat.".into());
            }
            if let Some(pending) = &self.pending {
                let Some(result) = pending.get() else {
                    return Ok(false);
                };
                check(result.as_deref().map_err(Clone::clone)?)?;
                return Ok(true);
            }
            if self.web.loading() || self.web.path().as_deref() != Some("/home") {
                return Ok(false);
            }
            let script = PROBE
                .replace("__LIST__", &inbox_probe("reader", ""))
                .replace("__THREAD__", &conversation_probe("reader", "", ROUTE))
                .replace("__WITH_ID__", &conversation_probe("reader", "123", ROUTE));
            let pending = Rc::new(OnceCell::new());
            self.pending = Some(pending.clone());
            self.web.evaluate(&script, move |raw| {
                let _ = pending.set(raw);
            });
            Ok(false)
        }
    }
    impl eframe::App for Check {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            if self.finished.get().is_none() {
                match self.tick() {
                    Ok(false) => return ctx.request_repaint_after(Duration::from_millis(40)),
                    result => {
                        let _ = self.finished.set(result.map(|_| ()));
                    }
                }
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
    let finished = Rc::new(OnceCell::new());
    let output = finished.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_active(false)
            .with_inner_size([420., 160.]),
        ..Default::default()
    };
    eframe::run_native(
        "Zitter offline chat check",
        options,
        Box::new(move |cc| {
            let web = webkit::Surface::new(cc)?;
            web.stage();
            web.load_fixture(FIXTURE);
            let started = Instant::now();
            Ok(Box::new(Check {
                web,
                started,
                pending: None,
                finished: output,
            }))
        }),
    )?;
    finished
        .get()
        .ok_or("Check closed before completion.")?
        .clone()?;
    println!("Offline WebKit chat checks passed.");
    Ok(())
}
