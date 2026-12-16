//! Exercise one reviewed message in an ephemeral, CSP-restricted WebKit
//! fixture. No account or network is used. All button presses are intercepted.
//! cargo run --locked --offline -p zitter --example check_chat_send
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
    use zitter_api::chat::{MessageStep::*, message_script};

    const ROUTE: &str = "/i/chat/100-200";
    const TEXT: &str = "Synthetic 💬 private draft 'quoted' & text";
    const FIXTURE: &str = r#"
      <meta http-equiv="x-dns-prefetch-control" content="off">
      <header>
        <nav>
          <a href="/home">Home</a><a href="/notifications">Alerts</a>
          <a href="/reader" aria-label="Profile">Profile</a>
        </nav>
        <div role="button" aria-label="Account menu">
          <div>Reader</div><div data-testid="UserId">100</div><div>@reader</div>
        </div>
      </header>
      <main id="offline-direct">
        <a href="/i/chat/100-200" aria-current="page" style="display:block"><div>Rae</div></a>
        <section data-conversation-id="100-200">
          <h2>Rae</h2>
          <div role="log">
            <article data-message-id="501" data-direction="incoming">
              <span data-message-sender>Rae</span><p>Hello</p>
            </article>
          </div>
          <form>
            <textarea aria-label="Message"></textarea>
            <button type="submit" aria-label="Send message">Send</button>
          </form>
        </section>
      </main>
    "#;

    // Every failure returns a fixed fixture label, never a message, script,
    // conversation, requested recipient or raw JavaScript error.
    const CASES: &str = r#"
      (() => {
        const main = document.querySelector('#offline-direct');
        if (!main || location.pathname !== '/home') return 'wrong document';
        const route = path => history.replaceState(null,'',path);
        const here = __ROUTE__, text = __TEXT__;
        const card = main.querySelector('a'), pane = main.querySelector('section');
        const title = pane.querySelector('h2'), log = pane.querySelector('[role="log"]');
        const form = pane.querySelector('form'), editor = form.querySelector('textarea');
        const button = form.querySelector('button'), user = document.querySelector('[data-testid="UserId"]');
        let clicks = 0, edits = 0, stray = 0;
        document.addEventListener('click', event => {
          event.preventDefault();
          event.stopImmediatePropagation();
          if (event.target === button) clicks++; else stray++;
        }, true);
        document.addEventListener('submit', event => { event.preventDefault(); stray++; }, true);
        document.addEventListener('input', event => {
          if (event.target === editor) edits++; else stray++;
        }, true);
        const inspect = () => __INSPECT__;
        const named = () => __EMOJI_NAME__;
        const prepare = () => __PREPARE__;
        const send = () => __SEND__;
        const changedRecipient = () => __CHANGED_RECIPIENT__;
        const changedBody = () => __CHANGED_BODY__;
        const clear = () => __CLEAR__;
        const check = () => __CHECK__;
        const refused = result => ['missing','changed','mismatch','ambiguous','locked','blocked','account','null'].includes(result);
        const duplicate = node => {
          const copy = node.cloneNode(true);
          node.after(copy);
          return copy;
        };
        if (!refused(inspect())) return 'outside thread';
        route(here);
        if (inspect() !== 'ready' || inspect() !== 'ready') return 'inspection';
        const emoji = '<img alt="💬" width="16" height="16">';
        const byline = log.querySelector('[data-message-sender]');
        for (const el of [card.firstElementChild,title,byline]) el.insertAdjacentHTML('beforeend',emoji);
        if (named() !== 'ready' || !refused(inspect())) return 'recipient emoji';
        title.querySelector('img').alt = '🧪';
        if (!refused(named())) return 'different recipient emoji';
        for (const el of [card.firstElementChild,title,byline]) el.textContent = 'Rae';
        if (send() === 'pressed' || check() === 'confirmed') return 'skipped review';
        route(here + '?unexpected=1');
        if (!refused(prepare())) return 'query string';
        route(here);
        user.textContent = '999';
        if (!refused(prepare())) return 'account';
        user.textContent = '100';
        const pin = document.createElement('input');
        pin.type = 'password';
        pane.prepend(pin);
        if (inspect() !== 'locked' || !refused(prepare())) return 'locked conversation';
        pin.remove();
        const modal = document.createElement('div');
        modal.setAttribute('role','dialog');
        modal.textContent = 'An unrelated dialog';
        pane.prepend(modal);
        if (inspect() !== 'blocked' || !refused(prepare())) return 'obstructed conversation';
        modal.remove();
        const link = document.createElement('div');
        link.setAttribute('role','link');
        link.dataset.href = here;
        link.setAttribute('aria-current','page');
        link.textContent = 'Rae';
        card.replaceWith(link);
        if (!refused(inspect()) || !refused(prepare())) return 'read-only non-anchor';
        link.replaceWith(card);
        pane.dataset.conversationId = '100-201';
        if (!refused(prepare())) return 'stale conversation';
        pane.dataset.conversationId = '100-200';
        for (const node of [card, title, log, editor, button]) {
          const copy = duplicate(node);
          if (!refused(prepare())) return 'ambiguous controls or recipient';
          copy.remove();
        }
        const other = duplicate(card);
        other.href = '/i/chat/100-201';
        other.removeAttribute('aria-current');
        if (!refused(prepare())) return 'duplicate recipient name';
        other.remove();
        title.textContent = 'Other';
        if (!refused(prepare())) return 'changed title';
        title.textContent = 'Rae';
        editor.value = 'Existing draft';
        if (!refused(prepare()) || editor.value !== 'Existing draft') return 'overwrote draft';
        editor.value = text;
        if (send() === 'pressed' || clear() === 'cleared' || editor.value !== text) return 'unreviewed matching draft';
        editor.value = '';
        if (edits || stray || clicks || main.innerText.includes(text)) return 'inspection side effect';

        // Cancelling a review can only clear this editor's own unchanged text.
        if (prepare() !== 'prepared' || editor.value !== text || !edits || clicks || stray) return 'preparation';
        const firstEdits = edits;
        if (prepare() === 'prepared' || edits !== firstEdits) return 'duplicate preparation';
        editor.value = text + '!';
        if (clear() === 'cleared' || editor.value !== text + '!' || send() === 'pressed') return 'changed draft';
        editor.value = text;
        route('/i/chat/100-201');
        if (clear() === 'cleared' || send() === 'pressed' || editor.value !== text) return 'changed route';
        route(here);
        if (clear() !== 'cleared' || editor.value || send() === 'pressed' || clicks || stray) return 'cancel';
        if (prepare() !== 'prepared' || editor.value !== text || clicks || stray) return 'second review';
        const reviewed = edits;
        user.textContent = '999';
        if (send() === 'pressed' || clear() === 'cleared') return 'changed account';
        user.textContent = '100';
        title.textContent = 'Other';
        if (send() === 'pressed' || clear() === 'cleared') return 'changed recipient';
        // Even matching DOM and command arguments cannot change what the
        // earlier review bound to this private editor.
        card.firstElementChild.textContent = 'Other';
        if (changedRecipient() === 'pressed') return 'rebound recipient';
        card.firstElementChild.textContent = 'Rae';
        title.textContent = 'Rae';
        editor.value = 'Different draft';
        if (changedBody() === 'pressed') return 'rebound body';
        editor.value = text;
        const copy = editor.cloneNode(true);
        copy.value = text;
        editor.replaceWith(copy);
        if (send() === 'pressed' || clear() === 'cleared') return 'replaced editor';
        copy.replaceWith(editor);
        button.disabled = true;
        if (send() === 'pressed') return 'disabled button';
        button.disabled = false;
        const second = duplicate(button);
        if (send() === 'pressed') return 'ambiguous send';
        second.remove();
        if (clicks || stray || edits !== reviewed || editor.value !== text) return 'review side effect';

        const outgoing = id => {
          const row = document.createElement('article');
          row.dataset.messageId = id;
          row.dataset.direction = 'outgoing';
          row.innerHTML = '<span data-message-sender>@reader</span><p></p><time>now</time>';
          row.querySelector('p').textContent = text;
          row.querySelector('time').dateTime = new Date().toISOString();
          log.append(row);
          return row;
        };
        const existing = outgoing('502');
        if (send() !== 'pressed' || clicks !== 1 || stray || editor.value !== text) return 'explicit press';
        if (send() === 'pressed' || clear() === 'cleared' || check() === 'confirmed') return 'replayed press';
        editor.value = '';
        if (check() !== 'pending' || prepare() === 'prepared') return 'old outgoing or empty editor';
        existing.remove();
        const recycled = outgoing('502');
        if (check() === 'confirmed') return 'recycled message ID';
        recycled.remove();
        const row = outgoing('503');
        row.dataset.direction = 'incoming';
        if (check() === 'confirmed') return 'incoming message';
        row.dataset.direction = 'outgoing';
        row.querySelector('span').textContent = '@other';
        if (check() === 'confirmed') return 'wrong sender';
        row.querySelector('span').textContent = '@reader';
        row.querySelector('p').textContent = text + '!';
        if (check() === 'confirmed') return 'wrong body';
        row.querySelector('p').textContent = text;
        row.querySelector('time').dateTime = new Date(Date.now() - 60000).toISOString();
        if (check() === 'confirmed') return 'old timestamp';
        row.querySelector('time').dateTime = new Date().toISOString();
        row.dataset.status = 'pending';
        if (check() === 'confirmed') return 'pending delivery';
        delete row.dataset.status;
        row.dataset.messageStatus = 'failed';
        if (check() === 'confirmed') return 'failed delivery';
        delete row.dataset.messageStatus;
        row.insertAdjacentHTML('beforeend','<div role="alert">Message failed</div>');
        if (check() === 'confirmed') return 'failure alert';
        row.lastElementChild.remove();
        route('/i/chat/100-201');
        if (check() === 'confirmed') return 'different conversation';
        route(here);
        if (check() !== 'confirmed') return 'fresh outgoing';
        if (check() === 'confirmed' || send() === 'pressed') return 'replayed confirmation';
        if (clicks !== 1 || stray || edits !== reviewed || editor.value) return 'unexpected side effect';
        if (prepare() !== 'prepared' || clear() !== 'cleared' || clicks !== 1 || stray) return 'next review';
        if (prepare() !== 'prepared' || send() !== 'pressed' || clicks !== 2) return 'emoji review';
        editor.value = '';
        const body = outgoing('504').querySelector('p');
        const [prefix,suffix] = text.split('💬');
        body.textContent = prefix;
        body.insertAdjacentHTML('beforeend',emoji);
        body.append(document.createTextNode(suffix));
        const image = body.querySelector('img');
        image.alt = 'photo';
        if (check() === 'confirmed') return 'arbitrary image label';
        image.alt = '🧪';
        if (check() === 'confirmed') return 'wrong outgoing emoji';
        image.alt = '💬';
        image.hidden = true;
        if (check() === 'confirmed') return 'hidden outgoing emoji';
        image.hidden = false;
        if (check() !== 'confirmed' || clicks !== 2 || stray) return 'verified outgoing emoji';
        return 'ok';
      })()
    "#;

    fn script() -> Result<String, String> {
        let build = |text, step| message_script("reader", "100", ROUTE, "Rae", text, step);
        for bad in ["", "  ", "unsafe\0draft", "hidden\u{202e}direction"] {
            for step in [Prepare, Send, Check, Clear] {
                if build(bad, step).is_ok() {
                    return Err("Unsafe draft accepted.".into());
                }
            }
        }
        for route in [
            "/i/chat/200-300",
            "/i/chat/100-200-300",
            "/i/chat/100-200?x",
        ] {
            if message_script("reader", "100", route, "Rae", TEXT, Send).is_ok() {
                return Err("Unverified conversation accepted.".into());
            }
        }
        for recipient in ["", "  ", "Rae\nOther", "Rae\u{2066}"] {
            if message_script("reader", "100", ROUTE, recipient, TEXT, Prepare).is_ok() {
                return Err("Ambiguous recipient accepted.".into());
            }
        }
        let inspect = build(TEXT, Inspect)?;
        if inspect.contains(TEXT) {
            return Err("Inspection included the private draft.".into());
        }
        Ok(CASES
            .replace("__ROUTE__", &serde_json::json!(ROUTE).to_string())
            .replace("__TEXT__", &serde_json::json!(TEXT).to_string())
            .replace("__INSPECT__", &inspect)
            .replace(
                "__EMOJI_NAME__",
                &message_script("reader", "100", ROUTE, "Rae💬", "", Inspect)?,
            )
            .replace("__PREPARE__", &build(TEXT, Prepare)?)
            .replace("__SEND__", &build(TEXT, Send)?)
            .replace(
                "__CHANGED_RECIPIENT__",
                &message_script("reader", "100", ROUTE, "Other", TEXT, Send)?,
            )
            .replace("__CHANGED_BODY__", &build("Different draft", Send)?)
            .replace("__CLEAR__", &build(TEXT, Clear)?)
            .replace("__CHECK__", &build(TEXT, Check)?))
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
                let _ = self.result.set(Err("Chat send fixture timed out.".into()));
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
                    let _ = result.set(response.and_then(|label| {
                        if label == "ok" {
                            Ok(())
                        } else {
                            Err(format!("Chat send fixture failed at {label}."))
                        }
                    }));
                });
            }
            ctx.request_repaint_after(Duration::from_millis(30));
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
        "Zitter offline chat send check",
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
        .ok_or("Chat send check was interrupted.")?
        .clone()?;
    println!("Offline WebKit message review, cancellation and confirmation checks passed.");
    Ok(())
}
