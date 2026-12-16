//! X bookmarks exist only in the verified session. Local saves are separate.
use super::*;

#[derive(Default)]
pub(crate) struct Bookmarks {
    pub(crate) posts: Vec<Post>,
    pub(crate) remote: bool,
    selected: HashSet<String>,
    opened: bool,
    problem: Option<&'static str>,
    #[cfg(target_os = "macos")]
    pub(super) web: Option<webkit::Surface>,
    #[cfg(target_os = "macos")]
    reading: Option<Read>,
}

impl Bookmarks {
    #[cfg(target_os = "macos")]
    pub(crate) fn contains(&self, id: &str) -> bool {
        self.selected.contains(id)
    }

    pub(crate) fn empty(&self) -> (&'static str, &'static str) {
        if let Some(reason) = self.problem {
            return ("Couldn’t load X bookmarks", reason);
        }
        if self.remote && !self.opened {
            return ("Loading X bookmarks…", "Checking your signed-in account.");
        }
        (
            "No X bookmarks visible",
            "Refresh to check for recently saved posts.",
        )
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn confirmed(&mut self, post: Post, selected: bool) {
        // An earlier snapshot must never undo a more recent confirmation.
        self.web = None;
        self.problem = None;
        if self.reading.take().is_some() {
            self.opened = true;
        }
        self.posts.retain(|p| p.id != post.id);
        if selected {
            self.selected.insert(post.id.clone());
            self.posts.insert(0, post);
            self.posts.truncate(500);
        } else {
            self.selected.remove(&post.id);
        }
    }

    pub(crate) fn observe(&mut self, known: &[String], selected: &[String]) {
        for id in known {
            self.selected.remove(id);
        }
        self.selected.extend(selected.iter().cloned());
        self.posts
            .retain(|p| !known.contains(&p.id) || self.selected.contains(&p.id));
    }
}

#[cfg(target_os = "macos")]
use zeroize::Zeroizing;
#[cfg(target_os = "macos")]
use zitter_api::account::{SNAPSHOT, Snapshot as PageSnapshot, parse_snapshot};

#[cfg(target_os = "macos")]
struct Read {
    more: bool,
    started: Instant,
    next: Instant,
    pending: Option<ResultRx<Zeroizing<String>>>,
}

#[cfg(target_os = "macos")]
const CHANGED: &str = "The X account changed. Reconnect your original account.";
#[cfg(target_os = "macos")]
const FAILED: &str = "X bookmarks could not be verified. Try refreshing.";

#[cfg(target_os = "macos")]
impl Read {
    fn new(more: bool) -> Self {
        let started = Instant::now();
        Self {
            more,
            started,
            next: started + Duration::from_millis(450),
            pending: None,
        }
    }

    fn poll(
        &mut self,
        ctx: &Context,
        web: &webkit::Surface,
    ) -> Result<Option<PageSnapshot>, &'static str> {
        let now = Instant::now();
        if now.duration_since(self.started) > Duration::from_secs(if self.more { 6 } else { 18 }) {
            return Err(if self.more {
                "No older bookmarks were visible on this page."
            } else {
                FAILED
            });
        }
        let path = web.path();
        if !web.loading() && path.as_deref().is_some_and(webkit::login_path) {
            return Err("Sign in again to view X bookmarks.");
        }
        let ready = !web.loading() && path.as_deref() == Some("/i/bookmarks");
        ctx.request_repaint_after(Duration::from_millis(220));
        if let Some(rx) = self.pending.take() {
            self.next = now + Duration::from_millis(500);
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.pending = Some(rx),
                Ok(Ok(raw)) if ready => return Ok(parse_snapshot(&raw).ok()),
                _ => (),
            }
        }
        if ready && self.pending.is_none() && now >= self.next {
            let (tx, rx) = mpsc::sync_channel(1);
            let redraw = ctx.clone();
            self.pending = Some(rx);
            web.evaluate(SNAPSHOT, move |value| {
                let _ = tx.send(value.map(Zeroizing::new));
                redraw.request_repaint();
            });
        }
        Ok(None)
    }
}

#[cfg(target_os = "macos")]
impl Bookmarks {
    fn detach(&mut self) {
        self.web = None;
        self.reading = None;
        self.opened = false;
        self.problem = None;
    }

    fn start(
        &mut self,
        frame: &eframe::Frame,
        source: Option<&webkit::Surface>,
    ) -> Result<(), String> {
        let web = source.ok_or(FAILED)?.companion(frame)?;
        web.stage();
        web.load(&actions::Service::Bookmarks.url(None)?)?;
        self.problem = None;
        self.web = Some(web);
        self.reading = Some(Read::new(false));
        Ok(())
    }

    fn accept(
        &mut self,
        page: &PageSnapshot,
        account: &Author,
        more: bool,
        settled: bool,
    ) -> Result<bool, &'static str> {
        if page.path != "/i/bookmarks" {
            return Err(FAILED);
        }
        if !account.handle.eq_ignore_ascii_case(&page.account.handle)
            || !account.id.is_empty() && account.id != page.account.id
        {
            return Err(CHANGED);
        }
        // A bookmark page can include unrelated recommendations. Only an
        // explicit selected control establishes that a post is saved on X.
        let saved = |post: &&Post| page.bookmarked.contains(&post.id);
        if more {
            if !page
                .posts
                .iter()
                .filter(saved)
                .any(|p| !self.posts.iter().any(|s| s.id == p.id))
            {
                return Ok(false);
            }
        } else if page.bookmarked.is_empty() {
            if !settled {
                return Ok(false);
            }
            if !page.posts.is_empty() {
                return Err(FAILED);
            }
        }
        if !more {
            self.posts.clear();
        }
        self.observe(&page.bookmark_known, &page.bookmarked);
        for post in page.posts.iter().filter(saved) {
            if let Some(old) = self.posts.iter_mut().find(|p| p.id == post.id) {
                old.clone_from(post);
            } else if self.posts.len() < 500 {
                self.posts.push(post.clone());
            }
        }
        Ok(true)
    }
}

#[cfg(target_os = "macos")]
impl App {
    fn reading_bookmarks(&self) -> bool {
        self.remote_bookmarks()
            && self.desk == Desk::Feed
            && self.x.pane.is_none()
            && !self.alerts.suspended()
    }

    pub(crate) fn reload_bookmarks(&mut self, more: bool) {
        if !self.reading_bookmarks() {
            return;
        }
        let list = &mut self.x_bookmarks;
        if !more {
            list.detach();
            self.reset_selection();
        } else if list.reading.is_none() && list.posts.len() < 500 {
            if list
                .web
                .as_ref()
                .is_some_and(|web| web.path().as_deref() == Some("/i/bookmarks") && web.page_down())
            {
                list.problem = None;
                list.reading = Some(Read::new(true));
            } else {
                list.problem = Some(FAILED);
            }
        }
        self.ctx.request_repaint();
    }

    pub(crate) fn poll_x_bookmarks(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if !self.reading_bookmarks() {
            self.x_bookmarks.detach();
            if self.alerts.suspended() || !self.allow_x_bookmarks() {
                self.x_bookmarks.posts.clear();
                self.x_bookmarks.selected.clear();
                self.x_bookmarks.problem = self.alerts.suspended().then_some(CHANGED);
            }
            return;
        }
        let list = &mut self.x_bookmarks;
        if !list.opened
            && list.reading.is_none()
            && list.start(frame, self.x.surface.as_ref()).is_err()
        {
            list.opened = true;
            list.problem = Some(FAILED);
            return;
        }
        let (Some(read), Some(web)) = (&mut list.reading, &list.web) else {
            return;
        };
        let more = read.more;
        let settled = read.started.elapsed() >= Duration::from_secs(5);
        let result = read.poll(ctx, web).and_then(|page| {
            let Some(page) = page else { return Ok(None) };
            list.accept(&page, &self.account, more, settled)
                .map(|done| done.then_some(page))
        });
        match result {
            Ok(None) => return,
            Err(error) => {
                if error == CHANGED {
                    self.alerts.suspend();
                    list.posts.clear();
                    list.selected.clear();
                }
                list.web = None;
                list.problem = Some(error);
            }
            Ok(Some(page)) => {
                self.liked.retain(|id| !page.like_known.contains(id));
                self.liked.extend(page.liked);
                self.reposted.retain(|id| !page.repost_known.contains(id));
                self.reposted.extend(page.reposted);
                list.problem = None;
            }
        }
        list.opened = true;
        list.reading = None;
        ctx.request_repaint();
    }

    pub(crate) fn bookmarks_footer(&mut self, ui: &mut Ui) {
        if !self.reading_bookmarks() {
            return;
        }
        let list = &self.x_bookmarks;
        if let Some(message) = list.problem.filter(|_| !list.posts.is_empty()) {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(message).color(tone(ui, GREY)));
            });
        }
        let row = ui
            .allocate_exact_size(vec2(ui.available_width(), 72.), Sense::hover())
            .0;
        if list.reading.is_some() || !list.opened {
            Spinner::new().paint_at(ui, Rect::from_center_size(row.center(), Vec2::splat(22.)));
        } else if list.posts.len() >= 500 {
            centered(ui, row.center(), "500 bookmarks loaded", 14., false, GREY);
        } else {
            let more = list.problem.is_none() && !list.posts.is_empty() && list.web.is_some();
            let button = Rect::from_center_size(row.center(), vec2(211., 38.));
            if pill(
                ui,
                button,
                if more {
                    "Load older bookmarks"
                } else {
                    "Refresh X bookmarks"
                },
                false,
            ) {
                self.reload_bookmarks(more);
            }
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn sample(rows: &[(u64, Option<bool>)]) -> PageSnapshot {
        let posts: Vec<_> = rows
            .iter()
            .map(|(id, saved)| {
                serde_json::json!({
                    "id":id.to_string(), "text":"Offline example", "author":{"handle":"writer"},
                    "created_at":"2026-01-01T12:00:00Z", "bookmarked":saved
                })
            })
            .collect();
        parse_snapshot(
            &serde_json::json!({
                "path":"/i/bookmarks", "account":{"handle":"reader","id":"123"},
                "posts":posts
            })
            .to_string(),
        )
        .unwrap()
    }

    #[test]
    fn only_explicit_saves_on_a_verified_bookmarks_page_can_populate_the_list() {
        let mut list = Bookmarks::default();
        let mut first = sample(&[(101, Some(true)), (102, None), (103, Some(false))]);
        let account = first.account.clone();
        assert_eq!(list.accept(&first, &account, false, false), Ok(true));
        assert!(list.contains("101") && !list.contains("102") && !list.contains("103"));
        assert_eq!(list.posts.len(), 1);
        first.account.id.clear();
        assert_eq!(list.accept(&first, &account, false, true), Err(CHANGED));
        first.account.id = "123".into();
        first.account.handle = "other".into();
        assert_eq!(list.accept(&first, &account, false, true), Err(CHANGED));
        first.path = "/home".into();
        assert_eq!(list.accept(&first, &account, false, true), Err(FAILED));
        assert_eq!(list.posts[0].id, "101");
        assert_eq!(
            list.accept(&sample(&[(104, None)]), &account, false, true),
            Err(FAILED)
        );
        assert_eq!(list.accept(&sample(&[]), &account, false, false), Ok(false));
        assert_eq!(list.posts.len(), 1);
        assert_eq!(list.accept(&sample(&[]), &account, false, true), Ok(true));
        assert!(list.posts.is_empty());
    }

    #[test]
    fn paging_deduplicates_and_stale_reads_cannot_undo_a_confirmed_change() {
        let mut list = Bookmarks::default();
        let page = sample(&[(1, Some(true)), (2, Some(true))]);
        let next = sample(&[(2, Some(true)), (3, Some(true))]);
        assert_eq!(list.accept(&page, &page.account, false, true), Ok(true));
        assert_eq!(list.accept(&page, &page.account, true, true), Ok(false));
        assert_eq!(list.accept(&next, &next.account, true, true), Ok(true));
        assert_eq!(
            list.posts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["1", "2", "3"]
        );
        list.reading = Some(Read::new(true));
        list.confirmed(page.posts[0].clone(), false);
        assert!(list.reading.is_none() && !list.contains("1"));
        assert_eq!(list.posts.len(), 2);
        list.confirmed(page.posts[1].clone(), true);
        assert_eq!(list.posts.len(), 2);
        list.observe(&["2".into()], &[]);
        assert_eq!(list.posts.len(), 1);
        assert_eq!(list.posts[0].id, "3");
    }

    #[test]
    fn x_bookmarks_need_permission_and_an_active_tab_and_cannot_change_local_saves() {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        let page = sample(&[(10, Some(true))]);
        app.session = Session::SignedIn;
        app.login.grant_for_test(true);
        app.view = View::Saved;
        app.x_bookmarks.remote = true;
        assert!(!app.reading_bookmarks());
        app.login.extras.bookmarks = true;
        assert!(app.reading_bookmarks());
        app.x_bookmarks.remote = false;
        assert!(!app.reading_bookmarks());
        app.x_bookmarks.remote = true;
        app.x.pane = Some(Pane::CheckAccount);
        assert!(!app.reading_bookmarks());
        app.x.pane = None;
        app.view = View::Timeline;
        assert!(!app.reading_bookmarks());
        app.store.data.saved.push(page.posts[0].clone());
        app.x_bookmarks.confirmed(page.posts[0].clone(), false);
        assert!(app.x_bookmarks.posts.is_empty() && app.store.data.saved.len() == 1);
        assert!(app.browser_requests.is_empty());
    }
}
