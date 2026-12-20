//! Idle scans and login completion read the mounted Home document. A fresh
//! companion is reserved for an explicit refresh or a missing tab source.
use super::*;
use zitter_api::account::Snapshot as PageSnapshot;
use zitter_api::home::Tab;

#[cfg(any(test, target_os = "macos"))]
fn needs_navigation(
    manual: bool,
    resume: bool,
    target: Option<Tab>,
    mounted: bool,
    paging: bool,
) -> bool {
    // A completed page-down can leave both tabs mounted. Try them on
    // explicit selection. A missing switcher has a bounded fallback in
    // Check::poll. Never race an active read or reuse a tab for Refresh.
    manual && !resume && (target.is_none() || !mounted || paging)
}

#[derive(Default)]
pub(super) struct Updates {
    ready: Option<PageSnapshot>,
    #[cfg(target_os = "macos")]
    offer: Option<(Tab, usize)>,
    manual: bool,
    #[cfg(any(test, target_os = "macos"))]
    from_composer: bool,
    target: Option<Tab>,
    #[cfg(target_os = "macos")]
    resume: bool,
    #[cfg(target_os = "macos")]
    check: Option<Check>,
    #[cfg(target_os = "macos")]
    next: Option<Instant>,
}

impl Updates {
    #[cfg(target_os = "macos")]
    pub(super) fn reader_scrolled(&mut self) {
        // In-flight probes and pinned buttons refer to the old viewport.
        // A verified, already captured batch can still be merged by ID.
        if !self.manual {
            self.offer = None;
            self.check = None;
            self.next = None;
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn switching_tabs(&self) -> bool {
        self.target.is_some()
    }

    pub fn refreshing(&self) -> bool {
        self.manual
    }
    pub fn new_count(&self) -> Option<usize> {
        #[cfg(target_os = "macos")]
        if let Some((_, count)) = self.offer {
            return Some(count);
        }
        self.ready.as_ref().map(|page| page.posts.len())
    }
    #[cfg(target_os = "macos")]
    pub(super) fn queued_ids(&self) -> impl Iterator<Item = &str> {
        self.ready
            .iter()
            .flat_map(|page| page.posts.iter().map(|row| row.id.as_str()))
    }
}

#[cfg(target_os = "macos")]
mod check;
#[cfg(target_os = "macos")]
use check::{Check, Observed, Step};

#[cfg(any(test, target_os = "macos"))]
fn same_owner(current: &Author, received: &Author) -> bool {
    current.handle.eq_ignore_ascii_case(&received.handle)
        && (current.id.is_empty() || current.id == received.id)
}

// A late-rendering row below one we already have is not a new post.
// Only count the contiguous unseen head of the mounted timeline.
#[cfg(any(test, target_os = "macos"))]
fn new_prefix(rows: &[Post], existing: &[Post]) -> usize {
    rows.iter()
        .take_while(|row| !existing.iter().any(|post| post.id == row.id))
        .count()
}

impl App {
    #[cfg(target_os = "macos")]
    pub(super) fn can_switch_home(&self) -> bool {
        self.desk == Desk::Feed
            && self.view == View::Timeline
            && self.source == Source::Home
            && self.can_interact()
            && self.thread_session()
            && !self.heart_in_flight()
            && !self.sharing_in_flight()
            && !self.follow_in_flight()
            && !self.inline_quote_busy()
            && !self.x.updates.refreshing()
            && self.dialog == Dialog::None
    }

    #[cfg(target_os = "macos")]
    pub(super) fn switch_home(&mut self, tab: Tab) {
        if !self.can_switch_home() || Popup::is_any_open(&self.ctx) {
            self.notify("Wait for the current account action to finish.");
            return;
        }
        self.begin_tab_change(tab);
    }

    #[cfg(target_os = "macos")]
    fn begin_tab_change(&mut self, tab: Tab) {
        // A menu shortcut names a destination. Repeating it never reveals
        // a waiting batch, scrolls the current feed or reloads the page.
        if self.x.home_tab.as_deref().and_then(Tab::from_label) == Some(tab) {
            return;
        }
        // The outgoing player belongs to the current Home document. Stop
        // it while that document still owns the clip, even for an autoplay
        // GIF. Clearing the pending candidate also cancels a delayed start.
        if self.inline_video.is_some() {
            self.checkpoint("Released inline playback for a Home tab change");
        }
        self.stop_video();
        self.x.updates = Updates {
            target: Some(tab),
            manual: true,
            ..Default::default()
        };
        self.error = None;
        self.ctx.request_repaint();
    }

    pub(super) fn home_tabs(&mut self, ui: &mut Ui, area: Rect) {
        let selected = self.x.home_tab.as_deref().and_then(Tab::from_label);
        let width = (area.width() - 40.) * 0.5;
        for (idx, tab) in [Tab::ForYou, Tab::Following].into_iter().enumerate() {
            let r = rect(
                area.left() + idx as f32 * width,
                area.top(),
                width,
                area.height(),
            );
            let active = Some(tab) == selected;
            let pending = self.x.updates.target == Some(tab);
            let response = ui
                .interact(
                    r,
                    ui.make_persistent_id(("home-tab", tab.title())),
                    if pending {
                        Sense::hover()
                    } else {
                        Sense::click()
                    },
                )
                .on_hover_cursor(if pending {
                    CursorIcon::Progress
                } else {
                    CursorIcon::PointingHand
                })
                .on_hover_text(if pending {
                    format!("Loading {}", tab.title())
                } else if active && self.x.updates.new_count().is_some() {
                    "Show new posts".into()
                } else if active {
                    "Back to top".into()
                } else {
                    format!("Load {} from X", tab.title())
                });
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::SelectableLabel, !pending, active, tab.title())
            });
            if response.hovered() || response.has_focus() {
                box_fill(ui, r, 0, SIDE);
            }
            if response.has_focus() {
                border(ui, r.shrink(3.), 8, INK);
            }
            centered(
                ui,
                r.center(),
                tab.title(),
                15.5,
                active,
                if active { INK } else { GREY },
            );
            if active {
                let line_width = ui
                    .painter()
                    .layout_no_wrap(tab.title().into(), font(15.5, true), INK)
                    .size()
                    .x;
                box_fill(
                    ui,
                    rect(
                        r.center().x - line_width / 2.,
                        r.bottom() - 4.,
                        line_width,
                        4.,
                    ),
                    3,
                    INK,
                );
            }
            if pending {
                ui.painter().line_segment(
                    [
                        r.left_bottom() - vec2(0., 1.),
                        r.right_bottom() - vec2(0., 1.),
                    ],
                    Stroke::new(2., tone(ui, GREY)),
                );
            }
            if response.clicked() && !pending && !Popup::is_any_open(ui.ctx()) {
                #[cfg(target_os = "macos")]
                {
                    if active && self.x.updates.target.is_none() {
                        self.reselect_home();
                    } else {
                        self.switch_home(tab);
                    }
                }
            }
        }
        let pos = pos2(area.right() - 16., area.center().y);
        let r = Rect::from_center_size(pos, Vec2::splat(32.));
        let resp = hit(ui, r).on_hover_text("Filter loaded posts");
        let changed = self.sort != Sort::Following;
        if resp.hovered() || changed {
            box_fill(ui, r, 16, if changed { INK } else { SIDE });
        }
        glyph(
            ui,
            pos,
            I::ListFilter,
            17.,
            if changed { WHITE } else { GREY },
        );
        Popup::menu(&resp).width(180.).gap(6.).show(|ui| {
            for (sort, label) in [
                (Sort::Following, "As shown on X"),
                (Sort::Popular, "Popular"),
                (Sort::Originals, "Originals"),
                (Sort::Media, "Media"),
            ] {
                if ui.selectable_value(&mut self.sort, sort, label).clicked() {
                    self.reset_selection();
                    ui.close();
                }
            }
        });
    }

    #[cfg(any(test, target_os = "macos"))]
    fn accept_home_tab(&mut self, target: Tab, page: PageSnapshot) -> Result<(), String> {
        if !self.signed_in()
            || self.view != View::Timeline
            || self.desk != Desk::Feed
            || self.source != Source::Home
            || self.x.pane.is_some()
            || self.dialog != Dialog::None
            || page.path != "/home"
        {
            return Err("X didn’t confirm that timeline. Your previous feed is still here.".into());
        }
        if !same_owner(&self.account, &page.account) {
            self.alerts.suspend();
            return Err("The X account changed. Reopen X Home with the original account.".into());
        }
        if page.home_tab.as_deref().and_then(Tab::from_label) != Some(target) {
            return Err("X didn’t confirm that timeline. Your previous feed is still here.".into());
        }
        self.import_page(
            Pane::Feed {
                source: Source::Home,
                append: false,
            },
            page,
            false,
        )?;
        self.sort = Sort::Following;
        self.query.clear();
        self.cache.remove(&Source::Home);
        self.checkpoint("Verified selected Home timeline");
        Ok(())
    }

    #[cfg(target_os = "macos")]
    pub(super) fn refresh_from_composer(&mut self, web: webkit::Surface) {
        self.x.updates = Updates {
            manual: true,
            from_composer: true,
            check: Some(Check::published(web)),
            ..Default::default()
        };
        self.ctx.request_repaint();
    }
    #[cfg(target_os = "macos")]
    fn reveal_available(&mut self, tab: Tab, count: usize) -> Result<(), String> {
        if !self.can_interact()
            || self.dialog != Dialog::None
            || !self
                .ctx
                .input(|i| i.focused && i.viewport().minimized != Some(true))
            || self.home_paging()
            || self.x.home_tab.as_deref().and_then(Tab::from_label) != Some(tab)
        {
            return Err("Home changed. Refresh to check for new posts.".into());
        }
        let web = self
            .x
            .pages
            .home
            .as_ref()
            .or(self.x.surface.as_ref())
            .filter(|web| !web.loading() && web.path().as_deref() == Some("/home"))
            .ok_or("Open Home again to check for new posts.")?;
        let script = tab.updates(&self.account.handle, &self.account.id, Some(count))?;
        self.x.updates = Updates {
            manual: true,
            check: Some(Check::reveal(web, &script, &self.ctx)),
            ..Default::default()
        };
        self.ctx.request_repaint();
        Ok(())
    }

    #[cfg(target_os = "macos")]
    pub(super) fn resume_home(&mut self) {
        self.x.updates = Updates {
            manual: true,
            resume: true,
            ..Default::default()
        };
        self.ctx.request_repaint();
    }
    pub(super) fn request_home(&mut self) {
        if self.x.updates.refreshing()
            || self.alerts.suspended()
            || self.dialog != Dialog::None
            || self.x.pane.is_some()
        {
            return;
        }
        #[cfg(target_os = "macos")]
        if self.heart_in_flight()
            || self.sharing_in_flight()
            || self.follow_in_flight()
            || self.inline_quote_busy()
        {
            self.notify("Wait for the current account action to finish.");
            return;
        }
        self.error = None;
        #[cfg(target_os = "macos")]
        if let Some((tab, count)) = self.x.updates.offer.take() {
            if let Err(e) = self.reveal_available(tab, count) {
                self.error = Some(e);
            }
            return;
        }
        if let Some(mut page) = self.x.updates.ready.take() {
            // A later live observation always wins, including when the
            // user reacted or paged while the new-posts pill was visible.
            page.retain_home_posts(|row| !self.posts.iter().any(|old| row.id == old.id));
            if !page.posts.is_empty()
                && let Err(e) = self.prepend_home(page)
            {
                self.error = Some(e);
            }
            return;
        }
        // A pending idle scan cannot be promoted to an explicit refresh.
        self.x.updates = Updates {
            manual: true,
            ..Default::default()
        };
        self.ctx.request_repaint();
    }

    #[cfg(any(test, target_os = "macos"))]
    fn collect_home(&mut self, mut page: PageSnapshot, manual: bool) -> Result<(), String> {
        if !self.signed_in()
            || self.desk != Desk::Feed
            || page.path != "/home"
            || self.view != View::Timeline
            || self.source != Source::Home
            || self.x.pane.is_some()
        {
            return Ok(());
        }
        if !same_owner(&self.account, &page.account) {
            self.x.updates = Updates::default();
            self.alerts.suspend();
            return Err("The X account changed. Reopen X Home with the original account.".into());
        }
        #[cfg(target_os = "macos")]
        if !manual && self.x.home_tab.is_none() && self.x.pages.can_replace_home() {
            // A foreground check may already have the answer. Only the
            // exact ordered rows of the original feed can identify its tab.
            self.reconcile_home_tab(&page);
        }
        if self.x.home_tab.is_none() && !self.posts.is_empty() {
            // Unknown initial provenance cannot authorize a merge. A
            // deliberate refresh can replace the feed once its tab is known.
            if manual
                && !self.x.updates.from_composer
                && let Some(tab) = page.home_tab.as_deref().and_then(Tab::from_label)
            {
                return self.accept_home_tab(tab, page);
            }
            return Err("Choose For you or Following to reload this timeline.".into());
        }
        if page.home_tab != self.x.home_tab && !(self.posts.is_empty() && self.x.home_tab.is_none())
        {
            return Err(
                "X returned a different timeline. Choose For you or Following to reload it.".into(),
            );
        }
        if manual {
            let up_to_date = !self.x.updates.from_composer
                && page
                    .posts
                    .iter()
                    .all(|row| self.posts.iter().any(|known| known.id == row.id));
            self.prepend_home(page)?;
            if up_to_date {
                self.notify("You’re up to date");
            }
        } else {
            let count = new_prefix(&page.posts, &self.posts);
            if count > 0 {
                // Keep only unseen rows and their reaction state. The rest
                // of the snapshot can become stale before the user's click.
                page.posts.truncate(count);
                page.retain_home_posts(|_| true);
                self.x.updates.ready = Some(page);
                self.ctx.request_repaint();
            }
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    pub(super) fn poll_home(&mut self, ctx: &Context, frame: &eframe::Frame) {
        const INTERVAL: Duration = Duration::from_secs(120);
        // Check once while a newly displayed Home feed is still mounted.
        // X can offer the next batch just after painting the first rows.
        // All subsequent idle checks keep the normal low-power cadence.
        const AFTER_PAINT: Duration = Duration::from_secs(8);
        if !self.signed_in()
            || self.desk != Desk::Feed
            || self.view != View::Timeline
            || self.source != Source::Home
            || self.x.pane.is_some()
            || !self.can_interact()
        {
            self.x.updates = Default::default();
            return;
        }
        let foreground = self.dialog == Dialog::None
            && ctx.input(|i| i.focused && i.viewport().minimized != Some(true))
            && !self.heart_in_flight()
            && !self.sharing_in_flight()
            && !self.follow_in_flight()
            && !self.inline_quote_busy();
        if !foreground
            && self.x.updates.manual
            && !self.x.updates.resume
            && !self.x.updates.from_composer
        {
            if !self.x.updates.check.as_mut().is_some_and(Check::pause) {
                self.x.updates = Default::default();
            }
            return;
        }
        let current = self
            .x
            .pages
            .home
            .as_ref()
            .or(self.x.surface.as_ref())
            .filter(|web| web.path().as_deref() == Some("/home"));
        let paging = self.home_paging();
        let state = &mut self.x.updates;
        // A real page-down invalidates the pinned button at the source.
        // A completed page-down must not suppress all subsequent offers.
        if current.is_none() {
            state.offer = None;
        }
        if state.new_count().is_some() {
            return;
        }
        let manual = state.manual;
        if !manual {
            if current.is_none()
                || paging
                || !self.x.pages.home_at_top() && self.x.home_tab.is_none()
                || !self.store.data.check_home
                || self.sort != Sort::Following
                || !self.query.is_empty()
                || !foreground
                || Popup::is_any_open(ctx)
                || ctx.wants_keyboard_input()
            {
                state.check = None;
                return;
            }
            let now = Instant::now();
            let next = *state.next.get_or_insert(now + AFTER_PAINT);
            if next > now && state.check.is_none() {
                ctx.request_repaint_after(next - now);
                return;
            }
        }
        let Some(source) = self.x.surface.as_ref() else {
            self.x.updates = Default::default();
            return;
        };
        let result = (|| {
            if state.check.is_none() {
                // An explicit refresh should keep the selected timeline
                // even if the newly loaded Home document defaults to the other tab.
                let selected = self.x.home_tab.as_deref().and_then(Tab::from_label);
                let target = state
                    .target
                    .or(selected.filter(|_| manual && !state.resume));
                let step = if let Some(tab) = target {
                    Step::Select(tab, tab.selection(&self.account.handle, &self.account.id)?)
                } else if !manual && !self.x.pages.home_at_top() {
                    let tab = selected.ok_or("Select a Home timeline to check for updates.")?;
                    Step::ProbeButton(
                        tab,
                        tab.updates(&self.account.handle, &self.account.id, None)?,
                    )
                } else if !manual && let Some(tab) = selected {
                    Step::Probe(
                        tab,
                        tab.updates_since(
                            &self.account.handle,
                            &self.account.id,
                            self.posts
                                .first()
                                .map(|p| (p.id.as_str(), p.author.handle.as_str())),
                        )?,
                    )
                } else if !manual {
                    Step::Idle
                } else {
                    Step::Read
                };
                state.next = Some(Instant::now() + INTERVAL);
                let load = needs_navigation(
                    manual,
                    state.resume,
                    state.target,
                    current.is_some(),
                    paging,
                );
                state.check = Some(Check::start(frame, source, step, load)?);
            }
            state.check.as_mut().expect("created above").poll(
                ctx,
                frame,
                current,
                &self.posts,
                &self.account,
            )
        })();
        let outcome = match result {
            Ok(None) => return,
            Ok(Some(Observed::Skipped)) => {
                state.check = None;
                state.next = Some(Instant::now() + INTERVAL);
                ctx.request_repaint_after(INTERVAL);
                return;
            }
            Ok(Some(Observed::Signal(tab, count))) => {
                state.check = None;
                state.offer = Some((tab, count));
                self.checkpoint("New posts available on mounted Home");
                ctx.request_repaint();
                return;
            }
            Ok(Some(Observed::Posts(snapshot))) => Ok(*snapshot),
            Err(e) => Err(e),
        };
        state.manual = false;
        state.resume = false;
        let revealed = state.check.as_ref().is_some_and(Check::revealed);
        let fresh = state.check.take().and_then(|check| check.fresh);
        let delay = if manual && outcome.is_ok() {
            AFTER_PAINT
        } else {
            INTERVAL
        };
        state.next = Some(Instant::now() + delay);
        if self.store.data.check_home {
            ctx.request_repaint_after(delay);
        }
        if let Some(target) = state.target.take() {
            let loaded = outcome.and_then(|snapshot| self.accept_home_tab(target, snapshot));
            match loaded {
                Ok(()) => {
                    self.x.pages.replace_timeline(&mut self.x.surface, fresh);
                    if self.check_session
                        && let Some(web) = self.x.surface.as_ref()
                    {
                        eprintln!(
                            "Zitter check | App page loads through Home tab selection {}",
                            web.navigation_count()
                        );
                    }
                }
                Err(e) => self.error = Some(e),
            }
            return;
        }
        let result = outcome.and_then(|snapshot| self.collect_home(snapshot, manual));
        if revealed && result.is_ok() {
            // Only the accepted, user-requested batch brought the mounted
            // list back to its head. A stale click leaves paging intact.
            self.x.pages.replace_timeline(&mut self.x.surface, None);
        }
        let from_composer = std::mem::take(&mut self.x.updates.from_composer);
        // Keep the exact source of the accepted Home batch for its controls.
        // Never disrupt an in-flight reaction or a scrolled paging source.
        if result.is_ok()
            && self.x.pages.can_replace_home()
            && !self.heart_in_flight()
            && let Some(web) = fresh
        {
            self.x.pages.accept_home(&mut self.x.surface, web);
        }
        if manual && result.is_ok() && !self.posts.is_empty() {
            self.checkpoint("Home refresh loaded native posts");
        }
        if let Err(e) = result
            && ((manual && !from_composer) || self.alerts.suspended())
        {
            self.error = Some(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn incoming(handle: &str, tab: &str, ids: &[u64]) -> PageSnapshot {
        zitter_api::account::parse_snapshot(
            &serde_json::json!({
                "path":"/home","account":{"id":"","name":"Reader","handle":handle},
                "home_tab":tab,
                "posts":ids.iter().map(|n|serde_json::json!({
                    "id":n.to_string(),"author":{"handle":"writer"},"text":"In the timeline",
                    "created_at":"2026-03-02T12:00:00Z","likes":12,"liked":true
                })).collect::<Vec<_>>()
            })
            .to_string(),
        )
        .unwrap()
    }
    fn window() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.account.handle = "reader".into();
        app.account.id.clear();
        app.x.home_tab = Some("Following".into());
        app.posts = incoming("reader", "Following", &[22, 21]).posts;
        app.store.data.quick = "unsent".to_string();
        app
    }
    #[test]
    #[cfg(target_os = "macos")]
    fn only_changing_tabs_releases_the_player_and_blocks_an_old_clip_restart() {
        for gif in [false, true] {
            let mut app = window();
            app.inline_video = Some(app.video_selection("22".into(), "writer".into(), gif));
            app.begin_tab_change(Tab::Following);
            assert!(app.inline_video.is_some());
            assert!(!app.x.updates.switching_tabs());
            app.begin_tab_change(Tab::ForYou);
            assert!(app.inline_video.is_none());
            assert!(app.x.updates.switching_tabs() && app.x.updates.refreshing());
            assert_eq!(app.x.updates.target, Some(Tab::ForYou));
            assert_eq!(app.x.home_tab.as_deref(), Some("Following"));
            assert_eq!(app.posts[0].id, "22");
            assert_eq!(app.store.data.quick, "unsent");
            assert!(app.browser_requests.is_empty());
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn an_existing_foreground_read_can_identify_home_without_replacing_posts() {
        let mut app = window();
        app.x.home_tab = None;
        app.selected = Some(1);
        app.posts[0].likes = 22;
        assert!(
            app.collect_home(incoming("reader", "For you", &[33, 22, 21]), false)
                .is_err()
        );
        assert!(app.x.home_tab.is_none());
        app.collect_home(incoming("reader", "Following", &[22, 21, 20]), false)
            .unwrap();
        assert_eq!(app.x.home_tab.as_deref(), Some("Following"));
        assert_eq!(app.posts[0].likes, 22);
        assert_eq!(app.posts.len(), 2);
        assert_eq!(app.selected, Some(1));
        assert!(app.browser_requests.is_empty());
    }
    #[test]
    fn idle_resume_and_tab_selection_avoid_an_extra_home_load() {
        for mounted in [true, false] {
            for paging in [true, false] {
                assert!(!needs_navigation(false, false, None, mounted, paging));
                assert!(!needs_navigation(true, true, None, mounted, paging));
                assert!(needs_navigation(true, false, None, mounted, paging));
                for target in [Tab::ForYou, Tab::Following] {
                    assert_eq!(
                        needs_navigation(true, false, Some(target), mounted, paging),
                        !mounted || paging
                    );
                    assert!(!needs_navigation(
                        false,
                        false,
                        Some(target),
                        mounted,
                        paging
                    ));
                }
            }
        }
    }
    #[test]
    fn owner_change_during_tab_hydration_still_suspends_the_session() {
        let mut app = window();
        let mut page = incoming("other", "For you", &[77]);
        page.home_tab = None;
        assert!(app.accept_home_tab(Tab::ForYou, page).is_err());
        assert!(app.alerts.suspended());
        assert_eq!(app.posts[0].id, "22");
        assert_eq!(app.store.data.quick, "unsent");
        assert!(app.browser_requests.is_empty());
    }
    #[test]
    fn switching_requires_selected_tab_and_owner_and_replaces_the_entire_feed() {
        let mut app = window();
        assert!(
            app.accept_home_tab(Tab::ForYou, incoming("reader", "Following", &[17]))
                .is_err()
        );
        assert_eq!(app.posts[0].id, "22");
        app.accept_home_tab(Tab::ForYou, incoming("reader", "For you", &[25, 23]))
            .unwrap();
        assert_eq!(
            app.posts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["25", "23"]
        );
        assert_eq!(app.store.data.quick, "unsent");
        assert!(
            app.accept_home_tab(Tab::Following, incoming("other", "Following", &[77]))
                .is_err()
        );
        assert_eq!(app.posts[0].id, "25");
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn verified_updates_replace_older_paging_until_show_posts_is_chosen() {
        let mut app = window();
        app.next = Some("visible".into());
        app.to_top = false;
        let ctx = app.ctx.clone();
        configure(&ctx);
        let render = |app: &mut App| {
            let output = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    app.center(ui, rect(0., 0., 600., 800.), false);
                });
            });
            output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        render(&mut app);
        let before = render(&mut app);
        assert!(!before.iter().any(|s| s == "Show posts"));
        assert!(before.iter().any(|s| s == "Load older posts"));
        app.collect_home(incoming("reader", "Following", &[25, 24, 22, 21]), false)
            .unwrap();
        let ready = render(&mut app);
        assert_eq!(
            ready.iter().filter(|s| s.as_str() == "Show posts").count(),
            1
        );
        assert_eq!(app.x.updates.new_count(), Some(2));
        assert_eq!(app.posts[0].id, "22");
        assert!(app.reselect_home());
        assert_eq!(app.posts[0].id, "25");
        assert_eq!(app.store.data.quick, "unsent");
        assert_eq!(app.x.updates.new_count(), None);
        assert!(!render(&mut app).iter().any(|s| s == "Show posts"));
    }

    #[test]
    fn checks_preserve_the_reading_position_until_accepted() {
        let mut app = window();
        app.to_top = false;
        app.selected = Some(1);
        app.collect_home(incoming("Reader", "Following", &[25, 24, 22]), false)
            .unwrap();
        assert_eq!(app.x.updates.new_count(), Some(2));
        assert_eq!(app.posts[0].id, "22");
        assert!(!app.to_top && app.selected == Some(1));
        app.request_home();
        assert!(app.to_top && app.selected.is_none() && app.x.pane.is_none());
        assert_eq!(app.x.updates.new_count(), None);
        assert_eq!(
            app.posts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["25", "24", "22", "21"]
        );
        assert_eq!(app.store.data.quick, "unsent");
        assert!(app.liked.contains("25"));
        app.collect_home(incoming("reader", "Following", &[25, 24]), false)
            .unwrap();
        assert_eq!(app.x.updates.new_count(), None);
    }
    #[test]
    fn deferred_updates_never_undo_a_newer_reaction_or_show_older_rows_as_new() {
        let mut app = window();
        let mut pending = incoming("reader", "Following", &[27, 26, 22, 21, 20]);
        pending
            .repost_known
            .extend(["26".to_string(), "22".to_string()]);
        pending.bookmark_known.push("22".to_string());
        pending.bookmarked.push("22".to_string());
        app.collect_home(pending, false).unwrap();
        assert_eq!(app.x.updates.new_count(), Some(2));
        let batch = app.x.updates.ready.as_ref().unwrap();
        assert_eq!(batch.liked, ["27", "26"]);
        assert!(batch.bookmark_known.is_empty() && batch.bookmarked.is_empty());
        assert_eq!(batch.repost_known, ["26"]);
        // The older row is now unliked and reposted. Another read has also
        // supplied one of the waiting rows before the user returned to Home.
        app.posts[0].likes = 31;
        app.reposted.insert("22".into());
        app.posts
            .extend(incoming("reader", "Following", &[26]).posts);
        assert!(app.reselect_home());
        assert_eq!(
            app.posts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["27", "22", "21", "26"]
        );
        assert_eq!(app.posts[1].likes, 31);
        assert!(!app.liked.contains("22") && !app.liked.contains("26"));
        assert!(app.reposted.contains("22") && app.liked.contains("27"));
        assert!(app.to_top && !app.x.updates.refreshing());
        assert_eq!(app.store.data.quick, "unsent");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn scrolling_invalidates_the_previous_button_but_not_captured_posts() {
        let mut updates = Updates {
            offer: Some((Tab::Following, 35)),
            ..Default::default()
        };
        updates.reader_scrolled();
        assert_eq!(updates.new_count(), None);
        assert!(!updates.refreshing());
        updates.ready = Some(incoming("reader", "Following", &[27, 26]));
        updates.reader_scrolled();
        assert_eq!(updates.new_count(), Some(2));
    }

    #[test]
    fn successive_batches_rearm_show_posts_without_reusing_previous_rows() {
        let mut app = window();
        for head in [24, 26, 28] {
            let page = || incoming("reader", "Following", &[head, head - 1, head - 2]);
            app.collect_home(page(), false).unwrap();
            assert_eq!(app.x.updates.new_count(), Some(2));
            assert!(app.reselect_home());
            assert_eq!(app.posts[0].id, head.to_string());
            assert_eq!(app.posts.len(), (head - 20) as usize);
            assert!(app.x.updates.new_count().is_none());
            app.collect_home(page(), false).unwrap();
            assert!(app.x.updates.new_count().is_none());
            assert_eq!(app.store.data.quick, "unsent");
            assert!(app.browser_requests.is_empty());
        }
    }

    #[test]
    fn reselecting_home_does_not_force_a_reload_or_promote_a_late_tail() {
        let mut app = window();
        app.to_top = false;
        app.collect_home(incoming("reader", "Following", &[22, 21, 20, 19]), false)
            .unwrap();
        assert_eq!(app.x.updates.new_count(), None);
        assert!(app.reselect_home());
        assert!(app.to_top && !app.x.updates.refreshing());
        assert_eq!(app.posts.len(), 2);
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn new_account_route_or_changed_tab_cannot_merge() {
        let mut app = window();
        assert!(
            app.collect_home(incoming("reader", "For you", &[28]), true)
                .is_err()
        );
        assert!(
            app.collect_home(incoming("other", "Following", &[29]), true)
                .is_err()
        );
        assert!(app.alerts.suspended());
        assert_eq!(app.posts[0].id, "22");
        let mut bad = incoming("reader", "Following", &[31]);
        bad.path = "/i/grok".into();
        assert!(app.prepend_home(bad).is_err());
        app.view = View::Saved;
        assert!(
            app.prepend_home(incoming("reader", "Following", &[31]))
                .is_err()
        );
        assert_eq!(app.posts.len(), 2);
    }
    #[test]
    fn refresh_never_replaces_a_web_panel_or_imports_a_different_users_data() {
        let mut app = window();
        app.account.id = "55".into();
        assert!(
            app.collect_home(incoming("reader", "Following", &[26]), true)
                .is_err()
        );
        app.account.id.clear();
        app.collect_home(incoming("reader", "Following", &[25]), false)
            .unwrap();
        app.service(actions::Service::Analytics, None);
        assert!(app.x.updates.new_count().is_none());
        app.collect_home(incoming("reader", "Following", &[26]), true)
            .unwrap();
        assert_eq!(app.posts[0].id, "22");
        assert!(app.x.pane.is_none());
        assert_eq!(app.desk, Desk::Analytics);
    }
}
