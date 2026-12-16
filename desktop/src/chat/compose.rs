//! One foreground direct conversation owns its composer. Mutation is only
//! reachable through press(). The timer can inspect, read or confirm.
use super::*;
use webkit::Surface;
use zitter_api::chat::{MessageStep as Step, is_direct, message_script};

const REVIEW: Duration = Duration::from_secs(120);
const IDLE: Duration = Duration::from_secs(300);
const CHECK_DELAY: Duration = Duration::from_millis(440);
const REDRAW_GRACE: Duration = Duration::from_secs(5);
const UNCONFIRMED: &str = "Send unconfirmed. Check the chat before trying again.";
const UNAVAILABLE: &str = "Zitter couldn’t verify a direct message editor. This chat is read only.";
const EXPIRED: &str = "This session expired. Refresh the conversation to continue.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    // Keep receiving the selected conversation without inspecting an
    // editor or granting any capability to prepare or send a message.
    ReadOnly,
    Inspecting,
    Writing,
    Preparing,
    Review,
    Clearing,
    Sending,
    Checking,
    Stopped(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Press {
    Prepare,
    Edit,
    Send,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Read {
    Inspect,
    Check,
    Transcript,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Action(Press),
    Read(Read),
}

struct Observation {
    arrived: Instant,
    text: Zeroizing<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Account,
    Changed,
    Locked,
}

pub(super) enum Update {
    None,
    Sent,
    Messages(Transcript),
}

struct Target {
    owner: Owner,
    route: Zeroizing<String>,
    name: Zeroizing<String>,
}

impl Target {
    fn new(owner: &Owner, row: &Conversation) -> Self {
        Self {
            owner: Owner {
                handle: owner.handle.clone(),
                id: owner.id.clone(),
            },
            route: Zeroizing::new(row.route.clone()),
            name: Zeroizing::new(row.name.clone()),
        }
    }
    fn same(&self, owner: &Owner, row: &Conversation) -> bool {
        self.owner.id == owner.id
            && self.owner.handle == owner.handle
            && *self.name == row.name
            && *self.route == row.route
    }
}

pub(super) struct Composer {
    web: Option<Surface>,
    target: Target,
    ctx: Context,
    pub(super) mode: Mode,
    pub(super) text: Zeroizing<String>,
    pub(super) focus: bool,
    pub(super) warning: Option<&'static str>,
    pending: Option<(Operation, ResultRx<Observation>)>,
    next: Instant,
    deadline: Instant,
    last_active: Instant,
    next_read: Instant,
    send_after: Instant,
}

pub(super) fn input_id() -> Id {
    Id::new("direct-message-draft")
}

impl Drop for Composer {
    fn drop(&mut self) {
        self.clear_undo();
    }
}

impl Composer {
    pub(super) fn attach(
        ctx: &Context,
        owner: &Owner,
        row: &Conversation,
        web: Surface,
        send_allowed: bool,
    ) -> Self {
        let mut composer = Self::new(ctx, owner, row, Instant::now());
        if !send_allowed || !is_direct(&row.route, &owner.id) {
            composer.mode = Mode::ReadOnly;
        }
        composer.web = Some(web);
        ctx.request_repaint();
        composer
    }

    pub(super) fn read_only(&self) -> bool {
        self.mode == Mode::ReadOnly
    }

    // The user may grant sending access while this chat is already open.
    // Recheck the editor on the same page before showing an input field.
    pub(super) fn enable_editor(&mut self, now: Instant) {
        if self.read_only()
            && self.pending.is_none()
            && now.saturating_duration_since(self.last_active) < IDLE
            && is_direct(&self.target.route, &self.target.owner.id)
        {
            self.mode = Mode::Inspecting;
            self.next = now;
            self.deadline = now + Duration::from_secs(4);
            self.last_active = now;
        }
    }

    pub(super) fn new(ctx: &Context, owner: &Owner, row: &Conversation, now: Instant) -> Self {
        Self {
            web: None,
            target: Target::new(owner, row),
            ctx: ctx.clone(),
            mode: Mode::Inspecting,
            text: Zeroizing::default(),
            focus: false,
            warning: None,
            pending: None,
            next: now,
            deadline: now + Duration::from_secs(4),
            last_active: now,
            next_read: now + Duration::from_secs(6),
            send_after: now,
        }
    }

    fn clear_undo(&self) {
        emoji_picker::discard(&self.ctx, input_id());
        self.ctx
            .memory_mut(|memory| memory.surrender_focus(input_id()));
        if let Some(mut state) = text_edit::TextEditState::load(&self.ctx, input_id()) {
            state.clear_undoer();
        }
        self.ctx
            .data_mut(|data| data.remove::<text_edit::TextEditState>(input_id()));
    }

    pub(super) fn typing(&mut self) {
        self.last_active = Instant::now();
        self.warning = None;
    }

    pub(super) fn can_send(&self, now: Instant) -> bool {
        self.mode == Mode::Review
            && self.pending.is_none()
            && now >= self.send_after
            && now < self.deadline
    }

    pub(super) fn can_leave(&self) -> bool {
        !matches!(self.mode, Mode::Sending | Mode::Checking)
    }

    pub(super) fn reading(&self) -> bool {
        matches!(self.pending, Some((Operation::Read(Read::Transcript), _)))
    }

    pub(super) fn refresh(&mut self) -> bool {
        if matches!(self.mode, Mode::Writing | Mode::ReadOnly) {
            self.next_read = Instant::now();
            self.last_active = self.next_read;
            self.ctx.request_repaint();
            return true;
        }
        !matches!(self.mode, Mode::Stopped(_))
    }

    fn stop(&mut self, note: &'static str) {
        let note = if self.can_leave() { note } else { UNCONFIRMED };
        self.mode = Mode::Stopped(note);
        self.pending = None;
        self.web = None;
        self.clear_undo();
    }

    fn command(&self, step: Step) -> Result<Zeroizing<String>, String> {
        let t = &self.target;
        message_script(
            &t.owner.handle,
            &t.owner.id,
            &t.route,
            &t.name,
            if step == Step::Inspect {
                ""
            } else {
                &self.text
            },
            step,
        )
        .map(Zeroizing::new)
    }

    fn loaded(&self) -> bool {
        self.web.as_ref().is_some_and(|web| {
            !web.loading() && web.path().as_deref() == Some(self.target.route.as_str())
        })
    }

    fn evaluate(&mut self, operation: Operation, script: &str) {
        let Some(web) = &self.web else {
            return;
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let ctx = self.ctx.clone();
        web.evaluate(script, move |response| {
            let _ = tx.send(response.map(|text| Observation {
                arrived: Instant::now(),
                text: Zeroizing::new(text),
            }));
            ctx.request_repaint();
        });
        self.pending = Some((operation, rx));
        self.ctx.request_repaint_after(Duration::from_millis(150));
    }

    fn allowed(&self, action: Press, now: Instant) -> bool {
        if Popup::is_any_open(&self.ctx) {
            return false;
        }
        match action {
            Press::Prepare => {
                self.mode == Mode::Writing
                    && !self.text.trim().is_empty()
                    && now.saturating_duration_since(self.last_active) < IDLE
            }
            Press::Edit => self.mode == Mode::Review && now < self.deadline,
            Press::Send => self.can_send(now),
        }
    }

    pub(super) fn press(&mut self, action: Press, owner: &Owner, row: &Conversation) {
        let now = Instant::now();
        if !self.allowed(action, now)
            || !self
                .ctx
                .input(|i| i.focused && i.viewport().minimized != Some(true))
        {
            return;
        }
        if !self.target.same(owner, row) || !self.loaded() {
            self.stop(CHANGED);
            return;
        }
        // A scheduled read never blocks a foreground press, and its late
        // response cannot advance a preparation or an outgoing message.
        if self.reading() {
            self.pending = None;
        }
        if self.pending.is_some() {
            return;
        }
        let (step, next) = match action {
            Press::Prepare => (Step::Prepare, Mode::Preparing),
            Press::Edit => (Step::Clear, Mode::Clearing),
            Press::Send => (Step::Send, Mode::Sending),
        };
        let Ok(script) = self.command(step) else {
            self.warning = Some("Use 1–2,048 printable characters. Check for hidden formatting.");
            return;
        };
        self.mode = next;
        self.warning = None;
        self.clear_undo();
        self.last_active = now;
        self.deadline = now + Duration::from_secs(14);
        self.evaluate(Operation::Action(action), &script);
    }

    fn received(&mut self, op: Operation, response: &str, now: Instant) -> Result<Update, Failure> {
        use Operation::{Action, Read as Observe};
        if matches!(response, "account" | "mismatch") {
            return Err(Failure::Account);
        }
        if matches!(response, "changed" | "blocked") {
            return Err(Failure::Changed);
        }
        if response == "locked" {
            return Err(Failure::Locked);
        }
        match (self.mode, op, response) {
            (Mode::Inspecting, Observe(Read::Inspect), "ready") => {
                self.mode = Mode::Writing;
                self.next_read = now + Duration::from_secs(6);
            }
            (Mode::Inspecting, Observe(Read::Inspect), "missing") => {
                self.next = now + Duration::from_millis(600);
            }
            (Mode::Preparing, Action(Press::Prepare), "prepared") => {
                self.mode = Mode::Review;
                self.deadline = now + REVIEW;
                // Never turn the second mouse-up of a double click into Send.
                self.send_after = now + Duration::from_millis(500);
                self.ctx.request_repaint_after(Duration::from_millis(500));
            }
            (Mode::Clearing, Action(Press::Edit), "cleared") => {
                self.mode = Mode::Writing;
                self.focus = true;
                self.next_read = now + Duration::from_secs(6);
            }
            (Mode::Sending, Action(Press::Send), "pressed") => {
                self.mode = Mode::Checking;
                self.next = now + CHECK_DELAY;
            }
            (Mode::Checking, Observe(Read::Check), "pending") => self.next = now + CHECK_DELAY,
            (Mode::Checking, Observe(Read::Check), "confirmed") => {
                self.text.zeroize();
                self.clear_undo();
                self.mode = Mode::Writing;
                self.next_read = now;
                self.last_active = now;
                self.focus = true;
                return Ok(Update::Sent);
            }
            (Mode::Writing | Mode::ReadOnly, Observe(Read::Transcript), _) => {
                let t = &self.target;
                let result = parse_conversation(response, &t.owner.handle, &t.route)
                    .map_err(|_| Failure::Changed)?;
                self.next_read = now
                    + if now.duration_since(self.last_active) < Duration::from_secs(60) {
                        Duration::from_secs(6)
                    } else {
                        Duration::from_secs(15)
                    };
                if let Some(messages) = result {
                    return Ok(Update::Messages(messages));
                }
            }
            _ => self.stop(UNAVAILABLE),
        }
        Ok(Update::None)
    }

    fn next_probe(&self, now: Instant, foreground: bool) -> Option<Read> {
        if self.pending.is_some() {
            return None;
        }
        match self.mode {
            Mode::Inspecting if foreground && now >= self.next => Some(Read::Inspect),
            Mode::Checking if now >= self.next => Some(Read::Check),
            Mode::Writing | Mode::ReadOnly if foreground && now >= self.next_read => {
                Some(Read::Transcript)
            }
            _ => None,
        }
    }

    fn collect(&mut self, now: Instant) -> Result<Update, Failure> {
        if let Some((op, rx)) = self.pending.take() {
            match rx.try_recv() {
                Ok(Ok(result)) => {
                    // A foreground redraw can be delayed after WebKit already
                    // answered. Accept only a timely observation. A delayed
                    // frame can never reopen a review or extend a send.
                    let text = result.text.as_str();
                    let delayed_read = now < self.deadline + REDRAW_GRACE
                        && matches!(
                            (op, text),
                            (Operation::Read(Read::Check), "confirmed")
                                | (Operation::Read(Read::Transcript), _)
                        );
                    if matches!(
                        text,
                        "account" | "mismatch" | "changed" | "locked" | "blocked"
                    ) || result.arrived < self.deadline && (now < self.deadline || delayed_read)
                    {
                        return self.received(op, text, now);
                    }
                }
                Err(mpsc::TryRecvError::Empty) if now < self.deadline => {
                    self.pending = Some((op, rx));
                    return Ok(Update::None);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                _ => {
                    self.stop(UNAVAILABLE);
                    return Ok(Update::None);
                }
            }
        } else if matches!(self.mode, Mode::Writing | Mode::ReadOnly | Mode::Stopped(_))
            || now < self.deadline
        {
            return Ok(Update::None);
        }
        self.stop(if self.mode == Mode::Inspecting {
            UNAVAILABLE
        } else {
            EXPIRED
        });
        Ok(Update::None)
    }

    pub(super) fn poll(
        &mut self,
        owner: &Owner,
        row: &Conversation,
        foreground: bool,
    ) -> Result<Update, Failure> {
        if !self.target.same(owner, row) {
            return Err(Failure::Changed);
        }
        if self
            .web
            .as_ref()
            .and_then(Surface::path)
            .as_deref()
            .is_some_and(is_passcode)
        {
            return Err(Failure::Locked);
        }
        if matches!(self.mode, Mode::Stopped(_)) {
            return Ok(Update::None);
        }
        let now = Instant::now();
        if !self.loaded() {
            return Err(Failure::Changed);
        }
        if matches!(self.mode, Mode::Writing | Mode::ReadOnly)
            && now.duration_since(self.last_active) >= IDLE
        {
            self.stop(EXPIRED);
            return Ok(Update::None);
        }
        let update = self.collect(now)?;
        if let Some(probe) = self.next_probe(now, foreground) {
            let script = match probe {
                Read::Transcript => {
                    self.deadline = now + Duration::from_secs(6);
                    let t = &self.target;
                    Zeroizing::new(conversation_probe(&t.owner.handle, &t.owner.id, &t.route))
                }
                Read::Inspect => self.command(Step::Inspect).map_err(|_| Failure::Changed)?,
                Read::Check => self.command(Step::Check).map_err(|_| Failure::Changed)?,
            };
            self.evaluate(Operation::Read(probe), &script);
        }
        let wake = if self.pending.is_some() {
            self.deadline
        } else {
            match self.mode {
                Mode::Inspecting if foreground => self.next.min(self.deadline),
                Mode::Checking => self.next.min(self.deadline),
                Mode::Writing | Mode::ReadOnly if foreground => {
                    self.next_read.min(self.last_active + IDLE)
                }
                Mode::Writing | Mode::ReadOnly => self.last_active + IDLE,
                Mode::Stopped(_) => return Ok(update),
                _ => self.deadline,
            }
        };
        self.ctx
            .request_repaint_after(wake.saturating_duration_since(now));
        Ok(update)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipient() -> Conversation {
        Conversation {
            route: "/i/chat/100-200".into(),
            name: "Rae".into(),
            preview: String::new(),
            time: None,
            unread: false,
        }
    }
    fn owner() -> Owner {
        Owner {
            handle: Zeroizing::new("reader".into()),
            id: Zeroizing::new("100".into()),
        }
    }
    fn fixture() -> (Instant, Composer) {
        let ctx = Context::default();
        let start = Instant::now();
        (start, Composer::new(&ctx, &owner(), &recipient(), start))
    }

    fn queue(state: &mut Composer, op: Operation, arrived: Instant, text: &str) {
        let (tx, rx) = mpsc::sync_channel(1);
        let item = Observation {
            arrived,
            text: Zeroizing::new(text.to_owned()),
        };
        assert!(tx.send(Ok(item)).is_ok());
        state.pending = Some((op, rx));
    }

    #[test]
    fn a_timely_send_confirmation_survives_one_delayed_redraw_only() {
        for (delay, on_time, value, success) in [
            (1, true, "confirmed", true),
            (1, false, "confirmed", false),
            (1, true, "pending", false),
            (6, true, "confirmed", false),
        ] {
            let (start, mut state) = fixture();
            state.mode = Mode::Checking;
            state.text.push_str("Test draft");
            let arrived = if on_time { start } else { state.deadline };
            queue(&mut state, Operation::Read(Read::Check), arrived, value);
            let redraw = state.deadline + Duration::from_secs(delay);
            assert_eq!(matches!(state.collect(redraw), Ok(Update::Sent)), success);
            assert_eq!(state.text.is_empty(), success);
            assert!(matches!(state.collect(redraw), Ok(Update::None)));
            assert!(state.pending.is_none() && !state.can_send(redraw));
            if !success {
                assert_eq!(state.mode, Mode::Stopped(UNCONFIRMED));
                assert!(state.next_probe(redraw, true).is_none());
            }
        }
    }

    #[test]
    fn delayed_review_cannot_enable_send_and_a_modal_always_stops_the_operation() {
        let (start, mut state) = fixture();
        state.mode = Mode::Preparing;
        state.text.push_str("Test draft");
        queue(
            &mut state,
            Operation::Action(Press::Prepare),
            start,
            "prepared",
        );
        let redraw = state.deadline + Duration::from_secs(1);
        assert!(matches!(state.collect(redraw), Ok(Update::None)));
        assert_eq!(state.mode, Mode::Stopped(EXPIRED));
        assert!(!state.can_send(redraw));
        assert_eq!(state.text.as_str(), "Test draft");
        for (reason, expected) in [
            ("blocked", Failure::Changed),
            ("mismatch", Failure::Account),
            ("locked", Failure::Locked),
        ] {
            let (_, mut state) = fixture();
            state.mode = Mode::Checking;
            let late = state.deadline + REDRAW_GRACE;
            queue(&mut state, Operation::Read(Read::Check), late, reason);
            assert_eq!(state.collect(late).err(), Some(expected));
            assert!(state.pending.is_none());
        }
    }

    #[test]
    fn an_on_time_transcript_does_not_expire_the_draft_during_a_delayed_frame() {
        let (start, mut state) = fixture();
        state.mode = Mode::Writing;
        state.text.push_str("Unsent");
        queue(
            &mut state,
            Operation::Read(Read::Transcript),
            start,
            r#"{"path":"/i/chat/100-200","handle":"reader","rows":[],"empty":true}"#,
        );
        let redraw = state.deadline + Duration::from_secs(1);
        assert!(matches!(state.collect(redraw), Ok(Update::Messages(_))));
        assert_eq!(state.mode, Mode::Writing);
        assert_eq!(state.text.as_str(), "Unsent");
        assert_eq!(state.next_probe(redraw, true), None);
    }

    #[test]
    fn read_access_updates_only_the_selected_transcript_without_editor_actions() {
        let (start, mut state) = fixture();
        state.mode = Mode::ReadOnly;
        let now = start + Duration::from_secs(6);
        assert_eq!(state.next_probe(start, true), None);
        assert_eq!(state.next_probe(now, false), None);
        assert_eq!(state.next_probe(now, true), Some(Read::Transcript));
        for press in [Press::Prepare, Press::Edit, Press::Send] {
            assert!(!state.allowed(press, now));
        }
        let read = Operation::Read(Read::Transcript);
        let raw = r#"{"path":"/i/chat/100-200","handle":"reader","rows":[{"sender":"Rae","text":"Hello","mine":false,"time":null}],"empty":false}"#;
        assert!(
            matches!(state.received(read, raw, now), Ok(Update::Messages(m)) if m.rows.len()==1)
        );
        assert!(state.read_only());
        assert_eq!(state.next_probe(now, true), None);
        assert_eq!(
            state.next_probe(now + Duration::from_secs(6), true),
            Some(Read::Transcript)
        );
        assert!(matches!(
            state.received(read, "locked", now),
            Err(Failure::Locked)
        ));
        assert!(matches!(
            state.received(read, "mismatch", now),
            Err(Failure::Account)
        ));
        assert!(matches!(
            state.received(read, &raw.replace("100-200", "100-300"), now),
            Err(Failure::Changed)
        ));
    }

    #[test]
    fn enabling_send_requires_a_fresh_editor_check_on_an_existing_direct_chat() {
        let (now, mut state) = fixture();
        state.mode = Mode::ReadOnly;
        state.enable_editor(now);
        assert_eq!(state.mode, Mode::Inspecting);
        assert_eq!(state.next_probe(now, true), Some(Read::Inspect));
        assert!(!state.allowed(Press::Prepare, now));
        let (_, mut group) = fixture();
        group.mode = Mode::ReadOnly;
        group.target.route = Zeroizing::new("/i/chat/300".into());
        group.enable_editor(now);
        assert!(group.read_only());
    }

    #[test]
    fn timers_can_never_prepare_edit_or_send_a_message() {
        let (start, mut state) = fixture();
        assert_eq!(state.next_probe(start, false), None);
        assert_eq!(state.next_probe(start, true), Some(Read::Inspect));
        state.text.push_str("synthetic text");
        assert!(
            !state
                .command(Step::Inspect)
                .unwrap()
                .contains("synthetic text")
        );
        state
            .received(Operation::Read(Read::Inspect), "ready", start)
            .unwrap();
        assert_eq!(state.mode, Mode::Writing);
        assert!(state.allowed(Press::Prepare, start));
        assert!(!state.allowed(Press::Send, start));
        let later = start + Duration::from_secs(12);
        assert_eq!(state.next_probe(later, false), None);
        assert_eq!(state.next_probe(later, true), Some(Read::Transcript));
        for mode in [
            Mode::Preparing,
            Mode::Review,
            Mode::Clearing,
            Mode::Sending,
            Mode::Stopped(EXPIRED),
        ] {
            state.mode = mode;
            assert_eq!(state.next_probe(later, true), None);
            assert_eq!(state.next_probe(later, false), None);
        }
        state.mode = Mode::Checking;
        assert_eq!(state.next_probe(later, true), Some(Read::Check));
    }

    #[test]
    fn edit_retains_text_and_send_needs_its_own_press_and_positive_confirmation() {
        let (start, mut state) = fixture();
        state.text.push_str("Review this");
        for edit in [true, false] {
            state.mode = Mode::Preparing;
            state
                .received(Operation::Action(Press::Prepare), "prepared", start)
                .unwrap();
            assert_eq!(state.mode, Mode::Review);
            assert!(!state.allowed(Press::Send, start));
            assert!(state.allowed(Press::Send, start + Duration::from_secs(1)));
            assert!(!state.allowed(Press::Send, start + REVIEW));
            if edit {
                state.mode = Mode::Clearing;
                state
                    .received(Operation::Action(Press::Edit), "cleared", start)
                    .unwrap();
                assert_eq!(state.mode, Mode::Writing);
                assert_eq!(state.text.as_str(), "Review this");
            }
        }
        state.mode = Mode::Sending;
        assert!(!state.can_leave() && !state.allowed(Press::Send, start));
        state
            .received(Operation::Action(Press::Send), "pressed", start)
            .unwrap();
        assert_eq!(state.mode, Mode::Checking);
        let due = start + CHECK_DELAY;
        let limit = state.deadline;
        state
            .received(Operation::Read(Read::Check), "pending", due)
            .unwrap();
        assert_eq!(state.deadline, limit);
        assert_eq!(state.text.as_str(), "Review this");
        assert!(matches!(
            state.received(Operation::Read(Read::Check), "confirmed", due + CHECK_DELAY),
            Ok(Update::Sent)
        ));
        assert_eq!(state.mode, Mode::Writing);
        assert!(state.text.is_empty() && !state.allowed(Press::Send, due));
        assert_eq!(
            state.next_probe(due + CHECK_DELAY, true),
            Some(Read::Transcript)
        );
    }

    #[test]
    fn late_or_ambiguous_proof_never_clears_text_or_reopens_send() {
        let (now, mut state) = fixture();
        state.mode = Mode::Sending;
        state.text.push_str("Keep until confirmed");
        state
            .received(Operation::Read(Read::Check), "confirmed", now)
            .unwrap();
        assert_eq!(state.mode, Mode::Stopped(UNCONFIRMED));
        assert!(!state.text.is_empty());
        assert!(!state.allowed(Press::Send, now));
        let mut row = recipient();
        row.name = "Other".into();
        assert!(!state.target.same(&owner(), &row));
        row = recipient();
        row.route = "/i/chat/100-201".into();
        assert!(!state.target.same(&owner(), &row));
        let mut switched = owner();
        switched.id = Zeroizing::new("200".into());
        assert!(!state.target.same(&switched, &recipient()));
    }
}
