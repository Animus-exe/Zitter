//! Offline, credential-free WebKit tests for single-question Grok sessions.
//! Run with cargo run --locked --offline -p zitter --example check_grok.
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
    use zitter_api::grok::{Step::*, script};

    const FIXTURE: &str = r#"
      <meta http-equiv="x-dns-prefetch-control" content="off">
      <header>
        <nav>
          <a href="/home">Home</a><a href="/notifications">Alerts</a>
          <a href="/reader" aria-label="Profile">Profile</a>
        </nav>
        <div role="button" aria-label="Account menu"><div>Reader</div><div data-testid="UserId">7</div><div>@reader</div></div>
      </header>
      <main id="offline-grok">
        <aside aria-label="Chat history"><p>Earlier question</p><div class="markdown">An old reply</div></aside>
        <form role="search"><input type="search" value="Private search"></form>
        <section role="log"></section>
        <form id="fixture">
          <textarea placeholder="Ask anything"></textarea>
          <input type="file" hidden>
          <button type="submit" aria-label="Send message" disabled><svg height="16" width="16"></svg></button>
        </form>
      </main>
    "#;

    const INITIAL: &str = r#"
      (() => {
        if (!document.querySelector('#offline-grok') || location.pathname !== '/home') return 'wrong fixture';
        const form = document.querySelector('#fixture');
        const editor = form.querySelector('textarea');
        const send = form.querySelector('button');
        const log = document.querySelector('section');
        const stats = {presses:0,edits:0,unexpected:0};
        document.addEventListener('submit', e => {e.preventDefault();stats.unexpected++},true);
        document.addEventListener('click', e => {
          e.preventDefault(); e.stopImmediatePropagation();
          if (e.target === send) stats.presses++; else stats.unexpected++;
        },true);
        document.addEventListener('input', e => {
          if (e.target === editor) stats.edits++; else stats.unexpected++;
        },true);
        globalThis.fixture = {form, editor, send, log, stats};
        history.replaceState(null,'','/i/grok');
        return 'ok';
      })()
    "#;
    const GUARDS: &str = r#"
      (() => {
        const {form,editor,send,log,stats} = fixture;
        const inspect = () => __INSPECT__;
        const prepare = () => __PREPARE__;
        if (inspect() !== 'ready' || editor.value || stats.edits) return 'inspect';
        if ((__WRONG__) !== 'account') return 'identity';
        if ((__ASK__) === 'pressed') return 'unprepared';
        if ((__READ__) !== 'changed') return 'history';
        history.replaceState(null,'','/i/grok?conversation=1042');
        if (prepare() !== 'changed') return 'existing conversation';
        history.replaceState(null,'','/i/grok');
        const earlier = document.createElement('p');
        earlier.setAttribute('data-role','user');
        earlier.innerText = 'Unrelated history';
        log.append(earlier);
        if (prepare() !== 'occupied') return 'history present';
        earlier.remove();
        const other = form.cloneNode(true);
        form.after(other);
        if (inspect() !== 'ambiguous') return 'multiple editors';
        other.remove();
        editor.value = 'Unsent text';
        if (prepare() !== 'occupied' || editor.value !== 'Unsent text') return 'draft replaced';
        editor.value = '';
        form.insertAdjacentHTML('beforeend','<img alt="attachment">');
        if (prepare() !== 'ambiguous') return 'attachment';
        form.lastElementChild.remove();
        form.insertAdjacentHTML('beforeend','<div role="dialog">Unlock</div>');
        if (prepare() !== 'blocked') return 'dialog';
        form.lastElementChild.remove();
        const prepared = prepare();
        if (prepared !== 'prepared') return 'prepare ' + prepared;
        // WebKit may emit separate input events on either side of a newline.
        if (!stats.edits) return 'empty edit';
        stats.prepared = stats.edits;
        if (editor.value !== __QUESTION__) return 'question mismatch';
        return stats.presses || stats.unexpected ? 'side effect' : 'ok';
      })()
    "#;
    const SUBMIT: &str = r#"
      (() => {
        const {form,editor,send,stats} = fixture;
        const ask = () => __ASK__;
        if (ask() !== 'unavailable') return 'disabled control';
        send.disabled = false;
        const copy = send.cloneNode(true);
        send.after(copy);
        if (ask() !== 'ambiguous') return 'duplicate controls';
        copy.remove();
        editor.value += '!';
        if (ask() !== 'changed') return 'edited text';
        editor.value = __QUESTION__;
        const id = document.querySelector('[data-testid="UserId"]');
        id.innerText = '8';
        if (ask() !== 'account') return 'changed account';
        id.innerText = '7';
        if (stats.presses || stats.unexpected) return 'side effect';
        if (ask() !== 'pressed' || ask() === 'pressed' || stats.presses !== 1) return 'count';
        editor.value = '';
        return 'ok';
      })()
    "#;
    const RESPONSE: &str = r#"
      (() => {
        const {log,stats} = fixture;
        const read = () => __READ__;
        history.replaceState(null,'','/i/grok?conversation=123456');
        if (read() !== 'pending') return 'old answer';
        const question = document.createElement('p');
        const answer = document.createElement('div');
        question.innerText = 'Another prompt';
        answer.className = 'markdown';
        answer.innerHTML = '<p>A short answer.</p><button>Copy</button><span hidden>Secret</span>';
        log.append(question,answer);
        if (read() !== 'pending') return 'other prompt';
        question.innerText = __QUESTION__;
        answer.setAttribute('aria-busy','true');
        if (read() !== 'stream:A short answer.') return 'stream';
        answer.removeAttribute('aria-busy');
        if (read() !== 'answer:A short answer.') return 'unmarked turn';
        question.dataset.messageAuthorRole = 'user';
        answer.dataset.messageAuthorRole = 'assistant';
        if (read() !== 'answer:A short answer.') return 'marked turn';
        answer.querySelector('p').innerHTML += ' <img alt="🧑‍🚀"><img alt="photo"><img hidden alt="🔒">';
        if (read() !== 'answer:A short answer. 🧑‍🚀') return 'inline emoji';
        const twin = answer.cloneNode(true);
        log.append(twin);
        if (read() !== 'ambiguous') return 'duplicate assistant answer';
        twin.remove();
        if (document.querySelector('input').value !== 'Private search') return 'other input';
        return stats.presses === 1 && !stats.unexpected && stats.edits === stats.prepared ? 'ok' : 'side effect';
      })()
    "#;

    type Tests = VecDeque<(String, &'static str)>;
    fn steps() -> Result<Tests, String> {
        let question = "Why 'this'? 💬\nReview this example.";
        let fill = |s: &str| -> Result<String, String> {
            Ok(
                s.replace("__INSPECT__", &script("reader", "7", "", Inspect)?)
                    .replace("__WRONG__", &script("someone", "7", question, Prepare)?)
                    .replace("__PREPARE__", &script("reader", "7", question, Prepare)?)
                    .replace("__ASK__", &script("reader", "7", question, Ask)?)
                    .replace("__READ__", &script("reader", "7", question, Read)?)
                    .replace("__QUESTION__", &serde_json::json!(question).to_string()),
            )
        };
        Ok(VecDeque::from([
            (INITIAL.into(), "ok"),
            (fill(GUARDS)?, "ok"),
            (fill(SUBMIT)?, "ok"),
            (fill(RESPONSE)?, "ok"),
        ]))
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
                Err("Grok fixture timed out.".into())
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
        "Zitter offline Grok check",
        options,
        Box::new(move |frame| {
            let mut pages = vec![];
            {
                let web = webkit::Surface::new(frame)?;
                web.stage();
                web.load_fixture(FIXTURE);
                pages.push(LocalPage {
                    web,
                    checks: steps()?,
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
        .ok_or("Grok fixture was interrupted.")?
        .clone()?;
    println!("Offline WebKit Grok checks passed. No live account was opened.");
    Ok(())
}
