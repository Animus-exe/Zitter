//! Only the foreground profile may request a timeline. Keep the last
//! successful result on screen until the target and owner both match.
use super::*;
use zitter_api::account::Profile;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(crate) enum Tab {
    #[default]
    Posts,
    Replies,
    Media,
    Likes,
}

impl Tab {
    fn suffix(self) -> &'static str {
        match self {
            Self::Posts => "",
            Self::Replies => "with_replies",
            Self::Media => "media",
            Self::Likes => "likes",
        }
    }

    pub(super) fn accepts(self, path: &str, target: &str, owner: &str) -> bool {
        if self == Self::Posts {
            // Posts lives at the canonical profile path, without a suffix.
            return path.strip_prefix('/').is_some_and(|name| {
                !name.contains('/')
                    && !name.eq_ignore_ascii_case("home")
                    && name.eq_ignore_ascii_case(target)
                    && zitter_api::account::valid_path(path)
            });
        }
        zitter_api::account::profile_tab(path).is_some_and(|(handle, name)| {
            name == self.suffix()
                && handle.eq_ignore_ascii_case(target)
                && (self != Self::Likes || owner.eq_ignore_ascii_case(target))
        })
    }

    fn path(self, handle: &str, owner: &str) -> Option<String> {
        let path = match self {
            Self::Posts => format!("/{handle}"),
            _ => format!("/{handle}/{}", self.suffix()),
        };
        self.accepts(&path, handle, owner).then_some(path)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn loading(self) -> &'static str {
        match self {
            Self::Posts => "Loading posts",
            Self::Replies => "Loading replies",
            Self::Media => "Loading media",
            Self::Likes => "Loading your Likes",
        }
    }

    pub(super) fn empty(self) -> (&'static str, &'static str) {
        match self {
            Self::Posts => ("No posts visible", "Refresh to check this profile again."),
            Self::Replies => (
                "No replies visible",
                "X hasn’t shown posts or replies here yet.",
            ),
            Self::Media => ("No media visible", "Photos, videos and GIFs appear here."),
            Self::Likes => ("No Likes visible", "Only you can see the posts you like."),
        }
    }
}

#[derive(Default)]
pub(super) struct Tabs {
    active: Tab,
    // Posts and Popular are different presentations of the same page.
    requested_sort: Sort,
    // The current tab lives in App::posts, so the usual thread, paging
    // and keyboard paths all use exactly the same selection.
    pages: HashMap<Tab, Page>,
}

impl Tabs {
    pub(super) fn posts_mut(&mut self) -> impl Iterator<Item = &mut Post> {
        self.pages.values_mut().flat_map(|page| &mut page.posts)
    }
}

impl App {
    /// The user chose to check a publication. Fetch the requested account
    /// timeline once, even when it is already selected or was cached.
    #[cfg(target_os = "macos")]
    pub(crate) fn check_my_publications(&mut self, reply: bool) {
        let tab = if reply { Tab::Replies } else { Tab::Posts };
        if self.dialog != Dialog::None || self.x.pane.is_some() {
            return;
        }
        let handle = self.account.handle.clone();
        let Some(path) = tab.path(&handle, &handle).filter(|_| self.thread_session()) else {
            self.notify("Verify your account on Home before checking your posts.");
            return;
        };
        if self.desk == Desk::Chat && self.chat.protects_draft() {
            self.notify("Finish your message before checking your posts.");
            return;
        }
        self.cache.remove(&Source::Profile);
        if self.select_feed(View::Profile) {
            // No previous profile rows to park. In particular, don't
            // create a phantom empty Posts page on a first visit to Replies.
            self.x.own_tabs = Tabs {
                active: tab,
                ..Default::default()
            };
        }
        self.x.own_tabs.pages.remove(&tab);
        self.request_profile_tab(tab, handle, path, Sort::Following);
    }

    pub(super) fn profile_handle(&self) -> Option<&str> {
        match self.view {
            View::Profile => Some(&self.account.handle),
            View::Results => self.lookup.strip_prefix('@'),
            _ => None,
        }
    }

    pub(super) fn live_profile(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.signed_in()
                && self.login.scripting_allowed()
                && !self.alerts.suspended()
                && self.desk == Desk::Feed
                && self.profile_handle().is_some()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    pub(super) fn profile_tab(&self) -> Tab {
        if !self.signed_in() {
            return Tab::Posts;
        }
        match self.view {
            View::Profile => self.x.own_tabs.active,
            View::Results if self.lookup.starts_with('@') => self.x.author_tabs.active,
            _ => Tab::Posts,
        }
    }

    pub(super) fn list_sort(&self) -> Sort {
        match self.profile_tab() {
            Tab::Posts => self.sort,
            Tab::Media | Tab::Replies | Tab::Likes => Sort::ProfileActivity,
        }
    }

    fn profile_tabs_mut(&mut self) -> &mut Tabs {
        if self.view == View::Profile {
            &mut self.x.own_tabs
        } else {
            &mut self.x.author_tabs
        }
    }

    pub(super) fn choose_profile_tab(&mut self, tab: Tab, sort: Sort) {
        if !self.live_profile() || self.x.pane.is_some() || self.dialog != Dialog::None {
            return;
        }
        if tab == Tab::Likes
            && self
                .profile_handle()
                .is_none_or(|s| !s.eq_ignore_ascii_case(&self.account.handle))
        {
            return;
        }
        if tab != self.profile_tab() {
            let Some(page) = self.profile_tabs_mut().pages.remove(&tab) else {
                self.load_profile_tab(tab, sort);
                return;
            };
            self.install_profile_tab(tab, page, false, None);
        }
        self.sort = sort;
        self.reset_selection();
    }

    pub(super) fn read_profile_tab(&mut self, tab: Tab) {
        self.load_profile_tab(tab, Sort::Following);
    }

    fn load_profile_tab(&mut self, tab: Tab, sort: Sort) {
        if !self.live_profile() || self.x.pane.is_some() {
            return;
        }
        let Some(handle) = self.profile_handle().map(str::to_owned) else {
            return;
        };
        if let Some(path) = tab.path(&handle, &self.account.handle) {
            self.request_profile_tab(tab, handle, path, sort);
        }
    }

    fn request_profile_tab(&mut self, tab: Tab, handle: String, path: String, sort: Sort) {
        self.profile_tabs_mut().requested_sort = sort;
        self.open_account(
            Pane::ProfileTab {
                handle,
                tab,
                append: false,
            },
            Ok(format!("https://x.com{path}")),
        );
    }

    pub(super) fn install_profile_tab(
        &mut self,
        tab: Tab,
        page: Page,
        append: bool,
        profile: Option<Profile>,
    ) {
        if let Some(p) = profile {
            if p.author.handle.eq_ignore_ascii_case(&self.account.handle) {
                self.x.own_profile = Some(p);
            } else {
                self.x.author_profile = Some(p);
            }
        }
        if self.profile_tab() != tab {
            let previous = Page {
                posts: std::mem::take(&mut self.posts),
                next: self.next.take(),
            };
            let tabs = self.profile_tabs_mut();
            tabs.pages.insert(tabs.active, previous);
            tabs.active = tab;
            self.sort = std::mem::take(&mut tabs.requested_sort);
            self.query.clear();
        }
        self.set_page(page, append);
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use zitter_api::account::{Snapshot, parse_snapshot};

    fn row(id: &str, author: &str) -> Value {
        json!({"id":id, "text":format!("Full post {id}"),
            "author":{"name":author,"handle":author},"likes":11,"replies":2,
            "created_at":"2026-06-10T00:00:00Z"})
    }

    fn page(path: &str, posts: Vec<Value>) -> Snapshot {
        let handle = path.trim_start_matches('/').split('/').next().unwrap();
        let mut data = json!({"account":{"handle":"reader","id":"7"},"path":path,"posts":posts});
        if !path.contains("/status/") {
            data["profile"] =
                json!({"handle":handle, "name":"Profile", "followers":"19 Followers"});
        }
        parse_snapshot(&data.to_string()).unwrap()
    }

    fn accept(app: &mut App, snapshot: Snapshot) {
        app.import_page(app.x.pane.clone().unwrap(), snapshot, false)
            .unwrap();
        assert!(app.x.pane.is_none());
    }

    fn own() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.login.grant_for_test(false);
        app.navigate(View::Profile);
        accept(&mut app, page("/reader", vec![row("1", "reader")]));
        app
    }

    #[test]
    fn check_reply_skips_the_cached_profile_and_keeps_home_for_back_navigation() {
        let mut app = own();
        let mut home = app.posts[0].clone();
        home.id = "12".into();
        app.cache.insert(
            Source::Home,
            Page {
                posts: vec![home],
                next: Some("visible".into()),
            },
        );
        app.navigate(View::Timeline);
        assert_eq!(app.cache[&Source::Profile].posts[0].id, "1");
        app.check_my_publications(true);
        assert_eq!(app.view, View::Profile);
        assert_eq!(app.profile_tab(), Tab::Replies);
        assert!(app.posts.is_empty());
        assert!(!app.cache.contains_key(&Source::Profile));
        assert_eq!(app.cache[&Source::Home].posts[0].id, "12");
        let requested = app.x.pane.clone().unwrap();
        assert!(requested.accepts("/reader/with_replies", "reader"));
        assert!(!requested.accepts("/reader", "reader"));
        app.check_my_publications(false);
        assert_eq!(app.x.pane.as_ref(), Some(&requested));
        accept(
            &mut app,
            page("/reader/with_replies", vec![row("21", "reader")]),
        );
        assert!(!app.x.own_tabs.pages.contains_key(&Tab::Posts));
        app.choose_profile_tab(Tab::Posts, Sort::Popular);
        let pane = app.x.pane.as_ref().unwrap();
        assert!(pane.accepts("/READER", "reader"));
        for invalid in [
            "/reader/",
            "/reader/likes",
            "/reader/status/21",
            "/writer",
            "/home",
        ] {
            assert!(!pane.accepts(invalid, "reader"));
        }
        accept(&mut app, page("/reader", vec![row("22", "reader")]));
        assert_eq!(app.profile_tab(), Tab::Posts);
        assert_eq!(app.sort, Sort::Popular);
        assert_eq!(app.posts[0].id, "22");
        app.navigate(View::Timeline);
        assert_eq!(app.posts[0].id, "12");
        assert_eq!(app.next.as_deref(), Some("visible"));
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn check_post_refreshes_the_active_tab_and_ignores_cached_tab_contents() {
        let mut app = own();
        app.query = "stale".into();
        app.sort = Sort::Popular;
        app.check_my_publications(false);
        assert!(app.query.is_empty() && app.sort == Sort::Following);
        assert!(app.x.pane.as_ref().unwrap().accepts("/reader", "reader"));
        accept(&mut app, page("/reader", vec![row("2", "reader")]));
        assert_eq!(app.posts[0].id, "2");
        app.check_my_publications(true);
        accept(
            &mut app,
            page("/reader/with_replies", vec![row("3", "reader")]),
        );
        assert_eq!(app.x.own_tabs.pages[&Tab::Posts].posts[0].id, "2");
        app.check_my_publications(false);
        assert!(!app.x.own_tabs.pages.contains_key(&Tab::Posts));
        assert_eq!(app.posts[0].id, "3");
        accept(&mut app, page("/reader", vec![row("4", "reader")]));
        assert_eq!(app.posts[0].id, "4");
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn checking_publications_never_displaces_a_modal_or_uses_a_changed_session() {
        let mut app = own();
        app.dialog = Dialog::Editor;
        app.check_my_publications(true);
        assert!(app.x.pane.is_none() && app.dialog == Dialog::Editor);
        app.dialog = Dialog::None;
        app.x.profile = Some("changed".into());
        app.check_my_publications(false);
        assert!(app.x.pane.is_none());
        app.x.profile = None;
        app.alerts.suspend();
        app.check_my_publications(true);
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        assert_eq!(app.posts[0].id, "1");
    }

    #[test]
    fn reply_conversation_back_and_cached_tabs_preserve_profile_and_order() {
        let mut app = own();
        app.store.data.filters.no_replies = true;
        app.choose_profile_tab(Tab::Replies, Sort::Following);
        assert_eq!(app.posts[0].id, "1");
        let mut reply = row("21", "reader");
        reply["reply_to"] = json!("1");
        accept(&mut app, page("/Reader/with_replies", vec![reply.clone()]));
        assert_eq!(app.profile_tab(), Tab::Replies);
        assert_eq!(
            app.store
                .data
                .list(&app.posts, None, app.view, app.list_sort(), "")
                .len(),
            1
        );
        let append = Pane::ProfileTab {
            handle: "reader".into(),
            tab: Tab::Replies,
            append: true,
        };
        let mut continuation = page(
            "/reader/with_replies",
            vec![reply.clone(), row("18", "reader")],
        );
        continuation.profile = None;
        app.import_page(append.clone(), continuation, false)
            .unwrap();
        app.lookup("https://x.com/reader/status/21".into(), false);
        accept(
            &mut app,
            page("/reader/status/21", vec![row("23", "writer"), reply]),
        );
        assert_eq!(app.view, View::Thread);
        assert_eq!(app.posts[0].id, "21");
        app.lookup("https://x.com/writer/status/23".into(), false);
        accept(
            &mut app,
            page("/writer/status/23", vec![row("23", "writer")]),
        );
        app.back();
        assert_eq!(app.posts[0].id, "21");
        app.back();
        assert_eq!(app.profile_tab(), Tab::Replies);
        assert_eq!(app.posts[1].id, "18");
        app.choose_profile_tab(Tab::Posts, Sort::Popular);
        assert_eq!(app.posts[0].id, "1");
        assert!(
            app.import_page(
                append,
                page("/reader/with_replies", vec![row("3", "reader")]),
                false
            )
            .is_err()
        );
        app.choose_profile_tab(Tab::Replies, Sort::Following);
        assert_eq!(app.posts.len(), 2);
        assert!(app.x.pane.is_none());
        app.refresh(false);
        assert!(
            app.x
                .pane
                .as_ref()
                .unwrap()
                .accepts("/reader/with_replies", "reader")
        );
    }

    #[test]
    fn likes_are_private_and_return_to_the_original_profile_after_an_author_visit() {
        let mut app = own();
        app.choose_profile_tab(Tab::Likes, Sort::Following);
        let mut post = row("42", "writer");
        post["liked"] = json!(true);
        accept(&mut app, page("/reader/likes", vec![post]));
        assert!(app.liked.contains("42"));
        app.discover_target("/writer");
        accept(&mut app, page("/writer", vec![row("42", "writer")]));
        app.choose_profile_tab(Tab::Likes, Sort::Following);
        assert!(app.x.pane.is_none());
        let pane = Pane::ProfileTab {
            handle: "writer".into(),
            tab: Tab::Likes,
            append: false,
        };
        assert!(!pane.accepts("/writer/likes", "reader"));
        app.choose_profile_tab(Tab::Replies, Sort::Following);
        accept(
            &mut app,
            page("/writer/with_replies", vec![row("44", "writer")]),
        );
        app.discover_target("/writer/status/44");
        accept(
            &mut app,
            page("/writer/status/44", vec![row("44", "writer")]),
        );
        app.back();
        assert_eq!(app.profile_tab(), Tab::Replies);
        app.choose_profile_tab(Tab::Posts, Sort::Following);
        assert!(app.x.pane.is_none());
        assert_eq!(app.posts[0].id, "42");
        app.back();
        assert_eq!(app.profile_tab(), Tab::Likes);
        assert_eq!(app.posts[0].id, "42");
    }

    #[test]
    fn grid_opens_original_without_overwriting_full_body_or_totals() {
        let mut app = own();
        let id = "2006696907371447506";
        app.posts[0].id = id.to_owned();
        app.choose_profile_tab(Tab::Media, Sort::Following);
        let grid=parse_snapshot(&json!({"account":{"handle":"reader","id":"7"},"path":"/reader/media",
            "profile":{"handle":"reader"},"posts":[],
            "tiles":[{"handle":"reader","id":id,"caption":"Caption only","photos":["https://pbs.twimg.com/media/demo.jpg?name=small"]}]}).to_string()).unwrap();
        assert!(grid.media_tiles.contains(id));
        accept(&mut app, grid);
        assert_eq!(app.profile_tab(), Tab::Media);
        assert_eq!(app.x.own_tabs.pages[&Tab::Posts].posts[0].likes, 11);
        app.lookup(format!("https://x.com/reader/status/{id}"), false);
        accept(
            &mut app,
            page(&format!("/reader/status/{id}"), vec![row(id, "reader")]),
        );
        assert!(app.posts[0].photos.is_empty());
        assert_eq!(app.posts[0].likes, 11);
        assert_eq!(app.posts[0].text, format!("Full post {id}"));
        app.back();
        assert_eq!(app.profile_tab(), Tab::Media);
        app.choose_profile_tab(Tab::Posts, Sort::Following);
        assert_eq!(app.posts[0].text, "Full post 1");
        assert!(app.posts[0].photos.is_empty());
    }

    #[test]
    fn empty_tab_and_failed_or_stale_observations_do_not_discard_posts() {
        let mut app = own();
        app.choose_profile_tab(Tab::Replies, Sort::Following);
        let pane = app.x.pane.clone().unwrap();
        assert!(
            app.import_page(pane.clone(), page("/writer/with_replies", vec![]), false)
                .is_err()
        );
        let mut partial = page("/reader/with_replies", vec![row("22", "reader")]);
        partial.profile = None;
        assert!(app.import_page(pane.clone(), partial, false).is_err());
        assert_eq!(app.posts[0].id, "1");
        accept(&mut app, page("/reader/with_replies", vec![]));
        assert!(app.posts.is_empty() && app.next.is_none());
        app.navigate(View::Timeline);
        app.navigate(View::Profile);
        assert!(app.x.pane.is_none());
        assert_eq!(app.profile_tab(), Tab::Replies);
        app.choose_profile_tab(Tab::Posts, Sort::Following);
        assert_eq!(app.posts[0].id, "1");
        app.alerts.suspend();
        assert!(
            app.import_page(pane, page("/reader/with_replies", vec![]), false)
                .is_err()
        );
        app.choose_profile_tab(Tab::Likes, Sort::Following);
        assert!(app.x.pane.is_none());
    }
}
