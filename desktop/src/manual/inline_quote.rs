//! The Post button freezes one comment, account and canonical source.
//! Inspecting a draft or reopening a pending one never grants a new press.
use super::*;

const INTERRUPTED: &str = "The quote was interrupted. Your comment is saved in Drafts.";
const SAVE_FAILED: &str = "Couldn’t save the draft. Nothing was posted.";
const SUCCESS: Duration = Duration::from_secs(4);

pub(super) struct Dispatch {
    context: Id,
    expires: Instant,
}

fn valid_quote(draft: &Draft) -> bool {
    draft.quote
        && !draft.reply
        && draft.card.is_none()
        && reference(draft).is_some_and(|target| quote_text("", target).is_ok())
}

impl Dispatch {
    pub(super) fn current(&self, editor: &Editor, app: &App) -> bool {
        app.manual.quote_owner == Some(app.like_owner())
            && self.context == context(app)
            && app.thread_session()
            && editor.photos.is_empty()
            && app.manual.quote.as_ref().is_some_and(|draft| {
                valid_quote(draft)
                    && editor.matches(draft)
                    && draft.publication_pending == (editor.stage == Stage::Sending)
            })
            // A sent request can only check for a receipt. Losing focus
            // must not discard the result or trigger another press.
            && (editor.stage == Stage::Sending || foreground(app, Dialog::None))
    }
}

impl Editor {
    fn inline_quote(app: &App, draft: &Draft) -> Result<Self, String> {
        if !valid_quote(draft) || draft.publication_pending {
            return Err(INTERRUPTED.into());
        }
        let target = reference(draft).ok_or(INTERRUPTED)?;
        let text = quote_text(&draft.body, target)?;
        if draft.body.is_empty()
            || draft.body != draft.body.trim()
            || text.chars().count() > 280
            || text.chars().any(|c| c.is_control() && c != '\n')
        {
            return Err("Add a comment that fits within 280 characters including the link.".into());
        }
        let mut editor = Editor::review(&app.account, draft, Vec::new())?;
        editor.inline = Some(Dispatch {
            context: context(app),
            expires: Instant::now() + Duration::from_secs(42),
        });
        Ok(editor)
    }

    fn inline_step(&self, now: Instant) -> Result<ComposeStep, &'static str> {
        let request = self.inline.as_ref().ok_or(INTERRUPTED)?;
        if now >= request.expires
            || self.path != "/home"
            || !valid_quote(&self.draft)
            || !self.photos.is_empty()
            || !self.may_continue(self.stage, now)
        {
            return Err(INTERRUPTED);
        }
        match self.stage {
            Stage::Ready => Ok(ComposeStep::Prepare),
            Stage::Prepared => Ok(ComposeStep::Send),
            _ => Err(INTERRUPTED),
        }
    }
}

impl App {
    pub(crate) fn quote_left_context(&self) -> bool {
        self.manual.quote.is_some()
            && (!self.thread_session()
                || self.manual.quote_context != Some(context(self))
                || self.desk != Desk::Feed
                || self.dialog != Dialog::None
                || self.x.updates.switching_tabs())
    }

    pub(crate) fn inline_quote_busy(&self) -> bool {
        self.manual
            .editor
            .as_ref()
            .is_some_and(|editor| editor.inline.is_some())
    }

    pub(crate) fn begin_inline_quote(&mut self, post: &Post) {
        if self.manual.editor.is_some()
            || !self.signed_in()
            || !reader::real(post)
            || self.browser_feed.pasted.contains(&post.id)
        {
            return;
        }
        let target = (post.id.as_str(), post.author.handle.as_str());
        if quote_text("", target).is_err() {
            return;
        }
        if let Some(current) = &self.manual.quote
            && reference(current) == Some(target)
        {
            self.manual.quote_focus = !current.publication_pending;
            return;
        }
        // Resume the most recent comment for this exact post and author.
        // An unresolved submission takes precedence over other comments.
        let draft = self
            .store
            .data
            .drafts
            .iter()
            .filter(|draft| {
                valid_quote(draft)
                    && reference(draft).is_some_and(|(id, author)| {
                        id == post.id && author.eq_ignore_ascii_case(&post.author.handle)
                    })
            })
            .min_by_key(|draft| !draft.publication_pending)
            .cloned()
            .unwrap_or_else(|| {
                let mut draft = self.new_draft();
                draft.quote = true;
                draft.reference = Some(post.clone());
                draft
            });
        self.resume_inline_quote(draft);
    }

    pub(crate) fn resume_inline_quote(&mut self, draft: Draft) {
        if self.manual.editor.is_some() || !self.signed_in() || !valid_quote(&draft) {
            return;
        }
        self.close_inline_quote();
        self.manual.quote_owner = Some(self.like_owner());
        self.manual.quote_context = Some(context(self));
        self.manual.quote_focus = !draft.publication_pending;
        self.manual.quote_error = draft.publication_pending.then(|| UNKNOWN.into());
        // Resuming a populated draft must not turn the second half of
        // a double-click into publication, even if the buttons overlap.
        self.manual.quote_ready_at = (!draft.is_empty()).then(|| Instant::now() + CONFIRM_DELAY);
        if self.manual.quote_ready_at.is_some() {
            self.ctx.request_repaint_after(CONFIRM_DELAY);
        }
        self.manual.quote = Some(draft);
        self.manual.quote_sent = None;
        self.checkpoint("Opened inline quote draft");
        self.ctx.request_repaint();
    }

    pub(crate) fn close_inline_quote(&mut self) {
        if self.inline_quote_busy() {
            self.manual.editor = None;
        }
        if let Some(draft) = self.manual.quote.take()
            && self.manual.quote_owner == Some(self.like_owner())
            && self.signed_in()
        {
            self.store.data.put(&draft);
            self.store.save();
        }
        self.manual.quote_owner = None;
        self.manual.quote_context = None;
        self.manual.quote_ready_at = None;
        self.manual.quote_error = None;
        self.manual.quote_focus = false;
    }

    pub(crate) fn clear_quote_uncertainty(&mut self) {
        if !self.inline_quote_busy()
            && self.manual.quote_owner == Some(self.like_owner())
            && self
                .manual
                .quote
                .as_ref()
                .is_some_and(|draft| draft.publication_pending)
        {
            match self.mark_inline_quote_pending(false) {
                Ok(()) => {
                    self.manual.quote_error = None;
                    self.manual.quote_focus = true;
                    self.manual.quote_ready_at = Some(Instant::now() + CONFIRM_DELAY);
                    self.ctx.request_repaint_after(CONFIRM_DELAY);
                }
                Err(reason) => self.manual.quote_error = Some(reason.into()),
            }
        }
    }

    pub(super) fn mark_inline_quote_pending(&mut self, pending: bool) -> Result<(), &'static str> {
        let draft = self.manual.quote.as_mut().ok_or(INTERRUPTED)?;
        draft.publication_pending = pending;
        self.store.data.put(draft);
        self.store.save();
        if self.store.error.is_some() {
            draft.publication_pending = !pending;
            self.store.data.put(draft);
            return Err(if pending { SAVE_FAILED } else { UNKNOWN });
        }
        Ok(())
    }

    pub(crate) fn submit_inline_quote(&mut self) {
        if self.manual.editor.is_some()
            || !foreground(self, Dialog::None)
            || self.quote_left_context()
            || self
                .manual
                .quote_ready_at
                .is_some_and(|at| Instant::now() < at)
        {
            return;
        }
        let Some(draft) = self.manual.quote.as_ref() else {
            return;
        };
        if draft.publication_pending {
            self.manual.quote_error = Some(UNKNOWN.into());
            return;
        }
        if !self.can_publish_draft(draft)
            || !self.thread_session()
            || self.manual.quote_owner != Some(self.like_owner())
        {
            self.manual.quote_error =
                Some("Check your account and enable “Quote” in Settings → Access to X.".into());
            return;
        }
        let mut draft = draft.clone();
        draft.body = draft.body.trim().replace("\r\n", "\n");
        let editor = match Editor::inline_quote(self, &draft) {
            Ok(editor) => editor,
            Err(reason) => {
                self.manual.quote_error = Some(reason);
                return;
            }
        };
        self.store.data.put(&draft);
        self.store.save();
        if self.store.error.is_some() {
            self.manual.quote_error = Some(SAVE_FAILED.into());
            return;
        }
        self.manual.quote = Some(draft);
        self.manual.quote_focus = false;
        self.manual.quote_error = None;
        self.manual.editor = Some(editor);
        self.checkpoint("User requested publication of an inline quote");
        self.ctx.request_repaint();
    }

    pub(super) fn continue_inline_quote(
        &mut self,
        editor: &mut Editor,
        now: Instant,
    ) -> Result<(), &'static str> {
        let step = editor.inline_step(now)?;
        if !editor.current(self) || !foreground(self, Dialog::None) {
            return Err(INTERRUPTED);
        }
        let web = editor
            .loaded()
            .filter(|web| web.window_visible())
            .ok_or(INTERRUPTED)?;
        let script = zeroize::Zeroizing::new(editor.script(step).map_err(|_| INTERRUPTED)?);
        let stage = match step {
            ComposeStep::Prepare => Stage::Preparing,
            ComposeStep::Send => {
                // Persist first. A lost callback, quitting or navigating
                // away after this point must never enable an automatic retry.
                self.mark_inline_quote_pending(true)?;
                Stage::Sending
            }
            _ => return Err(INTERRUPTED),
        };
        editor.pending = Some((
            Request::Composer(step),
            observe_review(web, &script, &self.ctx),
        ));
        editor.stage = stage;
        editor.deadline = now + Duration::from_secs(14);
        Ok(())
    }

    pub(super) fn finish_inline_quote(&mut self) {
        self.manual.quote = None;
        self.manual.quote_owner = None;
        self.manual.quote_context = None;
        self.manual.quote_ready_at = None;
        self.manual.quote_error = None;
        self.manual.quote_focus = false;
        self.manual.quote_sent = Some(Instant::now() + SUCCESS);
        self.ctx.request_repaint();
        self.ctx.request_repaint_after(SUCCESS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ComposeStep::*;

    fn window() -> (App, Post) {
        let (mut app, mut post) = crate::manual::tests::fixture();
        post.author.handle = "writer".into();
        app.welcome = None;
        let _ = app.ctx.run(
            RawInput {
                focused: true,
                ..Default::default()
            },
            |_| {},
        );
        app.draft.body = "Private full editor draft".into();
        app.store.data.quick = "Private quick draft".into();
        app.begin_inline_quote(&post);
        app.manual.quote.as_mut().unwrap().body = "A comment".into();
        (app, post)
    }

    fn transaction(app: &App) -> Editor {
        Editor::inline_quote(app, app.manual.quote.as_ref().unwrap()).unwrap()
    }

    #[test]
    fn opening_and_reopening_a_quote_preserves_the_comment_and_other_drafts() {
        let (mut app, post) = window();
        let id = app.manual.quote.as_ref().unwrap().id;
        assert!(app.manual.quote_focus && app.manual.editor.is_none());
        assert!(app.dialog == Dialog::None && !app.quote_left_context());
        app.close_inline_quote();
        assert_eq!(app.store.data.drafts[0].id, id);
        app.begin_inline_quote(&post);
        let draft = app.manual.quote.as_ref().unwrap();
        assert_eq!(draft.id, id);
        assert_eq!(draft.body, "A comment");
        assert_eq!(reference(draft), Some((post.id.as_str(), "writer")));
        assert_eq!(app.store.data.quick, "Private quick draft");
        assert_eq!(app.draft.body, "Private full editor draft");
        assert!(app.manual.editor.is_none() && app.browser_requests.is_empty());
        assert!(app.toast.is_none());
        app.login.grant_for_test(false);
        app.submit_inline_quote();
        assert!(app.manual.editor.is_none());
    }

    #[test]
    fn one_quote_request_needs_exact_source_then_empty_editor_then_prepared_text() {
        let (mut app, post) = window();
        let mut editor = transaction(&app);
        let now = Instant::now();
        assert!(editor.inline_step(now).is_err());
        assert!(editor.received(Inspect, "ready", now).is_err());
        assert!(!editor.script(Inspect).unwrap().contains("A comment"));
        assert!(!editor.received(Inspect, "verified", now).unwrap());
        assert!(editor.inline_step(now).is_err());
        assert!(!editor.received(Inspect, "ready", now).unwrap());
        assert_eq!(editor.inline_step(now), Ok(Prepare));
        let edit = editor.script(Prepare).unwrap();
        assert!(edit.contains(&format!("https://x.com/writer/status/{}", post.id)));
        assert!(!edit.contains("Private full") && !edit.contains("Private quick"));
        editor.stage = Stage::Preparing;
        assert!(editor.inline_step(now).is_err());
        assert!(!editor.received(Prepare, "prepared", now).unwrap());
        assert!(editor.inline_step(now).is_err());
        let sent = now + CONFIRM_DELAY;
        assert_eq!(editor.inline_step(sent), Ok(Send));
        app.mark_inline_quote_pending(true).unwrap();
        editor.stage = Stage::Sending;
        assert!(editor.inline_step(sent).is_err());
        assert!(!editor.received(Send, "pressed", sent).unwrap());
        assert!(editor.inline_step(sent).is_err());
        assert!(!editor.received(Check, "pending", sent).unwrap());
        assert!(editor.received(Check, "confirmed", sent).unwrap());
        app.finish_review(editor);
        assert!(app.manual.quote.is_none() && app.manual.quote_sent.is_some());
        assert!(app.manual.receipt.is_none() && app.toast.is_none());
        assert!(app.store.data.drafts.is_empty() && app.browser_requests.is_empty());
        assert_eq!(app.draft.body, "Private full editor draft");
        assert_eq!(app.store.data.quick, "Private quick draft");
    }

    #[test]
    fn changed_target_view_account_or_text_and_expiry_cannot_send() {
        let (mut app, _) = window();
        let mut editor = transaction(&app);
        let current = |app: &App| editor.inline.as_ref().unwrap().current(&editor, app);
        assert!(current(&app));
        app.manual.quote.as_mut().unwrap().body.push('!');
        assert!(!current(&app));
        app.manual.quote.as_mut().unwrap().body.pop();
        app.view = View::Profile;
        assert!(app.quote_left_context() && !current(&app));
        app.view = View::Timeline;
        app.account.id.push('1');
        assert!(app.quote_left_context() && !current(&app));
        app.account.id.pop();
        assert!(current(&app));
        app.manual
            .quote
            .as_mut()
            .unwrap()
            .reference
            .as_mut()
            .unwrap()
            .id
            .push('1');
        assert!(!current(&app));
        let now = Instant::now();
        editor.received(Inspect, "verified", now).unwrap();
        editor.received(Inspect, "ready", now).unwrap();
        assert!(editor.inline_step(now + Duration::from_secs(43)).is_err());
        let mut regular = Editor::new(&app.account, &editor.draft).unwrap();
        regular.received(Inspect, "verified", now).unwrap();
        regular.received(Inspect, "ready", now).unwrap();
        assert!(regular.inline_step(now).is_err());
    }

    #[test]
    fn closing_an_uncertain_send_persists_the_warning_and_never_replays_it() {
        let (mut app, post) = window();
        let mut editor = transaction(&app);
        app.mark_inline_quote_pending(true).unwrap();
        editor.stage = Stage::Sending;
        app.manual.editor = Some(editor);
        app.clear_quote_uncertainty();
        app.request_like(&post);
        assert!(app.inline_quote_busy() && !app.heart_in_flight() && app.toast.is_none());
        app.close_inline_quote();
        assert!(!app.inline_quote_busy());
        app.begin_inline_quote(&post);
        assert!(app.manual.quote.as_ref().unwrap().publication_pending);
        assert_eq!(app.manual.quote_error.as_deref(), Some(UNKNOWN));
        assert!(Editor::inline_quote(&app, app.manual.quote.as_ref().unwrap()).is_err());
        app.submit_inline_quote();
        assert!(app.manual.editor.is_none() && app.store.data.drafts[0].publication_pending);
        app.clear_quote_uncertainty();
        assert!(!app.store.data.drafts[0].publication_pending);
        assert!(app.manual.editor.is_none() && app.manual.quote_error.is_none());
        assert!(
            app.manual
                .quote_ready_at
                .is_some_and(|at| at > Instant::now())
        );
        app.submit_inline_quote();
        assert!(app.manual.editor.is_none() && app.manual.quote_error.is_none());
    }

    #[test]
    fn private_references_and_comments_that_cannot_fit_never_create_requests() {
        let (app, _) = window();
        let mut draft = app.manual.quote.clone().unwrap();
        draft.quote = false;
        assert!(Editor::inline_quote(&app, &draft).is_err());
        draft.quote = true;
        for body in ["", "   ", "a\tb", &"x".repeat(280)] {
            draft.body = body.into();
            assert!(Editor::inline_quote(&app, &draft).is_err());
        }
        assert!(app.manual.editor.is_none() && app.browser_requests.is_empty());
    }
}
