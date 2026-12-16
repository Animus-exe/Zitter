//! The chat list and the selected conversation are separate
//! requests. Only an explicit selection can open a conversation on X.
use super::*;
use actions::Service;
use notifications::ChatBadgeStatus;
use zeroize::Zeroizing;
use zitter_api::chat::{
    Conversation, Snapshot, Transcript, conversation_probe, inbox_probe, is_conversation, is_inbox,
    is_passcode, parse_conversation, parse_snapshot,
};

mod bubble;
mod compose;
mod filter;
mod find;
mod footer;
#[cfg(test)]
mod tests;
mod view;
use compose::{Composer, Failure, Update as ChatUpdate};

#[derive(Default)]
pub(super) struct Chat {
    phase: Phase,
    // The current verified inbox can serve the first explicit selection.
    // Only the selected conversation stays mounted for incoming text.
    inbox: Option<Box<Visit>>,
    owner: Option<Owner>,
    rows: Vec<Conversation>,
    selected: Option<usize>,
    hide_previews: bool,
    expanded: Option<usize>,
    composer: Option<Composer>,
    filter: filter::Filter,
    find: Option<find::Find>,
}

struct Owner {
    handle: Zeroizing<String>,
    id: Zeroizing<String>,
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Requested,
    Reading(Box<Visit>),
    List,
    Messages(Transcript),
    Locked,
    Failed(String),
}

enum Action {
    Back,
    Refresh,
    RefreshList,
    Access,
    Alerts,
    Open(usize),
    Compose(compose::Press),
}

enum Page {
    List(Snapshot),
    Messages(Transcript),
    Locked,
}

const CHANGED: &str = "This chat changed. Go back and refresh the list.";
const ACCOUNT: &str = "Sign in again to verify your X account.";
const INBOX_LEASE: Duration = Duration::from_secs(30);
const INBOX_TIMEOUT: &str =
    "X didn’t return a verified inbox in time. Check your connection and try again.";
const THREAD_TIMEOUT: &str =
    "X didn’t return this conversation in time. Refresh the chat to try again.";

// A list visit can continue to one explicitly selected conversation.
// Dropping the visit discards late callbacks on Back or account changes.
struct Visit {
    web: webkit::Surface,
    in_conversation: bool,
    deadline: Instant,
    next: Instant,
    read: Option<ResultRx<Zeroizing<String>>>,
}

fn freshly_listed(list: &Snapshot, selected: &Conversation) -> bool {
    is_conversation(&selected.route)
        && list
            .rows
            .iter()
            .any(|row| row.route == selected.route && row.name == selected.name)
}

fn inbox_result(raw: &str, handle: &str) -> Result<Option<Page>, String> {
    match raw {
        "mismatch" => Err(ACCOUNT.into()),
        "locked" => Ok(Some(Page::Locked)),
        _ => Ok(parse_snapshot(raw, handle)?.map(Page::List)),
    }
}

// A delayed redraw can consume an already completed inbox read. Never
// start a conversation (which may mark it read) from an expired request.
fn accept_queued_inbox(now: Instant, until: Instant, selected: bool, queued: bool) -> bool {
    now < until || (!selected && queued && now.duration_since(until) < Duration::from_secs(2))
}

impl Visit {
    fn start(frame: &eframe::Frame, source: &webkit::Surface) -> Result<Self, String> {
        let web = source.companion(frame)?;
        web.stage();
        web.load(&Service::Chat.url(None)?)?;
        let now = Instant::now();
        Ok(Self {
            web,
            in_conversation: false,
            deadline: now + Duration::from_secs(18),
            next: now + Duration::from_millis(400),
            read: None,
        })
    }

    fn reuse_inbox(&mut self, now: Instant) -> bool {
        if self.in_conversation
            || self.read.is_some()
            || self.deadline <= now
            || self.web.loading()
            || !self.web.path().as_deref().is_some_and(is_inbox)
        {
            return false;
        }
        self.web.stage();
        self.next = now;
        self.deadline = now + Duration::from_secs(18);
        // poll() will re-read the owner, conversation route and name from
        // this exact inbox before navigating, just as on a fresh load.
        true
    }

    fn poll(
        &mut self,
        ctx: &Context,
        owner: &Owner,
        selected: Option<&Conversation>,
    ) -> Result<Option<Page>, String> {
        let now = Instant::now();
        let path = self.web.path();
        // X's recovery page has no readable inbox. Do not wait for an
        // observer, accept a response from before the redirect or run JS.
        if path.as_deref().is_some_and(is_passcode) {
            return Ok(Some(Page::Locked));
        }
        if let Some(notice) = self.web.take_notice() {
            return Err(notice);
        }
        let loading = self.web.loading();
        if !loading && path.as_deref().is_some_and(webkit::login_path) {
            return Err(ACCOUNT.into());
        }
        let thread = if self.in_conversation {
            Some(selected.ok_or(CHANGED)?.route.as_str())
        } else {
            None
        };
        let ready = !loading
            && match thread {
                Some(target) => path.as_deref() == Some(target),
                None => path.as_deref().is_some_and(is_inbox),
            };
        if !loading && !ready && path.as_deref().is_some_and(is_conversation) {
            return Err(CHANGED.into());
        }
        let reply = self.read.as_ref().map(|rx| rx.try_recv());
        let timeout = if selected.is_some() {
            THREAD_TIMEOUT
        } else {
            INBOX_TIMEOUT
        };
        if !accept_queued_inbox(
            now,
            self.deadline,
            selected.is_some() || self.in_conversation,
            ready && matches!(&reply, Some(Ok(Ok(_)))),
        ) {
            return Err(timeout.into());
        }
        if let Some(result) = reply {
            match result {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(self.deadline - now);
                    return Ok(None);
                }
                Ok(Ok(raw)) if ready => {
                    if let Some(route) = thread {
                        match raw.as_str() {
                            "mismatch" => return Err(ACCOUNT.into()),
                            "locked" => return Ok(Some(Page::Locked)),
                            _ => {}
                        }
                        if let Some(messages) = parse_conversation(&raw, &owner.handle, route)? {
                            return Ok(Some(Page::Messages(messages)));
                        }
                    } else if let Some(page) = inbox_result(&raw, &owner.handle)? {
                        let (Page::List(list), Some(row)) = (&page, selected) else {
                            return Ok(Some(page));
                        };
                        // Visiting a thread can mark it read. Never follow a stale
                        // link or a redirect to an unselected conversation.
                        if !freshly_listed(list, row) {
                            return Err(CHANGED.into());
                        }
                        if !ctx.input(|i| i.focused && i.viewport().minimized != Some(true)) {
                            return Err(
                                "Return to Chat and refresh to open this conversation.".into()
                            );
                        }
                        let url = Zeroizing::new(format!("https://x.com{}", row.route));
                        self.web.load(&url)?;
                        self.in_conversation = true;
                        self.deadline = now + Duration::from_secs(18);
                    }
                }
                _ => {}
            }
            if now >= self.deadline {
                return Err(timeout.into());
            }
            self.read = None;
            self.next = now + Duration::from_millis(650);
        } else if ready && now >= self.next {
            let (tx, rx) = mpsc::sync_channel(1);
            self.read = Some(rx);
            let repaint = ctx.clone();
            let script = Zeroizing::new(match thread {
                Some(route) => conversation_probe(&owner.handle, &owner.id, route),
                None => inbox_probe(&owner.handle, &owner.id),
            });
            self.web.evaluate(&script, move |result| {
                let _ = tx.send(result.map(Zeroizing::new));
                repaint.request_repaint();
            });
        }
        ctx.request_repaint_after(Duration::from_millis(250));
        Ok(None)
    }
}

impl App {
    pub(super) fn open_chat(&mut self) {
        // Reselecting Chat must not trigger another PIN challenge. Only
        // "Check again" on the native lock screen starts another visit.
        if self.desk == Desk::Chat && matches!(self.chat.phase, Phase::Locked) {
            return;
        }
        self.request_chat_inbox();
    }

    fn request_chat_inbox(&mut self) {
        if !self.signed_in() || !self.chat.can_leave() {
            return;
        }
        if self.desk == Desk::Chat && self.chat.protects_draft() && self.check_chat_access() {
            self.notify("Finish your message before refreshing the inbox.");
            return;
        }
        self.close_dialog();
        if self.desk == Desk::Chat
            && self.chat.selected.is_none()
            && matches!(self.chat.phase, Phase::Requested | Phase::Reading(_))
            && self.check_chat_access()
        {
            return;
        }
        self.job = None;
        self.error = None;
        self.focus = false;
        self.workspace(Desk::Chat);
        self.chat = Chat {
            phase: Phase::Requested,
            owner: Some(Owner {
                handle: Zeroizing::new(self.account.handle.clone()),
                id: Zeroizing::new(self.account.id.clone()),
            }),
            hide_previews: self.store.data.hide_chat_previews,
            ..Default::default()
        };
        self.check_chat_access();
    }

    pub(super) fn find_chat(&mut self) {
        self.chat.start_find(&self.ctx);
    }

    pub(super) fn back_from_chat(&mut self) -> bool {
        if self.desk == Desk::Chat
            && (self.chat.filter.dismiss_search() || self.chat.find.take().is_some())
        {
            self.ctx.request_repaint();
            return true;
        }
        if self.desk == Desk::Chat && !self.chat.can_leave() {
            return true;
        }
        if self.desk != Desk::Chat || self.chat.selected.take().is_none() {
            return false;
        }
        self.chat.composer = None;
        self.chat.phase = Phase::List;
        self.ctx.request_repaint();
        true
    }

    fn check_chat_access(&mut self) -> bool {
        if !self.signed_in() || self.desk != Desk::Chat || self.x.pane.is_some() {
            self.chat = Chat::default();
            return false;
        }
        if !self.login.scripting_allowed()
            || self.alerts.suspended()
            || self.x.profile.as_deref() != self.login.profile()
            || self.chat.owner.as_ref().is_some_and(|owner| {
                !owner.handle.eq_ignore_ascii_case(&self.account.handle)
                    || *owner.id != self.account.id
            })
        {
            self.chat = Chat {
                phase: Phase::Failed(
                    if self.login.scripting_allowed() {
                        ACCOUNT
                    } else {
                        "Chat previews require website scripting in Settings → Access to X."
                    }
                    .into(),
                ),
                hide_previews: self.chat.hide_previews,
                ..Default::default()
            };
            return false;
        }
        if !self.allow_chat_send() && self.chat.composer.as_ref().is_some_and(|c| !c.read_only()) {
            self.chat.composer = None;
        }
        if !self.allow_chats() {
            self.chat.inbox = None;
            // Permission revocation must not be intercepted by a search field
            // or defer clearing a selected transcript for even one frame.
            self.chat.find = None;
            self.chat.composer = None;
            if self.chat.selected.take().is_some() {
                self.chat.phase = Phase::List;
            }
        }
        self.chat.owner.is_some()
    }

    fn select_chat(&mut self, index: usize) {
        if !self.check_chat_access()
            || !self.allow_chats()
            || !self.chat.can_leave()
            || !matches!(
                self.chat.phase,
                Phase::List | Phase::Messages(_) | Phase::Failed(_)
            )
            || self
                .chat
                .rows
                .get(index)
                .is_none_or(|row| !is_conversation(&row.route))
        {
            return;
        }
        if self.chat.selected == Some(index) {
            return;
        }
        self.chat.find = None;
        self.chat.composer = None;
        self.chat.expanded = None;
        self.chat.selected = Some(index);
        self.chat.phase = if let Some(mut inbox) = self.chat.inbox.take()
            && inbox.reuse_inbox(Instant::now())
        {
            Phase::Reading(inbox)
        } else {
            Phase::Requested
        };
        self.ctx.request_repaint();
    }

    pub(super) fn poll_chat(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if !self.check_chat_access() {
            return;
        }
        if let Some(inbox) = &self.chat.inbox {
            let now = Instant::now();
            if now >= inbox.deadline || !ctx.input(|i| i.focused) {
                self.chat.inbox = None;
            } else {
                ctx.request_repaint_after(inbox.deadline - now);
            }
        }
        if matches!(self.chat.phase, Phase::Requested) {
            let result = self
                .x
                .surface
                .as_ref()
                .ok_or_else(|| ACCOUNT.to_owned())
                .and_then(|source| Visit::start(frame, source));
            self.chat.phase = match result {
                Ok(visit) => Phase::Reading(Box::new(visit)),
                Err(detail) => {
                    self.checkpoint("Chat could not start a signed-in visit");
                    Phase::Failed(detail)
                }
            };
        }
        if matches!(self.chat.phase, Phase::Reading(_)) {
            let Phase::Reading(mut visit) = std::mem::take(&mut self.chat.phase) else {
                return;
            };
            let Some(owner) = &self.chat.owner else {
                return;
            };
            let selected = self.chat.selected.and_then(|i| self.chat.rows.get(i));
            self.chat.phase = match visit.poll(ctx, owner, selected) {
                Ok(None) => Phase::Reading(visit),
                Ok(Some(Page::Locked)) => {
                    // Verification may replace the entire account shell.
                    // Erase previews, selections and drafts immediately.
                    self.chat.clear_private();
                    self.checkpoint("Chat locked by X, stopped before PIN entry");
                    self.checkpoint(
                        match self.alerts.chat_badge_status(self.store.data.notices) {
                            ChatBadgeStatus::Clear | ChatBadgeStatus::Unread(_) => {
                                "Native Chat received the current Home badge"
                            }
                            ChatBadgeStatus::Hidden => "Chat badge hidden by preferences",
                            ChatBadgeStatus::Disabled => "Chat monitoring disabled",
                            ChatBadgeStatus::Waiting => "Waiting for a current Chat badge",
                        },
                    );
                    Phase::Locked
                }
                Ok(Some(Page::List(list))) => {
                    self.checkpoint("Native Chat inbox verified");
                    self.alerts.acknowledge(actions::Service::Chat);
                    self.chat.rows = list.rows;
                    if self.allow_chats() && !self.chat.rows.is_empty() && ctx.input(|i| i.focused)
                    {
                        visit.web.hide();
                        visit.read = None;
                        visit.deadline = Instant::now() + INBOX_LEASE;
                        self.chat.inbox = Some(visit);
                        ctx.request_repaint_after(INBOX_LEASE);
                    }
                    Phase::List
                }
                Ok(Some(Page::Messages(messages))) => {
                    self.checkpoint("Native conversation loaded");
                    if self.allow_chats()
                        && self.can_interact()
                        && let Some(row) = selected
                    {
                        self.chat.composer = Some(Composer::attach(
                            ctx,
                            owner,
                            row,
                            visit.web,
                            self.allow_chat_send(),
                        ));
                    }
                    if let Some(index) = self.chat.selected {
                        self.chat.rows[index].unread = false;
                    }
                    Phase::Messages(messages)
                }
                Err(detail) => {
                    self.checkpoint(match detail.as_str() {
                        INBOX_TIMEOUT | THREAD_TIMEOUT => "Chat request timed out",
                        ACCOUNT => "Chat account verification failed",
                        _ => "Chat inbox or conversation unavailable",
                    });
                    if detail == ACCOUNT {
                        self.chat.clear_private();
                    }
                    Phase::Failed(detail)
                }
            };
        }
        if self.chat.composer.is_some() {
            let foreground = self.dialog == Dialog::None
                && ctx.input(|i| i.focused && i.viewport().minimized != Some(true));
            if foreground
                && self.allow_chat_send()
                && self.can_interact()
                && let Some(composer) = &mut self.chat.composer
            {
                composer.enable_editor(Instant::now());
            }
            match self.chat.poll_composer(foreground) {
                Ok(ChatUpdate::None) => {}
                Ok(ChatUpdate::Messages(messages)) => self.chat.accept_messages(messages),
                Ok(ChatUpdate::Sent) => self.notify("Message sent"),
                Err(reason) => self.chat.abandon(reason),
            }
        }
    }

    pub(super) fn chat_page(&mut self, ui: &mut Ui, area: Rect) {
        self.check_chat_access();
        let hidden = self.chat.hide_previews;
        let badge = if matches!(self.chat.phase, Phase::Locked) {
            self.alerts.chat_badge_status(self.store.data.notices)
        } else {
            ChatBadgeStatus::Disabled
        };
        let action = self.chat.show(ui, area, self.allow_chats(), &badge);
        // Persist only an explicit eye toggle. Discarding a chat on exit,
        // lock or account change must never reset this account's choice.
        if self.chat.hide_previews != hidden {
            self.store.data.hide_chat_previews = self.chat.hide_previews;
            self.store.save();
        }
        match action {
            Some(Action::Access) if self.chat.can_leave() => {
                self.ctx
                    .data_mut(|data| data.insert_temp(Id::new("show-chat-access"), true));
                self.dialog = Dialog::Filters;
            }
            Some(Action::Alerts) => self.show_alert_settings(),
            Some(Action::Back) => {
                self.back_from_chat();
            }
            Some(Action::Open(index)) => self.select_chat(index),
            Some(Action::Compose(press)) => {
                if self.allow_chat_send()
                    && self.can_interact()
                    && self.dialog == Dialog::None
                    && let Some(owner) = self.chat.owner.as_ref()
                    && let Some(row) = self.chat.selected.and_then(|i| self.chat.rows.get(i))
                    && let Some(composer) = &mut self.chat.composer
                {
                    composer.press(press, owner, row);
                }
            }
            Some(Action::RefreshList) => self.request_chat_inbox(),
            Some(Action::Refresh)
                if matches!(self.chat.phase, Phase::Requested | Phase::Reading(_)) => {}
            Some(Action::Refresh) if self.chat.selected.is_some() && self.allow_chats() => {
                if self.chat.composer.as_mut().is_some_and(Composer::refresh) {
                    return;
                }
                self.chat.find = None;
                self.chat.composer = None;
                self.chat.phase = Phase::Requested;
                self.ctx.request_repaint();
            }
            Some(Action::Refresh) => self.request_chat_inbox(),
            Some(Action::Access) | None => {}
        }
    }
}

impl Chat {
    fn clear_private(&mut self) {
        *self = Self {
            hide_previews: self.hide_previews,
            ..Self::default()
        };
    }

    pub(super) fn can_leave(&self) -> bool {
        self.composer.as_ref().is_none_or(Composer::can_leave)
    }

    // An alert click must not discard an editor, a prepared message or
    // the in-flight receipt. Never infer a send result from local text.
    pub(super) fn protects_draft(&self) -> bool {
        self.composer.as_ref().is_some_and(|c| {
            !c.text.is_empty()
                || matches!(
                    c.mode,
                    compose::Mode::Preparing | compose::Mode::Review | compose::Mode::Clearing
                )
                || !c.can_leave()
        })
    }

    fn poll_composer(&mut self, foreground: bool) -> Result<ChatUpdate, Failure> {
        let owner = self.owner.as_ref().ok_or(Failure::Account)?;
        let row = self
            .selected
            .and_then(|i| self.rows.get(i))
            .ok_or(Failure::Changed)?;
        if !matches!(self.phase, Phase::Messages(_)) {
            return Err(Failure::Changed);
        }
        self.composer
            .as_mut()
            .ok_or(Failure::Changed)?
            .poll(owner, row, foreground)
    }

    fn accept_messages(&mut self, messages: Transcript) {
        if let (Some(search), Phase::Messages(old)) = (&mut self.find, &self.phase) {
            search.replace(old, &messages);
        }
        if let Some(row) = self.selected.and_then(|i| self.rows.get_mut(i))
            && let Some(last) = messages.rows.last()
        {
            row.preview.zeroize();
            row.preview = last
                .text
                .chars()
                .filter(|c| !c.is_control())
                .take(420)
                .collect();
            row.time = last.time.or(row.time);
            row.unread = false;
        }
        self.phase = Phase::Messages(messages);
    }

    fn abandon(&mut self, reason: Failure) {
        let uncertain = !self.can_leave();
        if reason == Failure::Locked && !uncertain {
            self.clear_private();
            self.phase = Phase::Locked;
            return;
        }
        let hidden = self.hide_previews;
        let error = match reason {
            Failure::Account => ACCOUNT,
            Failure::Changed => CHANGED,
            Failure::Locked => "This chat is protected. Zitter cannot unlock it.",
        };
        let note = if uncertain {
            format!("{error} Send unconfirmed. Check the chat before trying again.")
        } else {
            error.into()
        };
        *self = Self {
            phase: Phase::Failed(note),
            hide_previews: hidden,
            ..Default::default()
        };
    }
}
