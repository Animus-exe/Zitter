//! Offline WebKit checks for separate text preparation, confirmation and outcome.
//! Only ephemeral, CSP-restricted local fixtures are used. No X account is loaded.
//! Run with cargo run --locked --offline -p zitter --example check_composer.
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
    use zitter_api::manual::{ComposeStep::*, compose_script, quote_script, quote_text};

    const FIXTURE: &str = r#"
        <meta http-equiv="x-dns-prefetch-control" content="off">
        <header>
          <nav>
            <a href="/home">Home</a><a href="/notifications">Alerts</a>
            <a href="/reader" aria-label="Profile">Profile</a>
          </nav>
          <div role="button" aria-label="Account menu"><div>Reader</div><div data-testid="UserId">7</div><div>@reader</div></div>
        </header>
        <main id="offline-composer">
          <form role="search"><input type="search" value="Unrelated search"></form>
          <form id="fixture-form">
            <textarea aria-multiline="true" placeholder="What’s happening?"></textarea>
            <input type="file" hidden>
            <button type="button" aria-label="Schedule post"><svg width="16" height="16"></svg></button>
            <button type="submit" disabled><svg aria-hidden="true" width="8" height="8"></svg><span>Post</span></button>
          </form>
        </main>
        <div role="alert">Your post was sent. View</div>
    "#;

    const INIT: &str = r#"
        (() => {
          if (!document.querySelector('#offline-composer') || location.pathname !== '/home') return 'wrong fixture';
          const form = document.querySelector('#fixture-form');
          const editor = form.querySelector('textarea,[role="textbox"]');
          const button = form.querySelector('button[type="submit"]');
          const stats = {clicks:0, edits:0, stray:0, opens:0};
          // Any unexpected click or submit is counted and prevented. The test
          // button deliberately does nothing until a later test changes the page.
          document.addEventListener('click', event => {
            event.preventDefault();
            event.stopImmediatePropagation();
            if (event.target === button) stats.clicks++;
            else if (event.target === fixture.prompt) stats.opens++;
            else stats.stray++;
          },true);
          document.addEventListener('submit',event => { event.preventDefault(); stats.stray++; },true);
          document.addEventListener('input',event => {
            if (event.target === editor) stats.edits++; else stats.stray++;
          },true);
          globalThis.fixture = {form, editor, button, stats};
          return 'ok';
        })()
    "#;
    const REPLY: &str = r#"
        (() => {
          const {form, editor, button} = fixture;
          history.replaceState(null,'','/writer/status/2006696907371447506');
          form.insertAdjacentHTML('beforebegin','<article><a href="/writer">Writer</a><a href="/writer/status/2006696907371447506">1h</a><div lang="en">Sample parent</div></article>');
          button.innerText = 'Reply';
          editor.placeholder = 'Post your reply';
          return 'ok';
        })()
    "#;
    const REPLY_GAPS: &str = r#"
        (() => {
          const {form,editor,stats} = fixture;
          const inspect = () => __EXPLAIN__;
          const parent = document.querySelector('article');
          form.hidden = true;
          if (inspect() !== 'field-hidden') return 'hidden reply field';
          form.remove();
          if (inspect() !== 'field') return 'absent reply field';
          parent.insertAdjacentHTML('beforeend','<div role="group"><button data-testid="reply" type="button" disabled>Reply</button></div>');
          const group = parent.lastElementChild;
          const action = group.firstElementChild;
          if (inspect() !== 'reply-disabled') return 'disabled action';
          action.removeAttribute('data-testid');
          action.setAttribute('aria-label','5 Replies. Reply');
          action.innerText = '5';
          if (inspect() !== 'reply-disabled') return 'unmarked disabled action';
          action.setAttribute('aria-label','Reply');
          action.innerText = 'Reply';
          action.insertAdjacentHTML('afterend','<button aria-label="Like">1</button>');
          if (inspect() !== 'reply-disabled') return 'disabled reply beside Like';
          action.nextElementSibling.remove();
          action.dataset.testid = 'reply';
          action.disabled = false;
          if (inspect() !== 'field') return 'enabled action';
          action.setAttribute('aria-disabled','true');
          if (inspect() !== 'reply-disabled') return 'aria-disabled action';
          parent.setAttribute('aria-busy','true');
          if (inspect() !== 'field-pending') return 'busy parent';
          parent.removeAttribute('aria-busy');
          const twin = action.cloneNode(true);
          group.append(twin);
          if (inspect() !== 'field') return 'two reply actions';
          twin.remove();
          parent.querySelector('div[lang]').append(group);
          if (inspect() !== 'field') return 'button in post text';
          parent.insertAdjacentHTML('beforeend','<blockquote></blockquote>');
          parent.lastElementChild.append(group);
          if (inspect() !== 'field') return 'button in quote';
          parent.lastElementChild.remove();
          parent.insertAdjacentHTML('afterend','<div data-testid="tweetTextarea_0">Post your reply</div>');
          if (inspect() !== 'collapsed') return 'collapsed composer';
          parent.nextElementSibling.replaceWith(form);
          form.hidden = false;
          if (inspect() !== 'ready') return 'late reply field';
          return stats.clicks || stats.edits || stats.stray || editor.value ? 'reply inspection side effect' : 'ok';
        })()
    "#;
    const REPLY_PROMPT: &str = r#"
        (() => {
          const {form,editor,stats} = fixture;
          const inspect = () => __EXPLAIN__;
          const open = () => __EXPAND__;
          const parent = document.querySelector('article');
          form.remove();
          parent.insertAdjacentHTML('beforeend','<div role="group"><button type="button" data-testid="reply">Reply</button></div>');
          const bar = parent.lastElementChild;
          parent.insertAdjacentHTML('afterend','<div><span>Post your reply</span><button data-testid="tweetButtonInline" type="button" disabled>Reply</button></div><div role="progressbar">Loading</div>');
          const area = parent.nextElementSibling;
          const prompt = fixture.prompt = area.firstElementChild;
          const submit = area.lastElementChild;
          const offered = () => inspect() === 'expandable';
          submit.disabled = false;
          if (offered()) return 'enabled submit mistaken for empty reply';
          submit.disabled = true;
          bar.firstElementChild.disabled = true;
          if (offered()) return 'disabled action';
          bar.firstElementChild.disabled = false;
          const other = area.cloneNode(true);
          area.after(other);
          if (offered()) return 'duplicate prompt';
          other.remove();
          parent.querySelector('[lang]').append(area);
          if (offered()) return 'prompt in post body';
          parent.append(area);
          if (!offered()) return 'nested prompt missing';
          parent.after(area);
          const intervening = document.createElement('article');
          intervening.textContent = 'Another post';
          area.before(intervening);
          if (offered()) return 'prompt below another post';
          intervening.remove();
          const mode = '__MODE__';
          const below = mode === 'long' || mode === 'covered';
          if (below) area.style.marginTop = '140vh';
          if (!offered() || stats.clicks || stats.edits || stats.stray || stats.opens)
            return 'prompt inspection';
          if (below && (window.scrollY || prompt.getBoundingClientRect().top < innerHeight))
            return 'inspection moved the page';
          if (mode === 'covered')
            document.body.insertAdjacentHTML('beforeend','<div style="position:fixed;inset:0;background:white"></div>');
          if (mode === 'replaced') prompt.replaceWith(prompt.cloneNode(true));
          if (mode === 'ready') area.replaceWith(form);
          if (mode === 'changed') document.querySelector('[data-testid="UserId"]').textContent = '8';
          const expected = mode === 'changed' ? 'account' :
            mode === 'replaced' || mode === 'covered' ? 'mismatch' : 'expanded';
          if (open() !== expected) return 'activation guard ' + mode;
          if (below && !window.scrollY) return 'did not reveal long post prompt';
          if (mode === 'changed') document.querySelector('[data-testid="UserId"]').textContent = '7';
          if (open() === 'expanded' || offered()) return 'repeated activation';
          if (mode === 'ready' && inspect() !== 'ready') return 'late editor rejected';
          if (stats.opens !== +(mode === 'open' || mode === 'long') || stats.clicks || stats.edits || stats.stray || editor.value)
            return 'unexpected interaction';
          if (mode === 'open') {
            // The expanded composer can mount inside the selected article.
            // A Reply action alone is enough to establish the action bar.
            area.remove();
            parent.append(form);
            const state = inspect();
            if (state !== 'ready') return 'opened nested field: ' + state;
          }
          return 'ok';
        })()
    "#;
    const NESTED_REPLY: &str = r#"
        (() => {
          const {form,editor,button,stats} = fixture;
          const inspect = () => __INSPECT__;
          const prepare = () => __PREPARE__;
          const send = () => __SEND__;
          const action = form.parentElement.querySelector('[data-testid="reply"]');
          action.disabled = true;
          if (inspect() === 'ready' || prepare() === 'prepared') return 'disabled parent';
          action.disabled = false;
          const recipient = document.createElement('div');
          recipient.dataset.testid = 'replyingTo';
          form.prepend(recipient);
          recipient.innerText = 'Replying to @other';
          if (inspect() === 'ready' || prepare() === 'prepared' || stats.edits) return 'wrong audience';
          recipient.innerText = 'Replying to @writer';
          // An inactive fixture window may not dispatch a focus event.
          // Model synchronous audience rendering at the actual focus call.
          editor.focus = options => {
            delete editor.focus;
            editor.focus(options);
            recipient.innerText = 'Replying to @other';
          };
          if (prepare() !== 'mismatch' || stats.edits || editor.value) return 'audience changed on focus';
          recipient.innerText = 'Replying to @writer';
          const parent = form.parentElement;
          const other = document.createElement('article');
          parent.after(other);
          editor.focus = options => {
            delete editor.focus;
            other.append(form);
            editor.focus(options);
          };
          if (prepare() !== 'mismatch' || stats.edits || editor.value) return 'form moved on focus';
          parent.append(form);
          other.remove();
          if (inspect() !== 'ready' || prepare() !== 'prepared') return 'nested preparation';
          button.disabled = false;
          recipient.innerText = 'Replying to @writer and @other';
          if (send() === 'pressed') return 'changed audience';
          recipient.innerText = 'Replying to @writer';
          action.setAttribute('aria-disabled','true');
          if (send() === 'pressed') return 'reply disabled before send';
          action.removeAttribute('aria-disabled');
          if (stats.clicks || stats.stray || stats.opens !== 1 || editor.value !== __TEXT__)
            return 'unexpected nested action';
          return send() === 'pressed' ? 'ok' : 'nested send';
        })()
    "#;
    const LATE_FIELD: &str = r#"
        (() => {
          const {form,editor,button,stats} = fixture;
          const inspect = () => __EXPLAIN__;
          const parent = form.previousElementSibling;
          form.remove();
          // An unmarked Reply action in the post's group and a separate,
          // initially disabled submit button below it. No testing attributes.
          parent.insertAdjacentHTML('beforeend',
            '<div role="group"><button aria-label="5 Replies. Reply">5</button></div>' +
            '<div><span>Post your reply</span><button disabled>Reply</button></div>');
          const prompt = parent.lastElementChild;
          if (inspect() !== 'expandable') return 'unmarked reply prompt';
          const area = document.createElement('div');
          area.append(editor,button);
          prompt.replaceWith(area);
          if (inspect() !== 'ready') return 'late unmarked textarea';
          const link = parent.querySelector('a[href*="/status/"]');
          link.href += '/photo/1';
          if (inspect() === 'ready') return 'caption used as media evidence';
          link.innerHTML = '<img width="32" height="32" src="https://pbs.twimg.com/media/sample.jpg">';
          if (inspect() !== 'ready') return 'media permalink not recognized';
          const other = link.cloneNode(true);
          other.href = '/writer/status/2006696907371447507/photo/1';
          link.after(other);
          if (inspect() === 'ready') return 'conflicting media links';
          other.remove();
          if (stats.opens || stats.clicks || stats.edits || stats.stray || editor.value)
            return 'late field side effect';
          if ((__PREPARE__) !== 'prepared') return 'unmarked textarea preparation';
          button.disabled = false;
          return (__SEND__) === 'pressed' ? 'ok' : 'unmarked textarea send';
        })()
    "#;
    const RICH_EDITOR: &str = r#"
        (() => {
          const editor = document.createElement('div');
          editor.setAttribute('role','textbox');
          editor.contentEditable = 'true';
          editor.dataset.testid = 'tweetTextarea_0';
          editor.style.cssText = 'min-height:32px;white-space:pre-wrap';
          document.querySelector('#fixture-form textarea').replaceWith(editor);
          return 'ok';
        })()
    "#;
    const RICH_REVIEW: &str = r#"
        (() => {
          const {editor,button,stats} = fixture;
          if (editor.innerText !== __TEXT__ || stats.clicks || !stats.edits) return 'rich preparation';
          const send = () => __SEND__;
          button.disabled = false;
          const markup = '<div data-block="true"><span>Say </span><img width="20" height="20" alt="💬" src="https://abs.twimg.com/emoji/v2/svg/1f4ac.svg"><span> now</span></div>';
          editor.innerHTML = markup;
          const emoji = editor.querySelector('img');
          emoji.alt = '😄';
          if (send() === 'pressed') return 'spoofed emoji accepted';
          emoji.alt = '💬';
          emoji.hidden = true;
          if (send() === 'pressed') return 'hidden emoji accepted';
          emoji.hidden = false;
          editor.append(' unreviewed');
          if (send() === 'pressed') return 'extra text outside block';
          editor.lastChild.remove();
          editor.firstChild.lastChild.textContent = ' later';
          if ((__ALTERED_SEND__) === 'pressed') return 'unprepared edit accepted';
          editor.firstChild.lastChild.textContent = ' now';
          if (stats.stray || stats.clicks) return 'unexpected press in review';
          if (send() !== 'pressed' || stats.clicks !== 1) return 'verified emoji refused';
          if (send() === 'pressed') return 'replayed press';
          editor.replaceChildren();
          const check = () => __CHECK__;
          if (check() !== 'pending') return 'editor clearing is not a receipt';
          const id = ((BigInt(Date.now()) - 1288834974657n) << 22n).toString();
          const main = document.querySelector('main');
          main.insertAdjacentHTML('beforeend','<article><a href="/reader">Reader</a><a href="/reader/status/'+id+'">1s</a><div lang="en">Say <img alt="💬" width="20" height="20" src="https://abs.twimg.com/emoji/v2/svg/1f44b.svg"> now</div></article>');
          if (check() !== 'pending') return 'spoofed emoji confirmed';
          const posted = main.lastElementChild.querySelector('img');
          posted.src = 'https://abs.twimg.com/emoji/v2/svg/1f4ac.svg';
          if ((__ALTERED_CHECK__) !== 'mismatch') return 'different review accepted';
          if (check() !== 'confirmed:' + id) return 'posted emoji lost';
          return stats.clicks === 1 && !stats.stray ? 'ok' : 'repeated rich press';
        })()
    "#;
    const QUOTE_SOURCE: &str = r#"
        (() => {
          const {form, editor, stats} = fixture;
          const inspect = () => __INSPECT__;
          const route = path => history.replaceState(null,'',path);
          const path = '/writer/status/2006696907371447506';
          route(path);
          if (inspect() !== 'missing') return 'missing quote target';
          form.insertAdjacentHTML('beforebegin','<article><a href="/writer">Writer</a><a href="/writer/status/2006696907371447506">1h</a><div lang="en">Example quote source</div></article>');
          const original = form.previousElementSibling;
          if (inspect() !== 'verified') return 'quote target not identified';
          if ((__PREPARE__) !== 'mismatch' || (__SEND__) === 'pressed') return 'used reply field for quote';
          route(path + '?s=20');
          if (inspect() !== 'mismatch') return 'unexpected source query';
          route(path);
          const twin = original.cloneNode(true);
          original.after(twin);
          if (inspect() !== 'ambiguous') return 'duplicate quote target';
          twin.remove();
          original.querySelector('a').href = '/other';
          if (inspect() !== 'missing') return 'changed quote author';
          original.remove();
          route('/home');
          return stats.edits || stats.stray || stats.clicks || editor.value ? 'quote source side effect' : 'ok';
        })()
    "#;
    const GUARDS: &str = r#"
        (() => {
          const {form, editor, button, stats} = fixture;
          const inspect = () => __INSPECT__;
          const prepare = () => __PREPARE__;
          const send = () => __SEND__;
          if (inspect() !== 'ready' || editor.value || stats.edits) return 'inspection mutated the page';
          const schedule = form.querySelector('[aria-label="Schedule post"]');
          schedule.setAttribute('aria-expanded','true');
          if (inspect() !== 'ambiguous') return 'open scheduler';
          schedule.removeAttribute('aria-expanded');
          if ((__WRONG_OWNER__) !== 'account' || (__WRONG_ID__) !== 'account') return 'owner check';
          if ((__WRONG_ROUTE__) !== 'mismatch') return 'route check';
          if (send() === 'pressed') return 'send skipped preparation';
          editor.value = 'Existing text';
          if (prepare() !== 'ambiguous' || editor.value !== 'Existing text') return 'existing draft';
          editor.value = '';
          const duplicate = form.cloneNode(true);
          form.after(duplicate);
          if (inspect() !== 'ambiguous') return 'two editors';
          duplicate.remove();
          form.insertAdjacentHTML('beforeend','<video></video>');
          if (prepare() !== 'ambiguous' || editor.value) return 'attachment';
          form.lastElementChild.remove();
          if (location.pathname !== '/home') {
            const original = document.querySelector('article');
            const copy = original.cloneNode(true);
            original.after(copy);
            if (inspect() !== 'ambiguous') return 'duplicate reply parent';
            copy.querySelector('a').href = '/other';
            if (inspect() !== 'ambiguous') return 'intervening post';
            copy.remove();
            original.querySelector('a').href = '/other';
            if (inspect() !== 'missing') return 'wrong reply author';
            original.querySelector('a').href = '/writer';
          }
          return stats.clicks || stats.stray || stats.edits || editor.value ? 'unexpected side effect' : 'ok';
        })()
    "#;
    const REVIEW: &str = r#"
        (() => {
          const {form, editor, button, stats} = fixture;
          const send = () => __SEND__;
          const reviewed = editor.value;
          if (reviewed !== __TEXT__ || !stats.edits || stats.clicks || stats.stray) return 'review';
          if (send() !== 'ambiguous') return 'disabled button';
          button.disabled = false;
          const twin = button.cloneNode(true);
          button.after(twin);
          if (send() !== 'ambiguous') return 'duplicate submit';
          twin.remove();
          const userId = document.querySelector('[data-testid="UserId"]');
          userId.textContent = '8';
          if (send() !== 'account') return 'account changed';
          userId.textContent = '7';
          editor.value = reviewed + ' ';
          if (send() !== 'mismatch' || editor.value !== reviewed + ' ') return 'edited text';
          editor.value = reviewed;
          form.insertAdjacentHTML('beforeend','<img alt="Media">');
          if (send() !== 'ambiguous') return 'added media';
          form.lastElementChild.remove();
          const replacement = editor.cloneNode(true);
          replacement.value = reviewed;
          editor.replaceWith(replacement);
          if (send() !== 'mismatch') return 'replaced editor';
          replacement.replaceWith(editor);
          if (editor.value !== reviewed || stats.clicks || stats.stray) return 'unintended send';
          return 'ok';
        })()
    "#;
    const QUOTE_REVIEW: &str = r#"
        (() => {
          const {form,editor,stats} = fixture;
          const send = () => __SEND__;
          if ((__PLAIN_SEND__) !== 'mismatch') return 'quote became a plain post';
          if ((__DIFFERENT_SEND__) !== 'mismatch') return 'different selected quote';
          const expected = "Comment on the original\nhttps://x.com/writer/status/2006696907371447506";
          if (editor.value !== expected) return 'link differs from review';
          editor.value = expected.replace('writer', 'other');
          if (send() !== 'mismatch') return 'edited quote URL';
          editor.value = expected;
          form.insertAdjacentHTML('beforeend','<article><a href="/other">Other</a><a href="/other/status/2006696907371447507">2h</a><div lang="en">Wrong preview</div></article>');
          const preview = form.lastElementChild;
          if (send() !== 'ambiguous') return 'accepted wrong quote preview';
          preview.innerHTML = '<a href="/writer">Writer</a><a href="/writer/status/2006696907371447506">1h</a><div lang="en">Example quote source</div>';
          const twin = preview.cloneNode(true);
          preview.after(twin);
          if (send() !== 'ambiguous') return 'duplicate quote preview';
          twin.remove();
          editor.value = 'Comment on the original';
          if (send() !== 'mismatch') return 'removed canonical URL';
          editor.value = expected;
          if (!__PREVIEW__) preview.remove();
          return stats.stray || stats.clicks ? 'quote activated early' : 'ok';
        })()
    "#;
    const OUTCOME: &str = r#"
        (() => {
          const {editor,stats} = fixture;
          const check = () => __CHECK__;
          if (stats.clicks !== 1 || stats.stray || editor.value !== __TEXT__) return 'single click';
          if (check() !== 'pending' || (__SEND__) === 'pressed') return 'duplicate press';
          editor.value = '';
          if (check() !== 'pending') return 'old toast or empty composer';
          let expected = 'confirmed';
          if (location.pathname === '/home') {
            document.body.insertAdjacentHTML('beforeend','<div role="status">Your post was sent. View</div>');
          } else {
            const id = ((BigInt(Date.now()) - 1288834974657n) << 22n).toString();
            expected += ':' + id;
            const main = document.querySelector('main');
            main.insertAdjacentHTML('beforeend','<article><a href="/reader">Reader</a><a href="/reader/status/'+id+'">1s</a><div lang="en">Other text</div></article>');
            if (check() !== 'pending') return 'wrong status text';
            main.lastElementChild.querySelector('div').textContent = __TEXT__;
          }
          if (check() !== expected || stats.clicks !== 1 || stats.stray || editor.value) return 'publication verification';
          if (document.querySelector('input').value !== 'Unrelated search') return 'search field modified';
          return 'ok';
        })()
    "#;

    type Tests = VecDeque<(String, &'static str)>;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Kind {
        Post,
        Reply,
        LateField,
        Prompt(&'static str),
        EmojiEditor,
        QuoteLink,
        QuotePreview,
    }

    fn steps(kind: Kind) -> Result<Tests, String> {
        let reply = matches!(kind, Kind::Reply | Kind::Prompt(_) | Kind::LateField);
        let quote = matches!(kind, Kind::QuoteLink | Kind::QuotePreview);
        let text = if kind == Kind::EmojiEditor {
            "Say 💬 now"
        } else if quote {
            "Comment on the original"
        } else if reply {
            "Thanks @writer"
        } else {
            "A local test\nWith 'quotes' & 💬"
        };
        let target = ("2006696907371447506", "writer");
        let parent = reply.then_some(target);
        let final_text = if quote {
            quote_text(text, target)?
        } else {
            text.into()
        };
        let script = |step| {
            if quote {
                quote_script("reader", "7", text, target, step)
            } else {
                compose_script("reader", "7", text, parent, step)
            }
        };
        let fill = |s: &str| -> Result<String, String> {
            Ok(s.replace("__INSPECT__", &script(Inspect)?)
                .replace("__PREPARE__", &script(Prepare)?)
                .replace("__SEND__", &script(Send)?)
                .replace("__CHECK__", &script(Check)?)
                .replace(
                    "__WRONG_ROUTE__",
                    &compose_script("reader", "7", text, (!reply).then_some(target), Prepare)?,
                )
                .replace(
                    "__WRONG_OWNER__",
                    &compose_script("someone", "7", text, parent, Prepare)?,
                )
                .replace(
                    "__WRONG_ID__",
                    &compose_script("reader", "8", text, parent, Prepare)?,
                )
                .replace("__TEXT__", &serde_json::json!(final_text).to_string()))
        };
        let mut checks = VecDeque::from([(INIT.into(), "ok")]);
        if kind == Kind::EmojiEditor {
            checks.push_front((RICH_EDITOR.into(), "ok"));
            checks.push_back((script(Inspect)?, "ready"));
            checks.push_back((script(Prepare)?, "prepared"));
            let verify = fill(RICH_REVIEW)?
                .replace(
                    "__ALTERED_SEND__",
                    &compose_script("reader", "7", "Say 💬 later", None, Send)?,
                )
                .replace(
                    "__ALTERED_CHECK__",
                    &compose_script("reader", "7", "Say 💬 later", None, Check)?,
                );
            checks.push_back((verify, "ok"));
            return Ok(checks);
        }
        if reply {
            checks.push_back((REPLY.into(), "ok"));
            let probe = zitter_api::manual::inspect_reply("reader", "7", target)?;
            if kind == Kind::LateField {
                checks.extend([
                    (fill(LATE_FIELD)?.replace("__EXPLAIN__", &probe), "ok"),
                    (fill(OUTCOME)?, "ok"),
                ]);
                return Ok(checks);
            }
            if let Kind::Prompt(mode) = kind {
                let open = zitter_api::manual::expand_reply("reader", "7", target)?;
                let check = REPLY_PROMPT
                    .replace("__MODE__", mode)
                    .replace("__EXPLAIN__", &probe)
                    .replace("__EXPAND__", &open);
                checks.push_back((check, "ok"));
                if mode == "open" {
                    checks.extend([(fill(NESTED_REPLY)?, "ok"), (fill(OUTCOME)?, "ok")]);
                }
                return Ok(checks);
            }
            checks.push_back((REPLY_GAPS.replace("__EXPLAIN__", &probe), "ok"));
        } else if quote {
            checks.push_back((fill(QUOTE_SOURCE)?, "ok"));
        }
        checks.extend([
            (fill(GUARDS)?, "ok"),
            (script(Prepare)?, "prepared"),
            (fill(REVIEW)?, "ok"),
        ]);
        if quote {
            let review = fill(QUOTE_REVIEW)?
                .replace(
                    "__PLAIN_SEND__",
                    &compose_script("reader", "7", &final_text, None, Send)?,
                )
                .replace(
                    "__DIFFERENT_SEND__",
                    &quote_script("reader", "7", text, ("2006696907371447507", "other"), Send)?,
                )
                .replace("__PREVIEW__", &(kind == Kind::QuotePreview).to_string());
            checks.push_back((review, "ok"));
        }
        checks.extend([(script(Send)?, "pressed"), (fill(OUTCOME)?, "ok")]);
        Ok(checks)
    }

    struct LocalPage {
        kind: Kind,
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
        page_started: Instant,
    }
    impl eframe::App for Guard {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            // Pages are polled in sequence. A slow WebKit startup on a CI runner
            // should not consume the time allowed for the remaining cases.
            let outcome = if let Some(page) = self.pages.last_mut() {
                if self.page_started.elapsed() > Duration::from_secs(30) {
                    Err(format!("Composer fixture timed out for {:?}.", page.kind))
                } else {
                    match page.poll() {
                        Ok(done) => {
                            if done {
                                self.pages.pop();
                                self.page_started = Instant::now();
                            }
                            ctx.request_repaint_after(Duration::from_millis(40));
                            return;
                        }
                        Err(error) => Err(error),
                    }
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
        "Zitter offline composer check",
        options,
        Box::new(move |frame| {
            let mut pages = vec![];
            for kind in [
                Kind::Post,
                Kind::Reply,
                Kind::LateField,
                Kind::Prompt("open"),
                Kind::Prompt("long"),
                Kind::Prompt("covered"),
                Kind::Prompt("replaced"),
                Kind::Prompt("ready"),
                Kind::Prompt("changed"),
                Kind::QuoteLink,
                Kind::QuotePreview,
                Kind::EmojiEditor,
            ] {
                let web = webkit::Surface::new(frame)?;
                web.stage();
                web.load_fixture(FIXTURE);
                pages.push(LocalPage {
                    kind,
                    web,
                    checks: steps(kind)?,
                    waiting: None,
                    result: Rc::new(Cell::new(None)),
                });
            }
            Ok(Box::new(Guard {
                pages,
                result: output,
                page_started: Instant::now(),
            }))
        }),
    )?;
    result
        .get()
        .ok_or("Composer fixture was interrupted.")?
        .clone()?;
    println!("Offline WebKit post, reply and quote checks passed. No live account was opened.");
    Ok(())
}
