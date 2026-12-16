//! A single publication owns one disposable companion. Replies and inline
//! quotes carry a one-use request from the native send button. Original
//! posts retain their separate review, preparation and publication steps.
use super::*;
use std::sync::Arc;
use zitter_api::manual::{
    ComposeStep, Publication, compose_script, photo_script, quote_script, quote_text,
};

#[path = "direct_reply.rs"]
mod direct_reply;
#[path = "inline_quote.rs"]
mod inline_quote;

// A double click must never carry from opening a draft to sending it,
// or between actions in the original post review.
const CONFIRM_DELAY: Duration = Duration::from_millis(500);
const PROMPT_DELAY: Duration = Duration::from_millis(1500);
const PROMPT_RECHECK: Duration = Duration::from_secs(1);
const REDRAW_GRACE: Duration = Duration::from_secs(5);

fn context(app: &App) -> Id {
    Id::new((
        app.like_owner(),
        app.view,
        app.source,
        &app.lookup,
        &app.x.home_tab,
        app.profile_tab(),
    ))
}

fn foreground(app: &App, dialog: Dialog) -> bool {
    // A ranked post in Analytics opens the full reply editor over that
    // workspace. Inline quotes and replies still require the visible feed.
    let analytics_reply = app.desk == Desk::Analytics
        && dialog == Dialog::Editor
        && app.draft.reply
        && !app.draft.quote
        && app.draft.card.is_none();
    (app.desk == Desk::Feed || analytics_reply)
        && app.dialog == dialog
        && app.welcome.is_none()
        && !app.heart_in_flight()
        && !app.sharing_in_flight()
        && !app.follow_in_flight()
        && !app.x.updates.switching_tabs()
        && app.ctx.input(|i| {
            i.focused
                && i.viewport().focused != Some(false)
                && i.viewport().minimized != Some(true)
                && !i.viewport().close_requested()
        })
}

struct Observation {
    arrived: Instant,
    state: String,
}

fn observe_review(web: &Surface, script: &str, ctx: &Context) -> ResultRx<Observation> {
    let (tx, rx) = mpsc::sync_channel(1);
    let repaint = ctx.clone();
    web.evaluate(script, move |result| {
        let _ = tx.send(result.map(|state| Observation {
            arrived: Instant::now(),
            state,
        }));
        repaint.request_repaint();
    });
    rx
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Inspecting,
    Expandable,
    Opening,
    Ready,
    Preparing,
    Uploading,
    Prepared,
    Sending,
    Failed,
}

// Keep a reply field activation distinct from all composer operations.
// It cannot enter the inspection cache or be mistaken for an Inspect result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    ExpandReply,
    Composer(ComposeStep),
}

pub(crate) struct Editor {
    draft: Draft,
    inline: Option<inline_quote::Dispatch>,
    reply: Option<direct_reply::Dispatch>,
    // Immutable, metadata-free JPEGs shared with this editor only.
    photos: Vec<Arc<[u8]>>,
    // Polling uses the same read-only command until the stage changes.
    // No image payload or mutating request is ever stored here.
    inspection: Option<(ComposeStep, zeroize::Zeroizing<String>)>,
    handle: String,
    account_id: String,
    path: String,
    web: Option<Surface>,
    stage: Stage,
    pressed: bool,
    publication: Option<Publication>,
    reply_check: Option<&'static str>,
    expandable_since: Option<Instant>,
    // A changing prompt cannot extend the initial inspection window.
    inspect_until: Instant,
    expansion_sent: bool,
    pending: Option<(Request, ResultRx<Observation>)>,
    deadline: Instant,
    next: Instant,
}

const CHANGED: &str = "The account, draft or conversation changed. Review the draft again.";
const UNKNOWN: &str =
    "X didn’t confirm publication. Check your profile before trying again. Your draft is saved.";
const UNAVAILABLE: &str =
    "Couldn’t open an empty X composer for this account. Your draft is saved.";
const REPLY_UNAVAILABLE: &str =
    "X didn’t show a verified reply field for this post. Your reply is saved in Drafts.";
const REPLY_DISABLED_MESSAGE: &str =
    "X showed a disabled Reply button on this post. Your reply is saved in Drafts.";
const EXPIRED: &str = "The review expired. Your draft is saved. Review it again when ready.";

fn reference(draft: &Draft) -> Option<(&str, &str)> {
    draft
        .reference
        .as_ref()
        .map(|p| (p.id.as_str(), p.author.handle.as_str()))
}

impl Editor {
    #[cfg(test)]
    fn new(owner: &Author, draft: &Draft) -> Result<Self, String> {
        Self::review(owner, draft, Vec::new())
    }

    fn review(owner: &Author, draft: &Draft, photos: Vec<Arc<[u8]>>) -> Result<Self, String> {
        if draft.publication_pending {
            return Err(UNKNOWN.into());
        }
        if draft.card.is_some() {
            return Err("Choose “Use in post” to attach this card as a photo.".into());
        }
        if draft.quote && !photos.is_empty() {
            return Err("Remove the quote or photos before posting.".into());
        }
        if draft.reply && draft.quote {
            return Err("Choose a reply or a quote before reviewing this draft.".into());
        }
        let path = if draft.reply || draft.quote {
            let Some((id, author)) = reference(draft) else {
                return Err("Select the original post before reviewing this draft.".into());
            };
            format!("/{author}/status/{id}")
        } else {
            "/home".into()
        };
        let now = Instant::now();
        let inspect_until = now + Duration::from_secs(18);
        let editor = Self {
            draft: draft.clone(),
            inline: None,
            reply: None,
            photos,
            inspection: None,
            handle: owner.handle.clone(),
            account_id: owner.id.clone(),
            path,
            web: None,
            stage: Stage::Inspecting,
            pressed: false,
            publication: None,
            reply_check: None,
            expandable_since: None,
            inspect_until,
            expansion_sent: false,
            pending: None,
            deadline: inspect_until,
            next: now + Duration::from_millis(500),
        };
        // Validate the target before creating a view. This script is never
        // evaluated here. Inspect always omits the draft body.
        editor.script(ComposeStep::Inspect)?;
        Ok(editor)
    }

    fn script(&self, step: ComposeStep) -> Result<String, String> {
        if self.draft.quote {
            if self.verifying_quote() && step != ComposeStep::Inspect {
                return Err("Verify the quoted post before preparing the comment.".into());
            }
            let target = reference(&self.draft).ok_or("The quoted post is missing.")?;
            return quote_script(
                &self.handle,
                &self.account_id,
                &self.draft.body,
                target,
                step,
            );
        }
        let reply = if self.draft.reply {
            reference(&self.draft)
        } else {
            None
        };
        if !self.photos.is_empty() {
            let slices: Vec<&[u8]> = self.photos.iter().map(AsRef::as_ref).collect();
            return photo_script(
                &self.handle,
                &self.account_id,
                &self.draft.body,
                reply,
                &slices,
                step,
            );
        }
        if step == ComposeStep::Inspect
            && let Some(target) = reply
        {
            return zitter_api::manual::inspect_reply(&self.handle, &self.account_id, target);
        }
        compose_script(
            &self.handle,
            &self.account_id,
            &self.draft.body,
            reply,
            step,
        )
    }

    fn expansion_script(&self) -> Result<String, String> {
        let (id, author) = reference(&self.draft).ok_or(CHANGED)?;
        let text = &self.draft.body;
        if self.stage != Stage::Expandable
            || self.expansion_sent
            || self.pending.is_some()
            || self.pressed
            || !self.draft.reply
            || self.draft.quote
            || self.draft.publication_pending
            || self.path != format!("/{author}/status/{id}")
            || text.is_empty() && self.photos.is_empty()
            || text.trim() != text
            || text.chars().count() > 280
            || text.chars().any(|ch| ch.is_control() && ch != '\n')
        {
            return Err(CHANGED.into());
        }
        zitter_api::manual::expand_reply(&self.handle, &self.account_id, (id, author))
    }

    fn poll_script(&mut self, step: ComposeStep) -> Result<&str, String> {
        if !matches!(
            step,
            ComposeStep::Inspect | ComposeStep::CheckMedia | ComposeStep::Check
        ) {
            return Err(CHANGED.into());
        }
        if self
            .inspection
            .as_ref()
            .is_none_or(|(cached, _)| *cached != step)
        {
            self.inspection = Some((step, zeroize::Zeroizing::new(self.script(step)?)));
        }
        Ok(self.inspection.as_ref().unwrap().1.as_str())
    }

    fn matches(&self, draft: &Draft) -> bool {
        draft.id == self.draft.id
            && draft.body == self.draft.body
            && draft.card.is_none()
            && draft.reply == self.draft.reply
            && draft.quote == self.draft.quote
            && reference(draft) == reference(&self.draft)
            && draft.brand == self.draft.brand
            && draft.theme == self.draft.theme
    }

    fn same_photos(&self, photos: &[Arc<[u8]>]) -> bool {
        photos.len() == self.photos.len()
            && self
                .photos
                .iter()
                .zip(photos)
                .all(|(a, b)| Arc::ptr_eq(a, b))
    }

    fn current(&self, app: &App) -> bool {
        if self.account_id != app.account.id
            || self.handle != app.account.handle
            || app.x.profile.as_deref() != app.login.profile()
            || !app.can_publish_draft(&self.draft)
        {
            return false;
        }
        if let Some(inline) = &self.inline {
            return inline.current(self, app);
        }
        if let Some(reply) = &self.reply {
            return reply.current(self, app);
        }
        app.dialog == Dialog::Editor
            && app.confirming
            && self.matches(&app.draft)
            && !app.photos.busy()
            && self.same_photos(&app.photos.bytes())
            && (self.photos.is_empty() || app.allow_photos())
    }

    fn loaded(&self) -> Option<&Surface> {
        self.web.as_ref().filter(|web| {
            !web.loading()
                && web
                    .path()
                    .is_some_and(|p| p.eq_ignore_ascii_case(&self.path))
        })
    }

    // A transient disabled control never ends review. Report it only
    // after the normal wait, if the latest check still matches this post.
    fn reply_timeout(&self, same_page: bool) -> &'static str {
        if same_page && self.reply_check == Some(REPLY_DISABLED) {
            if self.photos.is_empty() {
                REPLY_DISABLED_MESSAGE
            } else {
                "X showed a disabled Reply button on this post. Your photos haven’t been uploaded."
            }
        } else {
            self.failure(REPLY_UNAVAILABLE)
        }
    }

    fn failure(&self, fallback: &'static str) -> &'static str {
        if self.stage == Stage::Sending {
            if !self.photos.is_empty() {
                return "X didn’t confirm the photo post. Check your profile before retrying. Photos stay here only while the editor is open.";
            }
            UNKNOWN
        } else if self.reply.is_some() && matches!(fallback, CHANGED | EXPIRED) {
            "The reply was interrupted. Nothing was sent. Check your draft before trying again."
        } else if !self.photos.is_empty() {
            if self.stage == Stage::Uploading || self.stage == Stage::Preparing {
                "Couldn’t verify all photos on X. Nothing was published. Go back to edit or remove photos."
            } else {
                "Couldn’t verify the account, photo composer or attachments. Check your draft again."
            }
        } else if self.verifying_quote() {
            "Couldn’t verify the original post on X. Your quote remains a draft."
        } else {
            fallback
        }
    }

    fn verifying_quote(&self) -> bool {
        self.draft.quote && self.path != "/home"
    }

    fn may_continue(&self, stage: Stage, now: Instant) -> bool {
        self.stage == stage
            && matches!(stage, Stage::Expandable | Stage::Ready | Stage::Prepared)
            && (stage != Stage::Expandable || !self.expansion_sent)
            && self.pending.is_none()
            && !self.pressed
            && now >= self.next
            && now < self.deadline
    }

    fn may_publish(&self, now: Instant) -> bool {
        self.may_continue(Stage::Prepared, now)
    }

    // If opening is delayed, X may replace the prompt with an empty
    // textarea. Check again on the same companion before activation.
    fn prompt_recheck(&self, now: Instant) -> Option<Instant> {
        let due = self.next + PROMPT_RECHECK;
        (self.stage == Stage::Expandable
            && !self.expansion_sent
            && now.max(due) + PROMPT_RECHECK < self.inspect_until)
            .then_some(due)
    }

    // These explicit statuses can only be returned before button.click()
    // in the Send operation. A lost callback or a failed Check is uncertain.
    fn refused_before_press(&self, step: ComposeStep, value: &str) -> bool {
        self.stage == Stage::Sending
            && !self.pressed
            && step == ComposeStep::Send
            && matches!(value, "account" | "missing" | "mismatch" | "ambiguous")
    }

    fn accept_receipt(&mut self, value: &str) -> bool {
        if self.stage != Stage::Sending || !self.pressed || self.publication.is_some() {
            return false;
        }
        let parent = reference(&self.draft).map(|(id, _)| id);
        self.publication = Publication::parse(value, parent);
        self.publication.is_some()
    }

    // Only an on-time confirmation may survive a delayed redraw. This never
    // extends a request, revives a review, or sends another command to X.
    fn confirmed_before_timeout(&mut self, now: Instant) -> bool {
        if self.stage != Stage::Sending || !self.pressed || now >= self.deadline + REDRAW_GRACE {
            return false;
        }
        let Some((Request::Composer(ComposeStep::Check), rx)) = self.pending.take() else {
            return false;
        };
        matches!(rx.try_recv(), Ok(Ok(result))
            if result.arrived < self.deadline && self.accept_receipt(&result.state))
    }

    fn expanded(&mut self, value: &str, now: Instant) -> Result<bool, &'static str> {
        if self.stage != Stage::Opening
            || !self.expansion_sent
            || !self.draft.reply
            || self.pressed
            || value != "expanded"
            || now >= self.deadline
        {
            return Err(self.failure(REPLY_UNAVAILABLE));
        }
        // Reinspect the same page and retain the original opening deadline.
        // The acknowledgement alone never makes a draft ready to prepare.
        self.stage = Stage::Inspecting;
        self.next = now + Duration::from_millis(350);
        self.reply_check = None;
        Ok(false)
    }

    // Only a Check response after an acknowledged press can confirm publication.
    fn received(
        &mut self,
        step: ComposeStep,
        value: &str,
        now: Instant,
    ) -> Result<bool, &'static str> {
        use ComposeStep::*;
        let watching_prompt = self.stage == Stage::Expandable && step == Inspect;
        if watching_prompt {
            if value == "expandable" {
                // A repeated observation cannot extend the request.
                self.next = now;
                return Ok(false);
            }
            // Retire the old offer. A gap during replacement can use only
            // the remainder of the initial inspection window.
            self.stage = Stage::Inspecting;
            self.deadline = self.inspect_until;
        }
        if value != "expandable" {
            self.expandable_since = None;
        }
        let value = if self.stage == Stage::Inspecting && step == Inspect && self.draft.reply {
            self.reply_check = Some(reply_status(value));
            if reply_gap(value).is_some() {
                "missing"
            } else {
                value
            }
        } else {
            value
        };
        let stage = match (self.stage, step, value) {
            (Stage::Inspecting, Inspect, "verified") if self.verifying_quote() => {
                // The original post was visible under the same owner. Drop
                // its page and inspect a separate, fresh Home composer.
                self.web = None;
                self.inspection = None;
                self.path = "/home".into();
                self.next = now + Duration::from_millis(500);
                self.deadline = now + Duration::from_secs(18);
                return Ok(false);
            }
            (Stage::Inspecting, Inspect, "ready") if !self.verifying_quote() => Stage::Ready,
            (Stage::Inspecting, Inspect, "expandable") if self.draft.reply => {
                // The prompt may resolve to an empty editor as X loads.
                // Require consecutive sightings before offering to open it.
                if self.expansion_sent
                    || now.saturating_duration_since(*self.expandable_since.get_or_insert(now))
                        < PROMPT_DELAY
                {
                    // After an activation, only watch for an empty field
                    // within the existing timeout. Never offer the click again.
                    self.next = now + Duration::from_millis(500);
                    return Ok(false);
                }
                Stage::Expandable
            }
            (Stage::Inspecting, Inspect, "account" | "missing") => {
                // X can mount navigation and composer on different frames.
                self.next = now + Duration::from_millis(500);
                return Ok(false);
            }
            (Stage::Preparing, Prepare, "prepared") if self.photos.is_empty() => Stage::Prepared,
            (Stage::Preparing, Prepare, "uploading") if !self.photos.is_empty() => {
                self.stage = Stage::Uploading;
                self.inspection = None;
                self.next = now + Duration::from_millis(300);
                self.deadline = now + Duration::from_secs(60);
                return Ok(false);
            }
            (Stage::Uploading, CheckMedia, "pending") if !self.photos.is_empty() => {
                self.next = now + Duration::from_millis(500);
                return Ok(false);
            }
            (Stage::Uploading, CheckMedia, "prepared") if !self.photos.is_empty() => {
                self.inspection = None;
                Stage::Prepared
            }
            (Stage::Sending, Send, "pressed") if !self.pressed => {
                self.pressed = true;
                self.next = now + Duration::from_millis(350);
                return Ok(false);
            }
            (Stage::Sending, Check, "pending") if self.pressed => {
                self.next = now + Duration::from_millis(350);
                return Ok(false);
            }
            (Stage::Sending, Check, value) if self.accept_receipt(value) => return Ok(true),
            (_, _, "account" | "mismatch") => return Err(self.failure(CHANGED)),
            (_, _, "ambiguous") => {
                return Err(self.failure(
                    "X’s composer isn’t empty or has conflicting controls. Your draft is saved.",
                ));
            }
            _ => return Err(self.failure(UNAVAILABLE)),
        };
        self.stage = stage;
        self.next = if stage == Stage::Ready && !self.expansion_sent && !watching_prompt {
            now
        } else {
            now + CONFIRM_DELAY
        };
        self.deadline = now + Duration::from_secs(120);
        Ok(false)
    }
}

impl App {
    pub(crate) fn start_review(&mut self) {
        if self.dialog != Dialog::Editor
            || self.confirming
            || self.draft.reply
            || self.manual.editor.is_some()
            || self.draft.publication_pending
        {
            return;
        }
        // The native review must display exactly what the X editor receives.
        self.draft.body = self.draft.body.trim().replace("\r\n", "\n");
        self.store.data.put(&self.draft);
        self.store.save();
        self.confirming = true;
        self.error = None;
        if !self.can_publish_draft(&self.draft) {
            self.error =
                Some("Reconnect and enable posting in Settings. Your draft is saved.".into());
            return;
        }
        if self.photos.busy() || (self.photos.len() != 0 && !self.allow_photos()) {
            self.error = Some(
                "Wait for photos to finish loading and enable photo uploads before review.".into(),
            );
            return;
        }
        match Editor::review(&self.account, &self.draft, self.photos.bytes()) {
            Ok(editor) => self.manual.editor = Some(editor),
            Err(error) => self.error = Some(error),
        }
        self.ctx.request_repaint();
    }

    pub(crate) fn cancel_review(&mut self) {
        self.manual.editor = None;
        self.confirming = false;
        self.error = None;
    }

    pub(crate) fn review_stage(&self) -> Stage {
        self.manual
            .editor
            .as_ref()
            .map_or(Stage::Failed, |e| e.stage)
    }

    pub(crate) fn prepare_review(&mut self) {
        self.forward_review(ComposeStep::Prepare);
    }

    pub(crate) fn may_continue_review(&self) -> bool {
        self.manual
            .editor
            .as_ref()
            .is_some_and(|e| e.may_continue(e.stage, Instant::now()))
    }

    pub(crate) fn may_publish_review(&self) -> bool {
        self.manual
            .editor
            .as_ref()
            .is_some_and(|e| e.may_publish(Instant::now()))
    }

    pub(crate) fn send_review(&mut self) {
        if self.may_publish_review() {
            self.forward_review(ComposeStep::Send);
        }
    }

    fn forward_review(&mut self, step: ComposeStep) {
        let (required, next) = match step {
            ComposeStep::Prepare => (Stage::Ready, Stage::Preparing),
            ComposeStep::Send => (Stage::Prepared, Stage::Sending),
            _ => return,
        };
        if self.inline_quote_busy()
            || self
                .manual
                .editor
                .as_ref()
                .is_some_and(|editor| editor.draft.reply)
            || self.review_stage() != required
            || !self.may_continue_review()
        {
            return;
        }
        let Some(mut editor) = self.manual.editor.take() else {
            return;
        };
        let now = Instant::now();
        if !self
            .ctx
            .input(|i| i.focused && i.viewport().minimized != Some(true))
            || !editor.current(self)
            || self.draft.publication_pending
            || editor.pending.is_some()
            || now >= editor.deadline
        {
            self.error = Some("Review the saved draft again in this window.".into());
            return;
        }
        let Some(web) = editor.loaded() else {
            self.error = Some(CHANGED.into());
            return;
        };
        let mut script = match editor.script(step) {
            Ok(script) => script,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        if step == ComposeStep::Send {
            // If the process disappears after the press, opening this draft
            // again must not offer to submit it as though it were untouched.
            self.mark_publication_pending(true);
            self.checkpoint("User requested publication after review");
        }
        editor.pending = Some((
            Request::Composer(step),
            observe_review(web, &script, &self.ctx),
        ));
        script.zeroize();
        editor.stage = next;
        editor.deadline = now + Duration::from_secs(14);
        self.manual.editor = Some(editor);
        self.ctx.request_repaint_after(Duration::from_millis(150));
    }

    pub(crate) fn poll_review(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let Some(mut editor) = self.manual.editor.take() else {
            return;
        };
        if editor.inline.is_none()
            && !editor.inline_reply()
            && (self.dialog != Dialog::Editor || !self.confirming)
        {
            return;
        }
        match self.advance_review(&mut editor, ctx, frame) {
            Ok(true) => self.finish_review(editor),
            Ok(false) => self.manual.editor = Some(editor),
            Err(reason) if editor.inline.is_some() => {
                self.manual.quote_error = Some(reason.into());
            }
            Err(reason) => {
                if editor.reply.is_some() && !editor.inline_reply() {
                    self.confirming = false;
                    self.draft_focus = true;
                    self.delay_reply_button();
                }
                self.error = Some(reason.into());
            }
        }
    }

    // A pending request is always owned by this one transaction. Returning
    // an error drops the companion and every command it could still issue.
    fn advance_review(
        &mut self,
        editor: &mut Editor,
        ctx: &Context,
        frame: &eframe::Frame,
    ) -> Result<bool, &'static str> {
        let now = Instant::now();
        if !editor.current(self) {
            return Err(editor.failure(CHANGED));
        }
        // An outstanding inspection has invalidated the previous offer.
        // Never reuse it or accept a late answer on a longer deadline.
        if editor.stage == Stage::Expandable
            && editor.pending.is_some()
            && now >= editor.inspect_until
        {
            return Err(editor.failure(REPLY_UNAVAILABLE));
        }
        if now >= editor.deadline {
            if editor.loaded().is_some() && editor.confirmed_before_timeout(now) {
                return Ok(true);
            }
            if editor.stage == Stage::Inspecting && editor.draft.reply {
                self.checkpoint(editor.reply_check.unwrap_or("Reply field did not load"));
                return Err(editor.reply_timeout(editor.loaded().is_some()));
            }
            let reason = if editor.stage == Stage::Inspecting {
                UNAVAILABLE
            } else {
                EXPIRED
            };
            return Err(editor.failure(reason));
        }
        let prompt_recheck = editor.prompt_recheck(now);
        if editor.pending.is_none()
            && prompt_recheck.is_none_or(|due| due > now)
            && matches!(
                editor.stage,
                Stage::Expandable | Stage::Ready | Stage::Prepared
            )
        {
            if editor.reply.is_some() && now >= editor.next {
                // Polling precedes UI input. Process a Cancel, Escape or
                // navigation on this frame before forwarding another action.
                if !ctx.input(|i| {
                    i.pointer.any_down()
                        || i.pointer.any_released()
                        || i.events
                            .iter()
                            .any(|e| matches!(e, Event::Key { pressed: true, .. }))
                }) {
                    self.continue_reply(editor, now)?;
                }
                ctx.request_repaint_after(Duration::from_millis(100));
                return Ok(false);
            }
            if editor.inline.is_some() && now >= editor.next {
                self.continue_inline_quote(editor, now)?;
                ctx.request_repaint_after(Duration::from_millis(150));
                return Ok(false);
            }
            let wake = if now < editor.next {
                editor.next
            } else {
                prompt_recheck.unwrap_or(editor.deadline)
            };
            ctx.request_repaint_after(wake - now);
            return Ok(false);
        }
        if editor.web.is_none() && editor.stage == Stage::Inspecting {
            if editor.expansion_sent {
                return Err(editor.failure(CHANGED));
            }
            let web = self
                .x
                .surface
                .as_ref()
                .and_then(|source| source.companion(frame).ok())
                .ok_or(UNAVAILABLE)?;
            web.stage();
            web.load(&format!("https://x.com{}", editor.path))
                .map_err(|_| UNAVAILABLE)?;
            editor.web = Some(web);
        }
        if let Some((request, rx)) = editor.pending.take() {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => editor.pending = Some((request, rx)),
                Ok(Ok(value)) if editor.loaded().is_some() => {
                    if let Request::Composer(step) = request
                        && editor.refused_before_press(step, &value.state)
                    {
                        self.checkpoint("X composer rejected review before the submit press");
                        if editor.inline.is_some() {
                            self.mark_inline_quote_pending(false)?;
                            return Err("X’s composer changed. Your quote wasn’t posted.");
                        }
                        if editor.reply.is_some() {
                            self.mark_reply_pending(editor, false)?;
                            return Err("The account or reply field changed. Nothing was sent.");
                        }
                        self.mark_publication_pending(false);
                        return Err(
                            "The account or composer changed before submission. Nothing was sent. Edit the draft and review it again.",
                        );
                    }
                    let outcome = match request {
                        Request::ExpandReply => editor.expanded(&value.state, now),
                        Request::Composer(step) => editor.received(step, &value.state, now),
                    };
                    match outcome {
                        Ok(true) => return Ok(true),
                        Ok(false) => match editor.stage {
                            Stage::Expandable => self.checkpoint("Verified collapsed reply field"),
                            Stage::Inspecting if request == Request::ExpandReply => {
                                self.checkpoint("Reply field opened, checking the composer")
                            }
                            Stage::Ready => {
                                self.checkpoint("Verified empty composer for native review")
                            }
                            Stage::Prepared => self.checkpoint("X matched the prepared review"),
                            _ => {}
                        },
                        Err(message) => {
                            if let Some(reason) = editor.reply_check
                                && request == Request::Composer(ComposeStep::Inspect)
                            {
                                self.checkpoint(reason);
                            }
                            return Err(message);
                        }
                    }
                }
                _ => {
                    self.checkpoint("Composer review evaluation interrupted");
                    return Err(editor.failure(UNAVAILABLE));
                }
            }
        }
        if editor.pending.is_none()
            && now >= editor.next
            && editor.loaded().is_some()
            && let Some(step) = match editor.stage {
                Stage::Inspecting => Some(ComposeStep::Inspect),
                Stage::Expandable if editor.prompt_recheck(now).is_some_and(|due| now >= due) => {
                    Some(ComposeStep::Inspect)
                }
                Stage::Uploading => Some(ComposeStep::CheckMedia),
                Stage::Sending if editor.pressed => Some(ComposeStep::Check),
                _ => None,
            }
        {
            if editor.poll_script(step).is_err() {
                return Err(editor.failure(CHANGED));
            }
            if let (Some(web), Some((_, script))) =
                (editor.web.as_ref(), editor.inspection.as_ref())
            {
                editor.pending = Some((Request::Composer(step), observe_review(web, script, ctx)));
            }
        }
        ctx.request_repaint_after(Duration::from_millis(180));
        Ok(false)
    }

    fn finish_review(&mut self, editor: Editor) {
        let Some(publication) = editor.publication else {
            return;
        };
        self.checkpoint("X confirmed publication");
        if !editor.photos.is_empty() {
            self.checkpoint("X confirmed publication with photos");
        }
        self.store
            .data
            .drafts
            .retain(|draft| !editor.matches(draft));
        self.store.save();
        if editor.inline.is_some() {
            self.finish_inline_quote();
        } else if editor.inline_reply() {
            self.show_publication(publication, &editor.draft, false);
        } else {
            self.draft = Draft::default();
            self.cancel_review();
            self.close_dialog();
            self.show_publication(publication, &editor.draft, !editor.photos.is_empty());
        }
        self.cache.remove(&Source::Profile);
        if self.desk == Desk::Feed && self.view == View::Timeline && self.source == Source::Home {
            self.x.updates = Default::default();
            if editor.path == "/home"
                && let Some(web) = editor.web
            {
                self.refresh_from_composer(web);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_reply_gaps_are_retryable_and_no_site_text_is_logged() {
        for state in [
            "field",
            "field-pending",
            "field-hidden",
            "reply-disabled",
            "collapsed",
            "actions",
            "button",
            "parent",
            "column",
            "outside",
        ] {
            assert!(reply_gap(state).is_some());
        }
        for state in [
            "mismatch",
            "ambiguous",
            "ready",
            "expandable",
            "expanded",
            "pressed",
            "account",
            "unknown",
        ] {
            assert!(reply_gap(state).is_none());
        }
        assert_eq!(
            reply_status("untrusted reply text"),
            "Reply control check unavailable"
        );
    }

    fn fixture() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.account.handle = "reader".into();
        app.account.id = "42".into();
        app.session = Session::SignedIn;
        app.edit(app.new_draft());
        app.draft.body = "Example text for review".into();
        app
    }

    fn reply_fixture() -> App {
        let mut app = fixture();
        let mut post = examples().remove(0);
        post.author.handle = "writer".into();
        post.id = "2006696907371447506".into();
        post.text = "Reference text never sent during expansion".into();
        app.draft.reply = true;
        app.draft.reference = Some(post);
        app
    }

    fn jpeg(value: u8) -> Arc<[u8]> {
        let mut data = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut data)
            .encode(&[value; 12], 2, 2, image::ExtendedColorType::Rgb8)
            .unwrap();
        Arc::from(data)
    }

    fn stable_prompt(editor: &mut Editor, start: Instant) -> Instant {
        let deadline = editor.deadline;
        for millis in [0, 500, 1000, 1499] {
            let now = start + Duration::from_millis(millis);
            assert_eq!(
                editor.received(ComposeStep::Inspect, "expandable", now),
                Ok(false)
            );
            assert_eq!(editor.stage, Stage::Inspecting);
            assert_eq!(editor.deadline, deadline);
            assert!(editor.expansion_script().is_err());
        }
        let at = start + PROMPT_DELAY;
        assert_eq!(
            editor.received(ComposeStep::Inspect, "expandable", at),
            Ok(false)
        );
        assert_eq!(editor.stage, Stage::Expandable);
        assert!(!editor.may_continue(Stage::Expandable, at));
        assert!(editor.may_continue(Stage::Expandable, at + CONFIRM_DELAY));
        assert!(!editor.may_continue(Stage::Expandable, editor.deadline));
        at + CONFIRM_DELAY
    }

    #[test]
    fn transient_or_interrupted_prompt_can_resolve_directly_to_a_ready_reply() {
        use ComposeStep::Inspect;
        let app = reply_fixture();
        let mut editor = Editor::new(&app.account, &app.draft).unwrap();
        let start = Instant::now();
        for (millis, state) in [
            (0, "expandable"),
            (500, "field-pending"),
            (1600, "expandable"),
            (2100, "expandable"),
        ] {
            assert_eq!(
                editor.received(Inspect, state, start + Duration::from_millis(millis)),
                Ok(false)
            );
            assert_eq!(editor.stage, Stage::Inspecting);
        }
        let now = start + Duration::from_millis(2600);
        assert_eq!(editor.received(Inspect, "ready", now), Ok(false));
        assert!(editor.may_continue(Stage::Ready, now));
        assert!(!editor.expansion_sent && editor.expansion_script().is_err());
    }

    #[test]
    fn an_offered_prompt_can_become_ready_without_a_click_or_a_draft_transfer() {
        use ComposeStep::Inspect;
        let app = reply_fixture();
        for photos in [Vec::new(), vec![jpeg(21)]] {
            let mut editor = Editor::review(&app.account, &app.draft, photos).unwrap();
            let initial = editor.deadline;
            let shown = stable_prompt(&mut editor, Instant::now());
            let expiry = editor.deadline;
            let first = editor.prompt_recheck(shown).unwrap();
            assert!(first > shown && first < initial);
            assert!(editor.prompt_recheck(initial).is_none());
            let probe = editor.poll_script(Inspect).unwrap();
            assert!(!probe.contains(".click(") && !probe.contains(&app.draft.body));
            assert!(!probe.contains("execCommand(") && !probe.contains("payload"));
            assert_eq!(editor.received(Inspect, "expandable", first), Ok(false));
            assert_eq!(editor.deadline, expiry);
            assert!(editor.may_continue(Stage::Expandable, first));
            let ready = editor.prompt_recheck(first).unwrap();
            assert!(ready > first);
            assert_eq!(editor.received(Inspect, "ready", ready), Ok(false));
            assert_eq!(editor.stage, Stage::Ready);
            assert!(editor.prompt_recheck(ready).is_none());
            assert!(editor.expansion_script().is_err());
            assert!(!editor.may_continue(Stage::Ready, ready));
            assert!(editor.may_continue(Stage::Ready, ready + CONFIRM_DELAY));
            assert!(!editor.pressed && !editor.expansion_sent && !editor.may_publish(ready));
        }
    }

    #[test]
    fn a_disappearing_prompt_cannot_renew_the_initial_read_budget() {
        let app = reply_fixture();
        let mut editor = Editor::new(&app.account, &app.draft).unwrap();
        let deadline = editor.deadline;
        let shown = stable_prompt(&mut editor, Instant::now());
        let due = editor.prompt_recheck(shown).unwrap();
        assert_eq!(
            editor.received(ComposeStep::Inspect, "field-pending", due),
            Ok(false)
        );
        assert_eq!(editor.stage, Stage::Inspecting);
        assert_eq!(editor.deadline, deadline);
        assert!(editor.expansion_script().is_err());
        assert_eq!(
            editor.received(ComposeStep::Inspect, "ready", editor.next),
            Ok(false)
        );
        assert_eq!(editor.stage, Stage::Ready);
        assert!(!editor.expansion_sent && !editor.pressed);
    }

    #[test]
    fn a_single_expansion_shares_no_text_or_photos_and_requires_a_fresh_inspection() {
        use ComposeStep::*;
        let mut app = reply_fixture();
        for images in [Vec::new(), vec![jpeg(21)]] {
            let mut editor = Editor::review(&app.account, &app.draft, images).unwrap();
            let start = Instant::now();
            let at = stable_prompt(&mut editor, start);
            let script = editor.expansion_script().unwrap();
            assert!(script.contains("2006696907371447506"));
            assert!(!script.contains(&app.draft.body));
            assert!(!script.contains(&app.draft.reference.as_ref().unwrap().text));
            assert!(!script.contains("payload") && !script.contains("DataTransfer"));
            assert!(!editor.may_continue(Stage::Ready, at));
            assert!(!editor.may_publish(at));
            assert!(editor.received(Inspect, "expanded", at).is_err());
            editor.expansion_sent = true;
            editor.stage = Stage::Opening;
            editor.deadline = at + Duration::from_secs(14);
            let deadline = editor.deadline;
            assert!(editor.received(Inspect, "ready", at).is_err());
            assert!(editor.expansion_script().is_err());
            assert_eq!(editor.expanded("expanded", at), Ok(false));
            assert_eq!(editor.stage, Stage::Inspecting);
            assert!(editor.expanded("expanded", at).is_err());
            let probe = editor.poll_script(Inspect).unwrap();
            assert!(!probe.contains(".click(") && !probe.contains(&app.draft.body));
            for state in ["expandable", "missing", "expandable", "expandable"] {
                assert_eq!(editor.received(Inspect, state, editor.next), Ok(false));
                assert_eq!(editor.stage, Stage::Inspecting);
                assert_eq!(editor.deadline, deadline);
                assert!(editor.expansion_script().is_err());
            }
            let ready = editor.next;
            assert_eq!(editor.received(Inspect, "ready", ready), Ok(false));
            assert!(!editor.may_continue(Stage::Ready, ready));
            assert!(editor.may_continue(Stage::Ready, ready + CONFIRM_DELAY));
            assert!(!editor.pressed && !editor.may_publish(ready + CONFIRM_DELAY));
            assert!(editor.matches(&app.draft) && !app.draft.publication_pending);
            app.manual.editor = Some(editor);
            app.prepare_review();
            app.send_review();
            assert_eq!(app.review_stage(), Stage::Ready);
            assert!(app.manual.editor.take().unwrap().pending.is_none());
        }
    }

    #[test]
    fn a_lost_expansion_callback_or_mismatched_target_never_enables_another_press() {
        let mut app = reply_fixture();
        let mut editor = Editor::new(&app.account, &app.draft).unwrap();
        let at = stable_prompt(&mut editor, Instant::now());
        let path = std::mem::replace(&mut editor.path, "/home".into());
        assert!(editor.expansion_script().is_err());
        editor.path = path;
        editor.expansion_sent = true;
        editor.stage = Stage::Opening;
        for signal in [
            "",
            "ready",
            "pressed",
            "ambiguous",
            "account",
            "missing",
            "expandable",
        ] {
            assert!(editor.expanded(signal, at).is_err());
        }
        assert!(editor.expanded("expanded", editor.deadline).is_err());
        let (tx, rx) = mpsc::sync_channel(1);
        drop(tx);
        editor.pending = Some((Request::ExpandReply, rx));
        assert!(!editor.confirmed_before_timeout(editor.deadline));
        assert!(editor.expansion_script().is_err());
        app.manual.editor = Some(editor);
        app.prepare_review();
        app.send_review();
        assert_eq!(app.review_stage(), Stage::Opening);
        assert!(!app.draft.publication_pending && app.browser_requests.is_empty());
        app.cancel_review();
        assert!(app.manual.editor.is_none());
        app.draft.reply = false;
        let mut post = Editor::new(&app.account, &app.draft).unwrap();
        assert!(
            post.received(ComposeStep::Inspect, "expandable", at)
                .is_err()
        );
        assert!(post.expansion_script().is_err());
    }

    #[test]
    fn disabled_reply_is_provisional_and_only_the_latest_matching_check_can_explain_timeout() {
        let mut app = fixture();
        let mut post = examples().remove(0);
        post.author.handle = "writer".into();
        post.id = "2006696907371447506".into();
        app.draft.reply = true;
        app.draft.reference = Some(post);
        let mut editor = Editor::new(&app.account, &app.draft).unwrap();
        let deadline = editor.deadline;
        let now = Instant::now();
        for state in [
            "field-pending",
            "reply-disabled",
            "field-hidden",
            "collapsed",
            "field",
            "reply-disabled",
            "account",
        ] {
            assert_eq!(editor.received(ComposeStep::Inspect, state, now), Ok(false));
            assert_eq!(editor.stage, Stage::Inspecting);
            assert_eq!(editor.deadline, deadline);
            assert_eq!(editor.next, now + Duration::from_millis(500));
            assert_eq!(editor.reply_timeout(false), REPLY_UNAVAILABLE);
            assert_eq!(
                editor.reply_timeout(true),
                if state == "reply-disabled" {
                    REPLY_DISABLED_MESSAGE
                } else {
                    REPLY_UNAVAILABLE
                }
            );
            assert!(editor.matches(&app.draft) && !editor.pressed && !editor.may_publish(now));
        }
        assert_eq!(
            editor.received(ComposeStep::Inspect, "ready", now),
            Ok(false)
        );
        assert_eq!(editor.stage, Stage::Ready);
        assert_eq!(editor.reply_timeout(true), REPLY_UNAVAILABLE);
        assert!(!editor.pressed && !editor.may_publish(now));
    }

    #[test]
    fn quote_requires_a_verified_source_then_a_fresh_empty_home_composer() {
        use ComposeStep::*;
        let mut app = fixture();
        let mut post = examples().remove(0);
        post.id = "2006696907371447506".into();
        post.author.handle = "writer".into();
        post.text = "Unpublished annotation".into();
        app.draft.reference = Some(post);
        app.draft.quote = true;
        let mut editor = Editor::new(&app.account, &app.draft).unwrap();
        assert_eq!(editor.path, "/writer/status/2006696907371447506");
        let now = Instant::now();
        assert!(editor.received(Inspect, "ready", now).is_err());
        assert!(editor.script(Prepare).is_err());
        assert!(!editor.received(Inspect, "verified", now).unwrap());
        assert_eq!(editor.path, "/home");
        assert_eq!(editor.stage, Stage::Inspecting);
        assert!(editor.web.is_none());
        assert!(!editor.received(Inspect, "ready", now).unwrap());
        assert_eq!(editor.stage, Stage::Ready);
        let script = editor.script(Prepare).unwrap();
        assert!(script.contains("https://x.com/writer/status/2006696907371447506"));
        assert!(!script.contains("Unpublished annotation"));
        app.draft.quote = false;
        assert!(!editor.matches(&app.draft));
        app.draft.quote = true;
        app.draft.reply = true;
        assert!(Editor::new(&app.account, &app.draft).is_err());
        app.draft.reply = false;
        app.draft.reference.as_mut().unwrap().id = "42".into();
        assert!(!editor.matches(&app.draft));
        app.draft.reference = None;
        assert!(Editor::new(&app.account, &app.draft).is_err());
    }

    #[test]
    fn replies_bind_both_identity_and_target_and_private_references_stay_local() {
        let mut app = fixture();
        let mut post = examples().remove(0);
        post.id = "2006696907371447506".into();
        post.author.handle = "writer".into();
        post.text = "Private reference text".into();
        app.draft.reference = Some(post.clone());
        let post_editor = Editor::new(&app.account, &app.draft).unwrap();
        assert_eq!(post_editor.path, "/home");
        let script = post_editor.script(ComposeStep::Prepare).unwrap();
        assert!(!script.contains(&post.id) && !script.contains(&post.text));
        app.draft.reply = true;
        assert!(!post_editor.matches(&app.draft));
        let editor = Editor::new(&app.account, &app.draft).unwrap();
        assert_eq!(editor.path, format!("/writer/status/{}", post.id));
        assert!(
            !editor
                .script(ComposeStep::Inspect)
                .unwrap()
                .contains(&app.draft.body)
        );
        app.draft.reference.as_mut().unwrap().author.handle = "other".into();
        assert!(!editor.matches(&app.draft));
        app.draft.reference.as_mut().unwrap().id = "../home".into();
        assert!(Editor::new(&app.account, &app.draft).is_err());
        app.draft.reference = None;
        assert!(Editor::new(&app.account, &app.draft).is_err());
        app.draft.reply = false;
        app.draft.card = Some("Card".into());
        assert!(Editor::new(&app.account, &app.draft).is_err());
    }

    #[test]
    fn photos_require_a_distinct_upload_then_verification_before_publication() {
        use ComposeStep::*;
        let mut app = fixture();
        app.draft.body.clear();
        let (image, other) = (jpeg(12), jpeg(230));
        let selection = vec![image.clone(), other.clone()];
        let mut editor = Editor::review(&app.account, &app.draft, selection.clone()).unwrap();
        assert!(editor.poll_script(Prepare).is_err() && editor.poll_script(Send).is_err());
        let before = editor.poll_script(CheckMedia).unwrap().as_ptr();
        assert_eq!(before, editor.poll_script(CheckMedia).unwrap().as_ptr());
        assert!(editor.same_photos(&selection));
        assert!(!editor.same_photos(&[other, image]));
        assert!(!editor.same_photos(&[]));
        let now = Instant::now();
        assert_eq!(editor.received(Inspect, "ready", now), Ok(false));
        assert_eq!(editor.stage, Stage::Ready);
        assert!(editor.received(CheckMedia, "prepared", now).is_err());
        editor.stage = Stage::Preparing;
        assert!(editor.received(Prepare, "prepared", now).is_err());
        assert_eq!(editor.received(Prepare, "uploading", now), Ok(false));
        let deadline = editor.deadline;
        assert_eq!(editor.stage, Stage::Uploading);
        assert!(editor.received(Send, "pressed", now).is_err());
        assert!(editor.received(Prepare, "uploading", now).is_err());
        assert_eq!(
            editor.received(CheckMedia, "pending", now + Duration::from_secs(2)),
            Ok(false)
        );
        assert_eq!(editor.deadline, deadline);
        assert!(editor.received(CheckMedia, "mismatch", now).is_err());
        assert_eq!(editor.received(CheckMedia, "prepared", now), Ok(false));
        assert_eq!(editor.stage, Stage::Prepared);
        assert!(!editor.pressed);
        assert!(editor.received(Check, "confirmed", now).is_err());
        editor.stage = Stage::Sending;
        assert_eq!(editor.received(Send, "pressed", now), Ok(false));
        assert!(editor.received(Send, "pressed", now).is_err());
        assert_eq!(editor.received(Check, "confirmed", now), Ok(true));
        app.draft.quote = true;
        assert!(Editor::review(&app.account, &app.draft, selection).is_err());
        assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn review_trims_only_outer_whitespace_and_retains_the_visible_text() {
        let mut app = fixture();
        app.draft.body = "  first line\r\n\nsecond  line  \n".into();
        app.start_review();
        assert_eq!(app.draft.body, "first line\n\nsecond  line");
        assert_eq!(app.store.data.drafts[0].body, app.draft.body);
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn a_second_click_on_prepare_cannot_publish_or_discard_the_review() {
        use ComposeStep::*;
        let mut app = fixture();
        let mut editor = Editor::new(&app.account, &app.draft).unwrap();
        let at = Instant::now();
        editor.stage = Stage::Preparing;
        editor.received(Prepare, "prepared", at).unwrap();
        assert!(!editor.may_publish(at + CONFIRM_DELAY - Duration::from_millis(1)));
        assert!(editor.may_publish(at + CONFIRM_DELAY));
        assert!(!editor.may_publish(editor.deadline));
        app.manual.editor = Some(editor);
        app.send_review();
        assert_eq!(app.review_stage(), Stage::Prepared);
        assert!(app.manual.editor.as_ref().unwrap().pending.is_none());
        assert!(app.error.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn interrupted_publication_stays_flagged_after_reopening_the_saved_draft() {
        let mut app = fixture();
        app.mark_publication_pending(true);
        let data = serde_json::to_string(&app.store.data).unwrap();
        app.close_dialog();
        app.store.data = serde_json::from_str(&data).unwrap();
        let draft = app.store.data.drafts[0].clone();
        assert!(draft.publication_pending);
        assert!(Editor::new(&app.account, &draft).is_err());
        app.edit(draft);
        app.start_review();
        app.send_review();
        assert!(app.manual.editor.is_none() && !app.confirming);
        app.mark_publication_pending(false);
        assert!(Editor::new(&app.account, &app.draft).is_ok());
        assert!(app.manual.editor.is_none() && app.x.pane.is_none());
        assert!(!app.store.data.drafts[0].publication_pending);
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn a_refusal_must_precede_the_single_press_and_a_receipt_must_follow_it() {
        use ComposeStep::*;
        let app = fixture();
        let mut editor = Editor::new(&app.account, &app.draft).unwrap();
        editor.stage = Stage::Sending;
        for reason in ["account", "ambiguous", "missing", "mismatch"] {
            assert!(editor.refused_before_press(Send, reason));
            assert!(!editor.refused_before_press(Check, reason));
        }
        for other in ["", "pressed", "unknown", "pending", "confirmed"] {
            assert!(!editor.refused_before_press(Send, other));
        }
        let response = "confirmed:2132512810214506531";
        let now = Instant::now();
        assert!(editor.received(Check, response, now).is_err());
        assert_eq!(editor.received(Send, "pressed", now), Ok(false));
        assert!(!editor.refused_before_press(Send, "mismatch"));
        assert!(editor.received(Send, response, now).is_err());
        assert!(editor.received(Check, "confirmed:123", now).is_err());
        assert_eq!(editor.received(Check, response, now), Ok(true));
        assert_eq!(
            editor.publication,
            Some(Publication::Identified(2132512810214506531))
        );
        assert!(editor.received(Check, response, now).is_err());
    }

    #[test]
    fn delayed_redraw_only_accepts_a_timely_final_confirmation_once() {
        use ComposeStep::*;
        let app = fixture();
        let end = Instant::now();
        let early = end - Duration::from_millis(1);
        for (step, pressed, arrived, response, redraw, success) in [
            (Check, true, early, "confirmed", end, true),
            (
                Check,
                true,
                early,
                "confirmed:2132512810214506531",
                end,
                true,
            ),
            (
                Check,
                true,
                early,
                "confirmed:2132512810214506531?",
                end,
                false,
            ),
            (
                Check,
                true,
                early,
                "confirmed",
                end + Duration::from_secs(2),
                true,
            ),
            (Check, true, early, "confirmed", end + REDRAW_GRACE, false),
            (Check, true, end, "confirmed", end, false),
            (Check, true, early, "pending", end, false),
            (Check, false, early, "confirmed", end, false),
            (Send, true, early, "confirmed", end, false),
            (Prepare, true, early, "prepared", end, false),
        ] {
            let mut editor = Editor::new(&app.account, &app.draft).unwrap();
            editor.stage = Stage::Sending;
            editor.pressed = pressed;
            editor.deadline = end;
            let (tx, rx) = mpsc::sync_channel(1);
            editor.pending = Some((Request::Composer(step), rx));
            assert!(
                tx.send(Ok(Observation {
                    arrived,
                    state: response.into()
                }))
                .is_ok()
            );
            assert_eq!(editor.confirmed_before_timeout(redraw), success);
            if success && response.contains(':') {
                assert_eq!(
                    editor.publication,
                    Some(Publication::Identified(2132512810214506531))
                );
            }
            assert!(!editor.confirmed_before_timeout(redraw));
            assert_eq!(editor.deadline, end);
            assert_eq!(editor.failure(EXPIRED), UNKNOWN);
        }
    }

    #[test]
    fn failed_review_and_cancel_preserve_the_local_copy_without_a_surface() {
        let mut app = fixture();
        app.start_review();
        assert!(app.confirming && app.error.is_some());
        assert_eq!(app.review_stage(), Stage::Failed);
        app.prepare_review();
        app.send_review();
        app.cancel_review();
        assert!(!app.confirming && app.manual.editor.is_none());
        assert_eq!(app.store.data.drafts[0].body, app.draft.body);
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn only_an_acknowledged_press_and_separate_confirmation_clear_the_exact_draft() {
        use ComposeStep::*;
        let mut app = fixture();
        app.store.data.put(&app.draft);
        let mut newer = app.draft.clone();
        newer.body.push_str(" edited");
        app.store.data.drafts.push(newer.clone());
        app.cache.insert(
            Source::Profile,
            Page {
                posts: vec![],
                next: None,
            },
        );
        let mut editor = Editor::new(&app.account, &app.draft).unwrap();
        let now = Instant::now();
        assert_eq!(editor.received(Inspect, "missing", now), Ok(false));
        assert_eq!(editor.received(Inspect, "ready", now), Ok(false));
        assert_eq!(editor.stage, Stage::Ready);
        assert!(editor.received(Send, "pressed", now).is_err());
        editor.stage = Stage::Preparing;
        assert_eq!(editor.received(Prepare, "prepared", now), Ok(false));
        assert_eq!(editor.stage, Stage::Prepared);
        editor.stage = Stage::Sending;
        assert_eq!(editor.received(Check, "confirmed", now), Err(UNKNOWN));
        assert_eq!(editor.received(Send, "pressed", now), Ok(false));
        assert_eq!(editor.received(Send, "pressed", now), Err(UNKNOWN));
        assert_eq!(editor.received(Check, "pending", now), Ok(false));
        assert_eq!(app.store.data.drafts.len(), 2);
        assert_eq!(editor.received(Check, "confirmed", now), Ok(true));
        app.finish_review(editor);
        assert_eq!(app.store.data.drafts.len(), 1);
        assert_eq!(app.store.data.drafts[0].body, newer.body);
        assert!(app.dialog == Dialog::None && app.draft.is_empty());
        assert!(!app.cache.contains_key(&Source::Profile));
        assert!(app.browser_requests.is_empty());
    }
}
