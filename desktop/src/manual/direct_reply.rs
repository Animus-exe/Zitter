//! Only an explicit Reply click creates a dispatch. Its companion can open
//! one verified prompt, prepare this draft and submit it once.
use super::*;

const INTERRUPTED: &str = "Reply interrupted. Your draft is still here.";
const SAVE_FAILED: &str = "Couldn’t save the reply. Nothing was sent.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Thread,
    Editor,
}

impl Origin {
    fn active(self, app: &App) -> bool {
        let dialog = match self {
            Self::Thread => Dialog::None,
            Self::Editor => Dialog::Editor,
        };
        foreground(app, dialog) && !Popup::is_any_open(&app.ctx)
    }
}

pub(super) struct Dispatch {
    origin: Origin,
    desk: Desk,
    context: Id,
    expires: Instant,
}

fn same_thread(app: &App, draft: &Draft) -> bool {
    app.view == View::Thread
        && draft.reference.as_ref().is_some_and(|post| {
            reader::real(post)
                && reader::id_from_link(&app.lookup).as_deref() == Some(&post.id)
                && app
                    .posts
                    .first()
                    .is_some_and(|p| conversation::same_post(p, post))
        })
}

impl Dispatch {
    pub(super) fn current(&self, editor: &Editor, app: &App) -> bool {
        let sent = editor.stage == Stage::Sending;
        if self.desk != app.desk
            || self.context != context(app)
            || !app.thread_session()
            || !app.allow_replies()
            || (!sent && (!self.origin.active(app) || Instant::now() >= self.expires))
        {
            return false;
        }
        let matches = |draft: &Draft| editor.matches(draft) && draft.publication_pending == sent;
        match self.origin {
            Origin::Thread => {
                editor.photos.is_empty()
                    && same_thread(app, &editor.draft)
                    && app.store.data.drafts.iter().any(matches)
            }
            Origin::Editor => {
                app.dialog == Dialog::Editor
                    && app.confirming
                    && matches(&app.draft)
                    && !app.photos.busy()
                    && editor.same_photos(&app.photos.bytes())
                    && (editor.photos.is_empty() || app.allow_photos())
            }
        }
    }
}

impl Editor {
    pub(super) fn inline_reply(&self) -> bool {
        self.reply
            .as_ref()
            .is_some_and(|r| r.origin == Origin::Thread)
    }

    fn direct_reply(app: &App, draft: &Draft, origin: Origin) -> Result<Self, String> {
        if !draft.reply || draft.quote || draft.card.is_some() || draft.publication_pending {
            return Err(INTERRUPTED.into());
        }
        let photos = match origin {
            Origin::Thread if same_thread(app, draft) => Vec::new(),
            Origin::Thread => return Err(INTERRUPTED.into()),
            Origin::Editor => app.photos.bytes(),
        };
        let text = &draft.body;
        if text.is_empty() && photos.is_empty()
            || text.trim() != text
            || text.chars().count() > 280
            || text.chars().any(|c| c.is_control() && c != '\n')
        {
            return Err("Use up to 280 characters or attach a photo to reply.".into());
        }
        let mut editor = Self::review(&app.account, draft, photos)?;
        let seconds = if editor.photos.is_empty() { 42 } else { 102 };
        editor.reply = Some(Dispatch {
            origin,
            desk: app.desk,
            context: context(app),
            expires: Instant::now() + Duration::from_secs(seconds),
        });
        Ok(editor)
    }

    fn reply_step(&self, now: Instant) -> Result<Request, &'static str> {
        let dispatch = self.reply.as_ref().ok_or(INTERRUPTED)?;
        let (id, author) = reference(&self.draft).ok_or(INTERRUPTED)?;
        if now >= dispatch.expires
            || self.path != format!("/{author}/status/{id}")
            || !self.may_continue(self.stage, now)
        {
            return Err(INTERRUPTED);
        }
        match self.stage {
            Stage::Expandable => Ok(Request::ExpandReply),
            Stage::Ready => Ok(Request::Composer(ComposeStep::Prepare)),
            Stage::Prepared => Ok(Request::Composer(ComposeStep::Send)),
            _ => Err(INTERRUPTED),
        }
    }
}

impl App {
    pub(crate) fn delay_reply_button(&mut self) {
        self.manual.reply_ready_at = Some(Instant::now() + CONFIRM_DELAY);
        self.ctx.request_repaint_after(CONFIRM_DELAY);
    }

    pub(crate) fn reply_button_ready(&self) -> bool {
        self.manual.editor.is_none()
            && self.draft.reply
            && !self.draft.publication_pending
            && !self.confirming
            && Origin::Editor.active(self)
            && self
                .manual
                .reply_ready_at
                .is_none_or(|at| Instant::now() >= at)
    }

    pub(crate) fn inline_reply_busy(&self) -> bool {
        self.manual
            .editor
            .as_ref()
            .is_some_and(Editor::inline_reply)
    }

    pub(crate) fn inline_reply_stage(&self, post: &Post) -> Option<Stage> {
        let editor = self.manual.editor.as_ref()?;
        (editor.inline_reply() && conversation::same_post(editor.draft.reference.as_ref()?, post))
            .then_some(editor.stage)
    }

    pub(crate) fn cancel_inline_reply(&mut self) {
        if self.inline_reply_busy() && self.review_stage() != Stage::Sending {
            self.manual.editor = None;
            self.ctx.request_repaint();
        }
    }

    pub(crate) fn submit_inline_reply(&mut self, draft: Draft) {
        self.begin_reply(draft, Origin::Thread);
    }

    pub(crate) fn submit_reply(&mut self) {
        if self.reply_button_ready() {
            self.begin_reply(self.draft.clone(), Origin::Editor);
        }
    }

    fn begin_reply(&mut self, mut draft: Draft, origin: Origin) {
        if self.manual.editor.is_some() || draft.publication_pending {
            return;
        }
        if !origin.active(self) {
            self.error = Some(INTERRUPTED.into());
            return;
        }
        if !self.can_publish_draft(&draft) || !self.thread_session() {
            self.error = Some("Reconnect and enable Reply in Settings → Access to X.".into());
            return;
        }
        if origin == Origin::Editor
            && (self.photos.busy() || self.photos.len() != 0 && !self.allow_photos())
        {
            self.error = Some("Finish loading photos and enable uploads before replying.".into());
            return;
        }
        if self.store.data.drafts.iter().any(|saved| {
            saved.id == draft.id
                && (saved.publication_pending
                    || saved.body != draft.body
                    || !saved.reply
                    || saved.quote
                    || reference(saved) != reference(&draft))
        }) {
            self.error = Some(INTERRUPTED.into());
            return;
        }
        draft.body = draft.body.trim().replace("\r\n", "\n");
        let editor = match Editor::direct_reply(self, &draft, origin) {
            Ok(editor) => editor,
            Err(reason) => {
                self.error = Some(reason);
                return;
            }
        };
        self.store.data.put(&draft);
        self.store.save();
        if origin == Origin::Editor {
            self.draft = draft;
        }
        if self.store.error.is_some() {
            self.error = Some(SAVE_FAILED.into());
            return;
        }
        self.confirming = origin == Origin::Editor;
        self.error = None;
        self.manual.editor = Some(editor);
        self.checkpoint("User requested a reply");
        self.ctx.request_repaint();
    }

    // Persist uncertainty before the only Send. A photo-only draft lives in
    // the full editor for this session and cannot be reopened after a restart.
    pub(super) fn mark_reply_pending(
        &mut self,
        editor: &Editor,
        pending: bool,
    ) -> Result<(), &'static str> {
        let mut draft = editor.draft.clone();
        if !draft.is_empty() {
            let saved = self
                .store
                .data
                .drafts
                .iter()
                .find(|saved| saved.id == draft.id)
                .ok_or(INTERRUPTED)?;
            if !editor.matches(saved) || saved.publication_pending == pending {
                return Err(INTERRUPTED);
            }
            draft.publication_pending = pending;
            self.store.data.put(&draft);
            self.store.save();
            if self.store.error.is_some() {
                draft.publication_pending = !pending;
                self.store.data.put(&draft);
                return Err(if pending { SAVE_FAILED } else { UNKNOWN });
            }
        }
        if !editor.inline_reply() {
            self.draft.publication_pending = pending;
        }
        Ok(())
    }

    pub(super) fn continue_reply(
        &mut self,
        editor: &mut Editor,
        now: Instant,
    ) -> Result<(), &'static str> {
        let request = editor.reply_step(now)?;
        if !editor.current(self) {
            return Err(INTERRUPTED);
        }
        let web = editor
            .loaded()
            .filter(|web| web.window_visible())
            .ok_or(INTERRUPTED)?;
        let (script, stage) = match request {
            Request::ExpandReply => (editor.expansion_script(), Stage::Opening),
            Request::Composer(ComposeStep::Prepare) => {
                (editor.script(ComposeStep::Prepare), Stage::Preparing)
            }
            Request::Composer(ComposeStep::Send) => {
                (editor.script(ComposeStep::Send), Stage::Sending)
            }
            _ => return Err(INTERRUPTED),
        };
        let script = zeroize::Zeroizing::new(script.map_err(|_| INTERRUPTED)?);
        if stage == Stage::Sending {
            self.mark_reply_pending(editor, true)?;
        }
        editor.pending = Some((request, observe_review(web, &script, &self.ctx)));
        if stage == Stage::Opening {
            editor.expansion_sent = true;
            editor.inspection = None;
        }
        editor.stage = stage;
        editor.deadline = now + Duration::from_secs(14);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ComposeStep::*;

    fn window(origin: Origin) -> (App, Draft) {
        let (mut app, mut post) = crate::manual::tests::fixture();
        app.welcome = None;
        let _ = app.ctx.run(
            RawInput {
                focused: true,
                ..Default::default()
            },
            |_| {},
        );
        post.author.handle = "writer".into();
        app.posts[0] = post.clone();
        app.view = View::Thread;
        app.lookup = format!("https://x.com/writer/status/{}", post.id);
        let mut draft = app.new_draft();
        draft.reply = true;
        draft.body = "Reply to this exact post".into();
        draft.reference = Some(post);
        app.store.data.put(&draft);
        if origin == Origin::Editor {
            app.edit(draft.clone());
        } else {
            app.draft.body = "Unrelated draft".into();
        }
        (app, draft)
    }

    #[test]
    fn one_request_prepares_verifies_and_sends_once_with_or_without_a_prompt() {
        for origin in [Origin::Thread, Origin::Editor] {
            for collapsed in [false, true] {
                let (mut app, draft) = window(origin);
                let mut editor = Editor::direct_reply(&app, &draft, origin).unwrap();
                app.confirming = origin == Origin::Editor;
                assert!(editor.reply.as_ref().unwrap().current(&editor, &app));
                let now = Instant::now();
                assert!(editor.reply_step(now).is_err());
                if collapsed {
                    editor.received(Inspect, "expandable", now).unwrap();
                    editor
                        .received(Inspect, "expandable", now + PROMPT_DELAY)
                        .unwrap();
                    assert_eq!(editor.reply_step(editor.next), Ok(Request::ExpandReply));
                    assert!(!editor.expansion_script().unwrap().contains(&draft.body));
                    editor.expansion_sent = true;
                    editor.stage = Stage::Opening;
                    editor.expanded("expanded", editor.next).unwrap();
                    assert!(editor.reply_step(editor.next).is_err());
                }
                editor.received(Inspect, "ready", editor.next).unwrap();
                assert_eq!(
                    editor.reply_step(editor.next),
                    Ok(Request::Composer(Prepare))
                );
                editor.stage = Stage::Preparing;
                assert!(editor.reply_step(editor.next).is_err());
                editor.received(Prepare, "prepared", editor.next).unwrap();
                let at = editor.next;
                assert_eq!(editor.reply_step(at), Ok(Request::Composer(Send)));
                app.mark_reply_pending(&editor, true).unwrap();
                editor.stage = Stage::Sending;
                assert!(editor.reply.as_ref().unwrap().current(&editor, &app));
                assert!(app.store.data.drafts[0].publication_pending);
                assert!(editor.reply_step(at).is_err());
                assert!(!editor.received(Send, "pressed", at).unwrap());
                assert!(editor.reply_step(editor.next).is_err());
                assert!(editor.received(Check, "confirmed", editor.next).unwrap());
                app.finish_review(editor);
                assert!(app.store.data.drafts.is_empty());
                assert!(app.manual.receipt.is_some());
                assert!(app.dialog == Dialog::None);
                if origin == Origin::Thread {
                    assert_eq!(app.draft.body, "Unrelated draft");
                }
                assert!(app.browser_requests.is_empty());
            }
        }
    }

    #[test]
    fn analytics_replies_require_the_same_foreground_editor_and_workspace() {
        let (mut app, draft) = window(Origin::Editor);
        app.desk = Desk::Analytics;
        app.manual.reply_ready_at = None;
        assert!(app.reply_button_ready());
        let editor = Editor::direct_reply(&app, &draft, Origin::Editor).unwrap();
        let request = editor.reply.as_ref().unwrap();
        app.confirming = true;
        assert!(request.current(&editor, &app));
        app.desk = Desk::Feed;
        assert!(!request.current(&editor, &app));
        let from_feed = Editor::direct_reply(&app, &draft, Origin::Editor).unwrap();
        app.desk = Desk::Analytics;
        assert!(!from_feed.reply.as_ref().unwrap().current(&from_feed, &app));
        app.dialog = Dialog::None;
        assert!(!request.current(&editor, &app));
        assert!(!Origin::Thread.active(&app));
        assert!(!foreground(&app, Dialog::None));
        app.dialog = Dialog::Editor;
        app.confirming = false;
        app.draft.reply = false;
        assert!(!foreground(&app, Dialog::Editor));
        app.draft.reply = true;
        app.desk = Desk::Inbox;
        assert!(!app.reply_button_ready());
        assert!(app.manual.editor.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn opening_editing_or_reopening_a_reply_never_grants_a_send() {
        let (mut app, mut draft) = window(Origin::Editor);
        assert!(!app.reply_button_ready());
        app.start_review();
        app.submit_reply();
        assert!(app.manual.editor.is_none() && !app.confirming);
        let mut passive = Editor::new(&app.account, &draft).unwrap();
        passive.received(Inspect, "ready", Instant::now()).unwrap();
        assert!(passive.reply_step(passive.next).is_err());
        for body in ["", " ", " leading", "control\t", &"x".repeat(281)] {
            draft.body = body.to_owned();
            assert!(Editor::direct_reply(&app, &draft, Origin::Editor).is_err());
        }
        draft.body = "Unconfirmed reply".into();
        draft.publication_pending = true;
        assert!(Editor::direct_reply(&app, &draft, Origin::Editor).is_err());
        app.manual.reply_ready_at = None;
        app.login.grant_for_test(false);
        app.submit_reply();
        assert!(app.manual.editor.is_none() && !app.confirming);
    }

    #[test]
    fn changed_account_thread_author_text_focus_or_expiry_stops_a_request() {
        let (mut app, draft) = window(Origin::Thread);
        let mut editor = Editor::direct_reply(&app, &draft, Origin::Thread).unwrap();
        editor.received(Inspect, "ready", Instant::now()).unwrap();
        let request = editor.reply.as_ref().unwrap();
        assert!(request.current(&editor, &app));
        app.login.extras.replies = false;
        assert!(!request.current(&editor, &app));
        app.login.extras.replies = true;
        app.account.id.push('1');
        assert!(!request.current(&editor, &app));
        app.account.id.pop();
        app.posts[0].author.handle.push('x');
        assert!(!request.current(&editor, &app));
        app.posts[0].author.handle.pop();
        app.store.data.drafts[0].body.push('!');
        assert!(!request.current(&editor, &app));
        app.store.data.put(&draft);
        app.view = View::Timeline;
        assert!(!request.current(&editor, &app));
        app.view = View::Thread;
        assert!(request.current(&editor, &app));
        let _ = app.ctx.run(
            RawInput {
                focused: false,
                ..Default::default()
            },
            |_| {},
        );
        assert!(!request.current(&editor, &app));
        assert!(editor.reply_step(request.expires).is_err());
        editor.path = "/home".into();
        assert!(editor.reply_step(editor.next).is_err());
    }

    #[test]
    fn cancelling_keeps_text_and_uncertain_sends_cannot_be_cancelled_or_replayed() {
        let (mut app, draft) = window(Origin::Thread);
        let editor = Editor::direct_reply(&app, &draft, Origin::Thread).unwrap();
        app.manual.editor = Some(editor);
        assert!(app.inline_reply_busy());
        app.cancel_inline_reply();
        assert!(!app.inline_reply_busy());
        assert_eq!(app.store.data.drafts[0].body, draft.body);
        let mut editor = Editor::direct_reply(&app, &draft, Origin::Thread).unwrap();
        app.store.error = Some("Storage unavailable".into());
        assert_eq!(app.mark_reply_pending(&editor, true), Err(SAVE_FAILED));
        assert!(!app.store.data.drafts[0].publication_pending);
        app.store.error = None;
        app.mark_reply_pending(&editor, true).unwrap();
        editor.stage = Stage::Sending;
        app.manual.editor = Some(editor);
        app.cancel_inline_reply();
        assert!(app.inline_reply_busy());
        let editor = app.manual.editor.take().unwrap();
        let saved = app.store.data.drafts[0].clone();
        assert!(saved.publication_pending);
        assert!(Editor::direct_reply(&app, &saved, Origin::Thread).is_err());
        assert!(editor.refused_before_press(Send, "mismatch"));
        app.mark_reply_pending(&editor, false).unwrap();
        assert!(!app.store.data.drafts[0].publication_pending && app.manual.editor.is_none());
    }

    #[test]
    fn photo_only_reply_waits_for_matching_uploads_and_keeps_images_out_of_drafts() {
        let (mut app, _) = window(Origin::Editor);
        app.login.extras.photos = true;
        app.draft.body.clear();
        app.store.data.put(&app.draft);
        app.photos.attach_card(&app.ctx, ICON.to_vec());
        let until = Instant::now() + Duration::from_secs(8);
        while app.photos.busy() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
            app.photos.poll(&app.ctx);
        }
        let mut editor = Editor::direct_reply(&app, &app.draft, Origin::Editor).unwrap();
        app.confirming = true;
        let current =
            |editor: &Editor, app: &App| editor.reply.as_ref().unwrap().current(editor, app);
        assert!(current(&editor, &app));
        editor.received(Inspect, "ready", Instant::now()).unwrap();
        assert_eq!(
            editor.reply_step(editor.next),
            Ok(Request::Composer(Prepare))
        );
        editor.stage = Stage::Preparing;
        editor.received(Prepare, "uploading", editor.next).unwrap();
        editor.received(CheckMedia, "pending", editor.next).unwrap();
        assert!(editor.reply_step(editor.next).is_err());
        editor
            .received(CheckMedia, "prepared", editor.next)
            .unwrap();
        assert_eq!(editor.reply_step(editor.next), Ok(Request::Composer(Send)));
        app.login.extras.photos = false;
        assert!(!current(&editor, &app));
        app.login.extras.photos = true;
        app.mark_reply_pending(&editor, true).unwrap();
        editor.stage = Stage::Sending;
        assert!(current(&editor, &app));
        assert!(app.draft.publication_pending && app.store.data.drafts.is_empty());
        app.clear_photos();
        assert!(!current(&editor, &app));
    }
}
