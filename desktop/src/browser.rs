//! Local reading list, retaining access to the legacy browser.json library.
//! This workspace is never a signed-in account.
use super::*;
use actions::Service;

#[derive(Default)]
pub(crate) struct FeedState {
    pub pasted: HashSet<String>,
    pub editing: bool,
}

impl App {
    pub(crate) fn browser(&self) -> bool {
        matches!(self.session, Session::Browser)
    }

    pub(crate) fn enter_browser(&mut self, mut store: Store) {
        let who = Author {
            id: String::new(),
            name: "Reading list".into(),
            handle: String::new(),
            avatar: None,
            verified: false,
        };
        store.save();
        self.enter(Session::Browser, who, Some(store), vec![]);
        self.keyed = false;
        self.handles = self.store.data.handles.join(", ");
        if !self.handles.is_empty() {
            self.posts = self
                .store
                .data
                .snapshot
                .as_ref()
                .map(Snapshot::restore)
                .unwrap_or_default();
            self.load_browser_feed(self.handles.clone());
        }
    }

    pub(crate) fn load_browser_feed(&mut self, input: String) {
        let handles = match reader::handles(&input) {
            Ok(handles) => handles,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        if self.dialog == Dialog::Account {
            self.close_dialog();
            self.navigate(View::Timeline);
        }
        self.run(Request::Feed, async move {
            let (page, failed) = Reader::Public.page(Source::Home, &handles, None).await?;
            Ok(Update::BrowserFeed(handles, page, failed))
        });
    }

    pub(crate) fn apply_browser_feed(&mut self, handles: Vec<String>, public: Vec<Post>) {
        self.store.data.handles = handles;
        self.handles = self.store.data.handles.join(", ");
        self.browser_feed.editing = false;
        // Snapshot only the public provider response. Pasted content stays
        // in memory except when a user explicitly bookmarks or drafts with it.
        self.store.data.snapshot = (!public.is_empty()).then(|| Snapshot::capture(&public));
        self.store.save();
        self.posts
            .retain(|p| self.browser_feed.pasted.contains(&p.id));
        self.posts.extend(
            public
                .into_iter()
                .filter(|p| !self.browser_feed.pasted.contains(&p.id)),
        );
        self.reset_selection();
    }

    pub(crate) fn open_browser_url(&mut self, target: Result<String, String>) {
        match target {
            Ok(url) if url.starts_with("https://x.com/") => {
                self.close_dialog();
                self.open_external(&url);
            }
            Ok(_) => self.error = Some("Choose a page on X.".into()),
            Err(msg) => self.error = Some(msg),
        }
    }

    pub(crate) fn open_browser_view(&mut self, view: View) {
        if view == View::Profile && self.store.data.browser_profile.is_empty() {
            self.dialog = Dialog::Account;
            return;
        }
        let source = if view == View::Profile {
            Source::Profile
        } else {
            Source::Mentions
        };
        self.open_browser_url(actions::feed(source, &self.store.data.browser_profile));
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn paste_posts(&mut self) {
        if !self.browser() {
            return;
        }
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeHTML, NSPasteboardTypeString};
        // Only respond to an explicit Paste posts click. Ignore unrelated
        // types and never log, persist or upload the clipboard contents.
        let board = NSPasteboard::generalPasteboard();
        let read = |kind| {
            board
                .stringForType(kind)
                .filter(|s| s.length() <= 1024 * 1024)
                .map(|s| s.to_string())
        };
        // SAFETY: These are immutable AppKit string constants.
        let (html, text) = unsafe { (read(NSPasteboardTypeHTML), read(NSPasteboardTypeString)) };
        self.import_posts(html.as_deref(), text.as_deref());
    }

    pub(crate) fn import_posts(&mut self, html: Option<&str>, text: Option<&str>) {
        if !self.browser() {
            return;
        }
        let mut incoming = match zitter_api::paste::posts(html, text) {
            Ok(posts) => posts,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let ids: HashSet<_> = incoming.iter().map(|p| p.id.as_str()).collect();
        self.browser_feed
            .pasted
            .extend(ids.iter().map(|id| id.to_string()));
        self.posts.retain(|p| !ids.contains(p.id.as_str()));
        let n = incoming.len();
        incoming.append(&mut self.posts);
        incoming.truncate(500);
        self.posts = incoming;
        let visible: HashSet<_> = self.posts.iter().map(|p| p.id.as_str()).collect();
        self.browser_feed
            .pasted
            .retain(|id| visible.contains(id.as_str()));
        self.close_dialog();
        self.navigate(View::Timeline);
        self.notify(if n == 1 {
            "1 post added".to_owned()
        } else {
            format!("{n} posts added")
        });
    }

    pub(crate) fn browser_tools(&mut self, ui: &mut Ui) {
        let empty = self.posts.is_empty() && self.store.data.handles.is_empty();
        let h = if empty { 212. } else { 61. };
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let center = area.center().x;
        let top = area.top();
        if empty {
            centered(
                ui,
                pos2(center, top + 38.),
                "Your reading list",
                24.,
                true,
                INK,
            );
            centered(
                ui,
                pos2(center, top + 74.),
                "Copy a post or its link on X, then paste it here.",
                15.,
                false,
                BODY,
            );
            centered(
                ui,
                pos2(center, top + 97.),
                "Bookmark posts to keep them after you quit.",
                14.,
                false,
                GREY,
            );
        }
        let y = top + if empty { 121. } else { 11. };
        if pill(ui, rect(center - 151., y, 148., 38.), "Open X Home", false) {
            self.service(Service::Home, None);
        }
        if pill(ui, rect(center + 5., y, 146., 38.), "Paste posts", true) {
            #[cfg(target_os = "macos")]
            self.paste_posts();
            #[cfg(not(target_os = "macos"))]
            self.ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
        }
        if !empty {
            if icon_button(
                ui,
                pos2(area.left() + 29., y + 19.),
                I::UsersRound,
                "Manage public feeds",
            ) {
                self.browser_feed.editing = !self.browser_feed.editing;
            }
            if icon_button(
                ui,
                pos2(area.right() - 29., y + 19.),
                I::Bell,
                "Desktop notifications",
            ) {
                self.show_alert_settings();
            }
        }
        if empty {
            let link = Rect::from_center_size(pos2(center, top + 185.), vec2(224., 28.));
            let response = hit(ui, link);
            centered(
                ui,
                link.center(),
                "Desktop notifications",
                14.,
                false,
                if response.hovered() { INK } else { GREY },
            );
            if response.clicked() {
                self.show_alert_settings();
            }
        }
        line(ui, area.left(), area.bottom() - 1., area.width());
        if empty || self.browser_feed.editing {
            self.browser_sources(ui);
        }
    }

    fn browser_sources(&mut self, ui: &mut Ui) {
        let saved = !self.store.data.handles.is_empty();
        let loading = self.requesting(Request::Feed);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 161.), Sense::hover());
        let x = r.left() + 24.;
        let y = r.top();
        text(ui, x, y + 29., "Public feeds", 19., true, INK);
        if saved
            && icon_button(
                ui,
                pos2(r.right() - 32., y + 29.),
                I::X,
                "Close feed settings",
            )
        {
            self.handles = self.store.data.handles.join(", ");
            self.browser_feed.editing = false;
        }
        text(
            ui,
            x,
            y + 56.,
            "Add up to eight accounts to this timeline. Your follows on X stay the same.",
            14.,
            false,
            GREY,
        );
        let entry = rect(x, y + 75., r.width() - 176., 41.);
        let action = rect(entry.right() + 12., y + 75., 116., 41.);
        if loading {
            ui.put(rect(x, y + 87., 18., 18.), Spinner::new());
            text(
                ui,
                x + 30.,
                y + 96.,
                "Loading public posts…",
                15.,
                false,
                GREY,
            );
            if pill(ui, action, "Cancel", false) {
                self.job = None;
            }
        } else {
            let edit = field(
                ui,
                entry,
                "browser-feeds",
                &mut self.handles,
                "@ESA, @rustlang",
                1,
            );
            if pill(ui, action, "Load feeds", true)
                || edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
            {
                self.load_browser_feed(self.handles.clone());
            }
        }
        text(
            ui,
            x,
            y + 135.,
            "FxTwitter receives these usernames when you load or refresh.",
            13.,
            false,
            GREY,
        );
        if saved
            && !loading
            && icon_button(
                ui,
                pos2(r.right() - 32., y + 135.),
                I::Trash2,
                "Remove public feeds and stop refreshing",
            )
        {
            self.apply_browser_feed(vec![], vec![]);
        }
        line(ui, r.left(), r.bottom() - 1., r.width());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn window() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.enter_browser(Store::temporary_account());
        app
    }

    #[test]
    fn reading_list_is_not_an_authenticated_session() {
        let mut app = window();
        for service in [Service::Notifications, Service::Chat, Service::Explore] {
            app.service(service, None);
            #[cfg(target_os = "macos")]
            {
                assert!(app.dialog == Dialog::Account);
                assert!(app.browser_requests.is_empty());
                app.close_dialog();
            }
            #[cfg(not(target_os = "macos"))]
            assert_eq!(
                app.browser_requests.last(),
                Some(&service.url(None).unwrap())
            );
            assert!(!app.signed_in());
            assert!(app.login.profile().is_none());
        }
        let n = app.browser_requests.len();
        app.open_browser_url(Ok("https://x.com.example.org/".into()));
        assert!(app.error.is_some());
        assert_eq!(app.browser_requests.len(), n);
    }

    #[test]
    fn pasted_posts_stay_local_during_public_refresh_and_are_never_cached_as_public() {
        let mut app = window();
        let url = "https://x.com/demo_user/status/124";
        app.import_posts(None, Some(url));
        app.import_posts(None, Some(url));
        assert_eq!(app.posts.len(), 1);
        let public =
            zitter_api::paste::posts(None, Some("https://x.com/other/status/567")).unwrap();
        app.apply_browser_feed(vec!["other".into()], public);
        assert_eq!(app.posts.len(), 2);
        assert_eq!(app.posts[0].id, "124");
        assert!(app.browser_requests.is_empty());
        let serialized = serde_json::to_string(&app.store.data).unwrap();
        let library: Library = serde_json::from_str(&serialized).unwrap();
        assert!(
            !serde_json::to_value(&library)
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("restore_browser")
        );
        assert!(!serialized.contains("demo_user"));
        let cached = library.snapshot.unwrap().restore();
        assert_eq!(cached.len(), 1);
        assert_eq!(cached[0].id, "567");
        app.apply_browser_feed(vec![], vec![]);
        assert_eq!(app.posts.len(), 1);
        assert!(app.store.data.snapshot.is_none());
        app.bookmark(&app.posts[0].clone());
        assert_eq!(app.store.data.saved[0].id, "124");
        app.navigate(View::Saved);
        assert!(app.view == View::Saved && app.browser_requests.is_empty());
    }

    #[test]
    fn invalid_paste_and_unknown_profile_never_contact_a_provider() {
        let mut app = window();
        app.import_posts(None, Some("https://x.com.evil.test/person/status/123"));
        assert!(app.posts.is_empty() && app.error.is_some());
        app.navigate(View::Profile);
        assert!(app.dialog == Dialog::Account);
        app.load_browser_feed("https://evil.test".into());
        assert!(app.job.is_none() && app.browser_requests.is_empty());
    }
}
