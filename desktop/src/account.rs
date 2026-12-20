//! Keep the X page and its WebKit session together. The Rust side receives
//! only the displayed profile and posts, never the browser's authentication data.
use super::*;
#[cfg(target_os = "macos")]
#[path = "byline_images.rs"]
mod byline_images;
#[cfg(target_os = "macos")]
#[path = "sign_in.rs"]
mod sign_in;
use zitter_api::{
    account::{Profile, Snapshot as AccountSnapshot},
    actions::Service,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pane {
    SignIn,
    CheckAccount,
    Author {
        handle: String,
        append: bool,
    },
    ProfileTab {
        handle: String,
        tab: profile_tabs::Tab,
        append: bool,
    },
    Feed {
        source: Source,
        append: bool,
    },
    Thread {
        id: String,
        append: bool,
    },
}

#[derive(PartialEq, Eq)]
enum Placement {
    Normal,
    PrependHome,
    ExtendHome,
    FillOpenPost,
}

impl Pane {
    pub(super) fn accepts(&self, path: &str, handle: &str) -> bool {
        match self {
            Self::SignIn
            | Self::CheckAccount
            | Self::Feed {
                source: Source::Home,
                ..
            } => path == "/home",
            Self::Feed {
                source: Source::Mentions,
                ..
            } => path == "/notifications/mentions",
            Self::ProfileTab {
                handle: who, tab, ..
            } => tab.accepts(path, who, handle),
            Self::Author { handle: who, .. } => path.eq_ignore_ascii_case(&format!("/{who}")),
            Self::Feed {
                source: Source::Profile,
                ..
            } => path.eq_ignore_ascii_case(&format!("/{handle}")),
            Self::Thread { id, .. } => path
                .strip_prefix('/')
                .and_then(|s| s.split_once("/status/"))
                .is_some_and(|(who, post)| !who.is_empty() && !who.contains('/') && post == id),
        }
    }
}

#[cfg(target_os = "macos")]
struct ThreadAttempt {
    url: String,
    check_reply: bool,
    phase: ThreadPhase,
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum ThreadPhase {
    Opening,
    Failed,
    // One short check on return to the app. Never navigates.
    Returning,
    // A click on Retry checks the mounted document before replacing it.
    Retrying,
    Stalled,
}

#[cfg(target_os = "macos")]
impl ThreadAttempt {
    fn failed(&self) -> bool {
        matches!(self.phase, ThreadPhase::Failed | ThreadPhase::Stalled)
    }

    fn matches(&self, path: &str) -> bool {
        self.url.strip_prefix("https://x.com") == Some(path)
            && zitter_api::account::valid_path(path)
    }
}

#[derive(Default)]
pub(crate) struct AccountView {
    pub pane: Option<Pane>,
    pub home_tab: Option<String>,
    #[cfg(target_os = "macos")]
    pub(super) recommendations: Option<home_rail::Recommendations>,
    pub(super) updates: home::Updates,
    destination: Option<String>,
    pending: Option<(Service, Option<String>)>,
    #[cfg(target_os = "macos")]
    pub(super) pages: crate::paging::Pager,
    #[cfg(target_os = "macos")]
    pub(super) surface: Option<crate::webkit::Surface>,
    pub(super) profile: Option<String>,
    // Keep the reader's own header when another author opens on top of
    // their timeline. These observations never enter the on-disk library.
    pub(super) own_profile: Option<Profile>,
    pub(super) own_tabs: profile_tabs::Tabs,
    pub(super) author_tabs: profile_tabs::Tabs,
    pub(super) author_profile: Option<Profile>,
    #[cfg(target_os = "macos")]
    pictures: Option<byline_images::Pending>,
    #[cfg(target_os = "macos")]
    read: Option<ResultRx<String>>,
    #[cfg(target_os = "macos")]
    next_read: Option<Instant>,
    #[cfg(target_os = "macos")]
    deadline: Option<Instant>,
    #[cfg(target_os = "macos")]
    read_timeout: Option<Instant>,
    #[cfg(target_os = "macos")]
    auth: sign_in::Progress,
    #[cfg(target_os = "macos")]
    thread_attempt: Option<ThreadAttempt>,
    status: Option<String>,
}

impl AccountView {
    // A missing selection is not evidence for either timeline. In particular,
    // do not assign a freshly mounted tab to previously unlabelled rows.
    pub(super) fn matches_home_tab(&self, observed: Option<&str>) -> bool {
        self.home_tab
            .as_deref()
            .zip(observed)
            .is_some_and(|(old, new)| {
                zitter_api::home::Tab::from_label(old).is_some() && old.eq_ignore_ascii_case(new)
            })
    }
}

// A later read can include only part of a gallery, or return the images
// in a different order. Match the exact photo before adding its description.
pub(super) fn fill_descriptions(stored: &mut Post, incoming: &Post) -> bool {
    if !incoming.photo_descriptions.iter().any(Option::is_some)
        || !conversation::same_post(stored, incoming)
    {
        return false;
    }
    let mut changed = false;
    for (i, url) in stored.photos.iter().enumerate() {
        if stored.photo_description(i).is_none()
            && let Some(j) = incoming.photos.iter().position(|other| other == url)
            && let Some(alt) = incoming.photo_description(j)
        {
            stored.photo_descriptions.resize(stored.photos.len(), None);
            stored.photo_descriptions[i] = Some(alt.into());
            changed = true;
        }
    }
    changed
}

// Use only the current, owner-checked feed. A handle with conflicting
// portraits or account IDs is ambiguous. Never guess from a display name.
fn reconcile_portraits(posts: &mut [Post]) {
    if !posts.iter().any(|p| {
        p.author.avatar.is_none() || p.quote.as_ref().is_some_and(|q| q.author.avatar.is_none())
    }) {
        return;
    }
    let mut portraits = std::collections::HashMap::new();
    for author in posts
        .iter()
        .flat_map(|p| std::iter::once(&p.author).chain(p.quote.as_ref().map(|q| &q.author)))
    {
        if author.handle.is_empty() {
            continue;
        }
        let (id, photo, conflict) = portraits
            .entry(author.handle.to_ascii_lowercase())
            .or_insert_with(|| (String::new(), None, false));
        if !author.id.is_empty() {
            if !id.is_empty() && *id != author.id {
                *conflict = true;
            }
            id.clone_from(&author.id);
        }
        if let Some(url) = &author.avatar {
            if photo.as_ref().is_some_and(|old| old != url) {
                *conflict = true;
            }
            photo.clone_from(&author.avatar);
        }
    }
    for author in posts
        .iter_mut()
        .flat_map(|p| std::iter::once(&mut p.author).chain(p.quote.as_mut().map(|q| &mut q.author)))
    {
        if author.avatar.is_none()
            && let Some((_, Some(url), false)) = portraits.get(&author.handle.to_ascii_lowercase())
        {
            author.avatar = Some(url.clone());
        }
    }
}

// A repeated post can supply a portrait that was clipped off the first
// viewport. Do not import its text or action state during a paging probe.
pub(super) fn fill_portraits(stored: &mut Post, incoming: &Post) -> bool {
    if !conversation::same_post(stored, incoming) {
        return false;
    }
    let mut changed = false;
    if stored.author.avatar.is_none() && incoming.author.avatar.is_some() {
        stored.author.avatar.clone_from(&incoming.author.avatar);
        changed = true;
    }
    if let (Some(a), Some(b)) = (&mut stored.quote, &incoming.quote)
        && a.id == b.id
        && a.author.handle.eq_ignore_ascii_case(&b.author.handle)
        && (a.author.id.is_empty() || b.author.id.is_empty() || a.author.id == b.author.id)
        && a.author.avatar.is_none()
        && b.author.avatar.is_some()
    {
        a.author.avatar.clone_from(&b.author.avatar);
        changed = true;
    }
    changed
}

// A partially visible post may have its text on the first screen and its images on
// the next. Preserve earlier media and the order in which X displayed the post.
pub(super) fn merge_post(stored: &mut Post, incoming: &Post, like_known: bool, repost_known: bool) {
    if !conversation::same_post(stored, incoming) {
        return;
    }
    if like_known {
        stored.likes = incoming.likes;
    }
    if repost_known {
        stored.reposts = incoming.reposts;
    }
    stored.replies = incoming.replies;
    stored.views = incoming.views.or(stored.views);
    // Never replace an expanded conversation body with the shorter preview
    // when Home scrolls it back into view. Anchor ranges belong to the body.
    let prefix = if stored.truncated {
        stored
            .text
            .strip_suffix('…')
            .or_else(|| stored.text.strip_suffix("..."))
            .unwrap_or(&stored.text)
            .trim_end()
    } else {
        stored.text.trim_end_matches('…')
    };
    if stored.text.is_empty()
        || (!prefix.is_empty()
            && incoming.text.starts_with(prefix)
            && (incoming.text.len() > stored.text.len()
                || stored.truncated && !incoming.truncated
                || incoming.text == stored.text && stored.truncated == incoming.truncated))
    {
        stored.text.clone_from(&incoming.text);
        stored.links.clone_from(&incoming.links);
        stored.truncated = incoming.truncated;
    }
    fill_portraits(stored, incoming);
    if let Some(clip) = &incoming.video
        && (stored.video.is_none() || clip.poster.is_some())
    {
        stored.video = Some(clip.clone());
    }
    if stored.quote.is_none() {
        stored.quote.clone_from(&incoming.quote);
    }
    for url in &incoming.photos {
        if stored.photos.len() < 4 && !stored.photos.contains(url) {
            stored.photos.push(url.clone());
        }
    }
    fill_descriptions(stored, incoming);
    if stored.photos.is_empty() && stored.video.is_none() && stored.quote.is_none() {
        if let Some(card) = &incoming.link_card {
            let mut updated = card.clone();
            if updated.image.is_none()
                && let Some(old) = &stored.link_card
                && old.url == card.url
                && old.title == card.title
            {
                updated.image.clone_from(&old.image);
            }
            stored.link_card = Some(updated);
        }
    } else {
        stored.link_card = None;
    }
}

impl App {
    /// Never follow an old Notification Center click into a different
    /// signed-in session, even if a web-only account switch went unnoticed.
    pub(crate) fn open_alert(&mut self, service: Service) {
        self.open_alert_target(service, None);
    }

    pub(crate) fn open_alert_target(&mut self, service: Service, path: Option<String>) {
        if !self.signed_in() || !matches!(service, Service::Chat | Service::Notifications) {
            return;
        }
        self.open_account(Pane::CheckAccount, Ok(actions::HOME.to_owned()));
        self.x.pending = Some((service, path));
    }

    pub(crate) fn open_account(&mut self, pane: Pane, url: Result<String, String>) {
        let url = match url {
            Ok(url) => url,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        if !self.signed_in() && pane != Pane::SignIn {
            self.error = Some("Sign in to X before opening that view.".into());
            return;
        }
        self.close_dialog();
        self.job = None;
        self.toast = None;
        self.error = None;
        self.x.status = None;
        self.x.updates = Default::default();
        self.x.pending = None;
        #[cfg(target_os = "macos")]
        {
            self.x.pages.cancel();
            self.x.pictures = None;
            self.x.cancel_reads();
            self.x.thread_attempt =
                matches!(pane, Pane::Thread { append: false, .. }).then(|| ThreadAttempt {
                    url: url.clone(),
                    check_reply: false,
                    phase: ThreadPhase::Opening,
                });
        }
        self.x.destination = Some(url);
        self.x.pane = Some(pane);
        self.ctx.memory_mut(|m| m.stop_text_input());
        self.ctx.request_repaint();
    }
    pub(crate) fn end_pane(&mut self) {
        // Even if removing an interrupted profile fails, a late Home
        // observation must never sign the user back in after cancellation.
        #[cfg(target_os = "macos")]
        {
            self.x.cancel_reads();
            self.x.thread_attempt = None;
        }
        if !self.signed_in() {
            self.check_session = false;
            self.preview_pending = false;
            self.launch = Launch::Home;
            if self.x.profile.is_some() && !self.login.remembered() {
                self.forget_login();
                return;
            }
            // A guest may sign in within Grok. Only an explicit X Home sign-in
            // can attach that session to a Zitter account. Done discards it.
            self.x = AccountView::default();
        } else {
            #[cfg(target_os = "macos")]
            if let Some(surface) = &self.x.surface {
                // Keeping a mounted source preserves the visible article controls.
                surface.stage();
            }
            self.x.pane = None;
            self.x.pending = None;
            self.x.destination = None;
            self.x.status = None;
            #[cfg(target_os = "macos")]
            self.restore_thread();
        }
        self.ctx.request_repaint();
    }

    // Only use observations belonging to the requested page and the account
    // pinned at sign-in. Never restore the public reader as a signed-in fallback.
    #[cfg(any(test, target_os = "macos"))]
    fn receive_account(&mut self, snapshot: AccountSnapshot) -> Result<(), String> {
        let pane = self.x.pane.clone().ok_or("This view has already closed.")?;
        self.import_page(pane, snapshot, false)
    }

    pub(super) fn prepend_home(&mut self, snapshot: AccountSnapshot) -> Result<(), String> {
        if self.x.pane.is_some()
            || self.view != View::Timeline
            || self.source != Source::Home
            || !self.signed_in()
        {
            return Err("Home is no longer active.".into());
        }
        self.import_page(
            Pane::Feed {
                source: Source::Home,
                append: false,
            },
            snapshot,
            true,
        )
    }

    pub(super) fn import_page(
        &mut self,
        pane: Pane,
        snapshot: AccountSnapshot,
        prepend: bool,
    ) -> Result<(), String> {
        let placement = if prepend {
            Placement::PrependHome
        } else {
            Placement::Normal
        };
        self.install_snapshot(pane, snapshot, placement)
    }

    fn verify_page_owner(&mut self, account: &Author) -> Result<(), String> {
        if !self.account.handle.eq_ignore_ascii_case(&account.handle)
            || (!self.account.id.is_empty() && self.account.id != account.id)
        {
            self.x.pending = None;
            self.alerts.suspend();
            return Err(
                "The X account changed. Disconnect in Zitter before switching accounts.".into(),
            );
        }
        Ok(())
    }

    // The user already opened a post from the signed-in timeline. Import
    // the first conversation in place, preserving draft, selection and Back.
    #[cfg(target_os = "macos")]
    pub(super) fn fill_open_post(
        &mut self,
        id: &str,
        snapshot: AccountSnapshot,
        check_reply: bool,
    ) -> Result<bool, String> {
        if self.x.pane.is_some()
            || self.desk != Desk::Feed
            || self.view != View::Thread
            || !self.thread_session()
            || reader::id_from_link(&self.lookup).as_deref() != Some(id)
            || !matches!(self.posts.as_slice(), [post] if post.id == id)
        {
            return Err("The conversation changed. Reopen the post to continue.".into());
        }
        // Even an empty conversation can show a different signed-in owner.
        self.verify_page_owner(&snapshot.account)?;
        let Some(incoming) = snapshot.posts.first().filter(|p| p.id == id) else {
            return Ok(false);
        };
        if !conversation::same_post(incoming, &self.posts[0]) {
            return Err("The author changed. Reopen the post to continue.".into());
        }
        self.install_snapshot(
            Pane::Thread {
                id: id.to_owned(),
                append: true,
            },
            snapshot,
            Placement::FillOpenPost,
        )?;
        if check_reply {
            self.check_loaded_reply();
        }
        Ok(true)
    }

    fn install_snapshot(
        &mut self,
        pane: Pane,
        snapshot: AccountSnapshot,
        placement: Placement,
    ) -> Result<(), String> {
        let prepend = placement == Placement::PrependHome;
        let extending = placement == Placement::ExtendHome;
        let filling = placement == Placement::FillOpenPost;
        let initial_thread = filling || matches!(pane, Pane::Thread { append: false, .. });
        let AccountSnapshot {
            path,
            account,
            profile,
            home_tab,
            #[cfg(target_os = "macos")]
            sidebar,
            mut posts,
            mut ancestors,
            liked,
            reposted,
            like_known,
            repost_known,
            bookmarked,
            bookmark_known,
            ..
        } = snapshot;
        if !pane.accepts(&path, &account.handle) {
            return Err("Open the requested page on X, then try again.".into());
        }
        if self.signed_in() {
            self.verify_page_owner(&account)?;
        } else if pane != Pane::SignIn {
            return Err("Sign in again to load your timeline.".into());
        }
        if pane == Pane::CheckAccount && self.alerts.suspended() {
            self.x.pending = None;
            return Err("Verify your account on Home before opening this alert.".into());
        }
        if self.signed_in() && path == "/home" {
            self.alerts.verified();
            if self.account.avatar.is_none() {
                self.account.avatar.clone_from(&account.avatar);
            }
        }
        if self.check_session {
            if posts.iter().any(|p| p.link_card.is_some()) {
                self.checkpoint("Verified a website preview from the account timeline");
            }
            if posts.iter().any(|p| p.truncated) {
                self.checkpoint("Verified a long post disclosure from the account timeline");
            }
        }
        if pane == Pane::CheckAccount {
            let (next, _target) = self.x.pending.take().ok_or("This notification expired.")?;
            self.end_pane();
            #[cfg(target_os = "macos")]
            if next == Service::Notifications
                && let Some(path) = _target
            {
                let profile = path.strip_prefix('/').is_some_and(|handle| {
                    !handle.contains('/') && !handle.eq_ignore_ascii_case("home")
                });
                if !self.store.data.notices.detailed()
                    || !self.login.scripting_allowed()
                    || !(path.contains("/status/") || profile)
                    || !zitter_api::account::valid_path(&path)
                {
                    return Err("This notification expired.".into());
                }
                self.discover_target(&path);
                return Ok(());
            }
            self.service(next, None);
            return Ok(());
        }
        let new_profile = matches!(
            pane,
            Pane::Author { append: false, .. }
                | Pane::Feed {
                    source: Source::Profile,
                    append: false,
                }
        );
        let mut valid_empty = new_profile && profile.is_some();
        if let Pane::ProfileTab {
            handle,
            tab,
            append,
        } = &pane
        {
            if !self.live_profile()
                || self
                    .profile_handle()
                    .is_none_or(|h| !h.eq_ignore_ascii_case(handle))
                || (*append && self.profile_tab() != *tab)
                || (!append && profile.is_none())
                || prepend
            {
                return Err("This profile changed. Open the tab again.".into());
            }
            valid_empty = !append;
        }
        let target = zitter_api::account::profile_tab(&path)
            .map_or_else(|| path.trim_start_matches('/'), |(handle, _)| handle);
        if profile
            .as_ref()
            .is_some_and(|p| !target.eq_ignore_ascii_case(&p.author.handle))
        {
            return Err("The loaded profile does not match the requested account.".into());
        }
        if posts.is_empty() && pane != Pane::SignIn && !valid_empty {
            return Err("No posts are available for this view.".into());
        }
        if let Pane::Thread { id, append: false } = &pane
            && !posts.iter().any(|p| &p.id == id)
        {
            return Err("The requested post is unavailable.".into());
        }
        if pane == Pane::SignIn {
            let store = self.login.accept(&account, self.x.profile.as_deref())?;
            self.enter(Session::SignedIn, account, Some(store), Vec::new());
            self.checkpoint("Verified X account on Home");
            self.checkpoint(if posts.is_empty() {
                "Home has no visible posts yet"
            } else {
                "Native timeline received posts"
            });
        }
        let same_feed = !matches!(self.view, View::Thread | View::Results)
            && matches!(&pane, Pane::Feed { source, .. } if *source == self.source);
        let switched_tab = path == "/home"
            && home_tab
                .as_deref()
                .and_then(zitter_api::home::Tab::from_label)
                .zip(
                    self.x
                        .home_tab
                        .as_deref()
                        .and_then(zitter_api::home::Tab::from_label),
                )
                .is_some_and(|(a, b)| a != b);
        if prepend
            && self.x.home_tab != home_tab
            && !(self.posts.is_empty() && self.x.home_tab.is_none())
        {
            return Err("The Home feed changed. Refresh to see it.".into());
        }
        let append = match &pane {
            Pane::Feed { append, .. } => *append && same_feed && !switched_tab,
            Pane::Thread { append, .. }
            | Pane::Author { append, .. }
            | Pane::ProfileTab { append, .. } => *append,
            _ => false,
        };
        if append && path == "/home" && !self.x.matches_home_tab(home_tab.as_deref()) {
            return Err("Choose For you or Following before loading older posts.".into());
        }
        if extending && (!append || path != "/home" || self.view != View::Timeline) {
            return Err("Home changed before the remaining posts arrived.".into());
        }
        if path == "/home" && (home_tab.is_some() || !append) {
            self.x.home_tab = home_tab;
        }
        // The first detail render can include a blank reply counter while
        // the Home row already advertised replies. Keep observing that post.
        let expected = if let Pane::Thread { id, .. } = &pane
            && initial_thread
        {
            self.posts
                .iter()
                .chain(&self.store.data.saved)
                .chain(&self.x_bookmarks.posts)
                .any(|p| &p.id == id && p.replies > 0)
        } else {
            false
        };
        // Grid captions and posters belong only in the grid. Never treat
        // a thumbnail as a post body, observed engagement or a bookmark.
        if let Pane::ProfileTab {
            tab: profile_tabs::Tab::Media,
            ..
        } = &pane
        {
            posts.retain(|p| !p.photos.is_empty() || p.video.is_some());
            if append
                && posts
                    .iter()
                    .all(|p| self.posts.iter().any(|old| old.id == p.id))
            {
                return Err("These posts are already loaded.".into());
            }
            let page = Page {
                next: (!posts.is_empty()).then(|| "visible".into()),
                posts,
            };
            self.install_profile_tab(profile_tabs::Tab::Media, page, append, profile);
            if !append {
                self.end_pane();
            }
            return Ok(());
        }
        if let Pane::Thread { id, append: true } = &pane {
            if self.view != View::Thread || reader::id_from_link(&self.lookup).as_ref() != Some(id)
            {
                return Err("The conversation changed. Reopen the post to continue.".into());
            }
            if let Some(root) = self.posts.first_mut().filter(|post| &post.id == id) {
                self.details.thread.hydrate(root, &posts, &ancestors);
            }
        }
        let from_grid = self.profile_tab() == profile_tabs::Tab::Media;
        self.x_bookmarks.observe(&bookmark_known, &bookmarked);
        let mut found_new = false;
        // Map real states instead of incrementing counters on click or on dismissal.
        for (is_reply_or_post, p) in posts
            .iter_mut()
            .map(|p| (true, p))
            .chain(ancestors.iter_mut().map(|p| (false, p)))
        {
            let knows_like = like_known.contains(&p.id);
            let knows_repost = repost_known.contains(&p.id);
            if knows_like {
                self.liked.remove(&p.id);
            }
            if knows_repost {
                self.reposted.remove(&p.id);
            }
            if let Some(existing) = self.posts.iter_mut().find(|post| post.id == p.id) {
                merge_post(existing, p, knows_like, knows_repost);
                if !append
                    && !from_grid
                    && p.author
                        .handle
                        .eq_ignore_ascii_case(&existing.author.handle)
                {
                    merge_post(p, existing, true, true);
                }
            } else if is_reply_or_post {
                found_new = true;
            }
            for existing in self
                .store
                .data
                .saved
                .iter_mut()
                .chain(&mut self.x_bookmarks.posts)
                .chain(self.details.posts_mut())
                .chain(self.x.own_tabs.posts_mut())
                .chain(self.x.author_tabs.posts_mut())
                .chain(
                    self.cache
                        .values_mut()
                        .flat_map(|page| page.posts.iter_mut()),
                )
                .filter(|post| post.id == p.id)
            {
                merge_post(existing, p, knows_like, knows_repost);
            }
        }
        self.analytics
            .observe(&posts, &self.account.handle, &like_known, &repost_known);
        self.liked.extend(liked);
        self.reposted.extend(reposted);
        if append && !found_new && !filling {
            return Err("These posts are already loaded.".into());
        }
        #[cfg(target_os = "macos")]
        let sidebar_pending = if path == "/home" {
            self.receive_recommendations(sidebar, !append);
            !append && self.missing_recommendations()
        } else {
            false
        };
        let mut profile = profile;
        #[cfg(target_os = "macos")]
        let missing_follow = if !append
            && matches!(pane, Pane::Author { .. } | Pane::ProfileTab { .. })
            && !target.eq_ignore_ascii_case(&self.account.handle)
        {
            // Posts may paint before the entire profile header. Share the
            // same delayed read even if every post already has an avatar.
            if let Some(header) = &profile {
                self.check_profile_follow(header);
            }
            profile
                .as_ref()
                .is_none_or(|header| header.follow.is_none())
        } else {
            false
        };
        if new_profile {
            if path.eq_ignore_ascii_case(&format!("/{}", self.account.handle)) {
                if profile
                    .as_ref()
                    .is_some_and(|p| p.following.is_some() && p.followers.is_some())
                {
                    self.checkpoint("Native profile received both connection links");
                }
                self.x.own_profile = profile.take();
            }
            self.checkpoint("Native profile opened");
        }
        if self.check_session && posts.iter().any(|p| !p.photos.is_empty()) {
            self.checkpoint(
                if posts
                    .iter()
                    .any(|p| p.photo_descriptions.iter().any(Option::is_some))
                {
                    "Native view received described photos"
                } else {
                    "Native view received photos without descriptions"
                },
            );
        }
        let focal_only = initial_thread && posts.len() == 1;
        let empty_thread =
            focal_only && posts[0].replies == 0 && !expected && !snapshot.thread_pending;
        let end = matches!(pane, Pane::Thread { .. }) && snapshot.thread_ended;
        let page = Page {
            next: (!posts.is_empty() && !empty_thread && !end).then(|| "visible".into()),
            posts,
        };
        #[cfg(target_os = "macos")]
        let missing_pictures = path == "/home" && self.account.avatar.is_none()
            || page.posts.iter().any(|p| {
                p.author.avatar.is_none()
                    || p.quote.as_ref().is_some_and(|q| q.author.avatar.is_none())
                    || p.link_card.as_ref().is_some_and(|c| c.image.is_none())
            });
        #[cfg(target_os = "macos")]
        let inspect_reply = matches!(pane, Pane::Thread { append: false, .. })
            && self.x.pane.as_ref() == Some(&pane)
            && self
                .x
                .thread_attempt
                .as_ref()
                .is_some_and(|a| a.check_reply && a.phase == ThreadPhase::Opening);
        let connected = pane == Pane::SignIn;
        match pane {
            Pane::SignIn => {
                self.set_page(page, false);
                self.notify(format!("Signed in as @{}", self.account.handle));
            }
            Pane::Feed { source, .. } => {
                if source == Source::Profile && !append {
                    self.x.own_tabs = Default::default();
                }
                if source == Source::Profile && !page.posts.is_empty() {
                    self.checkpoint("Native profile received posts");
                }
                // An older page can arrive after the reader has started
                // typing. Re-entering the same workspace drops input focus.
                if !append || self.desk != Desk::Feed {
                    self.workspace(Desk::Feed);
                }
                if self.source != source
                    || matches!(
                        self.view,
                        View::Thread | View::Results | View::Saved | View::Drafts
                    )
                {
                    self.cache.remove(&source);
                    self.view = match source {
                        Source::Home => View::Timeline,
                        Source::Mentions => View::Mentions,
                        Source::Profile => View::Profile,
                    };
                    self.source = source;
                    self.query.clear();
                    self.sort = Sort::Following;
                    self.previous = None;
                    self.details = Default::default();
                    self.lookup.clear();
                }
                if prepend {
                    // X's order is authoritative for the refreshed section. A
                    // partially rendered first page must not discard older posts.
                    let old = std::mem::take(&mut self.posts);
                    self.set_page(page, false);
                    if self.check_session {
                        let unseen = self
                            .posts
                            .iter()
                            .take(2)
                            .take_while(|p| !old.iter().any(|q| p.id == q.id))
                            .count();
                        self.checkpoint(match unseen {
                            0 => "Native Home kept a known first post",
                            1 => "Verified a previously unseen first post in native Home",
                            _ => "Verified multiple previously unseen posts at the top of native Home",
                        });
                    }
                    self.set_page(
                        Page {
                            posts: old,
                            next: Some("visible".into()),
                        },
                        true,
                    );
                    self.posts.truncate(500);
                } else {
                    self.set_page(page, append);
                }
                reconcile_portraits(&mut self.posts);
                if switched_tab {
                    self.cache.remove(&Source::Home);
                    self.query.clear();
                    self.sort = Sort::Following;
                }
            }
            Pane::Thread { id, append } => {
                let replies = initial_thread && page.posts.len() > 1;
                // Retain the author's validated path on refresh, even when
                // a later page no longer contains the focal article.
                let url = if append && reader::id_from_link(&self.lookup).as_ref() == Some(&id) {
                    self.lookup.clone()
                } else if zitter_api::account::valid_path(&path) && !path.starts_with("/i/") {
                    format!("https://x.com{path}")
                } else {
                    actions::thread(&id)?
                };
                self.show_lookup_context(url, page, append, ancestors);
                if initial_thread {
                    if !filling {
                        self.workspace(Desk::Feed);
                    }
                    #[cfg(target_os = "macos")]
                    if self.check_session
                        && let Some(web) = &self.x.surface
                    {
                        eprintln!(
                            "Zitter check | App page loads through post {}",
                            web.navigation_count()
                        );
                        // If the first paint contains just the parent, wait
                        // for the existing reply read before inspecting.
                        if !focal_only || end {
                            self.inspect_reply_control();
                        }
                    }
                    if !self.details.thread.parents.is_empty() {
                        self.checkpoint("Native conversation received earlier posts");
                    }
                    self.checkpoint(if replies {
                        "Native post opened with replies"
                    } else {
                        "Native post opened"
                    });
                }
            }
            Pane::Author { handle, append } => {
                if !page.posts.is_empty() {
                    self.checkpoint("Native author profile received posts");
                }
                self.apply(Update::Lookup(format!("@{handle}"), page, append));
                if !append {
                    self.x.author_profile = profile;
                    self.x.author_tabs = Default::default();
                    self.workspace(Desk::Feed);
                }
            }
            Pane::ProfileTab { tab, append, .. } => {
                if !append && self.view == View::Profile {
                    match tab {
                        profile_tabs::Tab::Replies => {
                            self.checkpoint("Native profile Replies verified")
                        }
                        profile_tabs::Tab::Posts => {
                            self.checkpoint("Native profile Posts verified")
                        }
                        _ => {}
                    }
                }
                self.install_profile_tab(tab, page, append, profile);
            }
            Pane::CheckAccount => unreachable!(),
        }
        if !prepend && self.x.pane.is_some() {
            self.end_pane();
        }
        if self.check_session && path == "/home" && self.view == View::Timeline {
            let rows =
                self.store
                    .data
                    .list(&self.posts, None, self.view, self.list_sort(), &self.query);
            self.checkpoint(if rows.len() > 1 {
                "Native Home has multiple displayable posts"
            } else if self.posts.len() > rows.len() {
                "Native Home is limited by the current filters"
            } else if self.posts.is_empty() {
                "Native Home is awaiting the first post"
            } else {
                "Native Home received only the first post"
            });
        }
        #[cfg(target_os = "macos")]
        if focal_only && !end {
            self.observe_replies(!empty_thread);
        }
        #[cfg(target_os = "macos")]
        if !self.loading_replies() && !extending {
            // Share the one post-paint check. A late sidebar doesn't need
            // its own timer, new navigation or second callback.
            let missing_tab = path == "/home" && self.x.home_tab.is_none() && !append;
            let short_home = path == "/home" && !append && (1..=3).contains(&self.posts.len());
            self.schedule_pictures(
                path,
                missing_pictures || missing_follow || sidebar_pending || missing_tab || short_home,
            );
        }
        // Only the one-shot saved-session check can request this second
        // read. end_pane has already destroyed the originating attempt.
        #[cfg(target_os = "macos")]
        if inspect_reply {
            self.check_loaded_reply();
        }
        if connected {
            if self
                .x
                .home_tab
                .as_deref()
                .and_then(zitter_api::home::Tab::from_label)
                .is_some()
            {
                self.checkpoint("Verified active Home tab");
            }
            if !repost_known.is_empty() {
                self.checkpoint("Read native repost state from Home");
            }
            #[cfg(target_os = "macos")]
            if !matches!(
                self.launch,
                Launch::CheckPost | Launch::CheckReply | Launch::CheckProfile
            ) {
                self.inspect_controls();
            }
            self.launch_destination();
            #[cfg(target_os = "macos")]
            if self.posts.is_empty() && self.view == View::Timeline && self.desk == Desk::Feed {
                self.resume_home();
            }
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn check_loaded_reply(&mut self) {
        if self.check_session
            && self.can_interact()
            && self.login.remembered()
            && self.x.profile.as_deref() == self.login.profile()
            && self.dialog == Dialog::None
            && self
                .ctx
                .input(|i| i.focused && i.viewport().minimized != Some(true))
        {
            if let Some(url) = check_reply_url(&self.keyboard_posts()) {
                self.checkpoint("Opening one reply from the loaded conversation");
                self.lookup(url, false);
            } else {
                self.checkpoint("No eligible reply on the first conversation page");
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn account_frame(&mut self, _: &Context, _: &mut eframe::Frame) {
        self.end_pane();
        self.error = Some("Account sign-in is available on macOS.".into());
    }
}

#[cfg(target_os = "macos")]
fn check_post_url(posts: &[&Post]) -> Option<String> {
    posts
        .iter()
        .filter(|p| {
            let handle = &p.author.handle;
            p.replies > 0
                && p.id.len() >= 2
                && p.reply_to.is_none()
                && p.reposted_by.is_none()
                && !handle.eq_ignore_ascii_case("i")
                && zitter_api::account::valid_path(&format!("/{handle}"))
                && zitter_api::account::valid_path(&format!("/{handle}/status/{}", p.id))
        })
        .max_by_key(|p| p.replies)
        .map(|p| format!("https://x.com/{}/status/{}", p.author.handle, p.id))
}

#[cfg(target_os = "macos")]
fn check_reply_url(posts: &[&Post]) -> Option<String> {
    let (focal, replies) = posts.split_first()?;
    // Select only a byline permalink from the initial verified reply list.
    // Prefer an explicit relationship. Never use a link in the post body.
    replies
        .iter()
        .copied()
        .filter(|p| {
            p.reposted_by.is_none()
                && p.id.len() >= 2
                && p.id.parse::<u128>().ok() > focal.id.parse::<u128>().ok()
                && !p.author.handle.contains('/')
                && !p.author.handle.eq_ignore_ascii_case("i")
                && zitter_api::account::valid_path(&format!("/{}/status/{}", p.author.handle, p.id))
                && p.reply_to.as_deref().is_none_or(|id| id == focal.id)
        })
        .min_by_key(|p| p.reply_to.is_none())
        .map(|p| format!("https://x.com/{}/status/{}", p.author.handle, p.id))
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use crate::webkit::Surface;
    use zitter_api::account::{SNAPSHOT, parse_snapshot};

    impl AccountView {
        fn recent_thread_result(&self, now: Instant) -> bool {
            // A stale result from before a long sleep must go through a
            // fresh check. This grace period never initiates another read.
            self.read_timeout
                .is_some_and(|end| now.saturating_duration_since(end) < Duration::from_secs(5))
        }

        // Reuse the pager's parked Home for an alert click without replacing
        // the user's current page. Ordinary reads always use the primary view.
        fn read_surface(&self) -> Option<&Surface> {
            if self.pane == Some(Pane::CheckAccount) && self.pages.home.is_some() {
                return self.pages.home.as_ref();
            }
            self.surface.as_ref()
        }

        pub(super) fn cancel_reads(&mut self) {
            // Drop any receiver before navigating. A late response must not
            // update a different pane or a different account.
            self.read = None;
            self.read_timeout = None;
            self.next_read = None;
            self.deadline = None;
            self.auth = Default::default();
        }

        // Keep the route's observation budget across timeouts. A stale
        // WebKit callback must not start an entire new sign-in attempt.
        fn retry_sign_in_read(&mut self, now: Instant) {
            self.read = None;
            self.read_timeout = None;
            self.deadline = None;
            self.next_read = self.auth.retry_home_at(now);
            if self.next_read.is_none() {
                self.status = Some(
                    "Couldn’t verify your account on Home. Try again or go back to sign in.".into(),
                );
            }
        }

        pub(super) fn thread_issue(&self) -> Option<&'static str> {
            self.thread_attempt
                .as_ref()
                .filter(|a| a.failed())
                .map(|_| "Couldn’t load this conversation.")
        }

        // Leave the selected post and Back button in place. Dropping the
        // receiver first makes any late WebKit completion harmless.
        pub(super) fn fail_thread(&mut self) {
            self.cancel_reads();
            self.destination = None;
            self.status = None;
            if let Some(attempt) = &mut self.thread_attempt {
                attempt.phase = if attempt.phase == ThreadPhase::Opening {
                    ThreadPhase::Failed
                } else {
                    ThreadPhase::Stalled
                };
            }
        }

        pub(super) fn expire_read(&mut self, now: Instant) -> bool {
            if ![self.deadline, self.read_timeout]
                .into_iter()
                .flatten()
                .any(|until| now >= until)
            {
                return false;
            }
            if self.pane == Some(Pane::SignIn) {
                self.retry_sign_in_read(now);
            } else {
                self.cancel_reads();
            }
            if self.status.is_none() {
                self.status = Some(
                    "X is taking longer than expected. Wait for it to load, then try again.".into(),
                );
            }
            true
        }
    }

    impl App {
        pub(super) fn keep_thread_preview(&mut self) -> bool {
            if self.x.thread_attempt.is_none() || !self.thread_session() {
                return false;
            }
            if self.check_session {
                let issue = match (&self.x.pane, self.x.read_surface()) {
                    (_, None) => "No source view",
                    (_, Some(web)) if web.loading() => "Conversation still loading",
                    (Some(pane), Some(web))
                        if web
                            .path()
                            .is_none_or(|path| !pane.accepts(&path, &self.account.handle)) =>
                    {
                        "Conversation route changed"
                    }
                    _ => "No verified post in conversation",
                };
                self.checkpoint(issue);
            }
            self.x.fail_thread();
            self.checkpoint("Native conversation unavailable");
            self.ctx.request_repaint();
            true
        }

        pub(crate) fn thread_session(&self) -> bool {
            self.signed_in()
                && self.x.profile.as_deref() == self.login.profile()
                && !self.alerts.suspended()
                && self.login.scripting_allowed()
        }

        fn mounted_thread(&self) -> bool {
            let (Some(attempt), Some(web), Some(pane @ Pane::Thread { append: false, .. })) =
                (&self.x.thread_attempt, self.x.read_surface(), &self.x.pane)
            else {
                return false;
            };
            self.thread_session()
                && !web.loading()
                && web.path().is_some_and(|path| {
                    attempt.matches(&path) && pane.accepts(&path, &self.account.handle)
                })
        }

        // Returning to a window may wake WebKit after the initial deadline.
        // Give that document one short chance to finish. A second focus
        // change cannot restart the check, even if the first one failed.
        pub(super) fn resume_thread(&mut self, now: Instant) {
            if self
                .x
                .thread_attempt
                .as_ref()
                .is_some_and(|a| a.phase == ThreadPhase::Failed)
                && self.mounted_thread()
            {
                let attempt = self.x.thread_attempt.as_mut().unwrap();
                attempt.phase = ThreadPhase::Returning;
                self.x.next_read = Some(now + Duration::from_millis(400));
                self.x.deadline = Some(now + Duration::from_secs(2));
                self.ctx.request_repaint();
            }
        }

        pub(super) fn retry_thread(&mut self) {
            let (Some(pane @ Pane::Thread { append: false, .. }), Some(attempt)) = (
                &self.x.pane,
                self.x.thread_attempt.as_ref().filter(|a| a.failed()),
            ) else {
                return;
            };
            let valid = attempt.url.strip_prefix("https://x.com").is_some_and(|p| {
                zitter_api::account::valid_path(p) && pane.accepts(p, &self.account.handle)
            });
            if !valid || !self.thread_session() {
                self.end_pane();
                self.error = Some("Verify your account on Home before opening a post.".into());
                return;
            }
            if self.mounted_thread() {
                self.x.thread_attempt.as_mut().unwrap().phase = ThreadPhase::Retrying;
                self.sample(&self.ctx.clone());
                self.ctx.request_repaint();
            } else {
                self.open_account(pane.clone(), Ok(attempt.url.clone()));
            }
        }

        // The --check-post run takes exactly one ordinary foreground route
        // through the same handler as a Home click. It accepts no URL input.
        pub(crate) fn check_home_post(&mut self, check_reply: bool) {
            if !self.check_session
                || !self.login.remembered()
                || !self.can_interact()
                || self.x.profile.as_deref() != self.login.profile()
                || self.desk != Desk::Feed
                || self.view != View::Timeline
                || self.source != Source::Home
                || self.dialog != Dialog::None
                || self
                    .x
                    .surface
                    .as_ref()
                    .and_then(|web| web.path())
                    .as_deref()
                    != Some("/home")
            {
                self.checkpoint("Post check requires a verified Home");
                return;
            }
            let candidates =
                self.store
                    .data
                    .list(&self.posts, None, self.view, self.sort, &self.query);
            let Some(url) = check_post_url(&candidates) else {
                self.checkpoint("No eligible posts with replies on this Home page");
                return;
            };
            self.checkpoint("Opening one Home conversation");
            self.lookup(url, false);
            if let Some(attempt) = &mut self.x.thread_attempt {
                attempt.check_reply = check_reply;
            }
        }

        fn prepare_surface(&mut self, frame: &eframe::Frame, pane: &Pane) -> Result<(), String> {
            if !self.login.scripting_allowed() {
                return Err("Allow website scripting before connecting to X.".into());
            }
            let Some(url) = self.x.destination.take() else {
                return Ok(());
            };
            if *pane == Pane::CheckAccount {
                if self.alerts.suspended() || self.x.pending.is_none() {
                    return Err("Verify your account on Home before opening this alert.".into());
                }
                // Only a recently healthy Home can avoid navigation. The
                // click still requires a fresh, main-frame DOM observation.
                if self.alerts.recent_home(Instant::now())
                    && self
                        .x
                        .read_surface()
                        .is_some_and(|web| !web.loading() && web.path().as_deref() == Some("/home"))
                {
                    let now = Instant::now();
                    self.x.next_read = Some(now);
                    self.x.deadline = Some(now + Duration::from_secs(5));
                    return Ok(());
                }
            }
            if self.x.surface.is_none() {
                let profile = if *pane == Pane::SignIn {
                    self.login.profile().map(str::to_owned)
                } else {
                    None
                };
                self.x.profile = profile;
                self.x.surface = Some(match self.x.profile.as_deref() {
                    Some(id) => Surface::persistent(frame, id)?,
                    None => Surface::new(frame)?,
                });
            }
            if *pane != Pane::SignIn {
                self.stop_video();
                self.park_thread(frame);
                self.x
                    .pages
                    .preserve_home(&mut self.x.surface, frame, &url)?;
            }
            let web = self.x.surface.as_ref().unwrap();
            if *pane != Pane::SignIn {
                web.stage();
            }
            web.load(&url)?;
            self.x.next_read = Some(Instant::now() + Duration::from_millis(350));
            if *pane != Pane::SignIn {
                self.x.deadline = Some(Instant::now() + Duration::from_secs(15));
            }
            Ok(())
        }

        fn sample(&mut self, ctx: &Context) {
            let (tx, rx) = mpsc::sync_channel(1);
            self.x.read = Some(rx);
            self.x.read_timeout = Some(Instant::now() + Duration::from_secs(5));
            self.x.next_read = None;
            let Some(web) = self.x.read_surface() else {
                return;
            };
            let repaint = ctx.clone();
            let receive = move |data| {
                let _ = tx.send(data);
                repaint.request_repaint();
            };
            if self.x.pane == Some(Pane::CheckAccount) {
                web.evaluate_badge(zitter_api::alerts::CHECK_OWNER, receive);
            } else {
                web.evaluate(SNAPSHOT, receive);
            }
        }

        pub(super) fn poll_account(&mut self, ctx: &Context, pane: &Pane) {
            let now = Instant::now();
            let thread = matches!(pane, Pane::Thread { append: false, .. });
            if thread && !self.thread_session() {
                self.x.cancel_reads();
                self.x.status = Some("Verify your account on Home before opening a post.".into());
                return;
            }
            let phase = self.x.thread_attempt.as_ref().map(|a| a.phase);
            if matches!(phase, Some(ThreadPhase::Returning | ThreadPhase::Retrying))
                && (!self.mounted_thread()
                    || !ctx.input(|i| i.focused && i.viewport().minimized != Some(true)))
            {
                self.x.fail_thread();
                ctx.request_repaint();
                return;
            }
            // AppKit can defer a repaint while the window is covered. A
            // queued thread result must still pass all live route and owner
            // checks. Never extend a deadline to wait for a missing result.
            let ready = self.x.read.as_ref().map(|rx| rx.try_recv());
            let queued_thread = thread
                && matches!(&ready, Some(Ok(Ok(s))) if s != "null")
                && self.x.recent_thread_result(now);
            if !queued_thread && self.x.expire_read(now) {
                return;
            }
            if let Some(result) = ready {
                let raw = match result {
                    Ok(value) => value,
                    Err(mpsc::TryRecvError::Empty) => return,
                    Err(_) => Err("The X page changed before it could be read.".into()),
                };
                self.x.read = None;
                self.x.read_timeout = None;
                // Only the explicit Retry gesture may replace a still-empty
                // document. A malformed response or changed owner cannot
                // queue another navigation.
                if raw.as_deref() == Ok("null") && phase == Some(ThreadPhase::Retrying) {
                    let url = self.x.thread_attempt.as_ref().unwrap().url.clone();
                    self.open_account(pane.clone(), Ok(url));
                    return;
                }
                let login = *pane == Pane::SignIn;
                let auto = self.x.deadline.is_some();
                let mut verified_page = false;
                let result = raw.and_then(|s| parse_snapshot(&s)).and_then(|snapshot| {
                    // import_page verifies the Home owner independently of
                    // the feed. A new account can have no posts to import.
                    if self.x.read_surface().is_none_or(|web| {
                        web.loading() || web.path().as_deref() != Some(&snapshot.path)
                    }) {
                        return Err(
                            "The page changed. Read it again when it finishes loading.".into()
                        );
                    }
                    if login {
                        if snapshot.path != "/home" {
                            return Err("Waiting for X Home.".into());
                        }
                        if snapshot.posts.is_empty() && self.x.auth.wait_for_posts(now) {
                            return Err("Loading your timeline…".into());
                        }
                        verified_page = true;
                    } else if snapshot.profile.is_some()
                        && snapshot.posts.is_empty()
                        && self.x.auth.wait_for_posts(now)
                    {
                        // A profile header often arrives before its posts.
                        // Give them a chance to render, then allow the
                        // verified header to stand on its own.
                        return Err("Loading profile posts…".into());
                    }
                    self.receive_account(snapshot)
                });
                match result {
                    Ok(()) => return,
                    Err(_) if login && !verified_page => {
                        // No account yet, a redirect, or a partially rendered
                        // Home. Only a verified owner can unlock the library.
                        self.x.retry_sign_in_read(now);
                    }
                    Err(msg)
                        if auto
                            && !(matches!(pane, Pane::Thread { .. })
                                && self.alerts.suspended())
                            && !(*pane == Pane::CheckAccount && self.x.pending.is_none())
                            && self.x.deadline.is_some_and(|d| now < d) =>
                    {
                        self.x.status = Some(msg);
                        self.x.next_read = Some(now + Duration::from_millis(550));
                    }
                    Err(msg) => {
                        self.x.status = Some(msg);
                        self.x.deadline = None;
                        self.x.next_read = None;
                    }
                }
            }
            if let Some(t) = self.x.next_read
                && t <= now
                && let Some(web) = self.x.read_surface()
                && !web.loading()
                && web
                    .path()
                    .is_some_and(|path| pane.accepts(&path, &self.account.handle))
            {
                if *pane == Pane::SignIn {
                    self.x.auth.reading_home(now);
                } else {
                    self.x.deadline.get_or_insert(now + Duration::from_secs(12));
                }
                self.sample(ctx);
            }
        }

        pub(crate) fn account_frame(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
            let Some(pane) = self.x.pane.clone() else {
                return;
            };
            let opening =
                self.x.destination.is_some() && matches!(pane, Pane::Thread { append: false, .. });
            if let Err(e) = self.prepare_surface(frame, &pane) {
                if !e.starts_with("X page loads are paused") && self.keep_thread_preview() {
                    return;
                }
                if pane == Pane::SignIn {
                    self.x = AccountView::default();
                    self.checkpoint("Unable to open the saved WebKit profile");
                } else {
                    self.end_pane();
                }
                self.error = Some(e);
                return;
            }
            if opening && let Some(attempt) = &self.x.thread_attempt {
                let url = attempt.url.clone();
                let check_reply = attempt.check_reply;
                if self.start_open_thread(&url, check_reply) {
                    self.draw(ctx);
                    return;
                }
            }
            if pane == Pane::SignIn {
                self.sign_in_frame(ctx);
                return;
            }
            CentralPanel::default()
                .frame(Frame::NONE.fill(ctx.style().visuals.panel_fill))
                .show(ctx, |ui| {
                    let left = self.account_sidebar(ui) + 1.;
                    if self.x.pane.as_ref() == Some(&pane) && self.x.destination.is_none() {
                        self.reading_frame(ctx, &pane, left, ui);
                    }
                });
            if self.x.pane.as_ref() == Some(&pane) && self.x.destination.is_none() {
                if self.x.thread_issue().is_none() {
                    self.poll_account(ctx, &pane);
                }
                // A verified alert can have just queued its exact thread.
                if self.x.pane.as_ref() == Some(&pane)
                    && self.x.destination.is_none()
                    && self.x.deadline.is_none()
                    && self.x.read.is_none()
                {
                    if self.x.thread_issue().is_some() || self.keep_thread_preview() {
                        // A deferred redraw can deliver the focus event on
                        // the very frame that observes an expired deadline.
                        if ctx.input(|i| {
                            i.focused
                                && i.viewport().minimized != Some(true)
                                && i.events.contains(&Event::WindowFocused(true))
                        }) {
                            self.resume_thread(Instant::now());
                        }
                        return;
                    }
                    let msg = self
                        .x
                        .status
                        .take()
                        .unwrap_or_else(|| "This view is unavailable. Please retry.".into());
                    self.end_pane();
                    self.error = Some(msg);
                }
            }
            ctx.request_repaint_after(Duration::from_millis(180));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zitter_api::account::parse_snapshot;

    fn snapshot(path: &str, owner: &str, id: &str, reacted: bool) -> AccountSnapshot {
        parse_snapshot(
            &serde_json::json!({
                "path":path,
                "home_tab":(path == "/home").then_some("For you"),
                "account":{"id":"","handle":owner,"name":"An X reader"},
                "posts":[{
                    "id":id,"text":"A post seen by the signed-in reader",
                    "author":{"id":"","name":"Author","handle":"writer"},
                    "created_at":"2026-06-14T11:00:00Z",
                    "liked":reacted,"reposted":reacted,
                    "likes":if reacted{464}else{463},"reposts":if reacted{7}else{6}
                }]
            })
            .to_string(),
        )
        .unwrap()
    }

    #[test]
    fn a_missing_portrait_can_only_borrow_an_unambiguous_feed_match() {
        let mut original = snapshot("/home", "reader", "123", false).posts.remove(0);
        original.author.id = "42".into();
        let mut other = original.clone();
        other.id = "456".into();
        other.author.handle.make_ascii_uppercase();
        other.author.avatar = Some("known".into());
        let mut rows = vec![original.clone(), other.clone()];
        reconcile_portraits(&mut rows);
        assert_eq!(rows[0].author.avatar.as_deref(), Some("known"));
        rows[0] = original;
        rows[1].author.id = "43".into();
        reconcile_portraits(&mut rows);
        assert!(rows[0].author.avatar.is_none());
        rows[1].author.id.clear();
        other.author.avatar = Some("conflicting".into());
        rows.push(other);
        reconcile_portraits(&mut rows);
        assert!(rows[0].author.avatar.is_none());
    }

    #[test]
    fn overlapping_rows_fill_only_same_author_and_quote_portraits() {
        let mut post = snapshot("/home", "reader", "123", false).posts.remove(0);
        post.quote = Some(Box::new(zitter_api::QuotedPost {
            author: Author {
                handle: "quoted".into(),
                id: "2".into(),
                ..post.author.clone()
            },
            id: "44".into(),
            text: "Original".into(),
            photo: None,
        }));
        let mut fresh = post.clone();
        fresh.author.avatar = Some("first".into());
        fresh.text = "Different".into();
        fresh.quote.as_mut().unwrap().author.avatar = Some("second".into());
        fresh.author.handle = "other".into();
        assert!(!fill_portraits(&mut post, &fresh));
        fresh.author.handle = "WRITER".into();
        fresh.quote.as_mut().unwrap().author.id = "3".into();
        assert!(fill_portraits(&mut post, &fresh));
        assert!(post.quote.as_ref().unwrap().author.avatar.is_none());
        fresh.quote.as_mut().unwrap().author.id = "2".into();
        fresh.author.avatar = Some("replacement".into());
        assert!(fill_portraits(&mut post, &fresh));
        assert_eq!(post.author.avatar.as_deref(), Some("first"));
        assert_eq!(post.quote.unwrap().author.avatar.as_deref(), Some("second"));
        assert_ne!(post.text, fresh.text);
    }

    #[test]
    fn a_partial_gallery_can_gain_descriptions_without_relabeling_photos() {
        let mut stored = snapshot("/home", "reader", "123", false).posts.remove(0);
        stored.photos = vec!["first".into(), "second".into()];
        stored.photo_descriptions = vec![Some("Existing".into()), None];
        let mut fresh = stored.clone();
        fresh.photos = vec!["second".into(), "first".into(), "third".into()];
        fresh.photo_descriptions = vec![
            Some("Sea".into()),
            Some("Changed".into()),
            Some("Sky".into()),
        ];
        let mut other = fresh.clone();
        other.author.handle = "elsewhere".into();
        assert!(!fill_descriptions(&mut stored, &other));
        merge_post(&mut stored, &fresh, false, false);
        assert_eq!(stored.photos, ["first", "second", "third"]);
        assert_eq!(stored.photo_description(0), Some("Existing"));
        assert_eq!(stored.photo_description(1), Some("Sea"));
        assert_eq!(stored.photo_description(2), Some("Sky"));
        assert!(!fill_descriptions(&mut stored, &fresh));
    }

    #[test]
    fn opening_a_long_post_upgrades_only_the_matching_preview_once() {
        let mut p = snapshot("/home", "reader", "123", false).posts.remove(0);
        p.text = "First line…".into();
        p.truncated = true;
        let old = p.clone();
        let mut full = p.clone();
        full.text = "First line\nSecond line #news".into();
        full.truncated = false;
        full.author.handle = "other".into();
        merge_post(&mut p, &full, false, false);
        assert!(p.truncated);
        full.author.handle = old.author.handle.clone();
        merge_post(&mut p, &full, false, false);
        merge_post(&mut p, &old, false, false);
        assert_eq!(p.text, full.text);
        assert!(!p.truncated);
    }

    fn signed_in() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.store.data.quick = "Demo draft".into();
        app.query = "Demo search".into();
        app.open_account(Pane::SignIn, Ok(actions::SIGN_IN.into()));
        assert!(
            app.receive_account(snapshot("/other", "reader", "123", false))
                .is_err()
        );
        assert!(app.demo());
        app.receive_account(snapshot("/home", "reader", "123", false))
            .unwrap();
        assert!(app.signed_in());
        assert_eq!(app.account.handle, "reader");
        assert_eq!(app.posts.len(), 1);
        assert_eq!(app.posts[0].author.handle, "writer");
        assert!(app.store.data.quick.is_empty() && app.query.is_empty());
        assert!(app.store.data.snapshot.is_none());
        app
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reply_check_selects_at_most_one_matching_byline_and_never_follows_post_text() {
        let mut app = signed_in();
        let root = app.posts.first().unwrap().clone();
        let mut p = root.clone();
        p.id = "321".into();
        p.text = "https://x.com/fake/status/999".into();
        let mut direct = p.clone();
        direct.id = "400".into();
        direct.reply_to = Some(root.id.clone());
        assert_eq!(
            check_reply_url(&[&root, &p, &direct]).as_deref(),
            Some("https://x.com/writer/status/400")
        );
        p.author.handle = "unsafe/settings".into();
        direct.reply_to = Some(p.id.clone());
        assert!(check_reply_url(&[&root, &p, &direct]).is_none());
        app.launch = Launch::CheckReply;
        app.launch_destination();
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_post_check_never_follows_user_text_or_unverified_accounts() {
        let mut app = signed_in();
        app.check_session = true;
        let mut sample = app.posts[0].clone();
        sample.text = "https://elsewhere.invalid/w/status/11".into();
        assert_eq!(check_post_url(&[&sample]), None);
        sample.replies = 8;
        let mut tampered = sample.clone();
        tampered.author.handle = "not/an/author".into();
        tampered.replies = 90;
        assert_eq!(
            check_post_url(&[&tampered, &sample]).as_deref(),
            Some("https://x.com/writer/status/123")
        );
        app.posts = vec![sample];
        app.launch = Launch::CheckPost;
        app.launch_destination();
        assert!(matches!(app.launch, Launch::Home));
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        assert!(app.job.is_none() && app.dialog == Dialog::None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_failed_post_stays_open_and_only_an_explicit_retry_can_reload_it() {
        let mut app = signed_in();
        app.login.grant_for_test(false);
        let url = "https://x.com/writer/status/123";
        app.lookup(url.into(), false);
        let (tx, rx) = mpsc::sync_channel(1);
        app.x.read = Some(rx);
        assert!(app.keep_thread_preview());
        assert!(tx.send(Ok(String::new())).is_err());
        assert!(app.x.thread_issue().is_some());
        assert!(app.x.read.is_none() && app.x.deadline.is_none() && app.x.destination.is_none());
        assert_eq!(app.posts[0].id, "123");
        app.retry_thread();
        assert_eq!(app.x.destination.as_deref(), Some(url));
        assert!(app.x.thread_issue().is_none());
        app.x.destination = None;
        app.retry_thread();
        assert!(app.x.destination.is_none());
        assert!(app.keep_thread_preview());
        app.alerts.suspend();
        app.retry_thread();
        assert!(app.x.pane.is_none() && app.x.destination.is_none());
        assert!(app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_queued_result_has_bounded_grace_for_a_delayed_redraw_only_on_a_thread() {
        let mut app = signed_in();
        app.login.grant_for_test(false);
        let now = Instant::now();
        for (age, empty, checked) in [(1, false, true), (6, false, false), (1, true, false)] {
            app.lookup("https://x.com/writer/status/123".into(), false);
            let pane = app.x.pane.clone().unwrap();
            let (tx, rx) = mpsc::sync_channel(1);
            app.x.destination = None;
            app.x.read = Some(rx);
            app.x.read_timeout = Some(now - Duration::from_secs(age));
            app.x.deadline = app.x.read_timeout;
            tx.send(Ok(if empty { "null" } else { "{}" }.into()))
                .unwrap();
            app.poll_account(&app.ctx.clone(), &pane);
            // A malformed response reaching the parser gets the same
            // rejection as an on-time read. Nothing may bypass validation.
            assert_eq!(
                app.x
                    .status
                    .as_deref()
                    .unwrap()
                    .starts_with("Open your signed-in"),
                checked
            );
            assert!(app.x.read.is_none() && app.x.next_read.is_none());
            assert!(app.x.destination.is_none());
            assert_eq!(app.view, View::Timeline);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_focus_check_cannot_repeat_or_reload_and_back_discards_the_result() {
        let mut app = signed_in();
        app.login.grant_for_test(false);
        app.lookup("https://x.com/writer/status/123".into(), false);
        assert!(app.keep_thread_preview());
        app.resume_thread(Instant::now());
        assert!(app.x.thread_issue().is_some()); // No mounted page.
        app.x.thread_attempt.as_mut().unwrap().phase = ThreadPhase::Returning;
        app.x.fail_thread();
        assert!(matches!(
            app.x.thread_attempt.as_ref().unwrap().phase,
            ThreadPhase::Stalled
        ));
        assert!(app.x.destination.is_none() && app.x.next_read.is_none());
        let (tx, rx) = mpsc::sync_channel(1);
        app.x.read = Some(rx);
        app.end_pane();
        assert!(tx.send(Ok(String::new())).is_err());
        assert!(app.x.thread_attempt.is_none() && app.x.pane.is_none());
        assert!(app.x.destination.is_none() && app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn switching_profile_cancels_queued_results_and_cannot_reload_on_retry() {
        let mut app = signed_in();
        app.login.grant_for_test(false);
        app.lookup("https://x.com/writer/status/123".into(), false);
        let pane = app.x.pane.clone().unwrap();
        app.x.destination = None;
        let (tx, rx) = mpsc::sync_channel(1);
        app.x.read = Some(rx);
        app.x.read_timeout = Some(Instant::now());
        tx.send(Ok("null".into())).unwrap();
        app.x.thread_attempt.as_mut().unwrap().phase = ThreadPhase::Retrying;
        app.x.profile = Some("different".into());
        app.poll_account(&app.ctx.clone(), &pane);
        assert!(app.x.read.is_none() && app.x.destination.is_none());
        assert!(!app.keep_thread_preview());
        app.x.fail_thread();
        app.retry_thread();
        assert!(app.x.pane.is_none() && app.x.destination.is_none());
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn back_from_a_reply_restores_the_parent_conversation_then_home() {
        let mut app = signed_in();
        app.store.data.filters.no_replies = true;
        app.sort = Sort::Media;
        app.lookup("https://x.com/writer/status/123".into(), false);
        assert_eq!(
            app.x.destination.as_deref(),
            Some("https://x.com/writer/status/123")
        );
        let mut page = snapshot("/writer/status/123", "reader", "123", false);
        page.posts[0].replies = 1;
        let mut reply = snapshot("/writer/status/123", "reader", "456", false)
            .posts
            .remove(0);
        reply.reply_to = Some("123".into());
        page.posts.insert(0, reply);
        app.receive_account(page).unwrap();
        let visible = app
            .store
            .data
            .list(&app.posts, None, app.view, app.sort, "");
        assert_eq!(visible.len(), 2);
        assert_eq!(
            (visible[0].id.as_str(), visible[1].id.as_str()),
            ("123", "456")
        );
        app.selected = Some(1);
        app.lookup("https://x.com/writer/status/456".into(), false);
        app.receive_account(snapshot("/writer/status/456", "reader", "456", false))
            .unwrap();
        assert_eq!(app.posts[0].id, "456");
        assert!(app.next.is_none());
        app.back();
        assert_eq!(app.view, View::Thread);
        assert_eq!(app.posts.len(), 2);
        assert_eq!(app.posts[0].id, "123");
        assert_eq!(app.selected, Some(1));
        assert_eq!(app.next.as_deref(), Some("visible"));
        assert!(!app.to_top);
        assert!(app.x.pane.is_none() && app.job.is_none());
        app.back();
        assert_eq!(app.view, View::Timeline);
        assert_eq!(app.sort, Sort::Media);
        assert_eq!(app.posts.len(), 1);
        assert!(!app.to_top);
        assert!(app.x.pane.is_none() && app.job.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn navigating_between_two_profiles_and_a_post_keeps_their_headers_separate() {
        let mut app = signed_in();
        let open = |app: &mut App, name: &str| {
            app.discover_target(&format!("/{name}"));
            app.receive_account(
                parse_snapshot(
                    &serde_json::json!({
                        "path":format!("/{name}"), "account":{"handle":"reader"}, "posts":[],
                        "profile":{"handle":name,"name":name,"bio":format!("About {name}")}
                    })
                    .to_string(),
                )
                .unwrap(),
            )
            .unwrap();
        };
        open(&mut app, "artist");
        open(&mut app, "writer");
        app.discover_target("/writer/status/123");
        app.receive_account(snapshot("/writer/status/123", "reader", "123", false))
            .unwrap();
        app.back();
        assert_eq!(
            app.x.author_profile.as_ref().unwrap().bio.as_deref(),
            Some("About writer")
        );
        app.back();
        assert_eq!(
            app.x.author_profile.as_ref().unwrap().bio.as_deref(),
            Some("About artist")
        );
        assert_eq!(app.lookup, "@artist");
        app.back();
        assert_eq!(app.view, View::Timeline);
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn posts_before_the_author_header_schedule_one_read_even_with_complete_images() {
        let mut app = signed_in();
        app.login.grant_for_test(false);
        let pane = |append| Pane::Author {
            handle: "writer".into(),
            append,
        };
        let page = |id| {
            let mut page = snapshot("/writer", "reader", id, false);
            page.posts[0].author.avatar =
                Some("https://pbs.twimg.com/profile_images/123/writer.jpg".into());
            page
        };
        app.open_account(pane(false), Ok("https://x.com/writer".into()));
        app.receive_account(page("45")).unwrap();
        assert!(app.x.author_profile.is_none() && app.x.pictures.is_some());
        assert_eq!(app.posts[0].id, "45");

        app.import_page(pane(true), page("44"), false).unwrap();
        assert!(app.x.pictures.is_none());
        assert!(app.follow_action.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn an_empty_profile_is_readable_only_for_the_requested_user_and_owner() {
        let mut app = signed_in();
        let profile = |name: &str, owner: &str| {
            parse_snapshot(
                &serde_json::json!({
                    "path":format!("/{name}"), "account":{"handle":owner}, "posts":[],
                    "profile":{"handle":name,"name":"Offline Artist","bio":"Live on Fridays"}
                })
                .to_string(),
            )
            .unwrap()
        };
        app.navigate(View::Profile);
        app.receive_account(profile("reader", "reader")).unwrap();
        assert_eq!(app.view, View::Profile);
        assert!(app.posts.is_empty() && app.next.is_none());
        assert_eq!(
            app.x.own_profile.as_ref().unwrap().author.name,
            "Offline Artist"
        );
        let pane = |append| Pane::Author {
            handle: "writer".into(),
            append,
        };
        app.open_account(pane(false), Ok("https://x.com/writer".into()));
        assert!(app.receive_account(profile("other", "reader")).is_err());
        assert!(app.receive_account(profile("writer", "different")).is_err());
        assert!(app.x.author_profile.is_none());
        app.receive_account(profile("writer", "reader")).unwrap();
        assert!(app.posts.is_empty() && app.next.is_none());
        assert_eq!(app.lookup, "@writer");
        assert_eq!(app.x.own_profile.as_ref().unwrap().author.handle, "reader");
        assert_eq!(
            app.x.author_profile.as_ref().unwrap().author.handle,
            "writer"
        );
        app.import_page(
            pane(true),
            snapshot("/writer", "reader", "45", false),
            false,
        )
        .unwrap();
        assert_eq!(app.posts.len(), 1);
        assert_eq!(
            app.x.author_profile.as_ref().unwrap().bio.as_deref(),
            Some("Live on Fridays")
        );
        assert!(
            app.import_page(pane(true), profile("writer", "reader"), false)
                .is_err()
        );
        assert_eq!(app.posts[0].id, "45");
    }

    #[test]
    fn verified_home_can_sign_in_before_posts_arrive_but_cannot_replace_a_feed() {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        let home = || {
            parse_snapshot(r#"{"path":"/home","account":{"handle":"reader","name":"Reader","id":""},"posts":[]}"#).unwrap()
        };
        app.open_account(Pane::SignIn, Ok(actions::SIGN_IN.into()));
        app.receive_account(home()).unwrap();
        assert!(app.signed_in() && app.x.pane.is_none() && app.posts.is_empty());
        assert_eq!(app.account.handle, "reader");
        app.open_account(
            Pane::Feed {
                source: Source::Home,
                append: false,
            },
            Ok(actions::HOME.into()),
        );
        app.receive_account(snapshot("/home", "reader", "123", false))
            .unwrap();
        assert_eq!(app.posts.len(), 1);
        app.open_account(
            Pane::Feed {
                source: Source::Home,
                append: false,
            },
            Ok(actions::HOME.into()),
        );
        assert!(app.receive_account(home()).is_err());
        assert_eq!(app.posts[0].id, "123");
    }

    #[test]
    fn alert_clicks_reverify_the_visible_owner_before_opening_chat() {
        let mut app = signed_in();
        app.open_alert(Service::Chat);
        assert_eq!(app.x.pane, Some(Pane::CheckAccount));
        assert!(
            app.receive_account(snapshot("/home", "wrong", "42", false))
                .is_err()
        );
        assert!(app.x.pending.is_none());
        app.end_pane();
        // Another stale click must not clear a previous account mismatch.
        app.open_alert(Service::Chat);
        assert!(
            app.receive_account(snapshot("/home", "reader", "42", false))
                .is_err()
        );
        assert!(app.alerts.suspended());
        app.end_pane();
        app.open_account(
            Pane::Feed {
                source: Source::Home,
                append: false,
            },
            Ok(actions::HOME.into()),
        );
        app.receive_account(snapshot("/home", "reader", "42", false))
            .unwrap();
        assert!(!app.alerts.suspended());
        app.open_alert(Service::Chat);
        app.receive_account(snapshot("/home", "reader", "42", false))
            .unwrap();
        assert!(app.x.pane.is_none());
        #[cfg(target_os = "macos")]
        assert_eq!(app.desk, Desk::Chat);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn profile_alerts_recheck_the_owner_and_reject_non_profile_routes() {
        let mut app = signed_in();
        app.login.grant_for_test(false);
        app.store.data.notices.enabled = true;
        app.store.data.notices.activity_details = true;
        for path in [
            "/home",
            "/settings",
            "/i/bookmarks",
            "/notifications/mentions",
            "//outside.test",
        ] {
            app.open_alert_target(Service::Notifications, Some(path.into()));
            assert!(
                app.receive_account(snapshot("/home", "reader", "7", false))
                    .is_err()
            );
            assert!(app.x.pending.is_none() && app.x.pane.is_none());
        }
        app.open_alert_target(Service::Notifications, Some("/writer".into()));
        assert_eq!(app.x.pane, Some(Pane::CheckAccount));
        app.receive_account(snapshot("/home", "reader", "7", false))
            .unwrap();
        assert!(
            matches!(app.x.pane, Some(Pane::Author { ref handle, append: false }) if handle == "writer")
        );
        assert!(app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn exact_alert_clicks_require_matching_owner_and_active_opt_in() {
        let mut app = signed_in();
        app.login.grant_for_test(false);
        app.store.data.notices.enabled = true;
        app.store.data.notices.activity_details = true;
        let open = |app: &mut App| {
            app.open_alert_target(Service::Notifications, Some("/writer/status/42".into()));
            assert_eq!(app.x.pane, Some(Pane::CheckAccount));
        };
        open(&mut app);
        app.receive_account(snapshot("/home", "reader", "7", false))
            .unwrap();
        assert!(matches!(app.x.pane, Some(Pane::Thread { ref id, append: false }) if id == "42"));
        app.end_pane();
        open(&mut app);
        app.store.data.notices.hide_counts = true;
        assert!(
            app.receive_account(snapshot("/home", "reader", "7", false))
                .is_err()
        );
        assert!(app.x.pending.is_none() && app.x.pane.is_none());
        app.store.data.notices.hide_counts = false;
        open(&mut app);
        assert!(
            app.receive_account(snapshot("/home", "other", "7", false))
                .is_err()
        );
        assert!(app.x.pending.is_none() && app.alerts.suspended());
        assert!(app.browser_requests.is_empty());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn sign_in_resumes_the_requested_service_and_cancel_discards_it() {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.service(Service::Explore, None);
        assert!(app.dialog == Dialog::Account);
        app.close_dialog();
        assert!(matches!(app.launch, Launch::Home));
        app.service(Service::Notifications, None);
        app.login.grant_for_test(false);
        app.begin_sign_in();
        app.receive_account(snapshot("/home", "reader", "42", false))
            .unwrap();
        assert!(app.x.pane.is_none() && app.x.destination.is_none());
        assert_eq!(app.desk, Desk::Inbox);
        assert!(app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn navigation_stays_native_after_login() {
        let mut app = signed_in();
        for (service, desk) in [
            (Service::Chat, Desk::Chat),
            (Service::Notifications, Desk::Inbox),
            (Service::Explore, Desk::Discover),
            (Service::Grok, Desk::Discover),
            (Service::Analytics, Desk::Analytics),
            (Service::Bookmarks, Desk::Feed),
        ] {
            app.service(service, None);
            assert_eq!(app.desk, desk);
            assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        }
        let post = app.posts[0].clone();
        app.service(Service::Profile, Some(&post));
        assert!(matches!(&app.x.pane, Some(Pane::Author{handle,..}) if handle=="writer"));
        assert!(
            app.receive_account(snapshot("/other", "reader", "124", false))
                .is_err()
        );
        app.receive_account(snapshot("/writer", "reader", "125", false))
            .unwrap();
        assert_eq!(app.posts[0].id, "125");
        assert!(app.x.pane.is_none());
        app.service(Service::Post, Some(&post));
        assert!(matches!(app.x.pane, Some(Pane::Thread { .. })));
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn personal_home_is_bound_to_one_profile_and_cannot_merge_other_feeds() {
        let mut app = signed_in();
        app.refresh(true);
        assert_eq!(app.x.destination.as_deref(), Some(actions::HOME));
        assert!(
            app.receive_account(snapshot("/home", "different", "321", true))
                .is_err()
        );
        assert_eq!(app.posts.len(), 1);
        assert!(!app.liked.contains("321"));
        app.receive_account(snapshot("/home", "reader", "321", true))
            .unwrap();
        assert_eq!(app.posts.len(), 2);
        assert!(app.liked.contains("321"));
        app.lookup("https://x.com/writer/status/123".into(), false);
        assert!(app.job.is_none());
        assert!(
            app.receive_account(snapshot("/writer/status/123", "reader", "567", false))
                .is_err()
        );
        app.receive_account(snapshot("/writer/status/123", "reader", "123", false))
            .unwrap();
        assert_eq!(app.view, View::Thread);
        app.refresh(true);
        app.receive_account(snapshot("/writer/status/123", "reader", "890", false))
            .unwrap();
        assert_eq!(app.posts[1].id, "890");
        assert_eq!(app.lookup, "https://x.com/writer/status/123");
        app.open_account(
            Pane::Feed {
                source: Source::Home,
                append: true,
            },
            Ok(actions::HOME.into()),
        );
        app.receive_account(snapshot("/home", "reader", "222", true))
            .unwrap();
        assert_eq!(app.view, View::Timeline);
        assert_eq!(app.posts.len(), 1);
        assert_eq!(app.posts[0].id, "222");
    }

    #[test]
    fn incomplete_home_refreshes_preserve_the_feed_and_overlapping_media() {
        let mut app = signed_in();
        let mut empty = snapshot("/home", "reader", "222", false);
        empty.posts.clear();
        app.refresh(false);
        assert!(app.receive_account(empty).is_err());
        assert_eq!(app.posts[0].id, "123");
        app.end_pane();
        let mut overlap = snapshot("/home", "reader", "123", true);
        overlap.posts[0]
            .photos
            .push("https://pbs.twimg.com/media/test.jpg".into());
        app.refresh(true);
        assert!(
            app.receive_account(overlap)
                .unwrap_err()
                .contains("already")
        );
        assert_eq!(app.posts.len(), 1);
        assert_eq!(app.posts[0].photos.len(), 1);
        assert!(app.x.pane.is_some());
        app.receive_account(snapshot("/home", "reader", "555", false))
            .unwrap();
        assert_eq!(app.posts.len(), 2);
        assert_eq!(app.posts[0].id, "123");
        assert_eq!(app.posts[0].photos.len(), 1);
    }

    #[test]
    fn home_tabs_never_mix_when_adding_a_page() {
        let mut app = signed_in();
        app.x.home_tab = Some("For You".into());
        let mut page = snapshot("/home", "reader", "555", false);
        page.home_tab = Some("Following".into());
        app.refresh(true);
        app.receive_account(page).unwrap();
        assert_eq!(app.posts.len(), 1);
        assert_eq!(app.posts[0].id, "555");
        assert_eq!(app.x.home_tab.as_deref(), Some("Following"));
    }

    #[test]
    fn unverified_home_append_cannot_replace_a_tab_or_change_engagement() {
        for (old, new) in [
            (Some("Following"), None),
            (None, Some("Following")),
            (None, None),
            (Some("Unknown"), Some("Unknown")),
            (Some("Following"), Some("Unknown")),
        ] {
            let mut app = signed_in();
            app.x.home_tab = old.map(str::to_owned);
            app.to_top = false;
            app.selected = Some(0);
            let mut page = snapshot("/home", "reader", "123", true);
            page.home_tab = new.map(str::to_owned);
            let target = Pane::Feed {
                source: Source::Home,
                append: true,
            };
            assert!(app.import_page(target, page, false).is_err());
            assert_eq!(app.x.home_tab.as_deref(), old);
            assert!(!app.to_top && app.selected == Some(0));
            assert!(!app.liked.contains("123") && !app.reposted.contains("123"));
            assert_eq!((app.posts[0].likes, app.posts[0].reposts), (463, 6));
        }
    }

    #[test]
    fn unknown_controls_do_not_undo_or_confirm_reactions() {
        let mut app = signed_in();
        app.refresh(false);
        app.receive_account(snapshot("/home", "reader", "123", true))
            .unwrap();
        let mut page = snapshot("/home", "reader", "123", false);
        page.like_known.clear();
        page.repost_known.clear();
        page.posts[0].likes = 0;
        page.posts[0].reposts = 0;
        app.refresh(false);
        app.receive_account(page.clone()).unwrap();
        assert!(app.liked.contains("123") && app.reposted.contains("123"));
        assert_eq!((app.posts[0].likes, app.posts[0].reposts), (464, 7));
        assert!(app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn login_read_timeouts_pause_without_reloading_or_ending_sign_in() {
        let mut x = AccountView {
            pane: Some(Pane::SignIn),
            ..Default::default()
        };
        let start = Instant::now();
        for seconds in [0, 6, 12] {
            let request = start + Duration::from_secs(seconds);
            x.auth.reading_home(request);
            let (tx, rx) = mpsc::channel();
            x.read = Some(rx);
            let end = request + Duration::from_secs(5);
            x.read_timeout = Some(end);
            assert!(x.expire_read(end));
            assert!(tx.send(Ok("late response".into())).is_err());
            assert_eq!(x.next_read.is_some(), seconds < 12);
            assert!(x.destination.is_none() && x.deadline.is_none());
            assert_eq!(x.pane, Some(Pane::SignIn));
        }
        assert!(x.status.as_deref().unwrap().contains("Try again"));
        assert!(!x.expire_read(start + Duration::from_secs(600)));
        assert!(x.next_read.is_none());
        // The user-triggered retry starts over with a new observation budget.
        x.cancel_reads();
        let retry = start + Duration::from_secs(700);
        x.auth.reading_home(retry);
        assert!(x.auth.retry_home_at(retry).is_some());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sign_in_does_not_expire_and_a_stalled_read_is_cancelled() {
        let mut x = AccountView {
            pane: Some(Pane::SignIn),
            ..Default::default()
        };
        let now = Instant::now();
        assert!(!x.expire_read(now + Duration::from_secs(600)));
        let (tx, rx) = mpsc::channel();
        x.read = Some(rx);
        x.read_timeout = Some(now);
        assert!(x.expire_read(now));
        assert!(tx.send(Ok("stale result".into())).is_err());
        assert!(x.status.is_some());
        assert!(x.next_read.is_some() && x.deadline.is_none());
        assert_eq!(x.pane, Some(Pane::SignIn));
    }

    #[test]
    fn real_likes_never_navigate_or_fake_a_count_without_write_access() {
        let mut app = signed_in();
        let post = app.posts[0].clone();
        let before = app.liked.clone();
        app.react(&post, Reaction::Like);
        assert_eq!(app.liked, before);
        assert_eq!(app.posts[0].likes, post.likes);
        assert!(app.browser_requests.is_empty() && app.x.pane.is_none());
    }

    #[test]
    fn account_drafts_are_never_published_locally_or_sent_to_a_browser() {
        let mut app = signed_in();
        app.edit(app.new_draft());
        app.draft.body = "Keep this draft local".into();
        app.publish();
        assert_eq!(app.store.data.drafts[0].body, "Keep this draft local");
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        assert_eq!(app.posts.len(), 1);
    }
}
