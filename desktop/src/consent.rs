//! Native account access. No WebKit surface is created while choosing access.
//! Choices are provisional until the user explicitly continues.
use super::*;
use crate::{
    dialogs::{note, row, subtitle},
    session::{Extras, Scripting},
    welcome::{Welcome, description, drag_titlebar, link},
};

const RISK: &str = "Zitter uses scripts to read and control the X website. X prohibits website scripting and may permanently suspend your account.";
const READ: &str = "Allow website scripting";
const EFFECT: &str = "Likes, follows, reposts, quotes and replies take effect on click. Photos require Post or Reply.";
const CHAT_READ: &str = "Read full chat conversations";
const ASK_GROK: &str = if crate::grok::AVAILABLE {
    "Allow asking Grok"
} else {
    "Grok"
};
const CHAT_SEND: &str = "Allow sending chat messages";
const OPTIONAL: [(&str, I, &str); 4] = [
    (
        "Use X bookmarks",
        I::Bookmark,
        "Read and change bookmarks on X. Your local saves stay separate.",
    ),
    (
        CHAT_READ,
        I::MessagesSquare,
        "Open selected conversations. X may mark them as read.",
    ),
    (
        CHAT_SEND,
        I::Send,
        "Choose Send for each message. Requires full chat access.",
    ),
    (
        ASK_GROK,
        I::Sparkles,
        if crate::grok::AVAILABLE {
            "Prepare questions and context to share with Grok."
        } else {
            crate::grok::LOCKED
        },
    ),
];
const OPTION_STEP: f32 = 54.;
const OPTIONS_HEIGHT: f32 = OPTION_STEP * OPTIONAL.len() as f32;

fn options(ui: &mut Ui, area: Rect, extras: &mut Extras) {
    let can_send = extras.chats;
    let flags = [
        (&mut extras.bookmarks, true),
        (&mut extras.chats, true),
        (&mut extras.chat_send, can_send),
        (&mut extras.grok, crate::grok::AVAILABLE),
    ];
    for (idx, ((label, icon, detail), (flag, enabled))) in
        OPTIONAL.into_iter().zip(flags).enumerate()
    {
        let y = area.top() + idx as f32 * OPTION_STEP;
        let r = rect(area.left(), y, area.width(), 34.);
        let mut control = ui.new_child(UiBuilder::new().max_rect(r).id_salt(label));
        if !enabled {
            control.disable();
        }
        let locked = !enabled && label == ASK_GROK;
        if locked {
            glyph(
                ui,
                pos2(r.left() + 10., r.center().y),
                I::LockKeyhole,
                17.,
                DIM,
            );
            text(ui, r.left() + 28., r.center().y, label, 15., true, DIM);
        } else {
            toggle(&mut control, r, label, icon, flag);
        }
        let detail = if locked || enabled {
            detail
        } else {
            "Turn on “Read full chat conversations” first."
        };
        description(
            ui,
            pos2(r.left() + 28., y + 35.),
            r.width() - 28.,
            detail,
            13.,
        );
    }
    extras.chat_send &= extras.chats;
}

const ACTION_STEP: f32 = 37.;
const ACTION_HEIGHT: f32 = ACTION_STEP * 4.;

// Identical controls at sign-in and in Settings. A toggle only edits the
// supplied choices. No account operation is initiated by this screen.
fn account_actions(ui: &mut Ui, area: Rect, read: bool, extras: &mut Extras) {
    let gap = 28.;
    let width = (area.width() - gap) / 2.;
    let mut action = |i: usize, label: &str, icon, flag: &mut bool, enabled: bool| {
        let r = rect(
            area.left() + (i % 2) as f32 * (width + gap),
            area.top() + (i / 2) as f32 * ACTION_STEP,
            width,
            ACTION_STEP,
        );
        let mut control = ui.new_child(UiBuilder::new().max_rect(r).id_salt(("access", label)));
        if !read || !enabled {
            control.disable();
        }
        toggle(&mut control, r, label, icon, flag);
    };
    action(0, "Follow", I::UserPlus, &mut extras.follows, true);
    action(1, "Unfollow", I::UserMinus, &mut extras.unfollows, true);
    action(2, "Like & unlike", I::Heart, &mut extras.likes, true);
    action(3, "Repost & undo", I::Repeat2, &mut extras.reposts, true);
    action(4, "Post", I::Feather, &mut extras.posts, true);
    action(5, "Reply", I::MessageCircle, &mut extras.replies, true);
    action(6, "Quote", I::Quote, &mut extras.quotes, true);
    let can_attach = extras.posts || extras.replies;
    extras.photos &= can_attach;
    action(7, "Photos", I::Image, &mut extras.photos, can_attach);
}

impl App {
    pub(crate) fn allow_follows(&self) -> bool {
        self.signed_in() && self.login.scripting_allowed() && self.login.extras.follows
    }
    pub(crate) fn allow_unfollows(&self) -> bool {
        self.signed_in() && self.login.scripting_allowed() && self.login.extras.unfollows
    }
    pub(crate) fn allow_likes(&self) -> bool {
        self.signed_in() && self.login.scripting_allowed() && self.login.extras.likes
    }
    pub(crate) fn allow_quotes(&self) -> bool {
        self.signed_in() && self.login.scripting_allowed() && self.login.extras.quotes
    }
    pub(crate) fn allow_replies(&self) -> bool {
        self.signed_in() && self.login.scripting_allowed() && self.login.extras.replies
    }
    pub(crate) fn allow_reposts(&self) -> bool {
        self.signed_in() && self.login.scripting_allowed() && self.login.extras.reposts
    }
    pub(crate) fn allow_grok(&self) -> bool {
        crate::grok::AVAILABLE
            && self.signed_in()
            && self.login.scripting_allowed()
            && self.login.extras.grok
    }
    pub(crate) fn allow_chats(&self) -> bool {
        self.signed_in() && self.login.scripting_allowed() && self.login.extras.chats
    }
    pub(crate) fn allow_chat_send(&self) -> bool {
        self.allow_chats() && self.login.extras.chat_send
    }
    pub(crate) fn allow_x_bookmarks(&self) -> bool {
        self.signed_in() && self.login.scripting_allowed() && self.login.extras.bookmarks
    }
    pub(crate) fn allow_photos(&self) -> bool {
        (self.allow_posts() || self.allow_replies()) && self.login.extras.photos
    }
    pub(crate) fn allow_posts(&self) -> bool {
        self.signed_in() && self.login.scripting_allowed() && self.login.extras.posts
    }
    pub(crate) fn allow_draft(&self, draft: &Draft) -> bool {
        match (draft.reply, draft.quote) {
            (false, false) => self.allow_posts(),
            (true, false) => self.allow_replies(),
            (false, true) => self.allow_quotes(),
            (true, true) => false,
        }
    }

    pub(super) fn request_script_consent(&mut self, reset: bool) {
        if self.login.erasing() || self.login.clearing() {
            self.error = Some("Finish removing the previous login first.".into());
            return;
        }
        let destination = self.launch;
        self.close_dialog();
        self.launch = destination;
        self.job = None;
        self.toast = None;
        self.error = None;
        self.welcome = Some(Welcome::Consent {
            read: false,
            extras: Default::default(),
            more: false,
            reset,
        });
        self.ctx.memory_mut(|m| m.stop_text_input());
        self.ctx.request_repaint();
    }

    fn leave_consent(&mut self) {
        self.login.clear_unbound_permission();
        self.launch = Launch::Home;
        self.check_session = false;
        self.preview_pending = false;
        self.error = None;
        self.welcome = Some(Welcome::SignIn);
        self.ctx.request_repaint();
    }

    // Stop all observers and detach the account's surfaces. Unlike forgetting
    // the login, keep its data store and locally saved library for later.
    fn pause_scripting(&mut self) {
        self.alerts.reset();
        self.x = AccountView::default();
        self.manual = Default::default();
        self.close_dialog();
        if !self.demo() {
            self.switch(None, demo_user(), Vec::new());
        }
        self.leave_consent();
        if let Err(e) = self.login.set_scripting(Scripting::Off) {
            self.error = Some(format!("Paused for this run only. {e}"));
        }
    }

    pub(crate) fn script_settings(&mut self, ui: &mut Ui) {
        subtitle(ui, "Access to X");
        note(ui, RISK);
        let mut read = self.login.scripting_allowed();
        let r = row(ui, 34.);
        if toggle(ui, r, READ, I::Eye, &mut read) && !read {
            self.pause_scripting();
            return;
        }
        note(
            ui,
            if self.login.remembered() {
                "Turning this off stops account activity and keeps your saved login."
            } else {
                "Turning this off ends your private session."
            },
        );
        let previous = self.login.extras;
        let mut extras = previous;
        subtitle(ui, "Account actions");
        let grid = row(ui, ACTION_HEIGHT);
        account_actions(ui, grid, read, &mut extras);
        note(ui, EFFECT);
        note(
            ui,
            "Reply sends text and attached photos in one click. Original posts have a review step.",
        );
        ui.add_space(6.);
        subtitle(ui, "Optional features");
        let r = row(ui, OPTIONS_HEIGHT);
        if ui
            .ctx()
            .data_mut(|d| d.remove_temp::<bool>(Id::new("show-chat-access")))
            == Some(true)
        {
            // Keep both messaging switches together even in a short window.
            let chat = rect(r.left(), r.top() + OPTION_STEP, r.width(), 2. * OPTION_STEP);
            ui.scroll_to_rect(chat, Some(Align::Center));
        }
        options(ui, r, &mut extras);
        if extras != previous {
            if previous.likes && !extras.likes {
                self.manual.cancel_likes();
            }
            if (previous.posts && !extras.posts)
                || (previous.replies && !extras.replies)
                || (previous.quotes && !extras.quotes)
                || (previous.photos && !extras.photos)
            {
                self.manual.editor = None;
                self.clear_photos();
            }
            if (previous.follows && !extras.follows) || (previous.unfollows && !extras.unfollows) {
                self.follow_action = None;
            }
            if (previous.reposts && !extras.reposts) || (previous.bookmarks && !extras.bookmarks) {
                self.share_action = None;
            }
            if (self.allow_chats() && !extras.chats)
                || (self.allow_chat_send() && !extras.chat_send)
            {
                self.chat = Default::default();
            }
            if !extras.grok {
                self.grok.disconnect();
            }
            if !extras.bookmarks {
                self.x_bookmarks = Default::default();
            }
            if let Err(e) = self.login.set_permissions(Scripting::Read, extras) {
                self.error = Some(e);
            }
        }
    }

    pub(crate) fn consent_frame(&mut self, ctx: &Context) -> bool {
        if !self.login.scripting_allowed()
            && (self.signed_in() || self.x.pane.is_some() || self.x.surface.is_some())
        {
            self.pause_scripting();
        }
        if !self.signed_in() && self.x.pane.is_none() {
            self.login.clear_unbound_permission();
        }
        let Some(Welcome::Consent {
            mut read,
            mut extras,
            mut more,
            reset,
        }) = self.welcome
        else {
            return false;
        };
        self.sync_theme(ctx);
        let mut cancel = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut help = None;
        let mut proceed = false;
        CentralPanel::default()
            .frame(Frame::NONE.fill(ctx.style().visuals.panel_fill))
            .show(ctx, |ui| {
                let area = ui.max_rect();
                drag_titlebar(ui, rect(80., 0., area.width() - 145., 40.));
                if icon_button(ui, pos2(area.right() - 32., 30.), if self.store.data.dark { I::Sun } else { I::Moon }, "Switch appearance") {
                    self.store.data.dark = !self.store.data.dark;
                    self.store.save();
                    ctx.request_repaint();
                }
                let width = 506_f32.min(area.width() - 48.);
                let x = area.center().x - width / 2.;
                let y = (area.center().y - if more { 190. } else { 264. }).max(38.);
                let strip = |dy, h| rect(x, y + dy, width, h);
                brand(ui, pos2(x + 20., y + 20.), 40.);
                if more {
                    text(ui, x + 56., y + 20., "Optional features", 30., true, INK);
                    description(ui, pos2(x, y + 50.), width, "These features also use website scripting.", 15.);
                    let list = strip(74., OPTIONS_HEIGHT);
                    options(ui, list, &mut extras);
                    let done = list.bottom() - y + 8.;
                    if pill(ui, strip(done, 44.), "Done", true) {
                        more = false;
                    }
                    if link(ui, strip(done + 48., 36.), "Reset optional features") {
                        extras.bookmarks = false;
                        extras.chats = false;
                        extras.chat_send = false;
                        extras.grok = false;
                    }
                    return;
                }
                let saved = self.login.profile().is_some();
                let title = if reset { "Set up your password" } else if saved { "Review access to X" } else { "Sign in to Zitter" };
                text(ui, x + 56., y + 20., title, 30., true, INK);
                description(ui, pos2(x, y + 51.), width, RISK, 14.);
                toggle(ui, strip(89., 34.), READ, I::Eye, &mut read);
                description(ui, pos2(x + 28., y + 123.), width - 28.,
                    "Read posts, profiles, notifications and chat previews, including background checks for updates.", 13.);
                if !read {
                    extras = Default::default();
                }
                line(ui, x, y + 166., width);
                text(ui, x, y + 187., "Account actions", 16., true, INK);
                let more_area = rect(x + width - 148., y + 169., 148., 36.);
                if read {
                    more = link(ui, more_area, "Optional features");
                } else {
                    centered(ui, more_area.center(), "Optional features", 14., false, DIM);
                }
                account_actions(ui, strip(205., ACTION_HEIGHT), read, &mut extras);
                description(ui, pos2(x, y + 359.), width,
                    if extras.posts || extras.replies || extras.quotes || extras.likes || extras.follows || extras.reposts { EFFECT } else {
                        "Leave actions off for read-only access. Photos require Post or Reply. You can change these choices in Settings → Access to X."
                    }, 13.);
                if let Some(error) = self.error.as_ref().or(self.login.fault.as_ref()) {
                    description(ui, pos2(x, y + 400.), width, error, 13.);
                } else if self.login.can_save() && !saved {
                    toggle(ui, strip(399., 36.), "Stay signed in on this Mac", I::LockKeyhole, &mut self.login.remember);
                } else {
                    text(ui, x, y + 418., if self.login.remember {"Choices saved with this login"} else {"This session only"}, 14., false, GREY);
                }
                let next = strip(444., 46.);
                let continue_label = if reset { "Continue" } else if saved { "Resume X session" } else { "Continue with X" };
                if read {
                    proceed = pill(ui, next, continue_label, true);
                } else {
                    box_fill(ui, next, 24, LIGHT);
                    centered(ui, next.center(), continue_label, 15., true, GREY);
                }
                let half = width / 2.;
                cancel |= link(ui, rect(x, y + 494., half, 36.), "Not now");
                if link(ui, rect(x + half, y + 494., half, 36.), if saved { "Forget saved login" } else { "I usually sign in with Google" }) {
                    help = Some(if saved { Welcome::Forget } else { Welcome::GoogleHelp });
                }
            });
        self.welcome = Some(Welcome::Consent {
            read,
            extras,
            more,
            reset,
        });
        if cancel || help.is_some() {
            self.leave_consent();
            if !cancel {
                self.welcome = help;
            }
        } else if read && proceed {
            match self.login.set_permissions(Scripting::Read, extras) {
                Err(e) => self.error = Some(e),
                Ok(()) => {
                    self.welcome = Some(Welcome::SignIn);
                    self.error = None;
                    self.start_auth(reset);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Exercise the native controls at the minimum window size. Never call
    // account_frame, construct WebKit, or read the user's saved login.
    fn click(app: &mut App, label: &str, settings: bool) {
        let ctx = app.ctx.clone();
        let mut frame = |events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., 700., 600.)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    if settings {
                        CentralPanel::default().show(ctx, |ui| app.script_settings(ui));
                    } else {
                        assert!(app.consent_frame(ctx));
                    }
                },
            )
        };
        let pos = frame(Vec::new())
            .shapes
            .into_iter()
            .find_map(|s| match s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("No control named {label}"));
        assert!(rect(0., 0., 700., 600.).contains(pos));
        frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
    }

    #[test]
    fn decline_google_help_and_password_reset_do_not_open_an_account_or_grant_access() {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.start_auth(true);
        click(&mut app, "Post", false);
        click(&mut app, "Continue", false);
        assert_eq!(
            app.welcome,
            Some(Welcome::Consent {
                read: false,
                extras: Default::default(),
                more: false,
                reset: true
            })
        );
        assert!(app.x.pane.is_none() && !app.login.scripting_allowed());
        click(&mut app, READ, false);
        click(&mut app, "Post", false);
        assert!(!app.login.scripting_allowed());
        click(&mut app, "Not now", false);
        assert_eq!(app.welcome, Some(Welcome::SignIn));
        app.begin_sign_in();
        assert_eq!(
            app.welcome,
            Some(Welcome::Consent {
                read: false,
                extras: Default::default(),
                more: false,
                reset: false
            })
        );
        click(&mut app, "I usually sign in with Google", false);
        assert_eq!(app.welcome, Some(Welcome::GoogleHelp));
        assert!(!app.login.scripting_allowed());
        assert!(app.x.pane.is_none() && app.x.surface.is_none());
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn private_login_only_grants_confirmed_choices_and_clears_on_cancel() {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        for actions in [false, true] {
            app.begin_sign_in();
            click(&mut app, READ, false);
            click(&mut app, "Post", false);
            if !actions {
                click(&mut app, READ, false);
                click(&mut app, READ, false);
            }
            assert!(app.x.pane.is_none() && !app.login.scripting_allowed());
            click(&mut app, "Continue with X", false);
            assert!(app.login.scripting_allowed() && !app.allow_posts());
            assert_eq!(app.login.extras.posts, actions);
            assert_eq!(app.x.pane, Some(Pane::SignIn));
            assert!(app.x.surface.is_none());
            app.end_pane();
            assert!(!app.consent_frame(&ctx));
            assert!(!app.login.scripting_allowed());
        }
    }

    #[test]
    fn first_screen_and_settings_grant_only_the_selected_action() {
        for (label, expected) in [
            (
                "Follow",
                Extras {
                    follows: true,
                    ..Default::default()
                },
            ),
            (
                "Unfollow",
                Extras {
                    unfollows: true,
                    ..Default::default()
                },
            ),
            (
                "Like & unlike",
                Extras {
                    likes: true,
                    ..Default::default()
                },
            ),
            (
                "Repost & undo",
                Extras {
                    reposts: true,
                    ..Default::default()
                },
            ),
            (
                "Post",
                Extras {
                    posts: true,
                    ..Default::default()
                },
            ),
            (
                "Reply",
                Extras {
                    replies: true,
                    ..Default::default()
                },
            ),
            (
                "Quote",
                Extras {
                    quotes: true,
                    ..Default::default()
                },
            ),
        ] {
            let ctx = Context::default();
            let mut app =
                App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
            app.begin_sign_in();
            click(&mut app, label, false);
            click(&mut app, READ, false);
            assert!(
                matches!(app.welcome, Some(Welcome::Consent { extras, .. }) if extras == Extras::default())
            );
            click(&mut app, label, false);
            assert!(!app.login.scripting_allowed() && app.login.extras == Extras::default());
            assert!(app.x.pane.is_none() && app.x.surface.is_none());
            click(&mut app, "Continue with X", false);
            assert_eq!(app.login.extras, expected, "{label}");
            assert!(
                !app.allow_likes() && !app.allow_quotes() && !app.allow_draft(&app.new_draft())
            );
            app.end_pane();
            app.session = Session::SignedIn;
            assert_eq!(app.allow_likes(), expected.likes);
            assert_eq!(app.allow_follows(), expected.follows);
            assert_eq!(app.allow_unfollows(), expected.unfollows);
            assert_eq!(app.allow_reposts(), expected.reposts);
            let mut draft = app.new_draft();
            assert_eq!(app.allow_draft(&draft), expected.posts);
            draft.reply = true;
            assert_eq!(app.allow_draft(&draft), expected.replies);
            draft.quote = true;
            assert!(!app.allow_draft(&draft));
            draft.reply = false;
            assert_eq!(app.allow_draft(&draft), expected.quotes);
            click(&mut app, label, true);
            assert_eq!(app.login.extras, Extras::default(), "{label}");
            click(&mut app, label, true);
            assert_eq!(app.login.extras, expected, "{label}");
            assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
        }
    }

    #[test]
    fn clearing_read_resets_every_action_including_the_optional_page() {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.begin_sign_in();
        for label in [
            READ,
            "Follow",
            "Unfollow",
            "Like & unlike",
            "Repost & undo",
            "Post",
            "Reply",
            "Quote",
            "Photos",
            "Optional features",
            "Use X bookmarks",
            CHAT_READ,
            CHAT_SEND,
            "Done",
        ] {
            click(&mut app, label, false);
        }
        assert!(
            matches!(app.welcome, Some(Welcome::Consent { extras, .. }) if extras.photos && extras.quotes && extras.chat_send && !extras.grok)
        );
        click(&mut app, READ, false);
        click(&mut app, READ, false);
        click(&mut app, "Continue with X", false);
        assert!(app.login.scripting_allowed());
        assert_eq!(app.login.extras, Extras::default());
    }

    #[test]
    fn reposts_are_a_separate_choice_at_sign_in_and_in_settings() {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.begin_sign_in();
        click(&mut app, READ, false);
        click(&mut app, "Repost & undo", false);
        assert!(!app.login.extras.reposts);
        click(&mut app, "Continue with X", false);
        assert!(app.login.extras.reposts);
        assert!(!app.allow_reposts());
        app.end_pane();
        app.session = Session::SignedIn;
        assert!(app.allow_reposts() && !app.allow_posts());
        assert!(!app.allow_grok() && !app.allow_chats() && !app.allow_x_bookmarks());
        click(&mut app, "Repost & undo", true);
        assert!(!app.allow_reposts());
        click(&mut app, "Post", true);
        assert!(app.allow_posts() && !app.allow_reposts());
        assert!(app.browser_requests.is_empty() && app.x.surface.is_none());
    }

    #[test]
    fn chat_sending_requires_read_access_and_its_own_choice_at_sign_in() {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.begin_sign_in();
        click(&mut app, READ, false);
        click(&mut app, "Optional features", false);
        click(&mut app, CHAT_SEND, false);
        let pending = |app: &App| match app.welcome {
            Some(Welcome::Consent { extras, .. }) => extras,
            _ => panic!("Expected the optional features page"),
        };
        assert!(!pending(&app).chat_send);
        click(&mut app, CHAT_READ, false);
        assert!(pending(&app).chats && !pending(&app).chat_send);
        click(&mut app, CHAT_SEND, false);
        assert!(pending(&app).chat_send);
        click(&mut app, CHAT_READ, false);
        assert!(!pending(&app).chats && !pending(&app).chat_send);
        click(&mut app, CHAT_READ, false);
        assert!(!pending(&app).chat_send);
        click(&mut app, CHAT_SEND, false);
        click(&mut app, "Done", false);
        assert_eq!(app.login.extras, Extras::default());
        click(&mut app, "Continue with X", false);
        assert!(app.login.extras.chat_send && !app.allow_chat_send());
        app.end_pane();
        app.session = Session::SignedIn;
        assert!(app.allow_chats() && app.allow_chat_send() && !app.allow_posts());
        assert!(app.browser_requests.is_empty() && app.x.surface.is_none());
    }

    #[test]
    fn either_chat_revocation_discards_the_open_inbox_even_with_posts_enabled() {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.session = Session::SignedIn;
        app.login.grant_for_test(true);
        click(&mut app, CHAT_SEND, true);
        assert!(!app.allow_chat_send() && app.allow_posts());
        click(&mut app, CHAT_READ, true);
        // Render the native page without ever polling the session or creating WebKit.
        let shows = |app: &mut App, expected: &str| {
            ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., 700., 600.)),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| app.chat_page(ui, ui.max_rect()));
                },
            )
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == expected))
        };
        for revoke in [CHAT_SEND, CHAT_READ] {
            assert!(!app.allow_chat_send());
            click(&mut app, CHAT_SEND, true);
            assert!(app.allow_chat_send());
            app.open_chat();
            assert!(shows(&mut app, "Loading chats…"));
            click(&mut app, revoke, true);
            assert!(!app.allow_chat_send() && !app.login.extras.chat_send);
            assert!(shows(&mut app, "Chat previews"));
            assert_eq!(app.allow_chats(), revoke == CHAT_SEND);
        }
        click(&mut app, CHAT_READ, true);
        assert!(app.allow_chats() && !app.allow_chat_send() && app.allow_posts());
        assert!(app.browser_requests.is_empty() && app.x.surface.is_none());
    }

    #[test]
    fn optional_features_and_both_footer_controls_fit_the_minimum_window() {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.begin_sign_in();
        click(&mut app, READ, false);
        click(&mut app, "Optional features", false);
        click(&mut app, CHAT_READ, false);
        let screen = rect(0., 0., 700., 600.);
        let output = ctx.run(
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| assert!(app.consent_frame(ctx)),
        );
        let mut bottom = 0.;
        for label in OPTIONAL
            .iter()
            .flat_map(|(title, _, detail)| [*title, *detail])
            .chain(["Done", "Reset optional features"])
        {
            let bounds = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"));
            assert!(
                screen.contains_rect(bounds) && bounds.top() > bottom,
                "{label}"
            );
            bottom = bounds.bottom();
        }
        click(&mut app, CHAT_SEND, false);
        click(&mut app, "Reset optional features", false);
        assert!(
            matches!(app.welcome, Some(Welcome::Consent { extras, .. }) if extras == Extras::default())
        );
    }

    #[test]
    fn photo_access_requires_both_choices_and_never_migrates_to_on() {
        let legacy: Extras = serde_json::from_str(r#"{"reposts":true,"follows":true}"#).unwrap();
        assert!(!legacy.photos);
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.begin_sign_in();
        click(&mut app, READ, false);
        click(&mut app, "Photos", false);
        assert!(matches!(app.welcome, Some(Welcome::Consent { extras, .. }) if !extras.photos));
        click(&mut app, "Reply", false);
        click(&mut app, "Photos", false);
        assert!(!app.login.extras.photos);
        click(&mut app, "Continue with X", false);
        app.end_pane();
        app.session = Session::SignedIn;
        assert!(app.allow_photos() && app.allow_replies() && !app.allow_posts());
        click(&mut app, "Reply", true);
        assert!(!app.allow_photos() && !app.login.extras.photos);
        click(&mut app, "Post", true);
        assert!(!app.allow_photos());
        assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn settings_can_change_actions_and_pause_all_activity_without_forgetting() {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        click(&mut app, "Post", true);
        assert!(app.allow_posts());
        click(&mut app, "Post", true);
        assert!(app.login.scripting_allowed() && !app.allow_posts());
        // Keep the test in memory when leaving the workspace.
        app.session = Session::Demo;
        app.check_session = true;
        app.preview_pending = true;
        click(&mut app, READ, true);
        assert_eq!(app.welcome, Some(Welcome::SignIn));
        assert!(!app.login.scripting_allowed() && !app.check_session && !app.preview_pending);
        app.begin_sign_in();
        assert!(matches!(
            app.welcome,
            Some(Welcome::Consent { read: false, .. })
        ));
    }
}
