#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod account;
#[cfg(target_os = "macos")]
mod activity;
mod ancestors;
mod bookmarks;
mod browser;
#[cfg(target_os = "macos")]
mod chat;
#[cfg(target_os = "macos")]
mod column;
#[cfg(target_os = "macos")]
mod connections;
#[cfg(target_os = "macos")]
mod consent;
mod conversation;
mod desktop_notifications;
mod destinations;
#[cfg(target_os = "macos")]
mod discover;
#[cfg(target_os = "macos")]
mod emoji;
mod emoji_picker;
#[cfg(target_os = "macos")]
mod exposure;
#[cfg(target_os = "macos")]
mod follow;
mod home;
#[cfg(target_os = "macos")]
mod home_rail;
#[cfg(target_os = "macos")]
mod inbox;
mod inline_links;
#[cfg(target_os = "macos")]
mod mac_menu;
#[cfg(target_os = "macos")]
mod manual;
mod notifications;
#[cfg(target_os = "macos")]
mod paging;
#[cfg(target_os = "macos")]
mod parked_thread;
#[cfg(target_os = "macos")]
mod profile_grid;
mod profile_tabs;
mod reply_order;
#[cfg(target_os = "macos")]
mod reply_paging;
mod session;
#[cfg(target_os = "macos")]
mod welcome;
use session::{Launch, Login};
mod analytics;
mod grok;
#[cfg(target_os = "macos")]
mod native_player;
mod palette;
#[cfg(target_os = "macos")]
mod photo_editor;
mod photo_viewer;
#[cfg(target_os = "macos")]
mod photos;
mod quick_draft;
#[cfg(target_os = "macos")]
mod sharing;
#[cfg(target_os = "macos")]
mod video;
mod workspace;
use workspace::Desk;
mod card;
mod details;
mod dialogs;
mod media;
mod model;
mod style;
mod timeline;
#[cfg(target_os = "macos")]
mod webkit;

use account::{AccountView, Pane};
use chrono::Utc;
use eframe::egui::*;
use media::Media;
use model::*;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc,
    time::{Duration, Instant},
};
use style::*;
use zeroize::Zeroize;
use zitter_api::actions;
use zitter_api::{Author, FxTwitter, Page, Post, Reader, Source, TwitterApi, reader};

const ICON: &[u8] = include_bytes!("../assets/icon.png");

fn window_icon() -> IconData {
    // Finder and the Dock already use the full-resolution bundle resource.
    // An explicit empty icon leaves it in place without keeping a second
    // 1024 × 1024 RGBA copy in the viewport.
    #[cfg(target_os = "macos")]
    if std::env::current_exe().is_ok_and(|exe| {
        exe.parent()
            .and_then(|bin| bin.parent())
            .is_some_and(|contents| contents.join("Resources/Zitter.icns").is_file())
    }) {
        return IconData::default();
    }
    eframe::icon_data::from_png_bytes(ICON).expect("bundled app icon")
}

fn main() -> eframe::Result {
    desktop_notifications::install();
    let viewport = ViewportBuilder::default()
        .with_inner_size([1210., 805.])
        .with_min_inner_size([700., 600.])
        .with_icon(window_icon())
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    eframe::run_native(
        "Zitter",
        eframe::NativeOptions {
            viewport,
            centered: true,
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))),
    )
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Dialog {
    #[default]
    None,
    Account,
    Palette,
    Alerts,
    Forget,
    More,
    Filters,
    Keys,
    Feed,
    Editor,
    PostMenu,
    Link,
    Repost,
    Image,
    DeleteDraft,
}

#[derive(Clone, Copy, PartialEq)]
enum Reaction {
    Like,
    Repost,
}
enum Update {
    BrowserFeed(Vec<String>, Page, Vec<String>),
    Connected(Reader, Author, Vec<String>, Page, Vec<String>),
    Lookup(String, Page, bool),
    Page(Page, bool, Source, Vec<String>),
    Published(String),
    Reacted(String, Reaction, bool),
}
type ResultRx<T> = mpsc::Receiver<Result<T, String>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    Connect,
    Feed,
    Lookup,
}

struct NetworkJob {
    kind: Request,
    result: ResultRx<Update>,
    // Dropping the sender when the user navigates away cancels the async work.
    _cancel: tokio::sync::oneshot::Sender<()>,
}

// No network executor runs at idle. The UI is woken when the result is available.
fn worker<T: Send + 'static>(
    ctx: &Context,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> ResultRx<T> {
    let (tx, rx) = mpsc::sync_channel(1);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

#[derive(Clone, Default)]
enum Session {
    #[default]
    Demo,
    Reader(Reader),
    Browser,
    SignedIn,
}

struct App {
    #[cfg(test)]
    browser_requests: Vec<String>,
    ctx: Context,
    media: Media,
    #[cfg(target_os = "macos")]
    inline_video: Option<video::Playback>,
    #[cfg(target_os = "macos")]
    gif: video::Gif,
    store: Store,
    save_at: Option<Instant>,
    account: Author,
    session: Session,
    browser_feed: browser::FeedState,
    x: AccountView,
    x_bookmarks: bookmarks::Bookmarks,
    #[cfg(target_os = "macos")]
    manual: manual::Manual,
    #[cfg(target_os = "macos")]
    share_action: Option<sharing::Review>,
    #[cfg(target_os = "macos")]
    follow_action: Option<follow::Review>,
    login: Login,
    #[cfg(target_os = "macos")]
    welcome: Option<welcome::Welcome>,
    #[cfg(target_os = "macos")]
    menu: mac_menu::Menu,
    launch: Launch,
    alerts: notifications::Alerts,
    check_session: bool,
    preview_pending: bool,
    last_permission: Option<desktop_notifications::Status>,
    #[cfg(target_os = "macos")]
    activity: activity::Activity,
    #[cfg(target_os = "macos")]
    connections: connections::Connections,
    #[cfg(target_os = "macos")]
    chat: chat::Chat,
    #[cfg(target_os = "macos")]
    discover: discover::Discover,
    search_tab: actions::SearchTab,
    desk: Desk,
    grok_back: Desk,
    grok: grok::Grok,
    analytics: analytics::Dashboard,
    palette: palette::Palette,
    handles: String,
    api_key: String,
    keyed: bool,
    lookup: String,
    cache: HashMap<Source, Page>,
    row_heights: HashMap<Id, f32>,
    previous: Option<(View, Sort, String)>,
    details: details::Details,
    reply: timeline::Reply,
    posts: Vec<Post>,
    next: Option<String>,
    source: Source,
    restored: bool,
    liked: HashSet<String>,
    reposted: HashSet<String>,
    job: Option<NetworkJob>,
    view: View,
    sort: Sort,
    query: String,
    search_active: bool,
    focus: bool,
    selected: Option<usize>,
    scroll_to: bool,
    to_top: bool,
    dialog: Dialog,
    target: Option<Post>,
    link: Option<String>,
    photo: usize,
    edit_feed: Feed,
    edit_index: Option<usize>,
    draft: Draft,
    draft_focus: bool,
    preview: dialogs::Preview,
    #[cfg(target_os = "macos")]
    photos: photos::Photos,
    #[cfg(target_os = "macos")]
    photo_access: bool,

    confirming: bool,
    toast: Option<(String, Instant)>,
    error: Option<String>,
}
impl App {
    fn can_post(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.can_interact() && self.allow_posts()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
    fn can_publish_draft(&self, draft: &Draft) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.can_interact() && self.allow_draft(draft)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = draft;
            false
        }
    }
    fn demo(&self) -> bool {
        matches!(self.session, Session::Demo)
    }
    fn signed_in(&self) -> bool {
        matches!(self.session, Session::SignedIn)
    }
    fn new(ctx: &Context) -> Self {
        #[cfg(target_os = "macos")]
        let login = Login::open();
        #[cfg(not(target_os = "macos"))]
        let login = Login::default();
        // A browser preference or old public cache is not an X session.
        // Never restore either before the user chooses a workspace on Mac.
        #[cfg(target_os = "macos")]
        let public = Store::temporary_account();
        #[cfg(not(target_os = "macos"))]
        let public = Store::open("reader");
        let mut app = Self::with_stores(ctx, Store::open("demo"), public);
        app.login = login;
        app.launch = Launch::read();
        app.alerts.install(ctx);
        #[cfg(target_os = "macos")]
        {
            app.welcome = Some(Default::default());
            // A cancelled login has a durable erase marker. A window closed
            // after X signed in but before Home was recognized is resumable.
            // It cannot unlock a library until a fresh owner check passes.
            let verify = app.login.profile().is_some()
                && std::env::args_os().any(|a| a == "--check-session");
            // This one-shot check is only for an existing, consented login.
            // A normal start, a new sign-in or a deep link can't activate it.
            if !verify
                && matches!(app.launch, Launch::Home)
                && app.login.remembered()
                && app.login.scripting_allowed()
            {
                if std::env::args_os().any(|a| a == "--check-post") {
                    app.launch = Launch::CheckPost;
                } else if std::env::args_os().any(|a| a == "--check-reply") {
                    app.launch = Launch::CheckReply;
                } else if std::env::args_os().any(|a| a == "--check-profile") {
                    app.launch = Launch::CheckProfile;
                }
            }
            app.check_session = verify
                || matches!(
                    app.launch,
                    Launch::CheckPost | Launch::CheckReply | Launch::CheckProfile
                )
                || app.login.remembered() && std::env::args_os().any(|a| a == "--check-home");
            if app.check_session {
                app.media.check_avatars();
            }
            if verify {
                app.launch = Launch::Alerts;
                app.preview_pending = true;
                app.checkpoint("Checking saved session");
            }
            if app.login.erasing() {
                let destination = app.launch;
                app.forget_login();
                app.launch = destination;
            } else {
                app.begin_sign_in();
            }
        }
        #[cfg(not(target_os = "macos"))]
        app.launch_destination();
        app
    }
    fn with_stores(ctx: &Context, demo: Store, public: Store) -> Self {
        configure(ctx);
        let mut app = Self {
            #[cfg(test)]
            browser_requests: Vec::new(),
            ctx: ctx.clone(),
            media: Media::default(),
            #[cfg(target_os = "macos")]
            inline_video: None,
            #[cfg(target_os = "macos")]
            gif: Default::default(),
            store: demo,
            save_at: None,
            account: demo_user(),
            session: Session::Demo,
            browser_feed: Default::default(),
            x: AccountView::default(),
            x_bookmarks: Default::default(),
            #[cfg(target_os = "macos")]
            manual: Default::default(),
            #[cfg(target_os = "macos")]
            share_action: None,
            #[cfg(target_os = "macos")]
            follow_action: None,
            login: Login::default(),
            #[cfg(target_os = "macos")]
            welcome: None,
            #[cfg(target_os = "macos")]
            menu: mac_menu::Menu::default(),
            launch: Launch::Home,
            alerts: notifications::Alerts::default(),
            check_session: false,
            preview_pending: false,
            last_permission: None,
            #[cfg(target_os = "macos")]
            activity: Default::default(),
            #[cfg(target_os = "macos")]
            connections: Default::default(),
            #[cfg(target_os = "macos")]
            chat: Default::default(),
            #[cfg(target_os = "macos")]
            discover: Default::default(),
            search_tab: actions::SearchTab::Top,
            desk: Desk::Feed,
            grok_back: Desk::Feed,
            grok: Default::default(),
            analytics: Default::default(),
            palette: Default::default(),
            handles: "ESA".into(),
            api_key: String::new(),
            keyed: false,
            lookup: String::new(),
            cache: HashMap::new(),
            row_heights: HashMap::new(),
            previous: None,
            details: Default::default(),
            reply: Default::default(),
            posts: vec![],
            next: None,
            source: Source::Home,
            restored: false,
            liked: HashSet::new(),
            reposted: HashSet::new(),
            job: None,
            view: View::Timeline,
            sort: Sort::Following,
            query: String::new(),
            search_active: false,
            focus: false,
            selected: None,
            scroll_to: false,
            to_top: true,
            dialog: Dialog::None,
            target: None,
            link: None,
            photo: 0,
            edit_feed: Feed::default(),
            edit_index: None,
            draft: Draft::default(),
            draft_focus: false,
            preview: dialogs::Preview::default(),
            #[cfg(target_os = "macos")]
            photos: Default::default(),
            #[cfg(target_os = "macos")]
            photo_access: false,

            confirming: false,
            toast: None,
            error: None,
        };
        app.demo_feed();
        if !public.data.handles.is_empty() {
            app.handles = public.data.handles.join(", ");
            if public.data.restore_reader
                && let Ok(list) = reader::handles(&app.handles)
            {
                app.account = reader::public_profile(&list[0]);
                app.session = Session::Reader(Reader::Public);
                app.store = public;
                app.posts = app
                    .store
                    .data
                    .snapshot
                    .as_ref()
                    .map(Snapshot::restore)
                    .unwrap_or_default();
                app.restored = !app.posts.is_empty();
                if !app.restored {
                    app.store.data.snapshot = None;
                }
                app.refresh(false);
            }
        }
        app
    }
    fn demo_feed(&mut self) {
        self.posts = self.store.data.demo_posts.clone();
        self.posts.extend(examples());
        self.posts.retain(|p| match self.source {
            Source::Home => true,
            Source::Profile => p.author.id == "demo",
            Source::Mentions => p.text.contains("@alexm"),
        });
    }
    fn save_soon(&mut self) {
        self.save_at = Some(Instant::now() + Duration::from_millis(350));
        self.ctx.request_repaint_after(Duration::from_millis(360));
    }
    fn notify(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now() + Duration::from_secs(4)));
        self.ctx.request_repaint_after(Duration::from_secs(4));
    }
    fn navigate(&mut self, view: View) {
        if self.browser() && matches!(view, View::Profile | View::Mentions) {
            self.open_browser_view(view);
            return;
        }
        if self.select_feed(view) {
            self.refresh(false);
        }
    }
    // Only an explicit activation may reveal waiting posts. Restoring a
    // session or going Back uses navigate() and keeps its reading position.
    fn choose_feed(&mut self, view: View) {
        if view != View::Timeline || !self.reselect_home() {
            self.navigate(view);
        }
    }
    // The active tab, Home, its keyboard shortcut and the new-posts pill
    // all mean "take me to the top". Never start a refresh just to scroll.
    fn reselect_home(&mut self) -> bool {
        if !self.signed_in()
            || self.desk != Desk::Feed
            || self.view != View::Timeline
            || self.source != Source::Home
            || self.x.pane.is_some()
        {
            return false;
        }
        if self.dialog != Dialog::None || Popup::is_any_open(&self.ctx) || self.alerts.suspended() {
            return true;
        }
        self.select_feed(View::Timeline);
        if self.x.updates.new_count().is_some() {
            self.request_home();
        }
        true
    }
    // Switch local navigation and cache state first. Return true when
    // the caller needs to load a page. A direct tab request can then
    // skip loading the profile's default timeline.
    fn select_feed(&mut self, view: View) -> bool {
        let mut needs_page = false;
        #[cfg(target_os = "macos")]
        if self.desk == Desk::Connections {
            // Selecting a rail destination abandons the entire covered
            // list, unlike Back or picking a person from the list.
            self.activity = Default::default();
            self.discover = Default::default();
        }
        self.workspace(Desk::Feed);
        let src = match view {
            View::Profile => Source::Profile,
            View::Mentions => Source::Mentions,
            View::Saved | View::Drafts => self.source,
            _ => Source::Home,
        };
        let in_lookup = matches!(self.view, View::Thread | View::Results);
        if in_lookup {
            #[cfg(target_os = "macos")]
            {
                self.x.pages.cancel();
                self.x.pages.parked = None;
            }
            self.details = Default::default();
            self.previous = None;
            self.lookup.clear();
        }
        if self.requesting(Request::Lookup) || self.source != src || in_lookup {
            self.job = None;
        }
        if self.source != src || in_lookup {
            if !in_lookup {
                self.cache_current();
            }
            self.source = src;
            self.view = view;
            self.posts.clear();
            self.next = None;
            if let Some(page) = self.cache.remove(&src) {
                self.posts = page.posts;
                self.next = page.next;
                #[cfg(target_os = "macos")]
                if matches!(src, Source::Profile | Source::Mentions)
                    && self.x.pages.home.is_some()
                    && let Some(web) = &self.x.surface
                {
                    web.stage();
                }
            } else if self.demo() {
                self.demo_feed();
            } else {
                needs_page = true;
            }
        }
        self.view = view;
        self.error = None;
        self.query.clear();
        self.sort = Sort::Following;
        self.search_active = false;
        self.reset_selection();
        needs_page
    }
    fn back(&mut self) {
        #[cfg(target_os = "macos")]
        if self.details.at_list() && (self.uncover_inbox() || self.uncover_discovery()) {
            return;
        }
        if self.restore_detail() {
            return;
        }
        let (view, sort, query) =
            self.previous
                .take()
                .unwrap_or((View::Timeline, Sort::Following, String::new()));
        self.navigate(view);
        self.sort = sort;
        self.query = query;
        // egui retains each feed's scroll offset while its thread is open.
        self.to_top = false;
    }
    fn reset_selection(&mut self) {
        self.selected = None;
        self.details.thread.selection = None;
        self.to_top = true;
        self.ctx.request_repaint();
    }
    fn new_draft(&self) -> Draft {
        let brand = if self.store.data.brand.is_empty() && self.demo() {
            format!("@{}", self.account.handle)
        } else {
            self.store.data.brand.clone()
        };
        Draft::blank(brand)
    }
    fn edit(&mut self, d: Draft) {
        #[cfg(target_os = "macos")]
        {
            if self.inline_quote_busy() || self.inline_reply_busy() {
                return;
            }
            if self.signed_in() && d.quote && !d.reply && d.card.is_none() {
                self.resume_inline_quote(d);
                return;
            }
            self.close_inline_quote();
            self.clear_photos();
            if d.reply && !d.is_empty() {
                self.delay_reply_button();
            }
        }
        self.draft = d;
        self.draft_focus = true;
        self.preview = Default::default();
        self.confirming = false;
        self.dialog = Dialog::Editor;
    }
    fn quick_edit(&mut self, card: bool) {
        #[cfg(target_os = "macos")]
        if self.inline_quote_busy() || self.inline_reply_busy() {
            return;
        }
        let mut d = self.new_draft();
        let s = std::mem::take(&mut self.store.data.quick);
        if card {
            d.card = Some(s);
        } else {
            d.body = s;
        }
        if !d.is_empty() {
            self.store.data.put(&d);
            self.store.save();
        }
        self.edit(d);
    }
    fn close_dialog(&mut self) {
        if self.dialog == Dialog::Image {
            photo_viewer::reset(&self.ctx);
        }
        #[cfg(target_os = "macos")]
        if self.dialog == Dialog::Repost {
            if self.sharing_in_flight() {
                return;
            }
            self.share_action = None;
        }
        #[cfg(target_os = "macos")]
        if self.dialog == Dialog::Editor && self.manual.editor.is_some() {
            if self.review_stage() == manual::editor::Stage::Sending {
                return;
            }
            self.cancel_review();
        }
        if self.dialog == Dialog::Editor {
            #[cfg(target_os = "macos")]
            {
                self.clear_photos();
            }
            if !self.draft.is_empty() {
                self.store.data.put(&self.draft);
                self.store.save();
            }
            self.preview = Default::default();
        }
        if self.dialog == Dialog::Account {
            self.launch = Launch::Home;
            self.api_key.zeroize();
            self.ctx
                .data_mut(|d| d.remove_by_type::<text_edit::TextEditState>());
            if self.requesting(Request::Connect) {
                self.job = None;
            }
        }
        self.dialog = Dialog::None;
        self.link = None;
        self.target = None;
        self.confirming = false;
    }
    fn loading_replies(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.view == View::Thread && self.posts.len() == 1 && self.x.pages.waiting_for_replies()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
    fn remote_bookmarks(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.view == View::Saved && self.x_bookmarks.remote && self.allow_x_bookmarks()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
    fn bookmark(&mut self, post: &Post) {
        #[cfg(target_os = "macos")]
        if self.remote_bookmarks() {
            self.open_share_action(post.clone(), sharing::Kind::Bookmark);
            return;
        }
        self.save_locally(post);
    }
    fn save_locally(&mut self, post: &Post) {
        let saved = self.store.data.bookmark(post);
        self.store.save();
        self.notify(if saved && self.signed_in() && self.account.id.is_empty() {
            "Bookmarked for this session"
        } else if saved {
            "Bookmarked on this device"
        } else {
            "Removed from bookmarks"
        });
    }
    fn requesting(&self, kind: Request) -> bool {
        self.job.as_ref().is_some_and(|job| job.kind == kind)
    }
    fn run(
        &mut self,
        kind: Request,
        task: impl Future<Output = Result<Update, String>> + Send + 'static,
    ) {
        self.job = None;
        self.error = None;
        let (cancel, cancelled) = tokio::sync::oneshot::channel();
        let result = worker(&self.ctx, move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            rt.block_on(async {
                tokio::select! {
                    biased;
                    _ = cancelled => Err("Request cancelled".into()),
                    result = task => result,
                }
            })
        });
        self.job = Some(NetworkJob {
            kind,
            result,
            _cancel: cancel,
        });
    }
    fn connect(&mut self) {
        if self.requesting(Request::Connect) {
            return;
        }
        if self.browser() && !self.keyed {
            self.load_browser_feed(self.handles.clone());
            return;
        }
        let accounts = match reader::handles(&self.handles) {
            Ok(handles) => handles,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        let reader = if self.keyed {
            let result = TwitterApi::new(self.api_key.trim());
            self.api_key.zeroize();
            match result {
                Ok(s) => Reader::Keyed(s),
                Err(e) => {
                    self.error = Some(e);
                    return;
                }
            }
        } else {
            Reader::Public
        };
        self.run(Request::Connect, async move {
            let (page, failed) = reader.page(Source::Home, &accounts, None).await?;
            let who = match &reader {
                Reader::Keyed(client) => client.profile(&accounts[0]).await?,
                Reader::Public => page
                    .posts
                    .iter()
                    .find(|p| p.author.handle.eq_ignore_ascii_case(&accounts[0]))
                    .map(|p| p.author.clone())
                    .unwrap_or_else(|| reader::public_profile(&accounts[0])),
            };
            Ok(Update::Connected(reader, who, accounts, page, failed))
        });
    }
    fn switch(&mut self, session: Option<Reader>, who: Author, handles: Vec<String>) {
        let mode = session.map(Session::Reader).unwrap_or_default();
        self.enter(mode, who, None, handles);
    }
    fn enter(
        &mut self,
        session: Session,
        who: Author,
        personal: Option<Store>,
        handles: Vec<String>,
    ) {
        self.job = None;
        self.restored = false;
        self.save_at = None;
        if !matches!(session, Session::Reader(_)) {
            self.store.data.restore_reader = false;
            self.store.data.snapshot = None;
        }
        self.store.save();
        if !matches!(session, Session::SignedIn) {
            self.x = AccountView::default();
        }
        self.store = match &session {
            Session::Reader(reader) => {
                let mut store = Store::open("reader");
                store.data.restore_reader = matches!(reader, Reader::Public);
                store.data.snapshot = None;
                store.data.handles = handles;
                store.save();
                store
            }
            Session::Demo => Store::open("demo"),
            Session::Browser => personal.unwrap_or_else(Store::temporary_account),
            Session::SignedIn => personal.unwrap_or_else(Store::temporary_account),
        };
        self.ctx
            .data_mut(|data| data.remove_by_type::<text_edit::TextEditState>());
        self.ctx.memory_mut(|m| m.stop_text_input());
        self.lookup.clear();
        self.search_tab = actions::SearchTab::Top;
        self.edit_index = None;
        self.edit_feed = Feed::default();
        self.grok = Default::default();
        self.grok_back = Desk::Feed;
        self.analytics = Default::default();
        self.palette = Default::default();
        self.toast = None;
        self.confirming = false;
        self.focus = false;
        #[cfg(target_os = "macos")]
        {
            self.stop_video();
            self.gif = Default::default();
        }
        self.media.clear_session();
        self.api_key.zeroize();
        self.account = who;
        self.session = session;
        #[cfg(target_os = "macos")]
        {
            self.manual = Default::default();
            self.clear_photos();
            self.share_action = None;
            self.follow_action = None;
            self.activity = Default::default();
            self.connections = Default::default();
            self.discover = Default::default();
            self.chat = Default::default();
        }
        #[cfg(target_os = "macos")]
        if self.signed_in() {
            self.welcome = None;
        }
        self.browser_feed = Default::default();
        self.posts.clear();
        self.cache.clear();
        self.x.own_tabs = Default::default();
        self.x.author_tabs = Default::default();
        self.details = Default::default();
        self.reply = Default::default();
        self.lookup.clear();
        self.previous = None;
        self.row_heights.clear();
        inline_links::clear_expanded(&self.ctx);
        self.x_bookmarks = Default::default();
        self.liked.clear();
        self.reposted.clear();
        self.dialog = Dialog::None;
        self.next = None;
        self.error = None;
        self.draft = Draft::default();
        self.target = None;
        self.link = None;
        self.preview = Default::default();
        self.source = Source::Home;
        self.view = View::Timeline;
        self.navigate(View::Timeline);
        if self.demo() {
            self.demo_feed();
        }
    }
    fn cache_current(&mut self) {
        if self.posts.is_empty()
            && !(self.source == Source::Profile && self.x.own_profile.is_some())
        {
            return;
        }
        self.cache.insert(
            self.source,
            Page {
                posts: std::mem::take(&mut self.posts),
                next: self.next.take(),
            },
        );
    }
    fn lookup(&mut self, input: String, more: bool) {
        if self.desk != Desk::Feed {
            self.workspace(Desk::Feed);
        }
        if self.requesting(Request::Connect) || (more && self.job.is_some()) {
            return;
        }
        if self.browser() {
            let url = if let Some(id) = reader::id_from_link(&input) {
                actions::thread(&id)
            } else {
                actions::search(&input, self.search_tab)
            };
            self.open_browser_url(url);
        } else if let Some(id) = reader::id_from_link(&input) {
            if self.signed_in() {
                // A known author's canonical link also identifies an expanded
                // post whose timestamp no longer links to itself.
                if let Some(path) = input.trim().strip_prefix("https://x.com")
                    && path.ends_with(&format!("/status/{id}"))
                    && zitter_api::account::valid_path(path)
                    && !more
                {
                    self.discover_target(path);
                    return;
                }
                self.open_account(
                    Pane::Thread {
                        id: id.clone(),
                        append: more,
                    },
                    actions::thread(&id),
                );
                return;
            }
            let cursor = if more { self.next.clone() } else { None };
            self.run(Request::Lookup, async move {
                Ok(Update::Lookup(
                    input,
                    FxTwitter::new()?
                        .conversation_page(&id, cursor.as_deref())
                        .await?,
                    more,
                ))
            });
        } else if self.signed_in() {
            #[cfg(target_os = "macos")]
            if !more && let Some(id) = zitter_api::links::list_id(&input) {
                self.open_inline_target(zitter_api::links::Target::List(id));
                return;
            }
            #[cfg(target_os = "macos")]
            self.open_discover(&input, self.search_tab);
        } else if let Session::Reader(Reader::Keyed(client)) = self.session.clone() {
            let cursor = if more { self.next.clone() } else { None };
            self.run(Request::Lookup, async move {
                let page = client.search(&input, cursor.as_deref()).await?;
                Ok(Update::Lookup(input, page, more))
            });
        } else {
            self.notify("Filtering loaded posts. Paste an X post link to open a conversation.");
        }
    }
    fn refresh(&mut self, more: bool) {
        #[cfg(target_os = "macos")]
        if self.remote_bookmarks() {
            self.reload_bookmarks(more);
            return;
        }
        #[cfg(target_os = "macos")]
        if self.signed_in() && more && self.x.surface.is_some() {
            self.next_posts();
            return;
        }
        if !more && self.profile_tab() != profile_tabs::Tab::Posts {
            self.read_profile_tab(self.profile_tab());
            return;
        }
        if self.signed_in() && self.view == View::Results && self.lookup.starts_with('@') {
            let user = self.lookup.trim_start_matches('@').to_owned();
            self.discover_target(&format!("/{user}"));
            return;
        }
        if self.job.is_some() {
            return;
        }
        if matches!(self.view, View::Thread | View::Results) {
            self.lookup(self.lookup.clone(), more);
            return;
        }
        if matches!(self.view, View::Saved | View::Drafts) {
            return;
        }
        if self.browser() {
            if self.store.data.handles.is_empty() {
                self.browser_feed.editing = true;
                self.navigate(View::Timeline);
            } else {
                self.load_browser_feed(self.store.data.handles.join(", "));
            }
            return;
        }
        if self.signed_in() {
            #[cfg(target_os = "macos")]
            if !more
                && self.view == View::Timeline
                && self.source == Source::Home
                && self.x.surface.is_some()
            {
                self.request_home();
                return;
            }
            self.open_account(
                Pane::Feed {
                    source: self.source,
                    append: more,
                },
                actions::feed(self.source, &self.account.handle),
            );
        } else if let Session::Reader(reader) = self.session.clone() {
            let accounts = self.store.data.handles.clone();
            let src = self.source;
            let cursor = if more { self.next.clone() } else { None };
            self.run(Request::Feed, async move {
                let (page, failed) = reader.page(src, &accounts, cursor.as_deref()).await?;
                Ok(Update::Page(page, more, src, failed))
            });
        } else {
            self.reset_selection();
            self.notify("Demo timeline. Choose Live feeds for real posts.");
        }
    }
    fn open_external(&mut self, url: &str) {
        // Legacy public and reading-list actions must not send X URLs
        // (especially a draft) to an unrelated account in another browser.
        #[cfg(target_os = "macos")]
        if url.starts_with("https://x.com/") {
            self.dialog = Dialog::Account;
            return;
        }
        #[cfg(test)]
        self.browser_requests.push(url.to_owned());
        #[cfg(not(test))]
        if webbrowser::open(url).is_err() {
            self.error = Some("Could not open the browser.".into());
        }
    }
    fn react(&mut self, p: &Post, kind: Reaction) {
        #[cfg(target_os = "macos")]
        if self.signed_in() {
            match kind {
                Reaction::Like => self.request_like(p),
                Reaction::Repost => self.direct_repost(p),
            }
            return;
        }
        if !self.demo() || reader::real(p) {
            self.notify(match kind {
                Reaction::Like => "Connect your X account to like posts.",
                Reaction::Repost => "Connect your X account to repost.",
            });
            return;
        }
        let value = !match kind {
            Reaction::Like => self.liked.contains(&p.id),
            Reaction::Repost => self.reposted.contains(&p.id),
        };
        self.apply(Update::Reacted(p.id.clone(), kind, value));
    }
    fn publish(&mut self) {
        self.store.data.put(&self.draft);
        self.store.save();
        if !self.demo() || self.draft.reference.as_ref().is_some_and(reader::real) {
            self.confirming = false;
            self.notify("Draft saved on this Mac. Publishing requires X write access.");
        } else {
            self.apply(Update::Published(format!(
                "local-{}",
                Utc::now().timestamp_micros()
            )));
        }
    }
    fn set_page(&mut self, page: Page, more: bool) {
        if !more {
            self.posts.clear();
            self.reset_selection();
        }
        self.next = page.next;
        let mut seen: HashSet<_> = self.posts.iter().map(|p| p.id.clone()).collect();
        self.posts
            .extend(page.posts.into_iter().filter(|p| seen.insert(p.id.clone())));
    }
    fn apply(&mut self, update: Update) {
        match update {
            Update::BrowserFeed(handles, page, failed) => {
                if self.browser() {
                    self.apply_browser_feed(handles, page.posts);
                    if !failed.is_empty() {
                        self.notify(format!("Could not load {}", failed.join(", ")));
                    }
                }
            }
            Update::Connected(reader, who, handles, page, failed) => {
                self.switch(Some(reader), who, handles);
                self.apply(Update::Page(page, false, Source::Home, failed));
            }
            Update::Lookup(input, page, more) => self.show_lookup(input, page, more),
            Update::Page(page, more, src, failed) => {
                if src != self.source {
                    return;
                }
                if matches!(self.session, Session::Reader(Reader::Public))
                    && let Some(author) = page
                        .posts
                        .iter()
                        .map(|p| &p.author)
                        .find(|who| who.handle.eq_ignore_ascii_case(&self.account.handle))
                {
                    self.account = author.clone();
                }
                if src == Source::Home && matches!(self.session, Session::Reader(Reader::Public)) {
                    self.store.data.snapshot = Some(Snapshot::capture(&page.posts));
                    self.restored = false;
                    self.store.save();
                }
                self.set_page(page, more);
                if !failed.is_empty() {
                    self.notify(format!("Could not load {}", failed.join(", ")));
                } else if !more {
                    self.notify("Timeline updated");
                }
            }
            Update::Reacted(id, kind, value) => {
                let set = match kind {
                    Reaction::Like => &mut self.liked,
                    Reaction::Repost => &mut self.reposted,
                };
                if value {
                    set.insert(id.clone());
                } else {
                    set.remove(&id);
                }
                for p in self
                    .posts
                    .iter_mut()
                    .chain(self.details.posts_mut())
                    .chain(self.x.own_tabs.posts_mut())
                    .chain(self.x.author_tabs.posts_mut())
                    .chain(self.store.data.saved.iter_mut())
                    .chain(self.x_bookmarks.posts.iter_mut())
                    .chain(
                        self.cache
                            .values_mut()
                            .flat_map(|page| page.posts.iter_mut()),
                    )
                    .filter(|p| p.id == id)
                {
                    let n = if kind == Reaction::Like {
                        &mut p.likes
                    } else {
                        &mut p.reposts
                    };
                    *n = if value {
                        n.saturating_add(1)
                    } else {
                        n.saturating_sub(1)
                    };
                }
                if kind == Reaction::Repost && !self.signed_in() {
                    self.notify(if value { "Reposted" } else { "Repost removed" });
                }
            }
            Update::Published(id) => {
                let d = std::mem::take(&mut self.draft);
                let mut photos = vec![];
                if let Some(tex) = self.preview.texture() {
                    self.media.keep(&id, tex.clone());
                    photos.push(id.clone());
                }
                let mut post = Post {
                    id,
                    author: self.account.clone(),
                    created_at: Utc::now(),
                    text: d.body.trim().into(),
                    links: zitter_api::links::scan(d.body.trim()),
                    likes: 0,
                    reposts: 0,
                    replies: 0,
                    views: None,
                    video: None,
                    photos,
                    photo_descriptions: Vec::new(),
                    quote: None,
                    link_card: None,
                    truncated: false,
                    reposted_by: None,
                    reply_to: d.parent().map(str::to_owned),
                };
                if let Some(parent) = d
                    .parent()
                    .and_then(|id| self.posts.iter_mut().find(|p| p.id == id))
                {
                    parent.replies += 1;
                }
                self.navigate(View::Timeline);
                self.cache.remove(&Source::Profile);
                self.x.own_tabs = Default::default();
                self.posts.insert(0, post.clone());
                if self.demo() {
                    if let Some(card) = d.card {
                        // Persist the accessible text of a local simulation, never a live upload.
                        post.text = format!("{}\n{}", post.text, card).trim().into();
                        post.links = zitter_api::links::scan(&post.text);
                        post.photos.clear();
                    }
                    self.store.data.demo_posts.insert(0, post);
                }
                self.store.data.drafts.retain(|item| item.id != d.id);
                self.store.save();
                self.preview = Default::default();
                self.dialog = Dialog::None;
                self.notify("Added to the demo timeline only");
            }
        }
    }
    fn poll(&mut self) {
        if let Some(job) = &self.job {
            let res = match job.result.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err("The background request stopped.".into())
                }
                Ok(res) => res,
            };
            self.job = None;
            match res {
                Ok(update) => self.apply(update),
                Err(msg) => self.error = Some(msg),
            }
        }
    }
    #[cfg(target_os = "macos")]
    fn fresh_feed_key(ctx: &Context, key: Key) -> bool {
        ctx.input(|input| {
            input.focused
                && input.viewport().minimized != Some(true)
                && input.events.iter().any(|event| {
                    matches!(
                        event, Event::Key { key: k, pressed: true, repeat: false, modifiers, .. }
                        if *k == key && modifiers.is_none()
                    )
                })
        })
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.dialog != Dialog::None || Popup::is_any_open(ctx) {
            return;
        }
        #[cfg(target_os = "macos")]
        if self.inline_reply_busy()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.cancel_inline_reply();
            return;
        }
        #[cfg(target_os = "macos")]
        if self.manual.quote.is_some()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            if !self.inline_quote_busy() {
                self.close_inline_quote();
            }
            return;
        }
        #[cfg(target_os = "macos")]
        if self.inbox_shortcut(ctx) || self.discovery_shortcut(ctx) || self.connection_shortcut(ctx)
        {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.search_current_view();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
            self.open_palette();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma)) {
            self.dialog = Dialog::Filters;
            return;
        }
        if !ctx.wants_keyboard_input() {
            if self.browser()
                && self.desk == Desk::Feed
                && self.view == View::Timeline
                && let Some(content) = ctx.input(|input| {
                    input.events.iter().find_map(|event| {
                        if let Event::Paste(text) = event {
                            Some(text.clone())
                        } else {
                            None
                        }
                    })
                })
            {
                self.import_posts(None, Some(&content));
                return;
            }
            for (index, key) in [
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
                #[cfg(target_os = "macos")]
                Key::Num0,
            ]
            .into_iter()
            .enumerate()
            {
                if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, key)) {
                    use actions::Service;
                    match index {
                        0 => self.choose_feed(View::Timeline),
                        1 => self.service(Service::Explore, None),
                        2 => self.service(Service::Notifications, None),
                        3 => self.service(Service::Chat, None),
                        4 => self.service(Service::Grok, None),
                        5 => self.navigate(View::Saved),
                        6 => self.navigate(View::Profile),
                        7 => self.workspace(Desk::Analytics),
                        9 => self.service(Service::Lists, None),
                        _ => self.dialog = Dialog::More,
                    }
                    return;
                }
            }
        }
        let pressed = |k| ctx.input(|i| i.key_pressed(k));
        if self.desk != Desk::Feed && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            #[cfg(target_os = "macos")]
            if self.desk == Desk::Chat && self.back_from_chat() {
                return;
            }
            self.leave_workspace();
            return;
        }
        if self.view == View::Thread
            && self.reply.expanded()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.reply.close();
            ctx.memory_mut(|m| m.stop_text_input());
            ctx.request_repaint();
            return;
        }
        if pressed(Key::Escape) {
            #[cfg(target_os = "macos")]
            if self.inline_video.is_some() {
                self.dismiss_video();
                return;
            }
            if self.requesting(Request::Lookup) {
                self.job = None;
                self.notify("Stopped loading");
                return;
            }
            if self.search_active || !self.query.is_empty() {
                self.query.clear();
                self.search_active = false;
                self.reset_selection();
            } else if matches!(self.view, View::Thread | View::Results) {
                self.back();
            } else {
                self.focus = false;
                self.selected = None;
            }
            ctx.memory_mut(|m| m.stop_text_input());
            return;
        }
        if ctx.wants_keyboard_input() || ctx.input(|i| i.modifiers.command || i.modifiers.alt) {
            return;
        }
        if grok::AVAILABLE && pressed(Key::G) {
            if !ctx.input(|i| i.modifiers.shift) {
                self.service(actions::Service::Grok, None);
                return;
            }
            if self.desk == Desk::Feed && self.view == View::Thread {
                self.ask_thread();
            } else if self.desk == Desk::Feed
                && self.view != View::Drafts
                && self.profile_tab() != profile_tabs::Tab::Media
                && let Some(index) = self.selected
                && let Some(p) = self
                    .store
                    .data
                    .list(
                        &self.posts,
                        self.remote_bookmarks().then_some(&self.x_bookmarks.posts),
                        self.view,
                        self.list_sort(),
                        &self.query,
                    )
                    .get(index)
                    .copied()
                    .cloned()
            {
                self.ask_post(&p);
            } else {
                self.workspace(Desk::Prompt);
            }
            return;
        }
        if pressed(Key::A) {
            self.workspace(Desk::Analytics);
            return;
        }
        if pressed(Key::Slash) {
            self.search_current_view();
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e,Event::Text(t) if t=="/")));
        }
        if pressed(Key::N) {
            self.edit(self.new_draft());
        }
        if self.desk != Desk::Feed {
            return;
        }
        if pressed(Key::F) {
            self.focus = !self.focus;
        }
        if pressed(Key::R) {
            self.refresh(false);
        }
        #[cfg(target_os = "macos")]
        if self.signed_in() && Self::fresh_feed_key(ctx, Key::V) {
            self.selected_video_action();
            return;
        }
        #[cfg(target_os = "macos")]
        if self.signed_in()
            && self.selected.is_some()
            && self.view != View::Drafts
            && Self::fresh_feed_key(ctx, Key::U)
            && ctx.memory(|m| m.focused().is_none())
        {
            let posts = self.keyboard_posts();
            if let Some(index) = self.selection_index(&posts) {
                let post = posts[index].clone();
                if reader::real(&post) && !post.author.handle.is_empty() {
                    self.service(actions::Service::Profile, Some(&post));
                }
            }
            return;
        }
        let open = self.selected.is_some()
            && pressed(Key::Enter)
            && !ctx.input(|i| i.modifiers.shift || i.modifiers.ctrl)
            && ctx.memory(|m| m.focused().is_none());
        if self.view != View::Drafts
            && (pressed(Key::J) || pressed(Key::K) || pressed(Key::B) || open)
        {
            let posts = self.keyboard_posts();
            if posts.is_empty() {
                return;
            }
            let current = self.selection_index(&posts);
            if open && current.is_none() {
                return;
            }
            let idx = current.unwrap_or(0);
            if open {
                let post = posts[idx].clone();
                if !reader::real(&post) {
                    self.target = Some(post);
                    self.dialog = Dialog::PostMenu;
                } else if self.view != View::Thread
                    || reader::id_from_link(&self.lookup).as_deref() != Some(post.id.as_str())
                {
                    self.lookup(
                        format!("https://x.com/{}/status/{}", post.author.handle, post.id),
                        false,
                    );
                }
            } else if pressed(Key::B) {
                if self.profile_tab() == profile_tabs::Tab::Media {
                    self.notify("Open the post to bookmark it.");
                } else {
                    self.bookmark(&posts[idx].clone());
                }
            } else {
                #[cfg(target_os = "macos")]
                if current.is_some()
                    && idx + 1 == posts.len()
                    && self.view == View::Timeline
                    && self.signed_in()
                    && self.sort == Sort::Following
                    && !pressed(Key::K)
                    && Self::fresh_feed_key(ctx, Key::J)
                {
                    let anchor = posts[idx].id.clone();
                    self.advance_home_selection(anchor);
                    return;
                }
                let new = if current.is_none() {
                    0
                } else if pressed(Key::K) {
                    idx.saturating_sub(1)
                } else {
                    (idx + 1).min(posts.len() - 1)
                };
                self.details.thread.selection =
                    (self.view == View::Thread).then(|| posts[new].id.clone());
                self.selected = Some(new);
                self.scroll_to = true;
            }
        }
    }
    fn sync_theme(&self, ctx: &Context) {
        let dark = self.store.data.dark;
        if ctx.style().visuals.dark_mode != dark {
            theme(ctx, dark);
            ctx.send_viewport_cmd(ViewportCommand::SetTheme(if dark {
                eframe::egui::SystemTheme::Dark
            } else {
                eframe::egui::SystemTheme::Light
            }));
        }
    }
    fn draw(&mut self, ctx: &Context) {
        self.poll();
        self.sync_theme(ctx);
        if let Some(when) = self.save_at {
            if when <= Instant::now() {
                self.store.save();
                self.save_at = None;
            } else {
                ctx.request_repaint_after(when.saturating_duration_since(Instant::now()));
            }
        }
        self.shortcuts(ctx);
        #[cfg(target_os = "macos")]
        if self.quote_left_context() {
            self.close_inline_quote();
        }
        CentralPanel::default()
            .frame(Frame::NONE.fill(ctx.style().visuals.panel_fill))
            .show(ctx, |ui| self.layout(ui));
        if self.dialog == Dialog::Palette {
            if let Some(action) = self
                .palette
                .show(ctx, &self.store.data.feeds, self.signed_in())
            {
                self.palette_action(action);
            }
        } else {
            self.dialogs(ctx);
        }
        self.messages(ctx);
        self.banners(ctx);
        ctx.request_repaint_after(Duration::from_secs(60));
    }
}
impl eframe::App for App {
    #[cfg(target_os = "macos")]
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        // Pack glyphs into narrower rows instead of allocating the GPU's
        // maximum row width. Glyph scale and the photo limits stay the same.
        input.max_texture_side = input.max_texture_side.map(|limit| limit.min(4096));
        self.mac_menu_input(ctx, input);
    }
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.poll_login();
        #[cfg(target_os = "macos")]
        self.begin_video_frame();
        #[cfg(target_os = "macos")]
        if self.finishing_sign_in(ctx) {
            self.sync_mac_menu(ctx, frame);
            return;
        }
        #[cfg(target_os = "macos")]
        if self.consent_frame(ctx) {
            self.sync_mac_menu(ctx, frame);
            return;
        }
        #[cfg(target_os = "macos")]
        if self.welcome.is_some() && self.x.pane.is_none() {
            self.welcome_frame(ctx);
            self.sync_mac_menu(ctx, frame);
            return;
        }
        self.poll_notifications(ctx, frame);
        #[cfg(target_os = "macos")]
        self.poll_review(ctx, frame);
        #[cfg(target_os = "macos")]
        self.poll_shared_actions(ctx, frame);
        #[cfg(target_os = "macos")]
        self.poll_follow(ctx, frame);
        #[cfg(target_os = "macos")]
        self.poll_x_bookmarks(ctx, frame);
        #[cfg(target_os = "macos")]
        self.poll_target(ctx, frame);
        #[cfg(target_os = "macos")]
        self.poll_like(ctx);
        #[cfg(target_os = "macos")]
        self.poll_home(ctx, frame);
        #[cfg(target_os = "macos")]
        self.poll_pages(ctx);
        #[cfg(target_os = "macos")]
        self.poll_pictures(ctx);
        #[cfg(target_os = "macos")]
        self.poll_activity(ctx, frame);
        #[cfg(target_os = "macos")]
        self.poll_discover(ctx, frame);
        #[cfg(target_os = "macos")]
        self.poll_connections(ctx, frame);
        #[cfg(target_os = "macos")]
        self.poll_chat(ctx, frame);
        #[cfg(target_os = "macos")]
        self.poll_grok(ctx, frame);
        if self.x.pane.is_some() {
            self.sync_theme(ctx);
            self.account_frame(ctx, frame);
        } else {
            self.draw(ctx);
        }
        #[cfg(target_os = "macos")]
        self.sync_video(ctx, frame);
        #[cfg(target_os = "macos")]
        if self.check_session
            && self.media.take_avatar_changes()
            && self.view == View::Timeline
            && self.source == Source::Home
        {
            self.report_home_avatars();
        }
        #[cfg(target_os = "macos")]
        self.sync_mac_menu(ctx, frame);
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        #[cfg(target_os = "macos")]
        self.stop_video();
        if self.signed_in() && self.x.profile.is_none() && self.store.data.notices.enabled {
            self.alerts.reset();
        }
        if self.dialog == Dialog::Editor && !self.draft.is_empty() {
            self.store.data.put(&self.draft);
        }
        self.store.save();
    }
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    struct TestWindow {
        app: App,
        dir: std::path::PathBuf,
        size: Vec2,
    }
    impl TestWindow {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("zitter-{name}-{}", Utc::now().timestamp_micros()));
            let ctx = Context::default();
            let app = App::with_stores(
                &ctx,
                Store::from_path(dir.join("demo.json"), true),
                Store::from_path(dir.join("reader.json"), false),
            );
            let mut window = Self {
                app,
                dir,
                size: vec2(1210., 805.),
            };
            window.frame(vec![]);
            window
        }
        fn frame(&mut self, events: Vec<Event>) {
            let ctx = self.app.ctx.clone();
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                    events,
                    ..Default::default()
                },
                |ctx| self.app.draw(ctx),
            );
            assert!(!output.shapes.is_empty());
        }
        fn key(&mut self, key: Key) {
            for pressed in [true, false] {
                self.frame(vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }
        fn click(&mut self, pos: Pos2) {
            self.frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }
    }
    impl Drop for TestWindow {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.dir.join("demo.json"));
            let _ = std::fs::remove_dir(&self.dir);
        }
    }
    #[test]
    fn desktop_notification_preview_is_usable_without_a_login_or_mac_permission() {
        for (name, size, dark) in [
            ("compact-alerts", vec2(700., 600.), true),
            ("light-alerts", vec2(1210., 805.), false),
        ] {
            let mut window = TestWindow::new(name);
            window.size = size;
            window.app.store.data.dark = dark;
            let original = window.app.store.data.notices;
            window.app.dialog = Dialog::Alerts;
            let find = |window: &mut TestWindow, label: &str| {
                window.frame(vec![]);
                window.frame(vec![]);
                let ctx = window.app.ctx.clone();
                let output = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, window.size)),
                        ..Default::default()
                    },
                    |ctx| window.app.draw(ctx),
                );
                assert!(output.platform_output.commands.is_empty());
                output
                    .shapes
                    .into_iter()
                    .find_map(|shape| match shape.shape {
                        Shape::Text(t) if t.galley.text() == label => {
                            Some(t.pos + t.galley.size() / 2.)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("Missing {label}"))
            };
            let preview = find(&mut window, "Preview");
            window.click(preview);
            assert!(window.app.dialog == Dialog::None);
            let activity = find(&mut window, "Example · Activity");
            let chat = find(&mut window, "Example · Chat");
            assert!(activity.y < chat.y);
            window.click(chat);
            assert!(window.app.dialog == Dialog::Alerts);
            assert!(window.app.store.data.notices == original && window.app.demo());
            assert!(window.app.browser_requests.is_empty() && window.app.x.pane.is_none());
        }
    }

    #[test]
    fn desk_and_palette_restore_the_selected_feed() {
        let mut window = TestWindow::new("workspace");
        window.app.navigate(View::Feed(0));
        window.key(Key::J);
        window.app.ask_post(&examples()[0]);
        window.frame(vec![]);
        assert_eq!(window.app.desk, Desk::Feed);
        assert_eq!(window.app.selected, Some(0));
        assert_eq!(window.app.view, View::Feed(0));
        window.key(Key::A);
        assert_eq!(window.app.desk, Desk::Analytics);
        for dark in [false, true] {
            window.app.store.data.dark = dark;
            for size in [vec2(700., 600.), vec2(1080., 650.), vec2(1210., 805.)] {
                window.size = size;
                window.frame(vec![]);
                window.frame(vec![]);
                window.app.ask_post(&examples()[0]);
                window.frame(vec![]);
                assert_eq!(window.app.desk, Desk::Analytics);
            }
        }
        window.key(Key::Escape);
        assert_eq!(window.app.view, View::Feed(0));
        window.frame(vec![Event::Key {
            key: Key::K,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }]);
        assert!(window.app.dialog == Dialog::Palette);
        window.frame(vec![Event::Text("analytics".into())]);
        window.key(Key::Enter);
        assert!(window.app.dialog == Dialog::None);
        assert_eq!(window.app.desk, Desk::Analytics);
        assert!(window.app.x.pane.is_none());
    }
    #[test]
    fn locked_grok_leaves_drafts_and_private_references_in_place() {
        let mut window = TestWindow::new("draft-grok");
        let mut draft = window.app.new_draft();
        let id = draft.id;
        draft.body = "Local draft".into();
        draft.reference = Some(examples()[0].clone());
        draft.reply = true;
        window.app.edit(draft);
        window.app.ask_draft("Local draft");
        window.frame(vec![]);
        assert_eq!(window.app.desk, Desk::Feed);
        assert!(window.app.dialog == Dialog::Editor);
        assert_eq!(window.app.draft.id, id);
        assert_eq!(window.app.draft.parent(), Some("sample-0"));
        assert_eq!(window.app.draft.body, "Local draft");
        assert!(window.app.x.pane.is_none());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn locked_grok_cannot_open_from_sidebar_keyboard_or_palette() {
        for route in 0..3 {
            let mut window = TestWindow::new("grok-service");
            match route {
                0 => window.click(pos2(92., 317.)),
                1 => window.key(Key::G),
                _ => {
                    window.app.open_palette();
                    window.frame(vec![]);
                    window.frame(vec![Event::Text("grok".into())]);
                    window.key(Key::Enter);
                }
            }
            assert!(window.app.x.pane.is_none());
            assert_eq!(window.app.desk, Desk::Feed);
            assert!(window.app.browser_requests.is_empty());
            assert_eq!(window.app.dialog == Dialog::Palette, route == 2);
        }
    }
    #[test]
    fn compact_smart_feed_menu_does_not_overlap_shortcuts() {
        let mut window = TestWindow::new("small-feeds");
        window.size = vec2(700., 600.);
        window.frame(vec![]);
        window.click(pos2(38., 431.));
        assert!(window.app.dialog == Dialog::Palette);
        window.key(Key::Enter);
        assert_eq!(window.app.view, View::Feed(0));
        window.click(pos2(38., 469.));
        assert!(window.app.dialog == Dialog::Keys);
    }
    #[test]
    fn home_composer_and_theme_switch_keep_drafts_local() {
        let mut window = TestWindow::new("inline");
        let delta = if cfg!(target_os = "macos") { 0. } else { -16. };
        assert!(window.app.store.data.dark);
        window.click(pos2(166., 56. + delta));
        window.frame(vec![]);
        assert!(!window.app.store.data.dark);
        assert!(
            !Store::from_path(window.dir.join("demo.json"), true)
                .data
                .dark
        );
        window.click(pos2(375., 116. + delta));
        window.frame(vec![Event::Text("A local thought".into())]);
        window.frame(vec![]);
        assert_eq!(window.app.store.data.quick, "A local thought");
        window.click(pos2(818., 164. + delta));
        assert!(window.app.dialog == Dialog::Editor);
        assert!(window.app.x.pane.is_none());
        assert_eq!(window.app.draft.body, "A local thought");
        window.key(Key::Escape);
        assert_eq!(window.app.store.data.drafts[0].body, "A local thought");
    }
    #[test]
    fn locked_prompt_tools_leave_posts_and_reports_in_place() {
        let mut window = TestWindow::new("report");
        let delta = if cfg!(target_os = "macos") { 0. } else { -16. };
        window.click(pos2(817., 217. + delta));
        assert_eq!(window.app.desk, Desk::Feed);
        let mut window = TestWindow::new("locked-report");
        window.key(Key::A);
        window.click(pos2(560., 427. + delta));
        window.click(pos2(818., 540. + delta));
        assert_eq!(window.app.desk, Desk::Analytics);
        assert!(window.app.x.pane.is_none());
    }
    #[test]
    fn keyboard_bookmark_focus_and_local_drafts() {
        let mut ui = TestWindow::new("keys");
        ui.key(Key::J);
        ui.key(Key::J);
        ui.key(Key::B);
        assert_eq!(ui.app.store.data.saved[0].id, "sample-1");
        ui.key(Key::F);
        assert!(ui.app.focus);
        ui.key(Key::Escape);
        assert!(!ui.app.focus);
        ui.key(Key::N);
        assert!(ui.app.dialog == Dialog::Editor);
        ui.frame(vec![Event::Text("A draft kept on disk".into())]);
        ui.key(Key::Escape);
        let restored = Store::from_path(ui.dir.join("demo.json"), true);
        assert_eq!(restored.data.drafts[0].body, "A draft kept on disk");
        assert_eq!(restored.data.saved[0].id, "sample-1");
    }
    #[test]
    fn navigating_cancels_pending_reads_without_losing_the_feed() {
        let mut ui = TestWindow::new("cancel");
        let (started, ready) = mpsc::channel();
        let (guard, stopped) = mpsc::channel::<()>();
        ui.app.run(Request::Feed, async move {
            let _guard = guard;
            started.send(()).unwrap();
            std::future::pending().await
        });
        ready.recv_timeout(Duration::from_secs(3)).unwrap();
        ui.app.navigate(View::Profile);
        assert_eq!(ui.app.view, View::Profile);
        assert!(ui.app.job.is_none());
        assert_eq!(
            stopped.recv_timeout(Duration::from_secs(3)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        ui.app.navigate(View::Timeline);
        ui.app.run(Request::Lookup, std::future::pending());
        ui.key(Key::Escape);
        assert!(ui.app.job.is_none());
        assert_eq!(ui.app.posts.len(), examples().len());
        assert!(ui.app.error.is_none());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn author_shortcut_only_opens_the_selected_native_profile() {
        let mut ui = TestWindow::new("keyboard-author");
        ui.app.session = Session::SignedIn;
        ui.app.login.grant_for_test(false);
        ui.app.posts[0].id = "5566".into();
        ui.app.posts[0].author.handle = "Writer".into();
        ui.key(Key::U);
        assert!(ui.app.x.pane.is_none());
        ui.key(Key::J);
        ui.key(Key::U);
        assert_eq!(
            ui.app.x.pane,
            Some(Pane::Author {
                handle: "Writer".into(),
                append: false
            })
        );
        assert!(ui.app.browser_requests.is_empty() && ui.app.follow_action.is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn enter_opens_only_the_selected_post_in_the_native_reader() {
        let mut ui = TestWindow::new("keyboard-thread");
        ui.app.session = Session::SignedIn;
        ui.app.login.grant_for_test(false);
        ui.app.posts[0].id = "5566".into();
        ui.key(Key::Enter);
        assert!(ui.app.x.pane.is_none());
        ui.key(Key::J);
        assert_eq!(ui.app.selected, Some(0));
        ui.key(Key::Enter);
        assert!(matches!(ui.app.x.pane, Some(Pane::Thread{ref id, append:false}) if id=="5566"));
        assert!(ui.app.browser_requests.is_empty() && ui.app.job.is_none());
    }

    #[test]
    fn thread_pages_deduplicate_and_back_restores_the_feed() {
        let mut ui = TestWindow::new("thread");
        ui.app.navigate(View::Feed(0));
        ui.app.sort = Sort::Media;
        let lookup = "https://x.com/example/status/23";
        for more in [false, true] {
            let page = Page {
                posts: examples()
                    .into_iter()
                    .skip(usize::from(more))
                    .take(2)
                    .collect(),
                next: None,
            };
            ui.app.apply(Update::Lookup(lookup.into(), page, more));
        }
        assert_eq!(ui.app.view, View::Thread);
        assert_eq!(ui.app.posts.len(), 3);
        ui.key(Key::Escape);
        assert_eq!(ui.app.view, View::Feed(0));
        assert_eq!(ui.app.sort, Sort::Media);
        assert_eq!(ui.app.posts.len(), examples().len());
    }
    #[test]
    fn desktop_controls_and_compact_layout_work_in_both_themes() {
        let mut ui = TestWindow::new("controls");
        let delta = if cfg!(target_os = "macos") { 0. } else { -16. };
        ui.click(pos2(1150., 441. + delta));
        assert!(ui.app.store.data.filters.no_metrics);
        ui.click(pos2(80., 636.));
        assert_eq!(ui.app.view, View::Drafts);
        ui.app.edit(ui.app.store.data.drafts[1].clone());
        for dark in [true, false] {
            ui.app.store.data.dark = dark;
            for size in [vec2(1210., 805.), vec2(700., 600.)] {
                ui.size = size;
                ui.frame(vec![]);
                ui.frame(vec![]);
                let id = Id::new(("modal", Dialog::Editor as u8));
                let r = ui.app.ctx.memory(|m| m.area_rect(id)).unwrap();
                assert!(
                    r.height() > size.y * 0.7 && r.height() <= size.y,
                    "{r:?} {size:?}"
                );
            }
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires live FxTwitter public services"]
fn live_public_reader() {
    let ctx = Context::default();
    let path = std::env::temp_dir().join(format!(
        "zitter-live-test-{}",
        Utc::now().timestamp_micros()
    ));
    let mut app = App::with_stores(
        &ctx,
        Store::from_path(path.join("demo.json"), true),
        Store::from_path(path.join("reader.json"), false),
    );
    // Exercise the actual first-run example, including its account selection.
    app.dialog = Dialog::Account;
    app.connect();
    // Read the result without committing live settings to the local user's library.
    let update = app
        .job
        .take()
        .unwrap()
        .result
        .recv_timeout(Duration::from_secs(40))
        .unwrap()
        .unwrap();
    let Update::Connected(reader, profile, handles, page, failed) = update else {
        panic!("No public feed")
    };
    assert_eq!(handles, ["ESA"]);
    assert!(failed.is_empty());
    app.session = Session::Reader(reader);
    app.account = profile;
    app.store = Store::from_path(path.join("reader.json"), false);
    app.store.data.handles = handles;
    app.dialog = Dialog::None;
    app.apply(Update::Page(page, false, Source::Home, failed));
    assert!(app.posts.iter().all(reader::real));
    assert!(!app.posts.is_empty());
    let now = Instant::now();
    for _ in 0..10 {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1210., 805.))),
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    }
    eprintln!(
        "{} live posts, ten headless frames in {:?}",
        app.posts.len(),
        now.elapsed()
    );
    app.lookup("https://x.com/jack/status/20".into(), false);
    let result = app
        .job
        .take()
        .unwrap()
        .result
        .recv_timeout(Duration::from_secs(40))
        .unwrap()
        .unwrap();
    app.apply(result);
    assert_eq!(app.view, View::Thread);
    assert_eq!(app.posts.first().unwrap().id, "20");
    eprintln!("{} posts in public conversation", app.posts.len());
    let _ = std::fs::remove_file(path.join("reader.json"));
    let _ = std::fs::remove_dir(path);
}
