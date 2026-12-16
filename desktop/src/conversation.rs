//! Navigation and display state for one open post. The main post and loaded
//! replies keep their original order. Only a verified chain of earlier posts
//! can appear above them. No background fetches are needed for context.
use super::*;

const MAX_ANCESTORS: usize = 8;

#[derive(Default)]
pub(super) struct Conversation {
    pub(super) parents: Vec<Post>,
    pub(super) order: reply_order::Order,
    pub(super) selection: Option<String>,
    pub(super) position_focal: bool,
    pub(super) reported_context: bool,
}

// Both account and public readers use numeric status links. Don't follow
// malformed, forward, self or cyclic relationships in a partial snapshot.
pub(super) fn parent_id(post: &Post) -> Option<&str> {
    let id = post.reply_to.as_deref()?;
    ((2..=20).contains(&id.len())
        && !id.starts_with('0')
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u128>().ok()? < post.id.parse::<u128>().ok()?)
    .then_some(id)
}

pub(super) fn same_post(a: &Post, b: &Post) -> bool {
    a.id == b.id
        && a.author.handle.eq_ignore_ascii_case(&b.author.handle)
        && (a.author.id.is_empty() || b.author.id.is_empty() || a.author.id == b.author.id)
}

impl Conversation {
    pub(super) fn open(app: &App, id: &str, page: &mut Page, observed: Vec<Post>) -> Self {
        let Some(target) = page.posts.iter_mut().find(|p| p.id == id) else {
            return Self::default();
        };
        let same =
            app.view == View::Thread && app.posts.first().is_some_and(|p| same_post(p, target));
        let prior = &app.details.thread;
        // The selected reply may no longer show its "Replying to" line in
        // expanded mode. Reuse only an exact ID + author from this screen.
        let known = |id: &str| app.posts.iter().chain(&prior.parents).find(|p| p.id == id);
        if target.reply_to.is_none()
            && app.view == View::Thread
            && let Some(old) = known(id).filter(|old| same_post(old, target))
        {
            target.reply_to = parent_id(old).map(str::to_owned);
        }
        let mut result = Self {
            order: if same {
                prior.order
            } else {
                reply_order::Order::default()
            },
            ..Default::default()
        };
        let mut next = parent_id(target).map(str::to_owned);
        let mut previous = observed.iter().rev();
        while let Some(id) = next.take() {
            if result.parents.len() >= MAX_ANCESTORS {
                break;
            }
            let supplied = previous.next();
            if supplied.is_some_and(|p| p.id != id) {
                break;
            }
            // Public conversation pages sometimes include context alongside
            // replies. A media thumbnail is never an authoritative post.
            let found = supplied
                .or_else(|| page.posts.iter().find(|p| p.id == id))
                .or_else(|| {
                    (app.profile_tab() != profile_tabs::Tab::Media)
                        .then(|| known(&id))
                        .flatten()
                });
            let Some(post) = found else { break };
            if !valid_link(post) {
                break;
            }
            let mut copy = post.clone();
            if copy.reply_to.is_none()
                && app.view == View::Thread
                && let Some(old) = known(&id).filter(|p| same_post(p, post))
            {
                copy.reply_to = parent_id(old).map(str::to_owned);
            }
            next = parent_id(&copy).map(str::to_owned);
            result.parents.push(copy);
        }
        result.parents.reverse();
        result.exclude_parents(page);
        result.position_focal = !result.parents.is_empty();
        result
    }

    // An initial article can paint before earlier posts. The bounded
    // reply observer can fill those in without another navigation.
    pub(super) fn hydrate(&mut self, root: &mut Post, posts: &[Post], ancestors: &[Post]) {
        let Some(incoming) = posts.first().filter(|p| same_post(p, root)) else {
            return;
        };
        if ancestors.len() <= self.parents.len()
            || root.reply_to.is_some() && root.reply_to != incoming.reply_to
            || !ancestors.iter().all(valid_link)
            || ancestors.len() > MAX_ANCESTORS
            || !self
                .parents
                .iter()
                .rev()
                .zip(ancestors.iter().rev())
                .all(|(known, supplied)| {
                    same_post(known, supplied)
                        && (known.reply_to.is_none() || known.reply_to == supplied.reply_to)
                })
            || !ancestors
                .iter()
                .zip(ancestors.iter().skip(1).chain([incoming]))
                .all(|(parent, child)| parent_id(child) == Some(parent.id.as_str()))
        {
            return;
        }
        self.parents = ancestors.to_vec();
        root.reply_to.clone_from(&incoming.reply_to);
        self.position_focal = true;
    }

    pub(super) fn exclude_parents(&self, page: &mut Page) {
        if !self.parents.is_empty() {
            page.posts
                .retain(|p| !self.parents.iter().any(|parent| parent.id == p.id));
        }
    }

    pub(super) fn visible_parents(&self, muted: &str) -> &[Post] {
        // Hide the entire part of the chain above a muted parent to avoid
        // joining two posts that aren't actually replying to each other.
        if !muted.trim().is_empty() {
            let terms = model::keywords(muted);
            if let Some(n) = self.parents.iter().rposition(|p| {
                let text =
                    format!("{} @{} {}", p.author.name, p.author.handle, p.text).to_lowercase();
                terms.iter().any(|term| text.contains(term))
            }) {
                return &self.parents[n + 1..];
            }
        }
        &self.parents
    }
}

pub(super) fn valid_link(post: &Post) -> bool {
    let who = &post.author.handle;
    !who.contains('/')
        && !who.eq_ignore_ascii_case("i")
        && zitter_api::account::valid_path(&format!("/{who}/status/{}", post.id))
}

impl App {
    // Keyboard navigation must follow the same display order as clicks.
    pub(super) fn keyboard_posts(&self) -> Vec<&Post> {
        let mut posts = self.store.data.list(
            &self.posts,
            self.remote_bookmarks().then_some(&self.x_bookmarks.posts),
            self.view,
            self.list_sort(),
            &self.query,
        );
        if self.view == View::Thread
            && let Some(id) = reader::id_from_link(&self.lookup)
        {
            self.details.thread.order.apply(&mut posts, &id);
        }
        posts
    }

    pub(super) fn selection_index(&self, posts: &[&Post]) -> Option<usize> {
        let current = self.selected?;
        if self.view == View::Thread
            && let Some(id) = &self.details.thread.selection
        {
            return posts.iter().position(|p| &p.id == id);
        }
        (current < posts.len()).then_some(current)
    }

    pub(super) fn open_parent(&mut self, id: &str) {
        if self.view != View::Thread || self.x.pane.is_some() || self.dialog != Dialog::None {
            return;
        }
        if self.signed_in()
            && self
                .posts
                .first()
                .and_then(|target| self.details.origin(target, &self.store.data.filters.muted))
                .is_some_and(|p| p.id == id)
        {
            self.restore_detail();
            return;
        }
        // The target must be part of the current loaded conversation.
        let context = &self.details.thread;
        let earlier = context.parents.iter().find(|p| p.id == id);
        if earlier.is_none()
            && !self
                .posts
                .iter()
                .chain(&context.parents)
                .any(|p| parent_id(p) == Some(id))
        {
            return;
        }
        if let Some(index) = self.keyboard_posts().iter().position(|p| p.id == id) {
            self.selected = Some(index);
            self.details.thread.selection = Some(id.to_owned());
            self.scroll_to = true;
            self.ctx.request_repaint();
            return;
        }
        if self.details.previous_is(id) {
            self.restore_detail();
            return;
        }
        if let Some(post) = earlier.filter(|post| valid_link(post)) {
            self.lookup(
                format!("https://x.com/{}/status/{}", post.author.handle, post.id),
                false,
            );
        } else if let Ok(url) = actions::thread(id) {
            self.lookup(url, false);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use reply_order::Order;
    use serde_json::{Value, json};
    use zitter_api::account::{Snapshot, parse_snapshot};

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
        app.posts.clear();
        app
    }

    fn post(id: &str, parent: &str, likes: u64) -> Value {
        json!({"id":id,"author":{"handle":format!("a{id}"),"name":format!("Person {id}")},
            "created_at":"2026-04-04T10:52:00Z","text":format!("Body {id}"),"reply_to":parent,
            "likes":likes,"liked":false,"replies":1})
    }
    fn snapshot(id: &str, earlier: Vec<Value>, rows: Vec<Value>) -> Snapshot {
        parse_snapshot(
            &json!({"path":format!("/a{id}/status/{id}"),"account":{"id":"7","handle":"reader"},
            "posts":rows,"ancestors":earlier})
            .to_string(),
        )
        .unwrap()
    }
    fn open(app: &mut App, data: Snapshot) {
        app.discover_target(&data.path);
        let pane = app.x.pane.clone().unwrap();
        app.import_page(pane, data, false).unwrap();
        assert!(app.x.pane.is_none());
    }
    fn sample() -> Snapshot {
        snapshot(
            "30",
            vec![post("10", "", 2), post("20", "10", 8)],
            vec![
                post("30", "20", 12),
                post("40", "30", 3),
                post("50", "30", 9),
                post("60", "40", 55),
            ],
        )
    }
    fn ids(posts: &[Post]) -> Vec<&str> {
        posts.iter().map(|p| p.id.as_str()).collect()
    }

    #[test]
    fn opening_a_search_result_parent_does_not_skip_the_result_or_search() {
        let mut app = app();
        open(&mut app, sample());
        app.details.thread.order = Order::Liked;
        app.open_inline_target(zitter_api::links::Target::Search("#rust".into()));
        open(&mut app, snapshot("40", vec![], vec![post("40", "30", 3)]));
        assert_eq!(app.posts[0].id, "40");
        app.open_parent("30");
        let pane = app.x.pane.clone().expect("open the parent above the list");
        app.import_page(pane, sample(), false).unwrap();
        assert_eq!(app.posts[0].id, "30");
        app.back();
        assert_eq!(app.posts[0].id, "40");
        app.back();
        assert_eq!(app.desk, Desk::Discover);
        app.leave_workspace();
        assert_eq!(app.desk, Desk::Feed);
        assert_eq!(app.posts[0].id, "30");
        assert_eq!(app.details.thread.order, Order::Liked);
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn opening_the_current_post_from_explore_retains_the_original_reply_selection() {
        let mut app = app();
        open(&mut app, sample());
        app.details.thread.selection = Some("40".into());
        app.open_discover("writer", actions::SearchTab::Latest);
        open(&mut app, sample());
        assert!(app.details.thread.selection.is_none());
        app.back();
        assert_eq!(app.desk, Desk::Discover);
        app.leave_workspace();
        assert_eq!(app.desk, Desk::Feed);
        assert_eq!(app.view, View::Thread);
        assert_eq!(app.details.thread.selection.as_deref(), Some("40"));
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn earlier_posts_stay_separate_nested_back_reuses_screen_and_reactions_propagate() {
        let mut app = app();
        open(&mut app, sample());
        assert_eq!(ids(&app.details.thread.parents), ["10", "20"]);
        assert_eq!(ids(&app.posts), ["30", "40", "50", "60"]);
        app.details.thread.order = Order::Liked;
        app.selected = Some(2);
        app.details.thread.selection = Some("40".into());
        open(
            &mut app,
            snapshot("40", vec![], vec![post("40", "", 3), post("60", "40", 55)]),
        );
        assert_eq!(ids(&app.details.thread.parents), ["10", "20", "30"]);
        assert_eq!(app.details.thread.order, Order::Relevant);
        app.apply(Update::Reacted("30".into(), Reaction::Like, true));
        assert_eq!(app.details.thread.parents[2].likes, 13);
        app.open_parent("30");
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        assert_eq!(app.posts[0].id, "30");
        assert_eq!(app.posts[0].likes, 13);
        assert_eq!(app.details.thread.order, Order::Liked);
        assert_eq!(app.selection_index(&app.keyboard_posts()), Some(2));
        assert_eq!(app.keyboard_posts()[2].id, "40");
        assert!(!app.to_top);
        app.open_parent("10");
        assert!(matches!(app.x.pane.as_ref(),Some(Pane::Thread{id,append:false}) if id=="10"));
        assert_eq!(ids(&app.posts), ["30", "40", "50", "60"]);
    }

    #[test]
    fn an_offscreen_parent_needs_an_explicit_open_and_muted_text_stays_out_of_context() {
        let mut app = app();
        let mut focal = post("30", "20", 0);
        focal["parent_offscreen"] = json!(true);
        open(&mut app, snapshot("30", vec![], vec![focal]));
        assert!(app.details.thread.parents.is_empty());
        app.open_parent("999");
        assert!(app.x.pane.is_none());
        app.open_parent("20");
        assert!(matches!(app.x.pane.as_ref(),Some(Pane::Thread{id,append:false}) if id=="20"));
        app.end_pane();
        open(&mut app, sample());
        assert_eq!(ids(app.details.thread.visible_parents("Body 10")), ["20"]);
        assert!(app.details.thread.visible_parents("@a20").is_empty());
        assert_eq!(
            ids(app.details.thread.visible_parents("other text")),
            ["10", "20"]
        );
    }

    #[test]
    fn longer_verified_context_must_end_with_the_existing_parents() {
        let page = sample();
        let mut root = page.posts[0].clone();
        let mut thread = Conversation {
            parents: vec![page.ancestors[1].clone()],
            ..Default::default()
        };
        thread.parents[0].reply_to = None;
        let mut wrong = page.clone();
        wrong.ancestors[1].author.handle = "other".into();
        thread.hydrate(&mut root, &wrong.posts, &wrong.ancestors);
        assert_eq!(ids(&thread.parents), ["20"]);
        thread.hydrate(&mut root, &page.posts, &page.ancestors);
        assert_eq!(ids(&thread.parents), ["10", "20"]);
        assert_eq!(thread.parents[1].reply_to.as_deref(), Some("10"));
    }

    #[test]
    fn a_late_context_snapshot_can_fill_the_chain_only_for_the_same_account_and_target() {
        let mut app = app();
        open(&mut app, snapshot("30", vec![], vec![post("30", "", 10)]));
        let pane = Pane::Thread {
            id: "30".into(),
            append: true,
        };
        let mut wrong = sample();
        wrong.account.id = "55".into();
        assert!(app.import_page(pane.clone(), wrong, false).is_err());
        assert!(app.details.thread.parents.is_empty());
        app.alerts.verified();
        let mut wrong = sample();
        wrong.posts[0].author.handle = "other".into();
        app.details
            .thread
            .hydrate(&mut app.posts[0], &wrong.posts, &wrong.ancestors);
        assert!(app.details.thread.parents.is_empty());
        app.import_page(pane, sample(), false).unwrap();
        assert_eq!(ids(&app.details.thread.parents), ["10", "20"]);
        assert_eq!(ids(&app.posts), ["30", "40", "50", "60"]);
        assert_eq!(app.posts[0].reply_to.as_deref(), Some("20"));
    }

    #[test]
    fn a_final_page_deduplicates_replies_and_remembers_the_boundary_after_back() {
        let mut app = app();
        open(&mut app, sample());
        assert!(app.next.is_some());
        let mut last = snapshot(
            "30",
            vec![],
            vec![post("60", "40", 55), post("70", "30", 8)],
        );
        last.thread_ended = true;
        app.import_page(
            Pane::Thread {
                id: "30".into(),
                append: true,
            },
            last,
            false,
        )
        .unwrap();
        assert!(app.next.is_none());
        assert_eq!(ids(&app.posts), ["30", "40", "50", "60", "70"]);
        open(&mut app, snapshot("70", vec![], vec![post("70", "30", 8)]));
        app.back();
        assert!(app.next.is_none());
        assert_eq!(ids(&app.posts), ["30", "40", "50", "60", "70"]);
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn first_page_boundary_replaces_the_load_more_control_without_hiding_a_reply() {
        let mut app = app();
        let mut page = snapshot("30", vec![], vec![post("30", "", 1), post("40", "30", 1)]);
        page.thread_ended = true;
        open(&mut app, page);
        assert!(app.next.is_none() && !app.loading_replies());
        let rows = frame(&mut app, 570., vec![]);
        assert!(rows.iter().any(|(text, _)| text == "Body 40"));
        assert!(
            rows.iter()
                .any(|(text, _)| text == "End of visible replies")
        );
        assert!(!rows.iter().any(|(text, _)| text == "Load more replies"));
    }

    #[test]
    fn ranked_keyboard_selection_survives_new_pages_and_follows_the_visible_reply() {
        let mut app = app();
        open(&mut app, sample());
        app.details.thread.order = Order::Liked;
        let key = |app: &mut App, key| {
            let ctx = app.ctx.clone();
            let _ = ctx.run(
                RawInput {
                    events: vec![true, false]
                        .into_iter()
                        .map(|pressed| Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: Modifiers::NONE,
                        })
                        .collect(),
                    ..Default::default()
                },
                |ctx| app.shortcuts(ctx),
            );
        };
        key(&mut app, Key::J);
        key(&mut app, Key::J);
        assert_eq!(app.details.thread.selection.as_deref(), Some("50"));
        let page = snapshot("30", vec![], vec![post("70", "30", 400)]);
        app.import_page(
            Pane::Thread {
                id: "30".into(),
                append: true,
            },
            page,
            false,
        )
        .unwrap();
        assert_eq!(app.selection_index(&app.keyboard_posts()), Some(2));
        key(&mut app, Key::Enter);
        assert!(matches!(app.x.pane.as_ref(),Some(Pane::Thread{id,append:false}) if id=="50"));
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn direct_parent_jump_and_focal_refresh_do_not_duplicate_rows() {
        let mut app = app();
        open(&mut app, sample());
        app.details.thread.order = Order::Liked;
        app.open_parent("40");
        assert_eq!(app.selected, Some(2));
        assert!(app.scroll_to && app.x.pane.is_none());
        open(&mut app, sample());
        assert_eq!(app.details.thread.order, Order::Liked);
        assert_eq!(ids(&app.details.thread.parents), ["10", "20"]);
        assert_eq!(ids(&app.posts), ["30", "40", "50", "60"]);
        app.back();
        assert_eq!(app.view, View::Timeline);
        assert!(app.details.thread.parents.is_empty());
    }
    fn frame(app: &mut App, width: f32, events: Vec<Event>) -> Vec<(String, Rect)> {
        let ctx = app.ctx.clone();
        let area = rect(0., 0., width, 650.);
        ctx.run(
            RawInput {
                screen_rect: Some(area),
                events,
                ..Default::default()
            },
            |ctx| {
                app.shortcuts(ctx);
                CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| app.center(ui, area, true));
            },
        )
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            Shape::Text(t) if s.clip_rect.intersects(t.visual_bounding_rect()) => {
                Some((t.galley.text().to_owned(), t.visual_bounding_rect()))
            }
            _ => None,
        })
        .collect()
    }

    fn click(app: &mut App, pos: Pos2) {
        frame(app, 570., vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                app,
                570.,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    }

    #[test]
    fn jumping_past_a_long_post_and_back_keeps_the_reply_order_and_never_navigates() {
        let mut app = app();
        let mut long = post("30", "", 2);
        long["text"] = json!("This is a post with a lot of context. ".repeat(75));
        let mut posts = vec![long];
        posts.extend((40..55).map(|n| post(&n.to_string(), "30", 1)));
        open(&mut app, snapshot("30", vec![], posts));
        app.details.thread.order = Order::Liked;
        let visible = |app: &mut App| {
            for _ in 0..3 {
                frame(app, 570., vec![]);
            }
            frame(app, 570., vec![])
        };
        let rows = visible(&mut app);
        assert!(!rows.iter().any(|(t, _)| t == "Body 40"));
        click(
            &mut app,
            rows.iter()
                .find(|(t, _)| t == "Replies")
                .unwrap()
                .1
                .center(),
        );
        let rows = visible(&mut app);
        assert!(rows.iter().any(|(t, _)| t == "Most liked"));
        assert!(rows.iter().any(|(t, _)| t == "Body 40"));
        click(
            &mut app,
            rows.iter().find(|(t, _)| t == "Post").unwrap().1.center(),
        );
        let rows = visible(&mut app);
        assert!(rows.iter().any(|(t, _)| t.starts_with("This is a post")));
        assert!(!rows.iter().any(|(t, _)| t == "Body 40"));
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        assert_eq!(app.details.thread.order, Order::Liked);
    }

    #[test]
    fn jump_to_pending_replies_reaches_the_footer_without_requesting_a_page() {
        let mut app = app();
        let mut long = post("30", "", 2);
        long["text"] = json!("This is a post with a lot of context. ".repeat(75));
        open(&mut app, snapshot("30", vec![], vec![long]));
        for _ in 0..3 {
            frame(&mut app, 570., vec![]);
        }
        let rows = frame(&mut app, 570., vec![]);
        let status = "Replies haven’t loaded yet";
        assert!(!rows.iter().any(|(t, _)| t == status));
        let jump = rows
            .iter()
            .find(|(t, _)| t == "Replies")
            .unwrap()
            .1
            .center();
        click(&mut app, jump);
        for _ in 0..3 {
            frame(&mut app, 570., vec![]);
        }
        assert!(
            frame(&mut app, 570., vec![])
                .iter()
                .any(|(t, _)| t == status)
        );
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn opening_a_long_reply_chain_keeps_the_focal_post_visible_at_compact_width() {
        for width in [360., 590.] {
            let mut app = app();
            let mut before = Vec::new();
            for n in 10..18 {
                let mut item = post(&n.to_string(), &(n - 1).to_string(), 1);
                item["text"] =
                    json!("An earlier message with more context and a lot to say. ".repeat(5));
                before.push(item);
            }
            open(
                &mut app,
                snapshot("20", before, vec![post("20", "17", 1), post("21", "20", 3)]),
            );
            assert_eq!(app.details.thread.parents.len(), 8);
            let mut rows = Vec::new();
            for _ in 0..25 {
                rows = frame(&mut app, width, vec![]);
            }
            let focal = rows
                .iter()
                .find(|(t, _)| t == "Body 20")
                .expect("focal post should be in view");
            assert!(focal.1.top() > 75. && focal.1.bottom() < 475., "{focal:?}");
            assert!(rows.iter().any(|(t, _)| t == "Most relevant"));
            assert!(app.x.pane.is_none());
        }
    }

    #[test]
    fn clicking_the_parent_label_jumps_in_place_while_clicking_a_reply_opens_the_selected_post() {
        let mut app = app();
        let mut one = post("40", "30", 3);
        one["text"] = json!("The first reply");
        open(
            &mut app,
            snapshot("30", vec![], vec![post("30", "", 2), one]),
        );
        let rows = frame(&mut app, 570., vec![]);
        let pos = |label: &str| {
            rows.iter()
                .find(|(t, _)| t == label)
                .unwrap_or_else(|| panic!("missing {label}"))
                .1
                .center()
        };
        click(&mut app, pos("Replying to @a30"));
        assert!(app.x.pane.is_none());
        assert_eq!(app.selected, Some(0));
        click(&mut app, pos("The first reply"));
        assert!(matches!(app.x.pane.as_ref(),Some(Pane::Thread{id,append:false}) if id=="40"));
        assert!(app.browser_requests.is_empty());
    }
    #[test]
    fn reply_without_a_parent_link_can_return_to_an_exact_cached_conversation() {
        let mut app = app();
        let focal = post("30", "", 2);
        let reply = post("40", "", 5);
        open(&mut app, snapshot("30", vec![], vec![focal, reply.clone()]));
        app.details.thread.order = Order::Recent;
        open(&mut app, snapshot("40", vec![], vec![reply]));
        let target = &app.posts[0];
        assert_eq!(app.details.origin(target, "").unwrap().id, "30");
        assert!(app.details.origin(target, "@a30").is_none());
        let mut unrelated = target.clone();
        unrelated.author.handle = "other".into();
        assert!(app.details.origin(&unrelated, "").is_none());
        unrelated = target.clone();
        unrelated.id = "50".into();
        assert!(app.details.origin(&unrelated, "").is_none());
        assert!(target.reply_to.is_none() && app.details.thread.parents.is_empty());
        let rows = frame(&mut app, 570., vec![]);
        assert!(
            rows.iter()
                .any(|(s, _)| s == "Earlier in this conversation")
        );
        assert!(rows.iter().all(|(s, _)| !s.starts_with("Replying to")));
        click(
            &mut app,
            rows.iter()
                .find(|(s, _)| s == "Body 30")
                .unwrap()
                .1
                .center(),
        );
        assert_eq!(app.posts[0].id, "30");
        assert_eq!(app.details.thread.order, Order::Recent);
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }
}
