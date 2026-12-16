//! Profile relationship lists are foreground-only. Retain two native tabs
//! and at most one live column. Back never needs a request to restore a list.
use super::*;
use column::{Column, Cursor, Progress, Visit};
use zitter_api::connections::{Kind, OWNER_CHANGED, Page as Destination, Person};

mod list;
use list::{Action, List, ViewModel};

const LIMIT: usize = 200;

struct Tab {
    page: Destination,
    people: Vec<Person>,
    list: List,
    progress: Progress,
    loading: bool,
    error: Option<String>,
}

impl Tab {
    fn new(page: Destination) -> Self {
        Self {
            page,
            people: Vec::new(),
            list: List::default(),
            progress: Progress::Ready,
            loading: true,
            error: None,
        }
    }
    fn retire(&mut self) {
        if !matches!(self.progress, Progress::End | Progress::Limit) {
            self.progress = Progress::Expired;
        }
        if self.loading {
            self.loading = false;
            if self.people.is_empty() {
                self.error = Some("Refresh to finish loading this list.".into());
            }
        }
    }
}

impl Column for Tab {
    fn accepts(&self, path: &str) -> bool {
        self.page.accepts(path)
    }
    fn request(&self, owner: &Author, moved: bool) -> Result<String, String> {
        if moved {
            self.page.probe_owner(&owner.handle, &owner.id)
        } else {
            self.page.advance_owner(&owner.handle, &owner.id)
        }
    }
    fn merge(&mut self, owner: &Author, raw: &str) -> Result<Option<Progress>, String> {
        let Some(rows) = self.page.parse(raw, &owner.handle)? else {
            return Ok(None);
        };
        let mut seen: HashSet<_> = self
            .people
            .iter()
            .map(|p| p.author.handle.to_ascii_lowercase())
            .collect();
        // X can add a row above the viewport during a page-down. Append
        // only the portion below the last overlapping account.
        let start = rows
            .iter()
            .rposition(|p| seen.contains(&p.author.handle.to_ascii_lowercase()))
            .map_or(0, |i| i + 1);
        let previous = self.people.len();
        self.people.extend(
            rows.into_iter()
                .skip(start)
                .filter(|p| seen.insert(p.author.handle.to_ascii_lowercase()))
                .take(LIMIT.saturating_sub(previous)),
        );
        Ok(if self.people.len() >= LIMIT {
            Some(Progress::Limit)
        } else if previous < self.people.len() {
            Some(Progress::Ready)
        } else {
            None
        })
    }
}

#[derive(Default)]
pub(super) struct Connections {
    owner: Option<Id>,
    active: Option<Tab>,
    other: Option<Tab>,
    visit: Option<Visit>,
    cursor: Option<Cursor>,
}

impl Connections {
    pub(super) fn park(&mut self) -> Self {
        self.visit = None;
        self.cursor = None;
        if let Some(tab) = &mut self.active {
            tab.retire();
        }
        std::mem::take(self)
    }

    fn switch(&mut self, page: Destination) {
        self.visit = None;
        self.cursor = None;
        if let Some(old) = &mut self.active {
            old.retire();
        }
        let tab = self
            .other
            .take()
            .filter(|old| {
                old.page == page && (!old.people.is_empty() || old.progress == Progress::End)
            })
            .unwrap_or_else(|| Tab::new(page));
        self.other = self.active.replace(tab);
    }

    fn refresh(&mut self) {
        if let Some(tab) = &mut self.active
            && !tab.loading
        {
            self.cursor = None;
            tab.loading = true;
            tab.error = None;
            tab.progress = Progress::Ready;
        }
    }

    fn poll(
        &mut self,
        ctx: &Context,
        frame: &eframe::Frame,
        source: &webkit::Surface,
        owner: &Author,
    ) -> Result<(), String> {
        let Some(tab) = &mut self.active else {
            return Ok(());
        };
        if tab.loading {
            if self.visit.is_none() {
                self.visit = Some(Visit::start(
                    frame,
                    source,
                    tab.page.url()?,
                    tab.page.probe_owner(&owner.handle, &owner.id)?,
                )?);
                ctx.request_repaint_after(Duration::from_millis(450));
                return Ok(());
            }
            let Some(visit) = &mut self.visit else {
                return Ok(());
            };
            if let Some(rows) = visit.poll(
                ctx,
                |p| tab.page.accepts(p),
                |raw| tab.page.parse(raw, &owner.handle),
            )? {
                tab.loading = false;
                tab.people = rows;
                tab.progress = if tab.people.is_empty() {
                    Progress::End
                } else {
                    Progress::Ready
                };
                self.cursor = self
                    .visit
                    .take()
                    .filter(|_| !tab.people.is_empty())
                    .map(|v| Cursor::new(v.web));
                ctx.request_repaint();
            }
        } else if tab.progress == Progress::Loading
            && let Some(cursor) = &mut self.cursor
        {
            tab.progress = cursor
                .poll(ctx, owner, tab)
                .map_err(|_| OWNER_CHANGED.to_owned())?;
            if matches!(
                tab.progress,
                Progress::End | Progress::Expired | Progress::Limit
            ) {
                self.cursor = None;
            }
        }
        Ok(())
    }
}

impl App {
    fn connections_owner(&self) -> Id {
        Id::new((
            "profile-people",
            &self.account.handle,
            &self.account.id,
            &self.x.profile,
        ))
    }

    fn connections_valid(&self) -> bool {
        self.signed_in()
            && self.login.scripting_allowed()
            && !self.alerts.suspended()
            && self.connections.owner == Some(self.connections_owner())
    }

    pub(super) fn open_connections(&mut self, handle: &str, kind: Kind) {
        let Ok(page) = Destination::new(handle, kind) else {
            return;
        };
        if !self.signed_in()
            || !self.login.scripting_allowed()
            || self.alerts.suspended()
            || self.x.pane.is_some()
            || self.dialog != Dialog::None
        {
            return;
        }
        let current = self.profile_handle();
        if !current.is_some_and(|name| name.eq_ignore_ascii_case(handle)) {
            return;
        }
        if self.desk == Desk::Connections
            && self.connections_valid()
            && self
                .connections
                .active
                .as_ref()
                .is_some_and(|tab| tab.page == page)
        {
            return;
        }
        if !self.connections_valid() || self.desk != Desk::Connections {
            self.connections = Connections {
                owner: Some(self.connections_owner()),
                ..Default::default()
            };
        }
        self.error = None;
        self.connections.switch(page);
        self.workspace(Desk::Connections);
    }

    pub(super) fn find_connection(&mut self) {
        if self.connections_valid()
            && let Some(tab) = &mut self.connections.active
        {
            tab.list.find();
        }
    }

    pub(super) fn connection_shortcut(&mut self, ctx: &Context) -> bool {
        self.desk == Desk::Connections
            && self.x.pane.is_none()
            && self.connections_valid()
            && !Popup::is_any_open(ctx)
            && ctx.input(|i| i.focused && i.viewport().minimized != Some(true))
            && self
                .connections
                .active
                .as_mut()
                .is_some_and(|tab| tab.list.shortcut(ctx))
    }

    pub(super) fn poll_connections(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if self.connections.owner.is_none() {
            return;
        }
        if !self.connections_valid() {
            self.connections = Default::default();
            return;
        }
        if self
            .connections
            .cursor
            .as_ref()
            .is_some_and(|c| c.idle(ctx))
        {
            self.connections.cursor = None;
            if let Some(tab) = &mut self.connections.active {
                tab.retire();
            }
        }
        if self.desk != Desk::Connections
            || self.x.pane.is_some()
            || self.dialog != Dialog::None
            || !ctx.input(|i| i.focused && i.viewport().minimized != Some(true))
        {
            if let Some(visit) = &mut self.connections.visit {
                visit.pause();
            }
            return;
        }
        let Some(web) = self.x.surface.as_ref() else {
            return;
        };
        if let Err(error) = self.connections.poll(ctx, frame, web, &self.account) {
            if error == OWNER_CHANGED {
                self.alerts.suspend();
                self.connections = Default::default();
            } else if let Some(tab) = &mut self.connections.active {
                self.connections.visit = None;
                tab.retire();
                tab.error = Some(error);
            }
        }
    }

    pub(super) fn connections_page(&mut self, ui: &mut Ui, area: Rect) {
        if !self.connections_valid() || self.connections.active.is_none() {
            centered(
                ui,
                area.center(),
                "Open Home to verify your X account.",
                16.,
                false,
                GREY,
            );
            if pill(
                ui,
                Rect::from_center_size(area.center() + vec2(0., 49.), vec2(128., 36.)),
                "Back",
                false,
            ) {
                self.leave_workspace();
            }
            return;
        }
        let Some(tab) = &mut self.connections.active else {
            return;
        };
        let model = ViewModel {
            handle: tab.page.handle(),
            kind: tab.page.kind(),
            people: &tab.people,
            loading: tab.loading,
            error: tab.error.as_deref(),
            progress: tab.progress,
        };
        if let Some(action) = tab.list.show(ui, area, &mut self.media, model) {
            self.connection_action(action);
        }
    }

    fn connection_action(&mut self, action: Action) {
        if !self.connections_valid() || self.x.pane.is_some() || self.dialog != Dialog::None {
            return;
        }
        let Some(tab) = &mut self.connections.active else {
            return;
        };
        match action {
            Action::Back => self.leave_workspace(),
            Action::Refresh => self.connections.refresh(),
            Action::Switch(kind) => {
                let handle = tab.page.handle().to_owned();
                self.open_connections(&handle, kind);
            }
            Action::More
                if !tab.loading
                    && matches!(
                        tab.progress,
                        Progress::Ready | Progress::Resample | Progress::Retry
                    ) =>
            {
                tab.progress = if self
                    .connections
                    .cursor
                    .as_mut()
                    .is_some_and(|c| c.start(&self.ctx, tab.progress))
                {
                    Progress::Loading
                } else {
                    Progress::Expired
                };
            }
            Action::Open(handle) if tab.people.iter().any(|p| p.author.handle == handle) => {
                self.discover_target(&format!("/{handle}"))
            }
            _ => (),
        }
        self.ctx.request_repaint();
    }

    pub(super) fn connections_sidebar(&mut self, ui: &mut Ui, rail: Rect) {
        if !self.connections_valid() {
            return;
        }
        let Some(tab) = self.connections.active.as_ref() else {
            return;
        };
        let left = rail.left() + 22.;
        let width = rail.width() - 44.;
        let card = rect(left, 38., width, 149.);
        border(ui, card, 17, LINE);
        let profile = if tab.page.handle().eq_ignore_ascii_case(&self.account.handle) {
            self.x.own_profile.as_ref()
        } else {
            self.x.author_profile.as_ref()
        };
        let fallback = reader::public_profile(tab.page.handle());
        let who = profile
            .filter(|p| p.author.handle.eq_ignore_ascii_case(tab.page.handle()))
            .map_or(&fallback, |p| &p.author);
        avatar(ui, &mut self.media, who, pos2(left + 43., 84.), 52.);
        text(
            ui,
            left + 83.,
            72.,
            elide(ui, &who.name, 16., true, width - 97.),
            16.,
            true,
            INK,
        );
        text(
            ui,
            left + 83.,
            95.,
            elide(ui, &format!("@{}", who.handle), 14., false, width - 97.),
            14.,
            false,
            GREY,
        );
        if pill(
            ui,
            rect(left + 17., 127., width - 34., 38.),
            "Back to profile",
            false,
        ) {
            self.leave_workspace();
        }
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;
    use serde_json::json;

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
        app
    }

    // Supply the result directly to the native importer. No WebKit surface,
    // account polling or real notification center is created by these tests.
    fn import_profile(app: &mut App, handle: &str, root: bool) {
        let pane = if root {
            Pane::Feed {
                source: Source::Profile,
                append: false,
            }
        } else {
            let pane = app.x.pane.clone().unwrap();
            assert_eq!(
                pane,
                Pane::Author {
                    handle: handle.into(),
                    append: false
                }
            );
            pane
        };
        let id = match handle {
            "reader" => "7",
            "artist" => "21",
            _ => "30",
        };
        let page = zitter_api::account::parse_snapshot(
            &json!({
                "path":format!("/{handle}"), "account":{"handle":"reader","name":"Reader","id":"7"},
                "profile":{"handle":handle,"name":handle,"bio":format!("Bio of {handle}"),
                    "following":"3 Following","followers":"2 Followers"},
                "posts":[{"id":format!("{id}1"),"author":{"id":id,"handle":handle,"name":handle},
                    "text":format!("Post by {handle}"),"created_at":"2024-05-16T11:00:00Z",
                    "likes":0,"reposts":0}]
            })
            .to_string(),
        )
        .unwrap();
        app.import_page(pane, page, false).unwrap();
        assert_eq!(app.desk, Desk::Feed);
        assert_eq!(app.profile_handle(), Some(handle));
        assert!(app.x.pane.is_none() && app.x.surface.is_none() && app.browser_requests.is_empty());
    }

    fn load_tab(app: &mut App, handle: &str, kind: Kind, person: &str) {
        let tab = app.connections.active.as_mut().unwrap();
        assert!(tab.loading && tab.people.is_empty());
        assert_eq!(tab.page, Destination::new(handle, kind).unwrap());
        let slug = if kind == Kind::Following {
            "following"
        } else {
            "followers"
        };
        let raw = json!({
            "path":format!("/{handle}/{slug}"),"handle":"reader","empty":false,
            "rows":[{"handle":person,"name":format!("Profile of {person}")}]
        })
        .to_string();
        tab.people = tab.page.parse(&raw, "reader").unwrap().unwrap();
        tab.loading = false;
    }

    fn assert_cached(app: &App, handle: &str, kind: Kind, person: &str) {
        assert_eq!(app.desk, Desk::Connections);
        assert!(app.connections_valid());
        let tab = app.connections.active.as_ref().unwrap();
        assert_eq!(tab.page, Destination::new(handle, kind).unwrap());
        assert_eq!(tab.people.len(), 1);
        assert_eq!(tab.people[0].author.handle, person);
        assert!(!tab.loading && tab.progress == Progress::Expired);
        assert!(app.connections.cursor.is_none() && app.connections.visit.is_none());
        assert!(app.browser_requests.is_empty() && app.x.pane.is_none() && app.job.is_none());
    }

    fn frame(app: &mut App, key: Option<Key>) -> Vec<String> {
        let area = rect(0., 0., 550., 600.);
        let input = RawInput {
            screen_rect: Some(area),
            focused: true,
            events: key
                .into_iter()
                .flat_map(|key| {
                    [true, false].map(|pressed| Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    })
                })
                .collect(),
            ..Default::default()
        };
        app.ctx
            .clone()
            .run(input, |ctx| {
                app.shortcuts(ctx);
                if app.desk == Desk::Connections {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        app.connections_page(ui, area);
                    });
                }
            })
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some(t.galley.text().into()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn back_from_a_person_restores_both_cached_lists_then_the_own_profile() {
        let mut app = app();
        import_profile(&mut app, "reader", true);
        assert_eq!(app.view, View::Profile);
        app.selected = Some(0);
        app.sort = Sort::Popular;
        app.open_connections("reader", Kind::Followers);
        load_tab(&mut app, "reader", Kind::Followers, "artist");
        app.connection_action(Action::Switch(Kind::Following));
        load_tab(&mut app, "reader", Kind::Following, "poet");
        app.connection_action(Action::Switch(Kind::Followers));
        assert_cached(&app, "reader", Kind::Followers, "artist");
        frame(&mut app, Some(Key::J));
        frame(&mut app, Some(Key::Enter));
        import_profile(&mut app, "artist", false);
        assert_eq!(app.view, View::Results);
        frame(&mut app, Some(Key::Escape));
        assert_cached(&app, "reader", Kind::Followers, "artist");
        app.connection_action(Action::Switch(Kind::Following));
        assert_cached(&app, "reader", Kind::Following, "poet");
        frame(&mut app, Some(Key::Escape));
        assert_eq!(app.desk, Desk::Feed);
        assert_eq!(app.view, View::Profile);
        assert_eq!(app.source, Source::Profile);
        assert_eq!(app.selected, Some(0));
        assert_eq!(app.sort, Sort::Popular);
        assert_eq!(app.posts[0].text, "Post by reader");
        assert_eq!(
            app.x.own_profile.as_ref().unwrap().bio.as_deref(),
            Some("Bio of reader")
        );
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn nested_profiles_restore_each_list_then_explore_then_home() {
        let mut app = app();
        let home_posts = app.posts.len();
        app.open_discover("artist", actions::SearchTab::People);
        app.discover_target("/artist");
        import_profile(&mut app, "artist", false);
        let mut reply = app.posts[0].clone();
        reply.id = "212".into();
        reply.text = "A reply by artist".into();
        app.install_profile_tab(
            profile_tabs::Tab::Replies,
            Page {
                posts: vec![reply],
                next: None,
            },
            false,
            None,
        );
        app.open_connections("artist", Kind::Followers);
        load_tab(&mut app, "artist", Kind::Followers, "reader");
        // Even a link to the signed-in reader must preserve the list below.
        app.connection_action(Action::Open("reader".into()));
        import_profile(&mut app, "reader", false);
        app.open_connections("reader", Kind::Following);
        load_tab(&mut app, "reader", Kind::Following, "poet");
        app.connection_action(Action::Open("poet".into()));
        import_profile(&mut app, "poet", false);
        for (who, kind, person) in [
            ("reader", Kind::Following, "poet"),
            ("artist", Kind::Followers, "reader"),
        ] {
            app.back();
            assert_cached(&app, who, kind, person);
            app.connection_action(Action::Back);
            assert_eq!(app.desk, Desk::Feed);
            assert_eq!(app.profile_handle(), Some(who));
            if who == "artist" {
                assert_eq!(app.profile_tab(), profile_tabs::Tab::Replies);
                assert_eq!(app.posts[0].text, "A reply by artist");
                app.choose_profile_tab(profile_tabs::Tab::Posts, Sort::Following);
                assert!(app.x.pane.is_none());
            }
            assert_eq!(app.posts[0].text, format!("Post by {who}"));
        }
        assert_eq!(
            app.x.author_profile.as_ref().unwrap().author.handle,
            "artist"
        );
        app.back();
        assert_eq!(app.desk, Desk::Discover);
        assert_eq!(app.search_tab, actions::SearchTab::People);
        app.leave_workspace();
        assert_eq!(app.desk, Desk::Feed);
        assert_eq!(app.view, View::Timeline);
        assert_eq!(app.posts.len(), home_posts);
        assert!(app.x.pane.is_none() && app.x.surface.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn choosing_home_from_a_list_forgets_covered_explore_results() {
        let mut app = app();
        app.open_discover("artist", actions::SearchTab::People);
        app.discover_target("/artist");
        import_profile(&mut app, "artist", false);
        app.open_connections("artist", Kind::Followers);
        load_tab(&mut app, "artist", Kind::Followers, "reader");

        app.navigate(View::Timeline);
        assert_eq!(app.desk, Desk::Feed);
        assert_eq!(app.view, View::Timeline);
        assert!(app.x.pane.is_none());
        app.discover_target("/poet");
        import_profile(&mut app, "poet", false);
        app.back();
        assert_eq!(app.desk, Desk::Feed);
        assert_eq!(app.view, View::Timeline);
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn revoked_consent_or_changed_identity_blocks_cached_rows_and_queued_navigation() {
        for change in 0..4 {
            let mut app = app();
            import_profile(&mut app, "reader", true);
            app.open_connections("reader", Kind::Followers);
            load_tab(&mut app, "reader", Kind::Followers, "artist");
            app.connection_action(Action::Open("artist".into()));
            import_profile(&mut app, "artist", false);
            match change {
                0 => app.login = Default::default(),
                1 => app.account.id = "8".into(),
                2 => app.x.profile = Some("other".into()),
                _ => app.alerts.suspend(),
            }
            app.back();
            assert!(!app.connections_valid());
            let labels = frame(&mut app, None);
            assert!(!labels.iter().any(|s| s.contains("artist")));
            app.connection_action(Action::Open("artist".into()));
            assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        }
    }
}
