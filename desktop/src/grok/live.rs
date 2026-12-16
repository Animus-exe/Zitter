//! One transient Grok session. No history, persistent answer cache or queued
//! question. Polling only opens an explicitly requested page and reads it.
use super::Grok;
use crate::{App, Desk, Dialog, ResultRx, webkit::Surface};
use eframe::egui::Context;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;
use zitter_api::grok::{Step, script, valid_path};

#[derive(Default, PartialEq, Eq, Clone, Copy, Debug)]
pub(super) enum Phase {
    #[default]
    Disabled,
    Disconnected,
    Idle,
    Requested,
    Checking,
    Ready,
    Preparing,
    Prepared,
    Sending,
    Reading,
    Done,
    Failed(&'static str),
}

const CONNECTION: &str = "Couldn’t verify an empty Grok chat for this account.";
const CHANGED: &str = "The X account or Grok chat changed. Connect again.";
const UNKNOWN: &str = "No verified answer. Your question may already have been sent.";
const UNAVAILABLE: &str = "Grok is unavailable. Check access and try again later.";

#[derive(Default)]
pub(super) struct Live {
    pub(super) phase: Phase,
    pub(super) answer: Zeroizing<String>,
    owner: Option<(String, String)>,
    visit: Option<Visit>,
}

struct Visit {
    web: Surface,
    handle: String,
    id: String,
    question: Zeroizing<String>,
    deadline: Instant,
    next: Instant,
    pending: Option<(Step, ResultRx<Zeroizing<String>>)>,
    stable: Option<Instant>,
}

impl Visit {
    fn open(app: &App, frame: &eframe::Frame) -> Result<Self, &'static str> {
        let web = app
            .x
            .surface
            .as_ref()
            .ok_or(CONNECTION)?
            .companion(frame)
            .map_err(|_| CONNECTION)?;
        web.stage();
        web.load("https://x.com/i/grok").map_err(|_| CONNECTION)?;
        let now = Instant::now();
        Ok(Self {
            web,
            handle: app.account.handle.clone(),
            id: app.account.id.clone(),
            question: Zeroizing::default(),
            deadline: now + Duration::from_secs(18),
            next: now + Duration::from_millis(450),
            pending: None,
            stable: None,
        })
    }

    fn loaded(&self) -> bool {
        !self.web.loading() && self.web.path().as_deref().is_some_and(valid_path)
    }

    fn same_account(&self, app: &App) -> bool {
        app.account.handle == self.handle && app.account.id == self.id
    }

    fn run(&mut self, step: Step, ctx: &Context) -> Result<(), &'static str> {
        if self.pending.is_some() || !self.loaded() {
            return Err(CHANGED);
        }
        let js = Zeroizing::new(
            script(&self.handle, &self.id, &self.question, step)
                .map_err(|_| "Check your question length and X account.")?,
        );
        let (tx, rx) = mpsc::sync_channel(1);
        let repaint = ctx.clone();
        self.web.evaluate(&js, move |value| {
            let _ = tx.send(value.map(Zeroizing::new));
            repaint.request_repaint();
        });
        self.pending = Some((step, rx));
        ctx.request_repaint_after(Duration::from_millis(200));
        Ok(())
    }

    fn poll(
        &mut self,
        ctx: &Context,
        phase: Phase,
        answer: &mut Zeroizing<String>,
    ) -> Result<Phase, &'static str> {
        use Phase::*;
        let now = Instant::now();
        let failure = match phase {
            Sending | Reading => UNKNOWN,
            Ready | Prepared => "This session expired. Connect again to continue.",
            _ => CONNECTION,
        };
        if now >= self.deadline {
            return Err(failure);
        }
        if matches!(phase, Ready | Prepared) {
            ctx.request_repaint_after(self.deadline - now);
            return Ok(phase);
        }
        if !self.web.loading() && self.web.path().is_some_and(|p| !valid_path(&p)) {
            return Err(failure);
        }
        if let Some((step, rx)) = &self.pending {
            let data = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(self.deadline - now);
                    return Ok(phase);
                }
                Ok(Ok(data)) if self.loaded() => data,
                _ => return Err(failure),
            };
            let step = *step;
            self.pending = None;
            self.next = now + Duration::from_millis(600);
            let new = match (phase, step, data.as_str()) {
                (Checking, Step::Inspect, "account" | "missing") => Checking,
                (Checking, Step::Inspect, "ready") => Ready,
                (Preparing, Step::Prepare, "prepared") => Prepared,
                (Sending, Step::Ask, "pressed") => {
                    self.deadline = now + Duration::from_secs(100);
                    Reading
                }
                (Reading, Step::Read, "pending") => {
                    self.stable = None;
                    Reading
                }
                (Reading, Step::Read, value)
                    if value.starts_with("stream:") || value.starts_with("answer:") =>
                {
                    let (kind, body) = value.split_once(':').ok_or(UNKNOWN)?;
                    if body.trim().is_empty() || body.len() > 128_000 {
                        return Err(UNKNOWN);
                    }
                    if body != answer.as_str() {
                        *answer = Zeroizing::new(body.into());
                        self.stable = None;
                    }
                    if kind == "stream" {
                        self.stable = None;
                    } else if now.duration_since(*self.stable.get_or_insert(now))
                        >= Duration::from_secs(2)
                    {
                        return Ok(Done);
                    }
                    Reading
                }
                (_, _, "blocked" | "unavailable") => return Err(UNAVAILABLE),
                (_, _, "occupied" | "ambiguous") => return Err(failure),
                (_, _, "account" | "changed") => return Err(CHANGED),
                _ => return Err(failure),
            };
            if matches!(new, Ready | Prepared) {
                self.deadline = now + Duration::from_secs(180);
            }
            ctx.request_repaint_after(Duration::from_millis(250));
            return Ok(new);
        }
        // Never infer permission to edit or submit from a polling state.
        if self.loaded() && now >= self.next {
            match phase {
                Checking => self.run(Step::Inspect, ctx)?,
                Reading => self.run(Step::Read, ctx)?,
                _ => return Err(failure),
            }
        }
        ctx.request_repaint_after(Duration::from_millis(200));
        Ok(phase)
    }
}

impl Grok {
    pub(super) fn active_handle(&self) -> Option<&str> {
        self.live.owner.as_ref().map(|(handle, _)| handle.as_str())
    }

    pub(crate) fn disconnect(&mut self) {
        self.live = Live::default();
    }
}

impl App {
    fn grok_permitted(&self) -> bool {
        self.desk == Desk::Prompt && self.allow_grok() && self.can_interact()
    }

    pub(crate) fn prepare_grok(&mut self) {
        if self.grok.live.phase == Phase::Ready {
            self.grok_press(Step::Prepare, Phase::Preparing);
        }
    }

    pub(crate) fn send_grok(&mut self) {
        if self.grok.live.phase == Phase::Prepared {
            self.grok_press(Step::Ask, Phase::Sending);
        }
    }

    fn grok_press(&mut self, step: Step, phase: Phase) {
        let Some(mut visit) = self.grok.live.visit.take() else {
            return;
        };
        self.grok.live.phase = Phase::Failed(CHANGED);
        if !self.grok_permitted()
            || self.dialog != Dialog::None
            || !self.ctx.input(|i| i.focused)
            || !visit.same_account(self)
            || Instant::now() >= visit.deadline
        {
            return;
        }
        let Some(question) = self.grok.prompt() else {
            return;
        };
        if step == Step::Prepare {
            visit.question = Zeroizing::new(question);
        } else if *visit.question != question {
            return;
        }
        if let Err(error) = visit.run(step, &self.ctx) {
            self.grok.live.phase = Phase::Failed(error);
            return;
        }
        visit.deadline = Instant::now() + Duration::from_secs(12);
        self.grok.live.phase = phase;
        self.grok.live.visit = Some(visit);
        self.ctx.memory_mut(|m| m.stop_text_input());
    }

    pub(crate) fn poll_grok(&mut self, ctx: &Context, frame: &eframe::Frame) {
        use Phase::*;
        if !self.grok_permitted() {
            let phase = if self.desk == Desk::Prompt && self.allow_grok() {
                Disconnected
            } else {
                Disabled
            };
            if self.grok.live.phase != phase {
                self.grok.disconnect();
                self.grok.live.phase = phase;
            }
            return;
        }
        if self
            .grok
            .live
            .owner
            .as_ref()
            .is_some_and(|(handle, id)| handle != &self.account.handle || id != &self.account.id)
        {
            self.grok = Grok::default();
        }
        match self.grok.live.phase {
            Disabled | Disconnected => self.grok.live.phase = Idle,
            Requested => {
                if self.dialog != Dialog::None || !ctx.input(|i| i.focused) {
                    self.grok.live.phase = Idle;
                    return;
                }
                match Visit::open(self, frame) {
                    Ok(visit) => {
                        self.grok.live.owner = Some((visit.handle.clone(), visit.id.clone()));
                        self.grok.live.visit = Some(visit);
                        self.grok.live.phase = Checking;
                    }
                    Err(e) => self.grok.live.phase = Failed(e),
                }
            }
            _ => (),
        }
        let Some(mut visit) = self.grok.live.visit.take() else {
            return;
        };
        if !visit.same_account(self) {
            self.grok.disconnect();
            return;
        }
        let live = &mut self.grok.live;
        match visit.poll(ctx, live.phase, &mut live.answer) {
            Ok(Done) => live.phase = Done,
            Ok(phase) => {
                live.phase = phase;
                live.visit = Some(visit);
            }
            Err(e) => {
                live.answer = Zeroizing::default();
                live.phase = Failed(e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Session, Store,
        style::{configure, theme},
    };
    use eframe::egui::*;

    #[test]
    fn separate_permission_and_connection_are_required_for_questions() {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.login.grant_for_test(true);
        app.workspace(Desk::Prompt);
        assert!(!app.allow_grok());
        app.login.grant_for_test(false);
        app.login.extras.grok = true;
        assert!(!app.allow_grok() && !app.allow_posts());
        assert_eq!(app.desk, Desk::Feed);
        assert!(!app.grok_permitted());
        app.grok.for_draft("Keep local");
        app.grok.live.phase = Phase::Ready;
        app.prepare_grok();
        app.send_grok();
        assert!(app.grok.live.visit.is_none() && app.browser_requests.is_empty());
        assert_eq!(app.grok.context, "Keep local");
    }

    #[test]
    fn connecting_preparing_and_asking_require_three_distinct_clicks() {
        use super::super::Command;
        let ctx = Context::default();
        configure(&ctx);
        let mut grok = Grok::default();
        grok.for_draft("Local note");
        grok.live.phase = Phase::Idle;
        let area = Rect::from_min_size(Pos2::ZERO, vec2(500., 600.));
        let click = |grok: &mut Grok, label: &str| {
            let mut frame = |events| {
                let mut action = None;
                let out = ctx.run(
                    RawInput {
                        screen_rect: Some(area),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                            action = grok.show(ui, area, true);
                        });
                    },
                );
                assert!(out.platform_output.commands.is_empty());
                (out, action)
            };
            let pos = frame(vec![])
                .0
                .shapes
                .into_iter()
                .find_map(|shape| match shape.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .expect("visible action");
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            assert!(frame(vec![Event::PointerMoved(pos)]).1.is_none());
            assert!(frame(vec![button(true)]).1.is_none());
            frame(vec![button(false)]).1
        };
        assert!(click(&mut grok, "Connect").is_none());
        assert_eq!(grok.live.phase, Phase::Requested);
        grok.live.phase = Phase::Ready;
        assert!(matches!(
            click(&mut grok, "Prepare"),
            Some(Command::Prepare)
        ));
        grok.live.phase = Phase::Prepared;
        assert!(matches!(click(&mut grok, "Ask Grok"), Some(Command::Send)));
    }

    #[test]
    fn native_turns_never_send_on_render_and_disconnect_discards_the_answer() {
        let ctx = Context::default();
        configure(&ctx);
        let mut grok = Grok::default();
        grok.for_draft("Review my draft");
        grok.draft_id = Some(33);
        for (width, height, dark) in [(500., 600., true), (700., 880., false)] {
            theme(&ctx, dark);
            let area = Rect::from_min_size(Pos2::ZERO, vec2(width, height));
            for phase in [
                Phase::Disabled,
                Phase::Idle,
                Phase::Ready,
                Phase::Preparing,
                Phase::Prepared,
                Phase::Sending,
                Phase::Reading,
                Phase::Done,
            ] {
                grok.live.phase = phase;
                if matches!(phase, Phase::Reading | Phase::Done) {
                    grok.live.answer = Zeroizing::new("Sample reply\n".repeat(70));
                }
                let frame = ctx.run(
                    RawInput {
                        screen_rect: Some(area),
                        focused: true,
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                            assert!(grok.show(ui, area, true).is_none());
                        });
                    },
                );
                assert!(frame.platform_output.commands.is_empty());
                assert_eq!(grok.live.phase, phase);
            }
            grok.disconnect();
            assert!(grok.live.answer.is_empty() && grok.live.visit.is_none());
            assert_eq!(grok.live.phase, Phase::Disabled);
            assert_eq!(grok.draft_id, Some(33));
            assert_eq!(grok.context, "Review my draft");
        }
    }
}
