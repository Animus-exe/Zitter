//! The profile header owns a single user request. A Follow press authorizes
//! one activation after the bound control is verified. Timer reads cannot
//! retry a press or accept an unfollow confirmation.
use super::*;
use zitter_api::{
    account::Profile,
    follow::{Control, State, Step, script},
};

const UNAVAILABLE: &str = "X didn’t show a matching public profile and follow control. Refresh the profile to check again.";
const UNKNOWN: &str =
    "X didn’t confirm the change. Refresh the profile to check before trying again.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Inspect,
    Ready,
    Sent,
    Prompt,
    Confirming,
    Failed,
}

pub(crate) struct Review {
    account: Author,
    target: Author,
    initial: Control,
    mounted: bool,
    web: Option<webkit::Surface>,
    phase: Phase,
    pending: Option<(Step, ResultRx<String>)>,
    deadline: Instant,
    next: Instant,
    observed: Option<State>,
    error: Option<&'static str>,
}

impl Review {
    fn new(account: Author, target: Author, initial: Control) -> Self {
        let now = Instant::now();
        let mut action = Self {
            account,
            target,
            initial,
            mounted: false,
            web: None,
            phase: Phase::Inspect,
            pending: None,
            deadline: now + Duration::from_secs(16),
            next: now + Duration::from_millis(450),
            observed: None,
            error: None,
        };
        if script(
            &action.account,
            &action.target,
            &action.initial,
            Step::Inspect,
        )
        .is_err()
        {
            action.failure();
        }
        action
    }

    fn bound(&self, app: &App) -> bool {
        app.profile_action_allowed(&self.initial)
            && app.dialog == Dialog::None
            && app.desk == Desk::Feed
            && app.view == View::Results
            && app
                .lookup
                .strip_prefix('@')
                .is_some_and(|s| s.eq_ignore_ascii_case(&self.target.handle))
            && app
                .account
                .handle
                .eq_ignore_ascii_case(&self.account.handle)
            && app.account.id == self.account.id
            && app.x.author_profile.as_ref().is_some_and(|p| {
                p.author.handle == self.target.handle
                    && p.author.name == self.target.name
                    && p.author.id == self.target.id
                    && p.follow.as_ref() == Some(&self.initial)
            })
    }

    fn active(&self) -> bool {
        matches!(self.phase, Phase::Sent | Phase::Confirming)
    }

    fn busy(&self) -> bool {
        self.phase == Phase::Inspect || self.active()
    }

    fn activation(&self, now: Instant, inline_press: bool) -> Option<Step> {
        if self.pending.is_some() || now >= self.deadline {
            return None;
        }
        match (self.phase, self.initial.state, inline_press) {
            (Phase::Ready, State::Available, false) => Some(Step::Activate),
            (Phase::Ready, State::Following, true) => Some(Step::Activate),
            (Phase::Prompt, State::Following, true) if now >= self.next => Some(Step::Confirm),
            _ => None,
        }
    }

    fn failure(&mut self) {
        self.error = Some(if self.active() { UNKNOWN } else { UNAVAILABLE });
        self.phase = Phase::Failed;
        self.pending = None;
        self.web = None;
    }
    fn loaded<'a>(&'a self, source: &'a webkit::Surface) -> Option<&'a webkit::Surface> {
        let web = if self.mounted {
            Some(source)
        } else {
            self.web.as_ref()
        };
        web.filter(|w| {
            !w.loading()
                && w.path().is_some_and(|path| {
                    path.eq_ignore_ascii_case(&format!("/{}", self.target.handle))
                })
        })
    }
    fn read_step(&self) -> Option<Step> {
        if self.pending.is_some() {
            return None;
        }
        match self.phase {
            Phase::Inspect => Some(Step::Inspect),
            Phase::Sent | Phase::Confirming => Some(Step::Check),
            _ => None,
        }
    }
    fn observe(&mut self, step: Step, result: &str, now: Instant) -> Option<State> {
        let mut seen = None;
        match (self.phase, step, result) {
            (Phase::Inspect, Step::Inspect, "ready") => {
                self.phase = Phase::Ready;
                self.deadline = now + Duration::from_secs(60);
            }
            (Phase::Inspect, Step::Inspect, "missing" | "account") if !self.mounted => (),
            (Phase::Sent, Step::Activate, "pressed")
            | (Phase::Confirming, Step::Confirm, "pressed") => (),
            (Phase::Sent, Step::Check, "prompt") if self.initial.state == State::Following => {
                self.phase = Phase::Prompt;
                self.deadline = now + Duration::from_secs(60);
            }
            (Phase::Sent | Phase::Confirming, Step::Check, "matched") => {
                seen = Some(if self.initial.state == State::Following {
                    State::Available
                } else {
                    State::Following
                });
            }
            (Phase::Sent, Step::Check, "requested") if self.initial.state == State::Available => {
                seen = Some(State::Requested);
            }
            (Phase::Sent | Phase::Confirming, Step::Check, "pending" | "missing") => (),
            _ => self.failure(),
        }
        self.next = now + Duration::from_millis(if seen.is_some() { 750 } else { 380 });
        let stable = self.observed == seen;
        self.observed = seen;
        if stable { seen } else { None }
    }

    fn dispatch(
        &mut self,
        ctx: &Context,
        source: &webkit::Surface,
        now: Instant,
        inline_press: bool,
    ) {
        let Some(step) = self.activation(now, inline_press) else {
            return;
        };
        if let Some(web) = self.loaded(source)
            && let Ok(operation) = script(&self.account, &self.target, &self.initial, step)
        {
            // Queue exactly once. Even a lost response never re-arms the
            // press. Check scripts contain no activation code.
            let receiver = manual::observe(web, &operation, ctx);
            self.phase = if step == Step::Confirm {
                Phase::Confirming
            } else {
                Phase::Sent
            };
            self.pending = Some((step, receiver));
            self.deadline = now + Duration::from_secs(12);
            ctx.request_repaint_after(Duration::from_millis(180));
        } else {
            self.failure();
        }
    }

    fn tick(
        &mut self,
        ctx: &Context,
        frame: &eframe::Frame,
        source: &webkit::Surface,
    ) -> Option<State> {
        let now = Instant::now();
        if self.phase == Phase::Failed {
            return None;
        }
        if now >= self.deadline {
            self.failure();
            return None;
        }
        if matches!(self.phase, Phase::Ready | Phase::Prompt) {
            ctx.request_repaint_after(self.deadline - now);
            return None;
        }
        if !self.mounted && self.web.is_none() {
            let surface = source.companion(frame).and_then(|web| {
                web.stage();
                web.load(&actions::Service::Profile.url(Some(&self.target.handle))?)?;
                Ok(web)
            });
            let Ok(web) = surface else {
                self.failure();
                return None;
            };
            self.web = Some(web);
        }
        ctx.request_repaint_after(Duration::from_millis(180));
        if let Some((step, rx)) = self.pending.take() {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.pending = Some((step, rx)),
                Ok(Ok(result)) if self.loaded(source).is_some() => {
                    // A scrolled profile may no longer have a rendered
                    // header. Resolve it once, strictly before any press.
                    if self.mounted
                        && step == Step::Inspect
                        && matches!(result.as_str(), "missing" | "offscreen" | "used")
                    {
                        self.mounted = false;
                        self.next = now + Duration::from_millis(450);
                        return None;
                    }
                    let state = self.observe(step, &result, now);
                    if step == Step::Inspect {
                        self.dispatch(ctx, source, now, false);
                    }
                    return state;
                }
                _ => self.failure(),
            }
        } else if now >= self.next
            && let Some(step) = self.read_step()
            && let Some(web) = self.loaded(source)
        {
            if let Ok(check) = script(&self.account, &self.target, &self.initial, step) {
                self.pending = Some((step, manual::observe(web, &check, ctx)));
            } else {
                self.failure();
            }
        }
        None
    }
}

impl App {
    pub(crate) fn check_profile_follow(&self, profile: &Profile) {
        if self.check_session
            && let Some(control) = &profile.follow
            && script(&self.account, &profile.author, control, Step::Inspect).is_ok()
        {
            self.checkpoint(match control.state {
                State::Available => "Native profile received a verified Follow control",
                State::Following => "Native profile received a verified Following control",
                State::Requested => return,
            });
        }
    }

    // The shared post-paint observer already checked the owner. Posts can
    // arrive before the header. Once present, preserve every known field
    // and never overwrite a newer native action.
    pub(crate) fn fill_profile_follow(&mut self, path: &str, incoming: &Profile) {
        let Some(handle) = self.lookup.strip_prefix('@') else {
            return;
        };
        if self.view != View::Results
            || self.desk != Desk::Feed
            || !self.thread_session()
            || self.x.pane.is_some()
            || self.follow_action.is_some()
            || self.account.handle.eq_ignore_ascii_case(handle)
            || !self
                .profile_tab()
                .accepts(path, handle, &self.account.handle)
            || !incoming.author.handle.eq_ignore_ascii_case(handle)
            || incoming.follow.is_none()
        {
            return;
        }
        if let Some(current) = &mut self.x.author_profile {
            if current.follow.is_some()
                || current.author.handle != incoming.author.handle
                || current.author.name != incoming.author.name
                || current.author.id != incoming.author.id
            {
                return;
            }
            current.follow.clone_from(&incoming.follow);
        } else if self.profile_tab() == profile_tabs::Tab::Posts {
            self.x.author_profile = Some(incoming.clone());
        } else {
            return;
        }
        self.check_profile_follow(incoming);
        self.ctx.request_repaint();
    }

    fn profile_action_allowed(&self, control: &Control) -> bool {
        control.actionable()
            && match control.state {
                State::Available => self.allow_follows(),
                State::Following => self.allow_unfollows(),
                State::Requested => false,
            }
    }

    fn can_act_on_profile(&self, control: &Control) -> bool {
        self.profile_action_allowed(control)
            && self.can_interact()
            && self.thread_session()
            && !self.sharing_in_flight()
            && !self.heart_in_flight()
            && self.manual.editor.is_none()
            && self.dialog == Dialog::None
            && !Popup::is_any_open(&self.ctx)
            && self.ctx.input(|i| {
                i.focused
                    && i.viewport().focused != Some(false)
                    && i.viewport().minimized != Some(true)
                    && !i.viewport().close_requested()
            })
    }

    fn open_follow(&mut self, profile: &Profile) {
        let Some(control) = profile.follow.clone() else {
            return;
        };
        if self.follow_action.is_some() || !self.can_act_on_profile(&control) {
            return;
        }
        let mut review = Review::new(self.account.clone(), profile.author.clone(), control);
        if !review.bound(self) {
            return;
        }
        // Reuse the mounted profile for Follow. Unfollow can require a
        // provider confirmation sheet. Keep that on a disposable surface
        // so Cancel always leaves the current profile immediately usable.
        if review.initial.state == State::Available
            && self.x.surface.as_ref().is_some_and(|web| {
                !web.loading()
                    && web.path().is_some_and(|path| {
                        path.eq_ignore_ascii_case(&format!("/{}", review.target.handle))
                    })
            })
        {
            review.mounted = true;
            review.next = Instant::now();
        }
        self.follow_action = Some(review);
        self.ctx.request_repaint();
    }

    pub(crate) fn follow_in_flight(&self) -> bool {
        self.follow_action.as_ref().is_some_and(Review::busy)
    }

    fn follow_pill(
        &self,
        ui: &Ui,
        profile: &Profile,
        button: Rect,
        label: &str,
        primary: bool,
    ) -> bool {
        // A new profile can replace the previous header between mouse down
        // and mouse up. A positional widget ID could follow the wrong person.
        let action = if label == "Following" {
            "Unfollow"
        } else {
            label
        };
        let id = ui.make_persistent_id((
            "profile-follow",
            &self.account.handle,
            &self.account.id,
            &self.x.profile,
            &profile.author.handle,
            &profile.author.name,
            profile
                .follow
                .as_ref()
                .and_then(|control| control.id.as_deref()),
            action,
        ));
        let response = ui
            .interact(button, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                true,
                format!("{action} @{}", profile.author.handle),
            )
        });
        if primary {
            box_fill(
                ui,
                button,
                17,
                if response.hovered() { PRESSED } else { INK },
            );
        } else {
            if response.hovered() {
                box_fill(ui, button, 17, LIGHT);
            }
            border(ui, button, 17, STROKE);
        }
        if response.has_focus() {
            border(ui, button.expand(3.), 20, INK);
        }
        centered(
            ui,
            button.center(),
            label,
            14.,
            true,
            if primary { WHITE } else { INK },
        );
        response.clicked()
    }

    pub(crate) fn profile_follow_button(
        &mut self,
        ui: &mut Ui,
        profile: &Profile,
        control: &Control,
        button: Rect,
    ) {
        let review = self.follow_action.as_ref().filter(|r| r.bound(self));
        let busy = review.is_some_and(Review::busy);
        if busy {
            border(ui, button, 17, STROKE);
            Spinner::new().paint_at(
                ui,
                Rect::from_center_size(button.center(), Vec2::splat(18.)),
            );
            return;
        }
        if let Some(action) = review {
            if action.phase == Phase::Failed {
                if self.follow_pill(ui, profile, button, "Refresh", false) {
                    self.follow_action = None;
                    self.refresh(false);
                }
            } else if self.follow_pill(ui, profile, button, "Cancel", false) {
                self.follow_action = None;
            }
            return;
        }
        let enabled = self.profile_action_allowed(control);
        let label = match control.state {
            State::Requested => "Requested",
            State::Following if enabled && ui.rect_contains_pointer(button) => "Unfollow",
            State::Following => "Following",
            State::Available if control.protected => "Protected",
            State::Available => "Follow",
        };
        if !enabled
            || self.sharing_in_flight()
            || self.heart_in_flight()
            || self.manual.editor.is_some()
        {
            border(ui, button, 17, STROKE);
            centered(ui, button.center(), label, 14., true, GREY);
        } else if self.follow_pill(
            ui,
            profile,
            button,
            label,
            control.state == State::Available,
        ) {
            self.open_follow(profile);
        }
    }

    /// Reserve the space inside the native scrolling profile. No sheet,
    /// toast or external link is needed for an error or a missing opt-in.
    pub(crate) fn profile_follow_note(
        &mut self,
        ui: &mut Ui,
        profile: &Profile,
        x: f32,
        y: f32,
        width: f32,
    ) -> f32 {
        let Some(control) = profile.follow.as_ref().filter(|c| c.actionable()) else {
            return y;
        };
        let action = self.follow_action.as_ref().filter(|r| r.bound(self));
        let (message, button) = if !self.profile_action_allowed(control) {
            let option = match control.state {
                State::Available => "Follow",
                State::Following => "Unfollow",
                State::Requested => return y,
            };
            (
                format!("Turn on “{option}” in Settings → Access to X."),
                None,
            )
        } else if let Some(action) = action {
            match action.phase {
                Phase::Ready if action.initial.state == State::Following => (
                    format!("Stop following @{}?", profile.author.handle),
                    Some("Unfollow"),
                ),
                Phase::Prompt => (
                    format!("Confirm unfollowing @{} on X?", profile.author.handle),
                    Some("Confirm"),
                ),
                Phase::Failed => (action.error.unwrap_or(UNKNOWN).to_owned(), None),
                _ => return y,
            }
        } else {
            return y;
        };
        let room = width - if button.is_some() { 120. } else { 0. };
        let text = ui
            .painter()
            .layout(message, font(14., false), tone(ui, GREY), room.max(1.));
        let height = text.size().y.max(if button.is_some() { 34. } else { 0. });
        let pos = pos2(x, y + (height - text.size().y) * 0.5);
        ui.painter().galley(pos, text, tone(ui, GREY));
        if let Some(label) = button
            && self.follow_pill(
                ui,
                profile,
                rect(x + width - 108., y + (height - 34.) / 2., 108., 34.),
                label,
                true,
            )
            && self.can_act_on_profile(control)
            && let Some(source) = &self.x.surface
            && let Some(review) = &mut self.follow_action
        {
            review.dispatch(&self.ctx, source, Instant::now(), true);
            self.ctx.request_repaint();
        }
        y + height + 12.
    }

    pub(crate) fn poll_follow(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let Some(mut action) = self.follow_action.take() else {
            return;
        };
        if !action.bound(self) || !self.can_interact() || !self.thread_session() {
            return;
        }
        // A queued press cannot survive a change of focus, account, route,
        // permission, or another action. Once sent, only read-back remains.
        if action.phase == Phase::Inspect && !self.can_act_on_profile(&action.initial) {
            return;
        }
        if let Some(source) = &self.x.surface
            && let Some(state) = action.tick(ctx, frame, source)
        {
            if let Some(current) = self
                .x
                .author_profile
                .as_mut()
                .and_then(|p| p.follow.as_mut())
            {
                current.state = state;
            }
            if matches!(state, State::Following | State::Requested) {
                self.remove_suggestion(&action.target.handle);
            }
            self.checkpoint("X reported the selected profile relationship");
            self.ctx.request_repaint();
            return;
        }
        self.follow_action = Some(action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review(state: State) -> Review {
        let mut owner = reader::public_profile("reader");
        owner.id = "42".into();
        let mut author = reader::public_profile("writer");
        author.id.clear();
        Review::new(
            owner,
            author,
            Control {
                state,
                protected: false,
                id: Some("17".into()),
            },
        )
    }

    fn profile_window() -> (App, Profile) {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        let action = review(State::Available);
        app.account = action.account;
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.view = View::Results;
        app.lookup = "@writer".into();
        let profile = Profile {
            author: action.target,
            bio: None,
            joined: None,
            location: None,
            website: None,
            post_count: None,
            follows_you: false,
            following: None,
            followers: None,
            banner: None,
            follow: Some(action.initial),
        };
        app.x.author_profile = Some(profile.clone());
        (app, profile)
    }

    #[test]
    fn late_author_header_requires_the_same_session_route_and_idle_view() {
        let (mut app, mut incoming) = profile_window();
        app.x.author_profile = None;
        incoming.bio = Some("Arrived after posts".into());
        app.fill_profile_follow("/other", &incoming);
        app.fill_profile_follow("/writer/with_replies", &incoming);
        let mut other = incoming.clone();
        other.author.handle = "other".into();
        app.fill_profile_follow("/writer", &other);
        app.x.profile = Some("another-session".into());
        app.fill_profile_follow("/writer", &incoming);
        app.x.profile = None;
        app.x.pane = Some(Pane::CheckAccount);
        app.fill_profile_follow("/writer", &incoming);
        app.x.pane = None;
        app.follow_action = Some(review(State::Available));
        app.fill_profile_follow("/writer", &incoming);
        app.follow_action = None;
        assert!(app.x.author_profile.is_none());

        app.fill_profile_follow("/Writer", &incoming);
        let current = app.x.author_profile.as_ref().unwrap();
        assert_eq!(current.bio, incoming.bio);
        assert_eq!(current.follow, incoming.follow);
        assert!(!app.allow_follows());
        assert!(app.follow_action.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn late_control_only_fills_the_same_missing_header_and_preserves_the_new_state() {
        let (mut app, mut incoming) = profile_window();
        app.x.author_profile.as_mut().unwrap().follow = None;
        app.fill_profile_follow("/other", &incoming);
        app.fill_profile_follow("/writer/with_replies", &incoming);
        let original = std::mem::replace(&mut incoming.author.name, "Changed".to_owned());
        app.fill_profile_follow("/writer", &incoming);
        assert!(app.x.author_profile.as_ref().unwrap().follow.is_none());
        incoming.author.name = original;
        app.fill_profile_follow("/writer", &incoming);
        assert_eq!(
            app.x.author_profile.as_ref().unwrap().follow,
            incoming.follow
        );
        incoming.follow.as_mut().unwrap().state = State::Following;
        app.fill_profile_follow("/writer", &incoming);
        assert_eq!(
            app.x
                .author_profile
                .as_ref()
                .unwrap()
                .follow
                .as_ref()
                .unwrap()
                .state,
            State::Available
        );
        assert!(app.follow_action.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn a_press_cannot_land_on_a_replacement_profile() {
        let (app, mut profile) = profile_window();
        let button = rect(90., 26., 112., 34.);
        let draw = |profile: &Profile, pressed: Option<bool>| {
            let pos = button.center();
            let mut events = vec![Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
            let mut click = false;
            let _ = app.ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., 350., 210.)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        click = app.follow_pill(ui, profile, button, "Follow", true);
                    });
                },
            );
            click
        };
        assert!(!draw(&profile, None));
        assert!(!draw(&profile, Some(true)));
        profile.follow.as_mut().unwrap().id = Some("91".into());
        assert!(!draw(&profile, Some(false)));
        assert!(!draw(&profile, Some(true)));
        assert!(draw(&profile, Some(false)));
    }

    #[test]
    fn permissions_and_unconfirmed_results_stay_inside_the_profile() {
        let (mut app, mut profile) = profile_window();
        let ctx = app.ctx.clone();
        let render = |app: &mut App, profile: &Profile| {
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., 330., 210.)),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        app.profile_follow_button(
                            ui,
                            profile,
                            profile.follow.as_ref().unwrap(),
                            rect(190., 10., 112., 34.),
                        );
                        let bottom = app.profile_follow_note(ui, profile, 20., 60., 290.);
                        assert!(bottom <= 210.);
                    });
                },
            );
            assert!(
                app.dialog == Dialog::None
                    && app.toast.is_none()
                    && app.browser_requests.is_empty()
            );
            output
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert!(render(&mut app, &profile).contains("Turn on “Follow”"));
        app.login.extras.follows = true;
        assert_eq!(render(&mut app, &profile), "Follow");
        let mut action = review(State::Available);
        action.phase = Phase::Sent;
        action.failure();
        app.follow_action = Some(action);
        let result = render(&mut app, &profile);
        assert!(result.contains(UNKNOWN) && result.contains("Refresh"));
        app.follow_action = None;
        profile.follow.as_mut().unwrap().state = State::Following;
        app.x.author_profile = Some(profile.clone());
        assert!(render(&mut app, &profile).contains("Turn on “Unfollow”"));
        app.login.extras.follows = false;
        app.login.extras.unfollows = true;
        assert_eq!(render(&mut app, &profile), "Following");
        let mut action = review(State::Following);
        action.phase = Phase::Prompt;
        app.follow_action = Some(action);
        assert!(render(&mut app, &profile).contains("Confirm unfollowing"));
        app.login.extras.unfollows = false;
        let result = render(&mut app, &profile);
        assert!(result.contains("Turn on “Unfollow”") && !result.contains("Confirm"));
    }

    #[test]
    fn follow_and_unfollow_require_separate_grants_until_dispatch() {
        let (mut app, mut profile) = profile_window();
        for follows in [false, true] {
            for unfollows in [false, true] {
                app.login.extras.follows = follows;
                app.login.extras.unfollows = unfollows;
                for (state, expected) in [
                    (State::Available, follows),
                    (State::Following, unfollows),
                    (State::Requested, false),
                ] {
                    let action = review(state);
                    profile.follow = Some(action.initial.clone());
                    app.x.author_profile = Some(profile.clone());
                    assert_eq!(app.profile_action_allowed(&action.initial), expected);
                    assert_eq!(action.bound(&app), expected);
                    let mut protected = action.initial.clone();
                    protected.protected = true;
                    assert!(!app.profile_action_allowed(&protected));
                }
            }
        }
        app.login.clear_unbound_permission();
        assert!(!app.profile_action_allowed(&review(State::Available).initial));
        assert!(!app.profile_action_allowed(&review(State::Following).initial));
        assert!(app.follow_action.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn a_verified_follow_can_dispatch_once_without_a_second_press() {
        let now = Instant::now();
        let mut action = review(State::Available);
        assert!(action.busy());
        assert_eq!(action.activation(now, false), None);
        action.observe(Step::Inspect, "ready", now);
        assert_eq!(action.activation(now, true), None);
        assert_eq!(action.activation(now, false), Some(Step::Activate));
        action.phase = Phase::Sent;
        action.observe(Step::Activate, "pressed", now);
        assert_eq!(action.activation(now, false), None);
        assert_eq!(action.observe(Step::Check, "matched", now), None);
        assert_eq!(
            action.observe(Step::Check, "matched", now),
            Some(State::Following)
        );
        assert_eq!(action.activation(now, false), None);
        assert_eq!(action.read_step(), Some(Step::Check));
    }

    #[test]
    fn stale_controls_and_expired_intents_never_dispatch() {
        let now = Instant::now();
        for result in ["protected", "mismatch", "unavailable", "unexpected"] {
            let mut action = review(State::Available);
            action.observe(Step::Inspect, result, now);
            assert_eq!(action.activation(now, false), None);
            assert_eq!(action.read_step(), None);
            assert_eq!(action.phase, Phase::Failed);
        }
        for initial in [State::Available, State::Following] {
            let mut action = review(initial);
            action.observe(Step::Inspect, "ready", now);
            assert_eq!(action.activation(action.deadline, true), None);
            assert_eq!(action.activation(action.deadline, false), None);
        }
        assert_eq!(review(State::Requested).phase, Phase::Failed);
    }

    #[test]
    fn polling_cannot_initiate_confirm_or_replay_an_unfollow() {
        let mut review = review(State::Following);
        let now = Instant::now();
        assert_eq!(review.read_step(), Some(Step::Inspect));
        assert_eq!(review.observe(Step::Inspect, "ready", now), None);
        assert_eq!(review.read_step(), None);
        assert_eq!(review.activation(now, false), None);
        assert_eq!(review.activation(now, true), Some(Step::Activate));
        review.phase = Phase::Sent;
        review.observe(Step::Activate, "pressed", now);
        assert_eq!(review.read_step(), Some(Step::Check));
        review.observe(Step::Check, "prompt", now);
        assert_eq!(review.phase, Phase::Prompt);
        assert_eq!(review.read_step(), None);
        assert_eq!(review.activation(review.next, false), None);
        assert_eq!(review.activation(now, true), None);
        assert_eq!(review.activation(review.next, true), Some(Step::Confirm));
        assert!(!review.active());
        review.phase = Phase::Confirming;
        review.observe(Step::Confirm, "pressed", now);
        assert_eq!(review.observe(Step::Check, "matched", now), None);
        assert_eq!(review.observe(Step::Check, "pending", now), None);
        assert_eq!(review.observe(Step::Check, "matched", now), None);
        assert_eq!(
            review.observe(Step::Check, "matched", now),
            Some(State::Available)
        );
    }

    #[test]
    fn pending_is_not_following_and_an_account_change_stops_all_checks() {
        let mut review = review(State::Available);
        let now = Instant::now();
        review.phase = Phase::Sent;
        assert_eq!(review.observe(Step::Check, "requested", now), None);
        assert_eq!(
            review.observe(Step::Check, "requested", now),
            Some(State::Requested)
        );
        assert_eq!(review.observe(Step::Check, "account", now), None);
        assert_eq!(review.phase, Phase::Failed);
        assert_eq!(review.error, Some(UNKNOWN));
        assert_eq!(review.read_step(), None);
    }

    #[test]
    fn review_is_bound_to_the_current_account_profile_and_state() {
        let (mut app, _) = profile_window();
        let review = review(State::Available);
        assert!(!app.allow_follows());
        app.login.extras.follows = true;
        assert!(app.allow_follows());
        assert!(app.dialog == Dialog::None);
        assert!(review.bound(&app));
        app.dialog = Dialog::Editor;
        assert!(!review.bound(&app));
        app.dialog = Dialog::None;
        app.lookup = "@other".into();
        assert!(!review.bound(&app));
        app.lookup = "@writer".into();
        app.account.id.clear();
        assert!(!review.bound(&app));
        app.account = review.account.clone();
        app.x.author_profile.as_mut().unwrap().author.name = "Replaced".into();
        assert!(!review.bound(&app));
        app.x.author_profile.as_mut().unwrap().author = review.target.clone();
        app.x
            .author_profile
            .as_mut()
            .unwrap()
            .follow
            .as_mut()
            .unwrap()
            .state = State::Following;
        assert!(!review.bound(&app));
        assert!(app.follow_action.is_none() && app.browser_requests.is_empty());
    }
}
