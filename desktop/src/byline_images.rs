//! Give the same document one chance to finish drawing Home, media
//! and previews. Never block rendering, navigate or scroll.
use super::*;

pub(super) struct Pending {
    path: String,
    owner: Id,
    at: Instant,
    response: Option<ResultRx<String>>,
    covered: bool,
    reported: bool,
}

impl Pending {
    /// Focus can arrive before AppKit unoccludes the window and before
    /// WebKit lays out the sticky Home header. Grant a short visible paint
    /// interval on return, without moving the original due time earlier.
    fn ready(&mut self, now: Instant, visible: bool) -> bool {
        if !visible {
            self.covered = true;
            return false;
        }
        if std::mem::take(&mut self.covered) {
            self.at = self.at.max(now + Duration::from_millis(500));
        }
        now >= self.at
    }
}

fn identity(app: &App) -> Id {
    Id::new((
        &app.account.handle,
        &app.account.id,
        &app.x.profile,
        app.view,
        &app.lookup,
        &app.x.home_tab,
        app.profile_tab(),
    ))
}

fn copy_image(to: &mut Author, from: &Author) -> bool {
    if to.avatar.is_some()
        || from.avatar.is_none()
        || !to.handle.eq_ignore_ascii_case(&from.handle)
        || !to.id.is_empty() && !from.id.is_empty() && to.id != from.id
    {
        return false;
    }
    to.avatar.clone_from(&from.avatar);
    true
}

// A delayed check can fill in a missing preview, never redirect one that
// the user is already reading. This is not a refresh of text or reactions.
fn fill_card(post: &mut Post, from: &Post) -> bool {
    if !conversation::same_post(post, from)
        || post.text != from.text
        || post.quote.is_some()
        || post.video.is_some()
        || !post.photos.is_empty()
    {
        return false;
    }
    let Some(new) = &from.link_card else {
        return false;
    };
    let Some(known) = &mut post.link_card else {
        post.link_card = Some(new.clone());
        return true;
    };
    if known.url != new.url
        || known.title != new.title
        || known.image.is_some()
        || new.image.is_none()
    {
        return false;
    }
    known.image.clone_from(&new.image);
    true
}

impl App {
    pub(crate) fn schedule_pictures(&mut self, path: String, missing: bool) {
        self.x.pictures = None;
        if !self.thread_session() || self.desk != Desk::Feed {
            return;
        }
        if let Some(profile) = &self.x.own_profile {
            copy_image(&mut self.account, &profile.author);
        }
        if !missing
            || self.profile_tab() == profile_tabs::Tab::Media
            || !matches!(
                self.view,
                View::Timeline | View::Profile | View::Mentions | View::Thread | View::Results
            )
        {
            return;
        }
        let delay = Duration::from_millis(1250);
        self.x.pictures = Some(Pending {
            path,
            owner: identity(self),
            at: Instant::now() + delay,
            response: None,
            covered: false,
            reported: false,
        });
        self.ctx.request_repaint_after(delay);
    }

    pub(crate) fn poll_pictures(&mut self, ctx: &Context) {
        let Some(mut pending) = self.x.pictures.take() else {
            return;
        };
        let now = Instant::now();
        // A covered launch might not receive its first focus event for
        // hours. An unstarted read owns no WebKit object or post content.
        // Only time out an actual request. All view guards still apply.
        if !self.thread_session()
            || self.x.pane.is_some()
            || self.desk != Desk::Feed
            || self.x.updates.refreshing()
            || identity(self) != pending.owner
            || !matches!(self.dialog, Dialog::None | Dialog::Alerts)
            || self.heart_in_flight()
            || self.sharing_in_flight()
            || self.manual.editor.is_some()
            || self.x.pages.waiting_for_replies()
            || pending.response.is_some()
                && now.saturating_duration_since(pending.at) >= Duration::from_secs(5)
        {
            return;
        }
        // Opening notification settings is local and leaves Home intact.
        // Resume its one pending read only after the settings sheet closes.
        if self.dialog == Dialog::Alerts {
            self.x.pictures = Some(pending);
            return;
        }
        if pending.response.is_none() {
            let focused = ctx.input(|i| i.focused && i.viewport().minimized != Some(true));
            let home = pending.path == "/home";
            let visible = focused
                && (!home
                    || self
                        .x
                        .pages
                        .home
                        .as_ref()
                        .or(self.x.surface.as_ref())
                        .is_some_and(webkit::Surface::window_visible));
            if !pending.ready(now, visible) {
                if now < pending.at {
                    ctx.request_repaint_after(pending.at - now);
                } else if !pending.reported
                    && self.check_session
                    && home
                    && self.x.home_tab.is_none()
                {
                    pending.reported = true;
                    self.checkpoint("Waiting for a visible window to reconcile Home");
                }
                // Focus and visibility changes wake the window. Never read
                // the page or spin a timer while it stays covered.
                self.x.pictures = Some(pending);
                return;
            }
        }
        let Some(web) = self
            .x
            .pages
            .home
            .iter()
            .chain(self.x.surface.iter())
            .find(|w| !w.loading() && w.path().as_deref() == Some(&pending.path))
        else {
            return;
        };
        if let Some(rx) = &pending.response {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => (),
                Ok(Ok(raw)) => {
                    if let Ok(page) = zitter_api::account::parse_snapshot(&raw)
                        && page.path == pending.path
                    {
                        let missing_tab = page.path == "/home" && self.x.home_tab.is_none();
                        if missing_tab {
                            self.reconcile_home_tab(&page);
                        }
                        self.apply_pictures(page);
                        if missing_tab
                            && self.check_session
                            && let Some(web) =
                                self.x.pages.home.as_ref().or(self.x.surface.as_ref())
                        {
                            self.inspect_home_switcher(web);
                        }
                    }
                    return;
                }
                _ => return,
            }
        } else {
            pending.at = now;
            pending.response = Some(manual::observe(web, zitter_api::account::SNAPSHOT, ctx));
        }
        ctx.request_repaint_after(Duration::from_secs(5));
        self.x.pictures = Some(pending);
    }

    // The header can mount after X returns the first rows. Only associate
    // it with those rows on a matching, unpaged view. Never move the feed,
    // reapply reactions, or relabel an already identified tab.
    pub(crate) fn reconcile_home_tab(&mut self, page: &AccountSnapshot) {
        if self.x.home_tab.is_some()
            || page.path != "/home"
            || self.view != View::Timeline
            || self.source != Source::Home
            || self.desk != Desk::Feed
            || self.x.pane.is_some()
            || !self.signed_in()
            || self.alerts.suspended()
            || !self
                .account
                .handle
                .eq_ignore_ascii_case(&page.account.handle)
            || !self.account.id.is_empty() && self.account.id != page.account.id
            || self.posts.is_empty()
            || page.posts.len() < self.posts.len()
            || !self
                .posts
                .iter()
                .zip(&page.posts)
                .all(|(a, b)| conversation::same_post(a, b))
        {
            return;
        }
        if let Some(tab) = page
            .home_tab
            .as_deref()
            .and_then(zitter_api::home::Tab::from_label)
        {
            self.x.home_tab = Some(tab.title().into());
            self.checkpoint("Verified late Home tab on the same timeline");
            self.ctx.request_repaint();
        }
    }

    // When X streams the first batch, the first paint can consist of
    // just one post. Append only a strict continuation of the exact
    // original sequence, never a new head or a different timeline.
    fn current_home_batch(&self, page: &AccountSnapshot) -> bool {
        page.path == "/home"
            && self.view == View::Timeline
            && self.source == Source::Home
            && self.desk == Desk::Feed
            && self.thread_session()
            && self.x.pane.is_none()
            && self.x.pages.can_replace_home()
            && self.x.matches_home_tab(page.home_tab.as_deref())
            && !self.x.updates.refreshing()
            && self.x.updates.new_count().is_none()
            && !self.posts.is_empty()
            && page.posts.len() >= self.posts.len()
            && self
                .posts
                .iter()
                .zip(&page.posts)
                .all(|(a, b)| conversation::same_post(a, b))
    }

    fn apply_pictures(&mut self, mut page: AccountSnapshot) {
        if let Err(error) = self.verify_page_owner(&page.account) {
            self.error = Some(error);
            return;
        }
        if page.path == "/home" {
            if page.home_tab != self.x.home_tab {
                return;
            }
            self.receive_recommendations(std::mem::take(&mut page.sidebar), false);
        }
        let mut changed = copy_image(&mut self.account, &page.account);
        if let Some(header) = &page.profile {
            self.fill_profile_follow(&page.path, header);
            for known in [&mut self.x.own_profile, &mut self.x.author_profile]
                .into_iter()
                .flatten()
            {
                changed |= copy_image(&mut known.author, &header.author);
            }
            changed |= copy_image(&mut self.account, &header.author);
        }
        let mut preview = false;
        let mut descriptions = false;
        let batch = self.current_home_batch(&page);
        if self.check_session && self.posts.len() == 1 && page.path == "/home" {
            self.checkpoint(match page.posts.len() {
                0 => "Home paint check has no posts",
                1 => "Home paint check still has one post",
                _ if batch => "Home paint check confirmed more posts",
                _ => "Home paint check saw a different batch",
            });
        }
        let mut attachments = false;
        for row in page.posts.iter().filter(|p| {
            p.author.avatar.is_some()
                || p.quote.as_ref().is_some_and(|q| q.author.avatar.is_some())
                || p.link_card.is_some()
                || p.photo_descriptions.iter().any(Option::is_some)
                || batch && (p.video.is_some() || !p.photos.is_empty())
        }) {
            if let Some(post) = self
                .posts
                .iter_mut()
                .find(|p| conversation::same_post(p, row))
            {
                changed |= fill_portraits(post, row);
                if batch
                    && post.text == row.text
                    && post.quote.is_none()
                    && post.link_card.is_none()
                {
                    if post.photos.is_empty() && !row.photos.is_empty() && post.video.is_none() {
                        post.photos.clone_from(&row.photos);
                        attachments = true;
                    }
                    if post.video.is_none() && row.video.is_some() && post.photos == row.photos {
                        post.video.clone_from(&row.video);
                        attachments = true;
                    }
                }
                preview |= fill_card(post, row);
                descriptions |= fill_descriptions(post, row);
            }
        }
        let mut appended = false;
        if batch && page.posts.len() > self.posts.len() {
            // Keep existing text, counters, bookmarks and any manual
            // reactions made while this read was waiting for layout.
            page.retain_home_posts(|row| !self.posts.iter().any(|p| p.id == row.id));
            if !page.posts.is_empty() {
                match self.install_snapshot(
                    Pane::Feed {
                        source: Source::Home,
                        append: true,
                    },
                    page,
                    Placement::ExtendHome,
                ) {
                    Ok(()) => appended = true,
                    Err(error) => self.error = Some(error),
                }
            }
        }
        if appended {
            self.checkpoint("Native Home filled in the first batch without navigation");
        }
        if attachments {
            self.checkpoint("Native Home received late post media");
        }
        if changed {
            self.checkpoint("Native view received late profile pictures");
        }
        if preview {
            self.checkpoint("Native view received a late website preview");
        }
        if descriptions {
            self.checkpoint("Native view received late photo descriptions");
        }
        if changed || preview || descriptions || attachments || appended {
            self.ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (App, AccountSnapshot) {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        let page = zitter_api::account::parse_snapshot(&serde_json::json!({
            "path":"/home", "account":{"handle":"reader","id":"7"},
            "posts":[{"id":"42","text":"Current text","author":{"handle":"writer","id":"12",
            "avatar":"https://pbs.twimg.com/profile_images/123/writer.jpg"},"created_at":"2026-01-01T00:00:00Z"}]
        }).to_string()).unwrap();
        app.account = page.account.clone();
        app.posts = page.posts.clone();
        app.posts[0].author.avatar = None;
        (app, page)
    }

    #[test]
    fn late_home_batch_preserves_selection_reactions_and_text_input() {
        let (mut app, mut page) = sample();
        page.home_tab = Some("For you".into());
        app.x.home_tab.clone_from(&page.home_tab);
        let mut tail = page.posts[0].clone();
        tail.id = "40".into();
        page.posts.push(tail);
        page.posts[0].likes = 500;
        page.posts[0]
            .photos
            .push("https://pbs.twimg.com/media/late.jpg".into());
        page.posts[0]
            .photo_descriptions
            .push(Some("A bridge".into()));
        page.like_known = vec!["42".into(), "40".into()];
        page.liked = vec!["40".into()];
        app.liked.insert("42".into());
        app.selected = Some(0);
        app.to_top = false;
        app.search_active = true;
        let focus = Id::new("editing");
        app.ctx.memory_mut(|m| m.request_focus(focus));
        app.apply_pictures(page);
        assert_eq!(app.posts.len(), 2);
        assert_eq!(app.posts[1].id, "40");
        assert_eq!(app.posts[0].likes, 0);
        assert_eq!(app.posts[0].photos.len(), 1);
        assert_eq!(
            app.posts[0].photo_descriptions[0].as_deref(),
            Some("A bridge")
        );
        assert!(app.liked.contains("42") && app.liked.contains("40"));
        assert_eq!(app.selected, Some(0));
        assert!(app.ctx.memory(|m| m.has_focus(focus)) && app.search_active);
        assert!(!app.to_top && app.x.pictures.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn late_home_batch_cannot_replace_a_head_or_mix_tabs_and_accounts() {
        let (mut app, mut page) = sample();
        page.home_tab = Some("Following".into());
        app.x.home_tab.clone_from(&page.home_tab);
        let mut extra = page.posts[0].clone();
        extra.id = "57".into();
        page.posts.insert(0, extra);
        app.apply_pictures(page.clone());
        page.posts.swap(0, 1);
        page.home_tab = Some("For you".into());
        app.apply_pictures(page.clone());
        page.home_tab.clone_from(&app.x.home_tab);
        page.posts[0].author.id = "99".into();
        app.apply_pictures(page.clone());
        page.posts[0].author.id = "12".into();
        page.account.id = "8".into();
        app.apply_pictures(page);
        assert!(app.alerts.suspended());
        assert_eq!(app.posts.len(), 1);
        assert_eq!(app.posts[0].id, "42");
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn a_late_tab_must_identify_the_same_owner_and_ordered_posts() {
        let (mut app, mut page) = sample();
        app.selected = Some(0);
        app.to_top = false;
        page.home_tab = Some("Following".into());
        page.account.id = "9".into();
        app.reconcile_home_tab(&page);
        assert!(app.x.home_tab.is_none());
        page.account.id = "7".into();
        page.posts[0].id = "99".into();
        app.reconcile_home_tab(&page);
        assert!(app.x.home_tab.is_none());
        page.posts[0].id = "42".into();
        app.reconcile_home_tab(&page);
        assert_eq!(app.x.home_tab.as_deref(), Some("Following"));
        page.home_tab = Some("For you".into());
        app.reconcile_home_tab(&page);
        assert_eq!(app.x.home_tab.as_deref(), Some("Following"));
        assert_eq!(app.selected, Some(0));
        assert!(!app.to_top && app.browser_requests.is_empty());
    }

    #[test]
    fn later_image_cannot_change_text_counters_or_focus() {
        let (mut app, mut page) = sample();
        app.selected = Some(0);
        page.posts[0].text = "Different text".into();
        page.posts[0].likes = 500;
        app.apply_pictures(page);
        assert!(app.posts[0].author.avatar.is_some());
        assert_eq!(app.posts[0].text, "Current text");
        assert_eq!(app.posts[0].likes, 0);
        assert_eq!(app.selected, Some(0));
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn new_author_other_tab_or_changed_login_cannot_supply_a_picture() {
        let (mut app, mut page) = sample();
        page.posts[0].author.id = "99".into();
        app.apply_pictures(page.clone());
        page.posts[0].author.id = "12".into();
        page.home_tab = Some("For you".into());
        app.apply_pictures(page.clone());
        page.home_tab = None;
        page.account.id = "8".into();
        app.apply_pictures(page);
        assert!(app.posts[0].author.avatar.is_none() && app.alerts.suspended());
    }

    #[test]
    fn home_waits_for_a_visible_paint_after_focus_and_uses_one_deadline() {
        let (mut app, _) = sample();
        app.schedule_pictures("/home".into(), true);
        let pending = app.x.pictures.as_mut().unwrap();
        let first = pending.at;
        assert!(!pending.ready(first, false));
        let visible = first + Duration::from_secs(3600);
        assert!(!pending.ready(visible, false));
        assert!(!pending.ready(visible, true));
        assert!(!pending.ready(visible + Duration::from_millis(300), true));
        assert!(pending.ready(visible + Duration::from_millis(500), true));
        // A transient focus event followed by a second cover restarts the
        // paint interval, not a page read or a network request.
        assert!(!pending.ready(visible + Duration::from_secs(1), false));
        assert!(!pending.ready(visible + Duration::from_secs(2), true));
        assert!(pending.ready(visible + Duration::from_secs(3), true));
        assert!(pending.response.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn a_background_launch_can_resume_the_single_read_on_focus() {
        let (mut app, _) = sample();
        let ctx = app.ctx.clone();
        let _ = ctx.run(
            RawInput {
                focused: false,
                ..Default::default()
            },
            |_| {},
        );
        app.schedule_pictures("/home".into(), true);
        app.x.pictures.as_mut().unwrap().at = Instant::now() - Duration::from_secs(7);
        app.poll_pictures(&ctx);
        assert!(
            app.x
                .pictures
                .as_ref()
                .is_some_and(|p| p.response.is_none())
        );
        // Even a long sleep must leave the one foreground check intact.
        app.x.pictures.as_mut().unwrap().at = Instant::now() - Duration::from_secs(3600);
        app.poll_pictures(&ctx);
        assert!(
            app.x
                .pictures
                .as_ref()
                .is_some_and(|p| p.response.is_none())
        );
        assert!(app.browser_requests.is_empty());
        // Once issued, an unanswered observation still expires promptly.
        app.x.pictures.as_mut().unwrap().response = Some(mpsc::channel().1);
        app.poll_pictures(&ctx);
        assert!(app.x.pictures.is_none());
    }

    #[test]
    fn switching_accounts_during_sleep_discards_the_unstarted_check() {
        let (mut app, _) = sample();
        let ctx = app.ctx.clone();
        app.schedule_pictures("/home".into(), true);
        app.x.pictures.as_mut().unwrap().at = Instant::now() - Duration::from_secs(100);
        app.account.id = "8".into();
        app.poll_pictures(&ctx);
        assert!(app.x.pictures.is_none());
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn late_website_artwork_never_changes_an_existing_link_or_reaction() {
        let (mut app, mut page) = sample();
        let p = &mut page.posts[0];
        p.author.avatar = None;
        p.likes = 251;
        p.link_card = Some(Box::new(zitter_api::link_card::LinkCard {
            title: "Reading list".into(),
            domain: "t.co".into(),
            displayed_domain: None,
            url: "https://t.co/abc".into(),
            image: None,
        }));
        app.apply_pictures(page.clone());
        let card = |app: &App| app.posts[0].link_card.clone().unwrap();
        assert!(card(&app).image.is_none());
        let image = "https://pbs.twimg.com/card_img/123/xyz.jpg";
        let next = page.posts[0].link_card.as_mut().unwrap();
        next.image = Some(image.into());
        next.url = "https://t.co/other".into();
        app.apply_pictures(page.clone());
        assert!(card(&app).image.is_none());
        page.posts[0].link_card.as_mut().unwrap().url = "https://t.co/abc".into();
        app.apply_pictures(page);
        assert_eq!(card(&app).image.as_deref(), Some(image));
        assert_eq!(app.posts[0].likes, 0);
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn alert_settings_defer_home_without_reloading_or_losing_the_pending_read() {
        let (mut app, _) = sample();
        app.schedule_pictures("/home".into(), true);
        let ctx = app.ctx.clone();
        app.dialog = Dialog::Alerts;
        app.poll_pictures(&ctx);
        assert!(
            app.x
                .pictures
                .as_ref()
                .is_some_and(|p| p.response.is_none())
        );
        app.close_dialog();
        app.poll_pictures(&ctx);
        assert!(app.x.pictures.is_some());
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn closing_the_view_before_paint_discards_the_check() {
        let (mut app, _) = sample();
        app.schedule_pictures("/home".into(), false);
        assert!(app.x.pictures.is_none());
        app.schedule_pictures("/home".into(), true);
        assert!(app.x.pictures.is_some());
        app.lookup("https://x.com/writer/status/42".into(), false);
        assert!(app.x.pictures.is_none());
    }
}
