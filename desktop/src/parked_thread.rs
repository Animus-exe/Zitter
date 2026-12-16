//! One hidden, short-lived scroll position for the immediately preceding
//! conversation. Owned by the login's pager, never by the native Back stack.
use super::*;
use webkit::Surface;

const LIFETIME: Duration = Duration::from_secs(120);

pub(super) struct ParkedThread {
    ticket: Ticket,
    web: Surface,
    check_path: Instant,
}

struct Ticket {
    owner: Id,
    path: String,
    child: Pane,
    expires: Instant,
}

fn owner(app: &App) -> Option<Id> {
    (app.signed_in()
        && app.login.scripting_allowed()
        && app.login.profile() == app.x.profile.as_deref()
        && !app.alerts.suspended()
        && !app.account.handle.is_empty()
        && !app.heart_in_flight()
        && !app.sharing_in_flight()
        && !app.follow_in_flight()
        && app.manual.editor.is_none())
    .then(|| Id::new((&app.account.handle, &app.account.id, &app.x.profile)))
}

fn foreground(app: &App) -> bool {
    app.desk == Desk::Feed
        && app.dialog == Dialog::None
        && app.welcome.is_none()
        && app.ctx.input(|i| {
            i.focused
                && i.viewport().focused != Some(false)
                && i.viewport().minimized != Some(true)
                && !i.viewport().close_requested()
        })
}

// The lookup URL, visible focal post and backing document must all agree.
// The only authorless URL the account reader uses is /i/status/<id>.
fn thread_matches(app: &App, path: &str) -> bool {
    let Some(root) = app.posts.first() else {
        return false;
    };
    let Some((author, id)) = path
        .strip_prefix('/')
        .and_then(|s| s.split_once("/status/"))
    else {
        return false;
    };
    app.view == View::Thread
        && app.lookup.strip_prefix("https://x.com") == Some(path)
        && id.len() >= 2
        && root.id == id
        && (author == "i" || author.eq_ignore_ascii_case(&root.author.handle))
}

impl Ticket {
    fn returning(&self, app: &App) -> bool {
        app.next.is_some() && thread_matches(app, &self.path)
    }

    fn capture(app: &App, path: String, now: Instant) -> Option<Self> {
        if !foreground(app)
            || app.inline_video.is_some()
            || app.next.is_none()
            || !zitter_api::account::valid_path(&path)
            || !thread_matches(app, &path)
        {
            return None;
        }
        let child = app.x.pane.as_ref()?;
        match child {
            Pane::Thread { id, append: false }
                if id.len() >= 2 && id != &app.posts[0].id && actions::thread(id).is_ok() => {}
            Pane::Author {
                handle,
                append: false,
            } if !handle.contains('/')
                && !handle.eq_ignore_ascii_case("home")
                && zitter_api::account::valid_path(&format!("/{handle}")) => {}
            _ => return None,
        }
        Some(Self {
            owner: owner(app)?,
            path,
            child: child.clone(),
            expires: now + LIFETIME,
        })
    }

    fn valid(&self, app: &App, now: Instant) -> bool {
        if now >= self.expires || owner(app) != Some(self.owner) || app.desk != Desk::Feed {
            return false;
        }
        // During the initial read or a retry the parent is still on screen.
        // A different destination must release this reader before allocating
        // another one, even if the older native screen is still in history.
        if let Some(pane) = &app.x.pane
            && pane != &self.child
            && !matches!((&self.child, pane),
                (Pane::Author{handle, ..}, Pane::ProfileTab{handle:who, ..})
                    if who.eq_ignore_ascii_case(handle))
        {
            return false;
        }
        if self.returning(app) {
            return true;
        }
        match &self.child {
            Pane::Thread { id, .. } => {
                app.posts.first().is_some_and(|p| &p.id == id)
                    && app
                        .lookup
                        .strip_prefix("https://x.com")
                        .is_some_and(|p| thread_matches(app, p))
            }
            Pane::Author { handle, .. } => {
                app.view == View::Results
                    && app
                        .lookup
                        .strip_prefix('@')
                        .is_some_and(|s| s.eq_ignore_ascii_case(handle))
            }
            _ => false,
        }
    }
}

impl ParkedThread {
    fn unchanged(&self) -> bool {
        // A discarded WebKit process can leave the last URL on the view.
        !self.web.loading()
            && self.web.take_notice().is_none()
            && self.web.path().as_deref() == Some(self.ticket.path.as_str())
    }
}

impl App {
    pub(super) fn park_thread(&mut self, frame: &eframe::Frame) {
        self.expire_thread();
        if self.x.pages.parked.is_some() {
            return;
        }
        let now = Instant::now();
        let Some(source) = self.x.surface.as_ref() else {
            return;
        };
        if self.view != View::Thread || source.loading() || source.take_notice().is_some() {
            return;
        }
        let Some(ticket) = source
            .path()
            .and_then(|path| Ticket::capture(self, path, now))
        else {
            return;
        };
        // Session data and the navigation budget stay shared. If WebKit
        // cannot create the child, the ordinary one-reader path still works.
        let Ok(child) = source.companion(frame) else {
            return;
        };
        let Some(web) = self.x.surface.replace(child) else {
            return;
        };
        web.hide();
        self.x.pages.parked = Some(ParkedThread {
            ticket,
            web,
            check_path: now + Duration::from_secs(1),
        });
        self.ctx.request_repaint_after(LIFETIME);
    }

    pub(super) fn restore_thread(&mut self) {
        self.expire_thread();
        if self.x.pane.is_some()
            || !self
                .x
                .pages
                .parked
                .as_ref()
                .is_some_and(|p| p.ticket.returning(self))
        {
            return;
        }
        let Some(parked) = self.x.pages.parked.take() else {
            return;
        };
        if !foreground(self) || !parked.unchanged() {
            return;
        }
        // Stop session playback against the outgoing primary. Returning
        // neither scrolls nor navigates. The next user gesture must still
        // pass the normal foreground, path and snapshot owner checks.
        self.stop_video();
        self.x.pages.cancel();
        self.x.surface = Some(parked.web);
        if let Some(web) = &self.x.surface {
            web.stage();
        }
    }

    pub(super) fn expire_thread(&mut self) {
        let Some(parked) = self.x.pages.parked.as_ref() else {
            return;
        };
        let now = Instant::now();
        if !parked.ticket.valid(self, now) || now >= parked.check_path && !parked.unchanged() {
            self.x.pages.parked = None;
            return;
        }
        self.ctx.request_repaint_after(parked.ticket.expires - now);
        // Inspect the hidden URL only on existing frames and at most once
        // per second. Never poll its page, extract content or run actions.
        if now >= parked.check_path
            && let Some(parked) = &mut self.x.pages.parked
        {
            parked.check_path = now + Duration::from_secs(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = "/artist/status/42";

    fn thread(id: &str) -> Pane {
        Pane::Thread {
            id: id.into(),
            append: false,
        }
    }

    fn app() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.view = View::Thread;
        app.lookup = format!("https://x.com{PATH}");
        let mut post = examples().remove(0);
        post.author.handle = "artist".into();
        post.id = "42".into();
        post.replies = 63;
        app.posts = vec![post];
        app.next = Some("visible".into());
        app.x.pane = Some(thread("43"));
        let _ = app.ctx.run(RawInput::default(), |_| {});
        assert!(foreground(&app));
        assert!(owner(&app).is_some());
        assert!(thread_matches(&app, PATH));
        app
    }

    #[test]
    fn only_a_different_foreground_detail_can_preserve_an_unfinished_conversation() {
        let mut app = app();
        let now = Instant::now();
        let eligible = |app: &App| Ticket::capture(app, PATH.into(), now).is_some();
        assert!(eligible(&app));
        for pane in [
            Pane::SignIn,
            Pane::CheckAccount,
            thread("42"),
            thread("bad"),
            Pane::Thread {
                id: "43".into(),
                append: true,
            },
            Pane::Author {
                handle: "home".into(),
                append: false,
            },
            Pane::Feed {
                source: Source::Home,
                append: false,
            },
        ] {
            app.x.pane = Some(pane);
            assert!(!eligible(&app));
        }
        app.x.pane = Some(thread("43"));
        for path in [
            "/writer/status/42",
            "/artist/status/43",
            "/i/status/42",
            "/home",
        ] {
            assert!(Ticket::capture(&app, path.into(), now).is_none());
        }
        app.posts[0].author.handle = "someone".into();
        assert!(!eligible(&app));
        app.lookup = "https://x.com/i/status/42".into();
        assert!(Ticket::capture(&app, "/i/status/42".into(), now).is_some());
        app.posts[0].author.handle = "artist".into();
        app.lookup = format!("https://x.com{PATH}");
        app.next = None;
        assert!(!eligible(&app));
        app.next = Some("visible".into());
        app.dialog = Dialog::More;
        assert!(!eligible(&app));
        app.dialog = Dialog::None;
        let _ = app.ctx.run(
            RawInput {
                focused: false,
                ..Default::default()
            },
            |_| {},
        );
        assert!(!eligible(&app));
    }

    #[test]
    fn cancelled_navigation_and_back_match_the_original_but_a_second_child_replaces_it() {
        let mut app = app();
        let now = Instant::now();
        let ticket = Ticket::capture(&app, PATH.into(), now).unwrap();
        app.end_pane();
        assert!(ticket.valid(&app, now) && ticket.returning(&app));
        let mut reply = app.posts[0].clone();
        reply.id = "43".into();
        reply.reply_to = Some("42".into());
        app.show_lookup(
            "https://x.com/artist/status/43".into(),
            Page {
                posts: vec![reply],
                next: None,
            },
            false,
        );
        assert!(ticket.valid(&app, now) && !ticket.returning(&app));
        app.x.pane = Some(thread("44"));
        assert!(!ticket.valid(&app, now));
        app.x.pane = None;
        assert!(app.restore_detail());
        assert!(ticket.valid(&app, now) && ticket.returning(&app));
        assert!(app.x.surface.is_none() && app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn author_visit_expires_on_timeout_owner_change_or_revoked_access() {
        let mut app = app();
        let now = Instant::now();
        app.x.pane = Some(Pane::Author {
            handle: "writer".into(),
            append: false,
        });
        let ticket = Ticket::capture(&app, PATH.into(), now).unwrap();
        app.x.pane = None;
        app.view = View::Results;
        app.lookup = "@Writer".into();
        app.posts.clear();
        app.next = None;
        assert!(ticket.valid(&app, now + Duration::from_secs(119)));
        assert!(!ticket.valid(&app, now + Duration::from_secs(120)));
        app.lookup = "@other".into();
        assert!(!ticket.valid(&app, now));
        app.lookup = "@writer".into();
        app.account.id = "8".into();
        assert!(!ticket.valid(&app, now));
        app.account.id = "7".into();
        app.account.handle = "other".into();
        assert!(!ticket.valid(&app, now));
        app.account.handle = "reader".into();
        app.x.profile = Some("another-store".into());
        assert!(!ticket.valid(&app, now));
        app.x.profile = None;
        app.login = Login::default();
        assert!(!ticket.valid(&app, now));
        app.login.grant_for_test(false);
        assert!(ticket.valid(&app, now));
        app.alerts.suspend();
        assert!(!ticket.valid(&app, now));
    }
}
