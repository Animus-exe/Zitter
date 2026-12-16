//! The signed-out window. Never draw a cached feed or accept feed commands
//! before the user has either authenticated with X or explicitly chosen a demo.
use super::*;

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum Welcome {
    #[default]
    SignIn,
    GoogleHelp,
    Forget,
    Consent {
        extras: session::Extras,
        more: bool,
        read: bool,
        reset: bool,
    },
}

pub(super) fn drag_titlebar(ui: &mut Ui, r: Rect) {
    if ui
        .interact(r, Id::new("login-titlebar"), Sense::drag())
        .drag_started()
    {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

pub(super) fn link(ui: &mut Ui, r: Rect, label: &str) -> bool {
    let resp = hit(ui, r);
    let active = resp.hovered() || resp.has_focus();
    centered(
        ui,
        r.center(),
        label,
        14.,
        active,
        if active { INK } else { GREY },
    );
    resp.clicked()
}

pub(super) fn description(ui: &Ui, top: Pos2, width: f32, value: &str, size: f32) {
    let galley = ui
        .painter()
        .layout(value.into(), font(size, false), tone(ui, GREY), width);
    ui.painter().galley(top, galley, tone(ui, GREY));
}

impl App {
    pub(crate) fn welcome_frame(&mut self, ctx: &Context) {
        self.sync_theme(ctx);
        let Some(page) = self.welcome else { return };
        CentralPanel::default().frame(Frame::NONE.fill(ctx.style().visuals.panel_fill)).show(ctx, |ui| {
            let area = ui.max_rect();
            let w = area.width();
            let h = area.height();
            drag_titlebar(ui, rect(80., 0., w - 145., 52.));
            if icon_button(ui, pos2(w-32., 30.), if self.store.data.dark { I::Sun } else { I::Moon }, "Switch appearance") {
                self.store.data.dark = !self.store.data.dark;
                self.store.save();
                ctx.request_repaint();
            }
            let wide = w >= 870.;
            let width = 360_f32.min(w - 48.);
            let cx = area.center().x;
            let x = if wide { cx + (w * 0.047).min(62.) } else { cx - width * 0.5 };
            let y = (area.center().y - if wide { 153. } else { 118. }).max(94.);
            if wide {
                let size = (w * 0.23).min(h * 0.42).min(300.);
                brand(ui, pos2(cx - (w*0.215).min(305.), area.center().y-12.), size);
            } else {
                brand(ui, pos2(x+25., y-51.), 50.);
            }
            let row = |dy: f32, height: f32| rect(x, y+dy, width, height);
            let mut note = self.error.clone().or_else(|| self.login.fault.clone());
            match page {
                Welcome::Consent { .. } => return, // Rendered before account polling.
                Welcome::SignIn => {
                    let saved = self.login.profile().is_some();
                    text(ui, x, y, "Sign in to Zitter", 40., true, INK);
                    description(ui, pos2(x, y+37.), width,
                        if saved && !self.login.remembered() { "Finish signing in with X on this Mac." } else if saved { "Continue with your saved X account." } else { "Use your X username and password or sign in with Apple. Your account stays in this app." }, 16.);
                    if self.login.clearing() {
                        Spinner::new().paint_at(ui, rect(x, y+114., 20., 20.));
                        text(ui, x+32., y+124., "Clearing the last session…", 15., false, GREY);
                    } else if self.login.erasing() {
                        if pill(ui, row(102.,50.), "Retry clearing sign-in", true) {
                            self.error = None;
                            self.forget_login();
                        }
                    } else {
                        let submit = pill(ui, row(102., 50.), if saved {"Resume X session"} else {"Continue with X"}, true);
                        if pill(ui, row(164., 48.), if saved {"Forget saved login"} else {"I usually sign in with Google"}, false) {
                            self.welcome = Some(if saved { Welcome::Forget } else { Welcome::GoogleHelp });
                            self.error = None;
                        } else if submit || ctx.input(|i| i.key_pressed(Key::Enter)) && ctx.memory(|m| m.focused().is_none()) {
                            self.begin_sign_in();
                        }
                        if self.login.can_save() && !saved {
                            toggle(ui, row(230., 36.), "Stay signed in on this Mac", I::LockKeyhole, &mut self.login.remember);
                        }
                    }
                    if link(ui, rect(cx-112., h-51., 224., 34.), "Explore the offline demo") {
                        self.welcome = None;
                        self.error = None;
                        self.launch = Launch::Home;
                        self.toast = None;
                        ctx.request_repaint();
                    }
                }
                Welcome::GoogleHelp | Welcome::Forget => {
                    let google = page == Welcome::GoogleHelp;
                    text(ui, x, y, if google { "Using Google?" } else { "Forget this login?" }, 36., true, INK);
                    description(ui, pos2(x,y+37.), width, if google {
                        "Google sign-in in a browser can’t connect this app. Use your X password here. If you don’t have one, choose Forgot password on X to set one for the same account."
                    } else {
                        "This removes the saved X session on this Mac. Local drafts and bookmarks tied to this login may become unavailable."
                    }, 16.);
                    if pill(ui, row(161., 48.), if google {"Sign in with an X password"} else {"Forget login"}, true) {
                        if google {
                            self.start_auth(false);
                        } else {
                            self.welcome = Some(Welcome::SignIn);
                            self.forget_login();
                        }
                    }
                    if google && pill(ui, row(221., 46.), "Set up a password on X", false) {
                        self.start_auth(true);
                    }
                    if link(ui, row(if google {277.} else {221.}, 34.), "Back to sign in") || ctx.input(|i| i.key_pressed(Key::Escape)) {
                        self.welcome = Some(Welcome::SignIn);
                        self.error = None;
                    }
                    if note.is_some() {
                        note = self.error.clone();
                    }
                }
            }
            if let Some(message) = note {
                let top = if page == Welcome::GoogleHelp { y+311. } else { y+278. };
                description(ui, pos2(x,top), width, &message, 13.);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_screen_sends_no_browser_requests_and_only_continues_in_app() {
        for (width, height) in [(700., 600.), (1210., 805.)] {
            let ctx = Context::default();
            let mut app =
                App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
            app.welcome = Some(Welcome::SignIn);
            let x = if width < 870. {
                width * 0.5
            } else {
                width * 0.547 + 180.
            };
            let y = height * 0.5 - if width < 870. { 118. } else { 153. };
            let click = |app: &mut App, dy: f32| {
                let pos = pos2(x, y + dy);
                let _ = ctx.run(
                    RawInput {
                        screen_rect: Some(rect(0., 0., width, height)),
                        events: vec![Event::PointerMoved(pos)],
                        ..Default::default()
                    },
                    |ctx| app.welcome_frame(ctx),
                );
                for pressed in [true, false] {
                    let raw = RawInput {
                        screen_rect: Some(rect(0., 0., width, height)),
                        events: vec![
                            Event::PointerMoved(pos),
                            Event::PointerButton {
                                pos,
                                button: PointerButton::Primary,
                                pressed,
                                modifiers: Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    };
                    let _ = ctx.run(raw, |ctx| app.welcome_frame(ctx));
                }
            };
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., width, height)),
                    ..Default::default()
                },
                |ctx| app.welcome_frame(ctx),
            );
            click(&mut app, 185.);
            assert_eq!(app.welcome, Some(Welcome::GoogleHelp));
            assert!(app.x.pane.is_none());
            click(&mut app, 294.);
            assert_eq!(app.welcome, Some(Welcome::SignIn));
            click(&mut app, 125.);
            assert_eq!(
                app.welcome,
                Some(Welcome::Consent {
                    read: false,
                    extras: Default::default(),
                    more: false,
                    reset: false,
                })
            );
            assert!(app.x.pane.is_none() && !app.login.scripting_allowed());
            assert!(app.browser_requests.is_empty() && !app.signed_in());
        }
    }
}
