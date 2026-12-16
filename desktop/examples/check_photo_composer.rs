//! Local WebKit smoke test for opt-in photo posts and replies. Only synthetic
//! JPEGs and CSP-restricted, nonpersistent fixture documents are used.
//! cargo run --locked --offline -p zitter --example check_photo_composer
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
    use base64::{Engine, engine::general_purpose::STANDARD};
    use eframe::egui::{self, ViewportCommand};
    use image::{Rgb, RgbImage, codecs::jpeg::JpegEncoder};
    use std::{
        cell::{Cell, OnceCell},
        rc::Rc,
        time::{Duration, Instant},
    };
    use zitter_api::manual::{ComposeStep::*, compose_script, photo_script};

    const FIXTURE: &str = r#"
      <meta http-equiv="x-dns-prefetch-control" content="off">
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
        <form id="offline-photos">
          <textarea aria-multiline="true" placeholder="What’s happening?"></textarea>
          <input type="file" data-testid="fileInput" accept="image/jpeg,image/png" multiple hidden>
          <button type="submit" data-testid="tweetButtonInline" disabled>Post</button>
        </form>
      </main>
      <div role="alert">Your post was sent. View</div>
    "#;

    // Local listeners simulate a site's asynchronous preview, never a real
    // upload. Keep progress visible until every FileReader and image finished.
    const INSTALL: &str = r#"
      (() => {
        const form = document.querySelector('#offline-photos');
        if (!form || location.pathname !== '/home') return 'wrong fixture';
        const editor = form.querySelector('textarea'), input = form.querySelector('input');
        const button = form.querySelector('button'), user = document.querySelector('[data-testid="UserId"]');
        const text = __TEXT__, expected = __PHOTOS__;
        if (__REPLY__) {
          history.replaceState(null,'','/writer/status/2006696907371447506');
          form.insertAdjacentHTML('beforebegin','<article><a href="/writer">Writer</a><a href="/writer/status/2006696907371447506">1h</a><div lang="en">Sample parent</div></article>');
          editor.placeholder = 'Post your reply';
          button.innerText = 'Reply';
        }
        const attachments = document.createElement('div');
        attachments.dataset.testid = 'attachments';
        const progress = document.createElement('div');
        progress.setAttribute('role','progressbar');
        progress.innerText = 'Uploading';
        let changes = 0, clicks = 0, edits = 0, stray = 0, failure = '';
        document.addEventListener('click', event => {
          event.preventDefault();
          event.stopImmediatePropagation();
          if (event.target === button) clicks++; else stray++;
        },true);
        document.addEventListener('submit',event => { event.preventDefault(); stray++; },true);
        editor.addEventListener('input', () => edits++);
        input.addEventListener('change', () => {
          if (++changes !== 1) return;
          if (input.files.length !== expected.length) { failure = 'wrong file count'; return; }
          button.before(attachments);
          attachments.append(progress);
          Array.from(input.files).forEach((file, i) => {
            if (file.type !== 'image/jpeg' || file.name !== 'photo-' + (i+1) + '.jpg') {
              failure = 'unexpected file type or name';
              return;
            }
            const img = document.createElement('img');
            img.alt = 'Image';
            attachments.append(img);
            const reader = new FileReader();
            reader.onerror = img.onerror = () => { failure = 'preview could not load'; };
            reader.onload = () => {
              if (reader.result !== 'data:image/jpeg;base64,' + expected[i]) failure = 'changed file or order';
              else img.src = __REPLY__ || expected.length === 4 ? URL.createObjectURL(file) : reader.result;
            };
            reader.readAsDataURL(file);
          });
        });
        const inspect = () => __INSPECT__;
        const prepare = () => __PREPARE__;
        const media = () => __MEDIA__;
        const send = () => __SEND__;
        const changedFiles = () => __CHANGED_FILES__;
        const check = () => __CHECK__;
        const plain = () => __PLAIN__;
        const initial = inspect();
        if (initial !== 'ready' || inspect() !== 'ready') return 'inspection returned ' + initial;
        if (__REPLY__) {
          const parent = form.previousElementSibling;
          parent.insertAdjacentHTML('beforeend','<div role="group"><button aria-label="2 Replies. Reply" disabled>2</button></div>');
          if (inspect() !== 'reply-disabled' || prepare() === 'uploading') return 'disabled photo reply';
          parent.lastElementChild.remove();
        }
        if (input.files.length || editor.value || edits || changes || clicks || stray) return 'inspection side effect';
        // Unrelated media in an otherwise pristine text composer must be
        // rejected independently of the later one-review-per-page guard.
        button.before(attachments);
        if (plain() !== 'ambiguous' || editor.value || edits) return 'plain composer accepted media';
        attachments.remove();
        user.textContent = '8';
        if (prepare() !== 'account') return 'wrong account prepared';
        user.textContent = '7';
        if (send() === 'pressed' || media() === 'prepared') return 'skipped preparation';
        if (input.files.length || editor.value || edits || changes || clicks || stray) return 'early side effect';
        const upload = prepare();
        if (upload !== 'uploading') return 'preparation returned ' + upload;
        if (failure) return failure;
        if (changes !== 1 || clicks || stray || editor.value !== text) return 'upload not isolated';
        const preparedEdits = edits;
        if (prepare() === 'uploading' || changes !== 1) return 'duplicate upload';
        if (media() !== 'pending' || send() === 'pressed') return 'accepted unfinished upload';
        globalThis.review = () => {
          if (failure) return failure;
          const images = Array.from(attachments.querySelectorAll('img'));
          if (images.length !== expected.length) return 'wrong number of previews';
          if (images.some(img => !img.complete || !img.naturalWidth)) return 'waiting';
          progress.remove();
          if (media() !== 'pending') return 'ignored disabled button';
          attachments.append(progress);
          button.disabled = false;
          if (media() !== 'pending') return 'ignored upload progress';
          progress.remove();
          const last = images[images.length - 1];
          last.remove();
          if (media() === 'prepared' || send() === 'pressed') return 'incomplete preview';
          attachments.append(last);
          if (__REPLY__) input.value = '';
          if (changes !== 1 || edits !== preparedEdits || clicks || stray) return 'premature side effect';
          return 'ok';
        };
        globalThis.verify = media;
        globalThis.finish = () => {
          const images = Array.from(attachments.querySelectorAll('img'));
          if (changes !== 1 || edits !== preparedEdits || clicks || stray) return 'media check mutated page';
          user.textContent = '8';
          if (send() !== 'account') return 'wrong account sent';
          user.textContent = '7';
          if (changedFiles() === 'pressed') return 'wrong file binding';
          editor.value = text + '!';
          if (send() === 'pressed') return 'changed caption';
          editor.value = text;
          if (__REPLY__) {
            const author = form.previousElementSibling.querySelector('a');
            author.href = '/other';
            if (send() === 'pressed') return 'changed reply author';
            author.href = '/writer';
          }
          const last = images[images.length - 1];
          last.remove();
          if (send() === 'pressed') return 'removed preview';
          attachments.append(last);
          if (images.length > 1) {
            attachments.prepend(last);
            if (send() === 'pressed') return 'reordered previews';
            attachments.append(last);
          }
          const extra = document.createElement('video');
          form.append(extra);
          if (send() === 'pressed') return 'unrelated media';
          extra.remove();
          if (changes !== 1 || clicks || stray || edits !== preparedEdits) return 'unexpected edit or send';
          const result = send();
          if (result !== 'pressed' || clicks !== 1) return 'explicit send returned ' + result;
          if (send() === 'pressed' || prepare() === 'uploading') return 'replayed send';
          if (check() !== 'pending') return 'unconfirmed send';
          editor.value = '';
          input.value = '';
          attachments.remove();
          for (const img of images) if (img.src.startsWith('blob:')) URL.revokeObjectURL(img.src);
          if (check() !== 'pending') return 'stale toast';
          document.body.insertAdjacentHTML('beforeend','<div role="status">Your post was sent. View</div>');
          if (check() !== 'confirmed') return 'fresh confirmation';
          return changes === 1 && clicks === 1 && !stray && edits === preparedEdits ? 'ok' : 'unexpected side effect';
        };
        return 'ok';
      })()
    "#;

    fn jpeg(color: [u8; 3]) -> image::ImageResult<Vec<u8>> {
        let pixels = RgbImage::from_pixel(48, 32, Rgb(color));
        let mut bytes = Vec::new();
        JpegEncoder::new(&mut bytes).encode_image(&pixels)?;
        Ok(bytes)
    }

    fn install(text: &str, reply: bool, photos: &[&[u8]]) -> Result<String, String> {
        let parent = reply.then_some(("2006696907371447506", "writer"));
        let script = |step| photo_script("reader", "7", text, parent, photos, step);
        let encoded: Vec<_> = photos.iter().map(|p| STANDARD.encode(p)).collect();
        let inspect = script(Inspect)?;
        let media = script(CheckMedia)?;
        let send = script(Send)?;
        let check = script(Check)?;
        if !text.is_empty() && inspect.contains(text) {
            return Err("Inspection included the draft.".into());
        }
        for action in [&inspect, &media, &send, &check] {
            if encoded.iter().any(|bytes| action.contains(bytes)) {
                return Err("Only preparation may include file data.".into());
            }
        }
        let mut changed = photos.to_vec();
        let green = jpeg([40, 250, 70]).map_err(|e| e.to_string())?;
        changed[0] = &green;
        Ok(INSTALL
            .replace("__TEXT__", &serde_json::json!(text).to_string())
            .replace("__PHOTOS__", &serde_json::json!(encoded).to_string())
            .replace("__REPLY__", &reply.to_string())
            .replace("__INSPECT__", &inspect)
            .replace("__PREPARE__", &script(Prepare)?)
            .replace("__MEDIA__", &media)
            .replace("__SEND__", &send)
            .replace(
                "__CHANGED_FILES__",
                &photo_script("reader", "7", text, parent, &changed, Send)?,
            )
            .replace("__CHECK__", &check)
            .replace(
                "__PLAIN__",
                &compose_script("reader", "7", "Plain", parent, Prepare)?,
            ))
    }

    struct Page {
        name: &'static str,
        web: webkit::Surface,
        install: String,
        step: usize,
        waiting: bool,
        received: Rc<Cell<Option<Result<String, String>>>>,
    }
    impl Page {
        fn poll(&mut self) -> Result<bool, String> {
            let steps = [
                (self.install.as_str(), "ok", None),
                ("review()", "ok", Some("waiting")),
                ("verify()", "prepared", Some("pending")),
                ("finish()", "ok", None),
            ];
            if self.web.loading() || self.web.path().is_none() {
                return Ok(false);
            }
            let (script, expected, waiting) = steps[self.step];
            if self.waiting {
                let Some(response) = self.received.take() else {
                    return Ok(false);
                };
                self.waiting = false;
                let value = response.map_err(|_| {
                    format!("{} step {} could not be evaluated.", self.name, self.step)
                })?;
                if value == expected {
                    self.step += 1;
                } else if waiting != Some(value.as_str()) {
                    return Err(format!("{} step {} failed ({value})", self.name, self.step));
                }
                return Ok(self.step == steps.len());
            }
            self.waiting = true;
            let received = self.received.clone();
            let check = format!(
                r#"(() => {{
                try {{ return ({script}); }}
                catch (error) {{ return "local " + error.name + " at line " + error.line; }}
            }})()"#
            );
            self.web
                .evaluate(&check, move |data| received.set(Some(data)));
            Ok(false)
        }
    }

    struct Check {
        pages: Vec<Page>,
        result: Rc<OnceCell<Result<(), String>>>,
        page_started: Instant,
    }
    impl eframe::App for Check {
        fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
            // Pages are polled in sequence. A slow WebKit startup on a CI runner
            // should not consume the time allowed for the remaining cases.
            let outcome = if let Some(page) = self.pages.last_mut() {
                if self.page_started.elapsed() > Duration::from_secs(30) {
                    Err(format!(
                        "Photo composer fixture timed out for {}.",
                        page.name
                    ))
                } else {
                    match page.poll() {
                        Ok(done) => {
                            if done {
                                self.pages.pop();
                                self.page_started = Instant::now();
                            }
                            ctx.request_repaint_after(Duration::from_millis(30));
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
    let red = jpeg([250, 40, 70])?;
    let blue = jpeg([40, 70, 250])?;
    let files = [red.as_slice(), blue.as_slice()];
    let gold = jpeg([210, 190, 40])?;
    let teal = jpeg([10, 170, 180])?;
    let four = [
        red.as_slice(),
        blue.as_slice(),
        gold.as_slice(),
        teal.as_slice(),
    ];
    let examples = [
        ("four photos", install("Four colours", false, &four)?),
        ("photo only", install("", false, &files[..1])?),
        ("captioned pair", install("Two colours", false, &files)?),
        ("reply", install("Thanks @writer", true, &files)?),
    ];
    eframe::run_native(
        "Zitter offline photo composer check",
        options,
        Box::new(move |frame| {
            let mut pages = Vec::new();
            for (name, install) in examples {
                let web = webkit::Surface::new(frame)?;
                web.stage();
                web.load_fixture(FIXTURE);
                pages.push(Page {
                    name,
                    web,
                    install,
                    step: 0,
                    waiting: false,
                    received: Rc::new(Cell::new(None)),
                });
            }
            Ok(Box::new(Check {
                pages,
                result: output,
                page_started: Instant::now(),
            }))
        }),
    )?;
    result
        .get()
        .ok_or("Photo composer fixture was interrupted.")?
        .clone()?;
    println!("Offline WebKit photo-only post, captioned post and reply checks passed.");
    Ok(())
}
