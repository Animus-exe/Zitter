//! The website owns sign-in and verification. Hide its Home screen as soon as
//! it appears and keep the user in the native transition until the observed
//! account has been checked against the local library.
use super::*;
use crate::welcome::drag_titlebar;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Progress {
    started: Option<Instant>,
    on_home: Option<Instant>,
    first_read: Option<Instant>,
    first_empty: Option<Instant>,
}

const VERIFY_HOME: Duration = Duration::from_secs(12);
const MOUNT_POSTS: Duration = Duration::from_secs(6);

impl Progress {
    fn home_changed(&mut self, home: bool, now: Instant) -> bool {
        if home == self.on_home.is_some() {
            return false;
        }
        self.on_home = home.then_some(now);
        self.first_read = None;
        self.first_empty = None;
        true
    }

    // Start the observation budget on the first ready document. Neither
    // time entering credentials nor a slow initial navigation counts.
    pub(super) fn reading_home(&mut self, now: Instant) {
        self.first_read.get_or_insert(now);
    }

    pub(super) fn retry_home_at(&self, now: Instant) -> Option<Instant> {
        let start = self.first_read.unwrap_or(now);
        let mut until = start + VERIFY_HOME;
        if let Some(verified) = self.first_empty {
            // A verified account that arrived late still gets its normal
            // window for posts. Further empty samples never extend it.
            until = until.max(verified + MOUNT_POSTS);
        }
        if now >= until {
            return None;
        }
        let delay = if now.saturating_duration_since(start) < Duration::from_secs(3) {
            Duration::from_millis(600)
        } else {
            Duration::from_millis(1500)
        };
        Some((now + delay).min(until))
    }

    pub(super) fn wait_for_posts(&mut self, now: Instant) -> bool {
        now.duration_since(*self.first_empty.get_or_insert(now)) < MOUNT_POSTS
    }
}

fn detail(ui: &Ui, center: Pos2, value: &str) {
    let galley = ui
        .painter()
        .layout(value.into(), font(15., false), tone(ui, GREY), 445.);
    ui.painter().galley(
        center - vec2(galley.size().x * 0.5, 0.),
        galley,
        tone(ui, GREY),
    );
}

fn waiting(ui: &mut Ui, message: &str, spinning: bool) {
    let center = ui.max_rect().center();
    brand(ui, center - vec2(0., 84.), 55.);
    centered(ui, center - vec2(0., 8.), message, 23., true, INK);
    if spinning {
        Spinner::new().paint_at(
            ui,
            Rect::from_center_size(center + vec2(0., 47.), Vec2::splat(21.)),
        );
    }
}

impl App {
    pub(super) fn sign_in_frame(&mut self, ctx: &Context) {
        let Some(web) = self.x.surface.as_ref() else {
            return;
        };
        let now = Instant::now();
        let path = web.path();
        let apple = web.popup_host().is_some();
        let home = path.as_deref() == Some("/home");
        let form = path.as_deref().is_some_and(webkit::login_path);
        let reset = path.as_deref() == Some("/i/flow/password_reset");
        let started = *self.x.auth.started.get_or_insert(now);
        if form && self.login.profile().is_some() {
            if self.check_session && path.as_deref() == Some("/i/flow/login") && !web.loading() {
                self.checkpoint("X requires sign-in again");
                self.check_session = false;
                self.preview_pending = false;
            }
            self.login.reauthenticating();
        }
        if self.x.auth.home_changed(home, now) {
            self.x.status = None;
            self.x.read = None;
            self.x.read_timeout = None;
            self.x.next_read = home.then_some(now + Duration::from_millis(200));
        }
        if web.external_link().is_some() {
            web.dismiss_link();
            self.x.status = Some("External links are disabled during sign-in.".into());
        }
        if let Some(note) = web.take_notice() {
            self.x.status = Some(note);
        }
        let stalled = (self.x.auth.first_read.is_none() || web.loading())
            && now.duration_since(self.x.auth.on_home.unwrap_or(started)) >= VERIFY_HOME;
        let failed = self.x.status.is_some() && self.x.read.is_none() && self.x.next_read.is_none();
        let contact = !(apple || form || reset || path.as_deref() == Some("/account/access"));
        let mut close = false;
        let mut jump = None;
        CentralPanel::default().frame(Frame::NONE.fill(ctx.style().visuals.panel_fill)).show(ctx, |ui| {
            let area = ui.max_rect();
            let center = area.center();
            let w = area.width();
            drag_titlebar(ui, rect(80., 0., w-160., 29.));
            let back = rect(20., 32., 95., 34.);
            if pill(ui, back, "Back", false) {
                if apple { web.back(); }
                else { close = true; }
            }
            let title = if apple { "appleid.apple.com" } else { "x.com" };
            glyph(ui, pos2(center.x - if apple {85.} else {42.}, 49.), I::LockKeyhole, 15., GREY);
            centered(ui, pos2(center.x + 8.,49.), title, 15., true, INK);
            if !apple {
                if reset || (!form && !contact && !home) {
                    if pill(ui, rect(w - 171., 32., 107., 34.), "Sign in", false) {
                        jump = Some(actions::SIGN_IN);
                    }
                } else if !contact && pill(ui, rect(w-195.,32.,131.,34.), if home {"Continue"} else {"X password"}, false) {
                    jump = Some(if home {actions::HOME} else {"https://x.com/i/flow/password_reset"});
                }
                if icon_button(ui, pos2(w-34.,49.), I::RefreshCw, "Try again") {
                    jump = Some(if home || self.login.remembered() {actions::HOME} else if reset {"https://x.com/i/flow/password_reset"} else {actions::SIGN_IN});
                }
            }
            if contact {
                if home { web.stage(); } else { web.hide(); }
                let issue = stalled || failed || (path.is_none() && self.x.status.is_some());
                waiting(ui, if failed {"Check your X account"} else if home {"Loading your Home timeline"} else {"Connecting to X"}, !issue);
                if issue {
                    let hint = self.x.status.as_deref().unwrap_or(if home {
                        "Couldn’t verify your profile on Home. Try again or return to sign in."
                    } else { "X hasn’t loaded. Check your connection and try again." });
                    detail(ui, center + vec2(0., 25.), hint);
                    let row = |dy| Rect::from_center_size(center + vec2(0., dy), vec2(210., 40.));
                    if pill(ui, row(118.), "Try again", true) {
                        jump = Some(if home || self.login.remembered() {actions::HOME} else {actions::SIGN_IN});
                    }
                }
            } else {
                let status = self.x.status.as_deref().unwrap_or(if apple {""} else if home {
                    "Complete any prompts on X. Zitter will open Home when it can verify your account."
                } else if reset {
                    "Set a password for your existing X account, then select Sign in."
                } else {
                    "Enter your X username and password or use Apple. If you use Google, choose X password to set one."
                });
                let top = if status.is_empty() {78.} else {106.};
                if !status.is_empty() {
                    centered(ui, pos2(center.x,86.), elide(ui, status, 14., false, w-32.), 14., false, if self.x.status.is_some() { INK } else { GREY });
                }
                line(ui, 0., top - 1., w);
                web.show(Rect::from_min_max(pos2(0., top), area.max), ctx.zoom_factor());
            }
        });
        if close {
            self.end_pane();
        } else if let Some(url) = jump {
            let destination = self.launch;
            self.open_account(Pane::SignIn, Ok(url.into()));
            self.launch = destination;
        } else {
            self.poll_account(ctx, &Pane::SignIn);
        }
        // Still observe a later redirect to a login form. The user can
        // always retry immediately and no snapshot runs while paused.
        ctx.request_repaint_after(if failed && home {
            Duration::from_secs(1)
        } else {
            Duration::from_millis(200)
        });
    }

    pub(super) fn reading_frame(
        &mut self,
        ctx: &Context,
        pane: &Pane,
        left: f32,
        ui: &mut Ui,
    ) -> bool {
        if let Pane::Thread { id, append: false } = pane {
            let column = self.reading_column(ui.max_rect());
            drag_titlebar(ui, rect(0., 0., ui.max_rect().width(), 30.));
            let mut inner = ui.new_child(UiBuilder::new().max_rect(column));
            inner.set_clip_rect(column.intersect(ui.clip_rect()));
            let ui = &mut inner;
            let back = icon_button(ui, pos2(column.left() + 31., 56.), I::ArrowLeft, "Back");
            text(ui, column.left() + 58., 56., "Post", 23., true, INK);
            line(ui, column.left(), 85., column.width());

            // Prefer the copy the user clicked. A quoted post may be visible
            // only inside another post. Never substitute that parent post.
            let local = &self.store.data.saved;
            let remote = if self.allow_x_bookmarks() {
                self.x_bookmarks.posts.as_slice()
            } else {
                &[]
            };
            let selected = match self.view {
                View::Saved if self.remote_bookmarks() => remote,
                View::Saved => local.as_slice(),
                _ => self.posts.as_slice(),
            };
            let known = self
                .posts
                .iter()
                .chain(remote)
                .chain(local)
                .chain(self.cache.values().flat_map(|p| &p.posts));
            let post = selected
                .iter()
                .find(|p| p.id == *id)
                .or_else(|| known.clone().find(|p| p.id == *id))
                .map(|p| {
                    (
                        &p.author,
                        &p.text,
                        p.photos.as_slice(),
                        p.video.as_ref().and_then(|v| v.poster.as_ref()),
                    )
                })
                .or_else(|| {
                    known
                        .filter_map(|p| p.quote.as_deref())
                        .find(|q| q.id == *id)
                        .map(|q| (&q.author, &q.text, q.photo.as_slice(), None))
                })
                .filter(|_| {
                    self.signed_in() && self.login.scripting_allowed() && !self.alerts.suspended()
                });

            let x = column.left() + 19.;
            let width = column.width() - 37.;
            let av = pos2(x + 22., 120.);
            let mut bottom = 155.;
            if let Some((author, body, photos, poster)) = post {
                if let Some(texture) = author
                    .avatar
                    .as_ref()
                    .and_then(|key| self.media.cached(ctx, key))
                {
                    image_at(
                        ui,
                        &texture,
                        Rect::from_center_size(av, Vec2::splat(44.)),
                        22,
                        true,
                    );
                } else {
                    ui.painter().circle_filled(av, 22., tone(ui, LIGHT));
                    centered(
                        ui,
                        av,
                        author.name.graphemes(true).next().unwrap_or("?"),
                        22.,
                        true,
                        INK,
                    );
                }
                let display = if author.name.is_empty()
                    || !author.name.is_ascii() && !supports_name(ui, &author.name)
                {
                    &author.handle
                } else {
                    &author.name
                };
                let name = elide(ui, display, 17., true, column.width() - 186.);
                let name = text(ui, x + 56., 109., name, 17., true, INK);
                if author.verified {
                    verify(ui, pos2(name.right() + 12., 109.));
                }
                if !author.handle.is_empty() {
                    text(
                        ui,
                        x + 56.,
                        132.,
                        format!("@{}", author.handle),
                        15.,
                        false,
                        GREY,
                    );
                }

                let preview = photos
                    .iter()
                    .chain(poster)
                    .find_map(|key| self.media.cached(ctx, key));
                let has_media = !photos.is_empty() || poster.is_some();
                let limit = column.bottom() - 88.;
                if body.is_empty() {
                    bottom -= 13.;
                } else {
                    let reserve = if has_media { 154. } else { 0. };
                    let rows = ((limit - bottom - reserve) / 29.).clamp(1., 16.) as usize;
                    let body = crate::timeline::wrapped(ui, body, 22., 29., width, rows, BODY);
                    let height = body.size().y;
                    ui.painter().galley(pos2(x, bottom), body, tone(ui, BODY));
                    bottom += height;
                }
                if has_media {
                    let ratio = if photos.first().is_some_and(|key| key == "dusk") {
                        0.44
                    } else {
                        0.5625
                    };
                    let height = (width * ratio).min(limit - bottom - 13.);
                    if height > 0. {
                        let image = rect(x, bottom + 13., width, height);
                        if let Some(texture) = preview {
                            image_at(ui, &texture, image, 15, true);
                        } else {
                            box_fill(ui, image, 15, LIGHT);
                            glyph(ui, image.center(), I::Image, 26., DIM);
                        }
                        bottom = image.bottom();
                    }
                }
            } else {
                ui.painter().circle_filled(av, 22., tone(ui, LIGHT));
                box_fill(ui, rect(x + 56., 102., 142., 14.), 7, LIGHT);
                box_fill(ui, rect(x + 56., 126., 94., 12.), 6, LIGHT);
                for fraction in [0.93, 0.82, 0.54] {
                    box_fill(ui, rect(x, bottom, width * fraction, 16.), 8, LIGHT);
                    bottom += 29.;
                }
            }
            line(ui, x, bottom + 18., width);
            let y = bottom + 52.;
            // Keep Back's hit target and widget ID when Retry appears.
            let cancel = pill(ui, rect(x + width - 88., y - 18., 88., 36.), "Back", false);
            let retry = if let Some(issue) = self.x.thread_issue() {
                text(
                    ui,
                    x,
                    y,
                    elide(ui, issue, 15., false, width - 204.),
                    15.,
                    false,
                    BODY,
                );
                pill(ui, rect(x + width - 186., y - 18., 88., 36.), "Retry", true)
            } else {
                Spinner::new().paint_at(
                    ui,
                    Rect::from_center_size(pos2(x + 10., y), Vec2::splat(19.)),
                );
                let label = if post.is_some() {
                    "Loading replies…"
                } else {
                    "Loading post…"
                };
                text(ui, x + 31., y, label, 15., false, GREY);
                false
            };
            if back || cancel || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.end_pane();
            } else if retry {
                self.retry_thread();
            }
            return true;
        }
        let panel = Rect::from_min_max(pos2(left, 0.), ui.max_rect().max);
        let mut inner = ui.new_child(UiBuilder::new().max_rect(panel));
        drag_titlebar(&mut inner, rect(left, 0., panel.width(), 45.));
        waiting(
            &mut inner,
            match pane {
                Pane::Feed {
                    source: Source::Profile,
                    ..
                } => "Loading profile",
                Pane::Feed {
                    source: Source::Mentions,
                    ..
                } => "Loading mentions",
                Pane::Author { .. } => "Loading profile",
                Pane::ProfileTab { tab, .. } => tab.loading(),
                Pane::Thread { .. } => "Loading conversation",
                Pane::CheckAccount => "Checking your account",
                _ => "Loading Home",
            },
            true,
        );
        if pill(
            &mut inner,
            Rect::from_center_size(panel.center() + vec2(0., 109.), vec2(110., 37.)),
            "Cancel",
            false,
        ) {
            self.end_pane();
            ctx.request_repaint();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        let mut post = examples().remove(0);
        post.id = "42".into();
        post.text = "Visible before replies".into();
        post.author.name = "Writer".into();
        post.author.handle = "writer".into();
        post.author.avatar = Some("terrain".into());
        post.photos = vec!["dusk".into()];
        app.posts = vec![post];
        app.x.pane = Some(Pane::Thread {
            id: "42".into(),
            append: false,
        });
        app.x.deadline = Some(Instant::now() + Duration::from_secs(12));
        app
    }

    fn window(app: &mut App, screen: Rect, events: Vec<Event>) -> FullOutput {
        let input = RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let ctx = app.ctx.clone();
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                if let Some(pane) = app.x.pane.clone() {
                    let left = app.account_sidebar(ui) + 1.;
                    if app.x.pane.as_ref() == Some(&pane) {
                        assert!(app.reading_frame(ctx, &pane, left, ui));
                    }
                } else {
                    app.layout(ui);
                }
            });
        });
        assert!(app.browser_requests.is_empty() && app.x.surface.is_none());
        output
    }

    fn frame(app: &mut App, events: Vec<Event>) -> FullOutput {
        let screen = rect(0., 0., 700., 600.);
        let output = window(app, screen, events);
        for item in &output.shapes {
            if let Shape::Text(text) = &item.shape {
                assert!(screen.contains_rect(text.visual_bounding_rect()));
            }
        }
        output
    }

    fn label(output: &FullOutput, name: &str) -> Option<Rect> {
        output.shapes.iter().find_map(|item| match &item.shape {
            Shape::Text(text) if text.galley.text() == name => Some(text.visual_bounding_rect()),
            _ => None,
        })
    }

    #[test]
    fn reading_column_does_not_move_when_the_post_arrives() {
        for (width, focus) in [
            (700., false),
            (844., false),
            (845., false),
            (1079., false),
            (1080., false),
            (1210., false),
            (1600., false),
            (700., true),
            (1600., true),
        ] {
            let mut app = pending();
            app.focus = focus;
            app.store.data.quick = "Unsent draft".into();
            app.posts[0].text = "Visible before replies. ".repeat(6);
            let screen = rect(0., 0., width, 805.);
            let loading = window(&mut app, screen, vec![]);
            assert!(label(&loading, "Unsent draft").is_none());
            let page = Page {
                posts: app.posts.clone(),
                next: None,
            };
            app.end_pane();
            app.show_lookup("https://x.com/writer/status/42".into(), page, false);
            let loaded = window(&mut app, screen, vec![]);
            for title in ["Post", "Writer", "@writer", &app.posts[0].text] {
                let before = label(&loading, title).unwrap();
                let after = label(&loaded, title).unwrap();
                assert!(
                    before.min.distance(after.min) <= 1.,
                    "{width} {focus} {title} {before:?} {after:?}"
                );
                assert!((before.height() - after.height()).abs() <= 1.);
            }
            let home = label(&loading, "Home");
            assert_eq!(home.is_some(), width >= 845. && !focus);
            assert_eq!(home, label(&loaded, "Home"));
            let photo = app.media.cached(&app.ctx, "dusk").unwrap().id();
            let bounds = |frame: &FullOutput| {
                frame
                    .shapes
                    .iter()
                    .find(|s| s.shape.texture_id() == photo)
                    .unwrap()
                    .shape
                    .visual_bounding_rect()
            };
            assert!(bounds(&loading).min.distance(bounds(&loaded).min) <= 1.);
            assert!((bounds(&loading).width() - bounds(&loaded).width()).abs() <= 1.);
        }
    }

    #[test]
    fn unavailable_post_keeps_its_content_and_only_retry_queues_a_fresh_visit() {
        let mut app = pending();
        let url = "https://x.com/writer/status/42";
        app.open_account(app.x.pane.clone().unwrap(), Ok(url.into()));
        let before = frame(&mut app, vec![]);
        app.x.fail_thread();
        let failed = frame(&mut app, vec![]);
        assert!(label(&failed, app.x.thread_issue().unwrap()).is_some());
        assert!(label(&failed, "Loading replies…").is_none());
        assert_eq!(
            label(&before, "Visible before replies"),
            label(&failed, "Visible before replies")
        );
        assert_eq!(label(&before, "Back"), label(&failed, "Back"));
        let pos = label(&failed, "Retry").unwrap().center();
        frame(&mut app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            assert!(app.x.destination.is_none());
            frame(
                &mut app,
                vec![Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        assert_eq!(app.x.destination.as_deref(), Some(url));
        assert!(app.x.thread_issue().is_none());
    }

    #[test]
    fn pending_thread_shows_only_the_matching_post_and_cached_images() {
        let mut app = pending();
        let output = frame(&mut app, vec![]);
        for name in [
            "Post",
            "Writer",
            "@writer",
            "Visible before replies",
            "Loading replies…",
        ] {
            assert!(label(&output, name).is_some());
        }
        for key in ["terrain", "dusk"] {
            let id = app.media.cached(&app.ctx, key).unwrap().id();
            assert!(output.shapes.iter().any(|s| s.shape.texture_id() == id));
        }
        app.posts[0].id = "43".into();
        let output = frame(&mut app, vec![]);
        assert!(label(&output, "Loading post…").is_some());
        assert!(label(&output, "@writer").is_none());
        app.posts[0].quote = Some(Box::new(zitter_api::QuotedPost {
            id: "42".into(),
            author: app.posts[0].author.clone(),
            text: "Quoted".into(),
            photo: None,
        }));
        let output = frame(&mut app, vec![]);
        assert!(label(&output, "Quoted").is_some());
        assert!(label(&output, "Visible before replies").is_none());
    }

    #[test]
    fn saved_and_cached_post_previews_honor_the_current_permissions() {
        let mut app = pending();
        let mut local = app.posts[0].clone();
        local.text = "Local copy".into();
        app.store.data.saved.push(local);
        app.view = View::Saved;
        assert!(label(&frame(&mut app, vec![]), "Local copy").is_some());
        app.x_bookmarks.posts = std::mem::take(&mut app.posts);
        app.store.data.saved.clear();
        assert!(label(&frame(&mut app, vec![]), "Loading post…").is_some());
        app.login.extras.bookmarks = true;
        assert!(label(&frame(&mut app, vec![]), "Visible before replies").is_some());
        app.cache.insert(
            Source::Home,
            Page {
                posts: std::mem::take(&mut app.x_bookmarks.posts),
                next: None,
            },
        );
        assert!(label(&frame(&mut app, vec![]), "Visible before replies").is_some());
        app.alerts.suspend();
        let output = frame(&mut app, vec![]);
        assert!(label(&output, "Visible before replies").is_none());
        assert!(label(&output, "Loading post…").is_some());
    }

    #[test]
    fn both_back_buttons_and_escape_cancel_the_pending_read_without_navigating() {
        for action in ["header", "footer", "escape"] {
            let mut app = pending();
            app.posts[0].text = "A longer post with a clip. ".repeat(110);
            app.posts[0].photos.clear();
            app.posts[0].video = Some(zitter_api::Video {
                poster: Some("walk".into()),
                gif: false,
            });
            let output = frame(&mut app, vec![]);
            let poster = app.media.cached(&app.ctx, "walk").unwrap().id();
            assert!(output.shapes.iter().any(|s| s.shape.texture_id() == poster));
            let footer = label(&output, "Back").unwrap();
            if action == "escape" {
                frame(
                    &mut app,
                    vec![Event::Key {
                        key: Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }],
                );
            } else {
                let pos = if action == "header" {
                    pos2(108., 56.)
                } else {
                    footer.center()
                };
                frame(&mut app, vec![Event::PointerMoved(pos)]);
                for pressed in [true, false] {
                    frame(
                        &mut app,
                        vec![Event::PointerButton {
                            pos,
                            pressed,
                            button: PointerButton::Primary,
                            modifiers: Modifiers::NONE,
                        }],
                    );
                }
            }
            assert!(app.x.pane.is_none() && app.x.deadline.is_none());
            assert_eq!(app.view, View::Timeline);
            assert_eq!(app.posts[0].id, "42");
        }
    }

    #[test]
    fn only_the_ready_home_document_uses_the_bounded_read_window() {
        let mut progress = Progress::default();
        let now = Instant::now();
        assert!(!progress.home_changed(false, now));
        assert!(progress.home_changed(true, now + Duration::from_secs(900)));
        let ready = now + Duration::from_secs(1000);
        let mut sample = ready;
        let mut reads = 0;
        loop {
            assert!(!progress.home_changed(true, sample));
            progress.reading_home(sample);
            reads += 1;
            assert!(reads <= 12);
            let Some(next) = progress.retry_home_at(sample) else {
                break;
            };
            if reads == 1 {
                assert_eq!(next - sample, Duration::from_millis(600));
            }
            sample = next;
        }
        assert_eq!(sample, ready + VERIFY_HOME);
        assert!(
            progress
                .retry_home_at(ready + Duration::from_secs(300))
                .is_none()
        );
        let later = ready + Duration::from_secs(400);
        assert!(progress.home_changed(false, later));
        assert!(progress.home_changed(true, later));
        progress.reading_home(later);
        assert_eq!(
            progress.retry_home_at(later),
            Some(later + Duration::from_millis(600))
        );
    }

    #[test]
    fn a_late_verified_owner_gets_one_post_mount_window() {
        let now = Instant::now();
        let mut progress = Progress::default();
        progress.home_changed(true, now);
        progress.reading_home(now);
        let first = now + VERIFY_HOME;
        assert!(progress.wait_for_posts(first));
        assert!(progress.retry_home_at(first).is_some());
        assert!(progress.wait_for_posts(first + Duration::from_secs(4)));
        assert!(!progress.wait_for_posts(first + MOUNT_POSTS));
        assert_eq!(progress.retry_home_at(first + MOUNT_POSTS), None);
        assert!(progress.home_changed(false, first + MOUNT_POSTS));
        assert!(progress.first_empty.is_none());
    }

    #[test]
    fn a_verified_empty_shell_gets_time_for_posts_without_blocking_new_accounts() {
        let mut progress = Progress::default();
        let now = Instant::now();
        assert!(progress.wait_for_posts(now));
        assert!(progress.wait_for_posts(now + Duration::from_secs(2)));
        assert!(!progress.wait_for_posts(now + Duration::from_secs(7)));
    }
}
