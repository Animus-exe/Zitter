//! Native Home suggestions share the current account's Home snapshot.
//! Only a deliberate selection can open a profile or a discovery page.
use super::*;
use zitter_api::home_sidebar::{Sidebar, Trend};
use zitter_api::{discover::Page as Destination, links::Target};

pub(super) struct Recommendations {
    owner: Id,
    data: Sidebar,
}

#[derive(Debug, PartialEq)]
enum Choice {
    Topic(String),
    Profile(String),
    Trending,
    People,
}

impl App {
    #[cfg(target_os = "macos")]
    pub(super) fn report_home_avatars(&self) {
        let report = |kind: &str, images: &mut dyn Iterator<Item = Option<&str>>| {
            let (mut rows, mut supplied, mut decoded) = (0, 0, 0);
            for image in images {
                rows += 1;
                if let Some(url) = image {
                    supplied += 1;
                    decoded += usize::from(self.media.decoded_avatar(url));
                }
            }
            eprintln!(
                "Zitter check | {kind} avatars: {rows} rows, {supplied} supplied, {decoded} decoded"
            );
        };
        report(
            "Home",
            &mut self.posts.iter().map(|post| post.author.avatar.as_deref()),
        );
        report(
            "Quote",
            &mut self
                .posts
                .iter()
                .filter_map(|p| p.quote.as_ref())
                .map(|q| q.author.avatar.as_deref()),
        );
        report(
            "Sidebar",
            &mut std::iter::once(self.account.avatar.as_deref()).chain(
                self.x
                    .recommendations
                    .iter()
                    .flat_map(|r| &r.data.suggestions)
                    .map(|s| s.avatar.as_deref()),
            ),
        );
    }

    fn rail_identity(&self) -> Id {
        Id::new((
            &self.account.handle,
            &self.account.id,
            &self.x.profile,
            &self.x.home_tab,
        ))
    }

    pub(super) fn receive_recommendations(&mut self, data: Sidebar, replace: bool) {
        let owner = self.rail_identity();
        if replace
            || self
                .x
                .recommendations
                .as_ref()
                .is_none_or(|old| old.owner != owner)
        {
            self.x.recommendations = Some(Recommendations {
                owner,
                data: Sidebar::default(),
            });
        }
        let Some(known) = &mut self.x.recommendations else {
            return;
        };
        let topics = !data.trends.is_empty() && data.trends != known.data.trends;
        let profiles = !data.suggestions.is_empty() && data.suggestions != known.data.suggestions;
        if topics {
            known.data.trends = data.trends;
        }
        if profiles {
            known.data.suggestions = data.suggestions;
        }
        if topics {
            self.checkpoint("Native Home received trending topics");
        }
        if profiles {
            self.checkpoint("Native Home received suggested profiles");
        }
    }

    pub(super) fn missing_recommendations(&self) -> bool {
        self.x
            .recommendations
            .as_ref()
            .is_none_or(|r| r.data.trends.is_empty() || r.data.suggestions.is_empty())
    }

    pub(super) fn remove_suggestion(&mut self, handle: &str) {
        if let Some(known) = &mut self.x.recommendations {
            known
                .data
                .suggestions
                .retain(|s| !s.handle.eq_ignore_ascii_case(handle));
        }
    }

    fn open_rail_choice(&mut self, choice: Choice) {
        if !self.thread_session()
            || self.x.pane.is_some()
            || self.desk != Desk::Feed
            || self.dialog != Dialog::None
            || self.heart_in_flight()
            || self.sharing_in_flight()
        {
            return;
        }
        match choice {
            Choice::Profile(handle) => self.open_inline_target(Target::Profile(handle)),
            Choice::Topic(query) => self.search_from_post(&query),
            Choice::Trending => self.discover_from_feed(Destination::Trending),
            Choice::People => self.discover_from_feed(Destination::People),
        }
    }

    pub(super) fn lists_sidebar(&mut self, ui: &mut Ui, area: Rect) {
        if !self.discovery_available() || self.x.pane.is_some() || !self.thread_session() {
            return;
        }
        let panel = Rect::from_min_max(area.min + vec2(22., 36.), area.max - vec2(22., 0.));
        let mut child = ui.new_child(UiBuilder::new().max_rect(panel).id_salt("list-sidebar"));
        child.set_clip_rect(ui.clip_rect().intersect(panel));
        let words = model::keywords(&self.store.data.filters.muted);
        let authors = self.discover.list_authors(&words);
        let owner = self.rail_identity();
        let trends: Vec<_> = self
            .x
            .recommendations
            .as_ref()
            .filter(|r| r.owner == owner)
            .into_iter()
            .flat_map(|r| &r.data.trends)
            .filter(|t| {
                t.title == t.query
                    && !words.iter().any(|s| {
                        t.title.to_lowercase().contains(s)
                            || t.category
                                .as_deref()
                                .is_some_and(|c| c.to_lowercase().contains(s))
                    })
            })
            .take(4)
            .collect();
        let action = ScrollArea::vertical()
            .show(&mut child, |ui| {
                let width = panel.width();
                if !authors.is_empty()
                    && let Some(choice) = people_card(ui, width, &mut self.media, &authors, true)
                {
                    return Some(choice);
                }
                if !trends.is_empty() {
                    return topics_card(ui, width, &trends, true);
                }
                None
            })
            .inner;
        if self.dialog != Dialog::None {
            return;
        }
        match action {
            Some(Choice::Topic(topic)) => {
                self.show_discovery(Destination::Search(topic, actions::SearchTab::Lists))
            }
            Some(Choice::Profile(handle)) => self.discover_target(&format!("/{handle}")),
            _ => (),
        }
    }

    pub(super) fn home_rail(&mut self, ui: &mut Ui, width: f32) {
        if self.desk != Desk::Feed
            || !self.thread_session()
            || self.x.pane.is_some()
            || !matches!(
                self.view,
                View::Timeline | View::Thread | View::Profile | View::Results
            )
        {
            return;
        }
        let owner = self.rail_identity();
        let Some(known) = self.x.recommendations.as_ref().filter(|r| r.owner == owner) else {
            return;
        };
        let words = model::keywords(&self.store.data.filters.muted);
        let muted = |s: &str| {
            !words.is_empty() && {
                let value = s.to_lowercase();
                words.iter().any(|term| value.contains(term))
            }
        };
        let trends: Vec<_> = known
            .data
            .trends
            .iter()
            .filter(|t| {
                t.title == t.query && !muted(&t.title) && !t.category.as_deref().is_some_and(muted)
            })
            .take(4)
            .collect();
        let mut people = Vec::with_capacity(3);
        let relevant = self.view == View::Thread;
        if relevant {
            if let Some(first) = self.posts.first()
                && reader::id_from_link(&self.lookup).as_deref() == Some(&first.id)
                && !muted(&first.text)
            {
                let parents = self
                    .details
                    .thread
                    .visible_parents(&self.store.data.filters.muted);
                let quote = first
                    .quote
                    .as_deref()
                    .filter(|q| !muted(&q.text))
                    .map(|q| &q.author);
                for person in std::iter::once(&first.author)
                    .chain(quote)
                    .chain(parents.iter().rev().map(|p| &p.author))
                {
                    if !muted_person(person, &muted)
                        && !people
                            .iter()
                            .any(|p: &Author| p.handle.eq_ignore_ascii_case(&person.handle))
                    {
                        people.push(person.clone());
                    }
                    if people.len() == 3 {
                        break;
                    }
                }
            }
        } else {
            for suggestion in &known.data.suggestions {
                if suggestion.handle.eq_ignore_ascii_case(&self.account.handle)
                    || self
                        .profile_handle()
                        .is_some_and(|who| who.eq_ignore_ascii_case(&suggestion.handle))
                {
                    continue;
                }
                let author = Author {
                    handle: suggestion.handle.clone(),
                    name: suggestion.name.clone(),
                    avatar: suggestion.avatar.clone(),
                    verified: suggestion.verified,
                    id: String::new(),
                };
                if !muted_person(&author, &muted) {
                    people.push(author);
                }
            }
        }
        let mut action = None;
        if relevant && !people.is_empty() {
            action = people_card(ui, width, &mut self.media, &people, true);
        }
        if !trends.is_empty() {
            action = topics_card(ui, width, &trends, false).or(action);
        }
        if !relevant && !people.is_empty() {
            action = people_card(ui, width, &mut self.media, &people, false).or(action);
        }
        if trends.is_empty() || !relevant && people.is_empty() {
            action =
                shortcuts(ui, width, trends.is_empty(), !relevant && people.is_empty()).or(action);
        }
        if let Some(choice) = action {
            self.open_rail_choice(choice);
        }
    }
}

fn muted_person(author: &Author, muted: &impl Fn(&str) -> bool) -> bool {
    muted(&author.name) || muted(&format!("@{}", author.handle))
}

fn card(ui: &mut Ui, width: f32, height: f32, title: &str) -> Rect {
    let (r, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if ui.is_rect_visible(r) {
        border(ui, r, 17, LINE);
        text(ui, r.left() + 17., r.top() + 25., title, 19., true, INK);
    }
    ui.add_space(12.);
    r
}

// A row can be replaced between pointer-down and pointer-up. Its identity
// follows the visible destination, never the index of a recycled slot.
fn row(ui: &mut Ui, area: Rect, key: impl std::hash::Hash, label: &str) -> Response {
    let response = ui
        .interact(
            area,
            ui.make_persistent_id(("rail-entry", key)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    if response.hovered() || response.has_focus() {
        box_fill(ui, area, 9, SIDE);
    }
    response
}

fn more(ui: &mut Ui, area: Rect, label: &str) -> bool {
    let r = rect(
        area.left() + 5.,
        area.bottom() - 47.,
        area.width() - 10.,
        42.,
    );
    let response = row(ui, r, label, label);
    text(
        ui,
        r.left() + 12.,
        r.center().y,
        "Show more",
        14.5,
        false,
        BODY,
    );
    glyph(
        ui,
        pos2(r.right() - 20., r.center().y),
        I::ArrowRight,
        16.,
        GREY,
    );
    response.on_hover_text(label).clicked()
}

fn topic_height(t: &Trend) -> f32 {
    38. + if t.category.is_some() { 18. } else { 0. } + if t.posts.is_some() { 18. } else { 0. }
}

fn topics_card(ui: &mut Ui, width: f32, trends: &[&Trend], lists: bool) -> Option<Choice> {
    let height =
        if lists { 60. } else { 96. } + trends.iter().map(|t| topic_height(t)).sum::<f32>();
    let bounds = card(
        ui,
        width,
        height,
        if lists {
            "Find lists about"
        } else {
            "What’s happening"
        },
    );
    if !ui.is_rect_visible(bounds) {
        return None;
    }
    let mut top = bounds.top() + 48.;
    let x = bounds.left() + 17.;
    let w = width - 34.;
    for trend in trends {
        let h = topic_height(trend);
        let r = rect(bounds.left() + 5., top, width - 10., h);
        top += h;
        if !ui.is_rect_visible(r) {
            continue;
        }
        let response = row(ui, r, ("trend", lists, &trend.query), &trend.title);
        let mut cy = r.top() + 18.;
        if let Some(category) = &trend.category {
            text(
                ui,
                x,
                cy,
                elide(ui, category, 13., false, w),
                13.,
                false,
                GREY,
            );
            cy += 18.;
        }
        text(
            ui,
            x,
            cy,
            elide(ui, &trend.title, 15.5, true, w),
            15.5,
            true,
            INK,
        );
        if let Some(posts) = &trend.posts {
            text(
                ui,
                x,
                cy + 19.,
                elide(ui, posts, 13., false, w),
                13.,
                false,
                GREY,
            );
        }
        if response
            .on_hover_text(if lists {
                format!("Search Lists for {}", trend.title)
            } else {
                trend.title.clone()
            })
            .clicked()
        {
            return Some(Choice::Topic(trend.query.clone()));
        }
    }
    (!lists && more(ui, bounds, "Explore trending topics")).then_some(Choice::Trending)
}

fn people_card(
    ui: &mut Ui,
    width: f32,
    media: &mut Media,
    people: &[Author],
    relevant: bool,
) -> Option<Choice> {
    let height = if relevant { 60. } else { 96. } + 63. * people.len() as f32;
    let bounds = card(
        ui,
        width,
        height,
        if relevant {
            "Relevant people"
        } else {
            "Who to follow"
        },
    );
    if !ui.is_rect_visible(bounds) {
        return None;
    }
    for (i, person) in people.iter().enumerate() {
        let r = rect(
            bounds.left() + 5.,
            bounds.top() + 48. + 63. * i as f32,
            width - 10.,
            63.,
        );
        if !ui.is_rect_visible(r) {
            continue;
        }
        let cy = r.center().y;
        let handle = format!("@{}", person.handle);
        let response = row(ui, r, ("person", &person.handle), &format!("View {handle}"));
        avatar(ui, media, person, pos2(r.left() + 32., cy), 40.);
        let x = r.left() + 62.;
        let available = r.right() - x - 34.;
        let name = if supports_name(ui, &person.name) {
            &person.name
        } else {
            &person.handle
        };
        let room = if person.verified {
            available - 21.
        } else {
            available
        };
        let title = text(
            ui,
            x,
            cy - 10.,
            elide(ui, name, 15., true, room),
            15.,
            true,
            INK,
        );
        if person.verified {
            verify(ui, pos2(title.right() + 11., cy - 10.));
        }
        text(
            ui,
            x,
            cy + 10.,
            elide(ui, &handle, 14., false, available),
            14.,
            false,
            GREY,
        );
        glyph(ui, pos2(r.right() - 20., cy), I::ChevronRight, 16., GREY);
        if response.on_hover_text(format!("View {handle}")).clicked() {
            return Some(Choice::Profile(person.handle.clone()));
        }
    }
    (!relevant && more(ui, bounds, "Find people to follow")).then_some(Choice::People)
}

fn shortcuts(ui: &mut Ui, width: f32, topics: bool, profiles: bool) -> Option<Choice> {
    let bounds = card(
        ui,
        width,
        if topics && profiles { 151. } else { 105. },
        "Explore",
    );
    if !ui.is_rect_visible(bounds) {
        return None;
    }
    for (i, (_, label, icon, choice)) in [
        (topics, "Trending", I::TrendingUp, Choice::Trending),
        (profiles, "Who to follow", I::UserRoundPlus, Choice::People),
    ]
    .into_iter()
    .filter(|(show, ..)| *show)
    .enumerate()
    {
        let r = rect(
            bounds.left() + 5.,
            bounds.top() + 47. + 46. * i as f32,
            width - 10.,
            46.,
        );
        let response = row(ui, r, label, label);
        glyph(ui, pos2(r.left() + 22., r.center().y), icon, 18., BODY);
        text(ui, r.left() + 43., r.center().y, label, 15., false, INK);
        glyph(
            ui,
            pos2(r.right() - 20., r.center().y),
            I::ChevronRight,
            16.,
            GREY,
        );
        if response.clicked() {
            return Some(choice);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use zitter_api::account::{Snapshot as PageSnapshot, parse_snapshot};

    fn page(handle: &str) -> PageSnapshot {
        parse_snapshot(&json!({
            "path":"/home","account":{"id":"71","handle":handle},"home_tab":"Following",
            "posts":[{"id":"42","author":{"handle":"artist","name":"Art Dept"},"text":"In the timeline",
                  "created_at":"2026-03-02T12:00:00Z","likes":12,"liked":true}],
            "sidebar":{"trends":[{"title":"The finals","category":"Sports · Trending","posts":"1,145 posts"}],
                        "suggestions":[{"handle":"Maya","name":"Maya Rivera","verified":true}]}
        }).to_string()).unwrap()
    }

    fn home() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account = page("reader").account;
        app.x.home_tab = Some("Following".into());
        app.posts.clear();
        app.prepend_home(page("reader")).unwrap();
        app.store.data.quick = "private draft".into();
        app
    }

    fn draw(app: &mut App, events: Vec<Event>) -> Vec<(String, Rect)> {
        let screen = rect(0., 0., 254., 750.);
        app.ctx
            .clone()
            .run(
                RawInput {
                    screen_rect: Some(screen),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |ui| app.home_rail(ui, 254.));
                },
            )
            .shapes
            .into_iter()
            .filter_map(|s| {
                if let Shape::Text(t) = s.shape {
                    return Some((t.galley.text().to_owned(), t.visual_bounding_rect()));
                }
                None
            })
            .collect()
    }

    fn locate(app: &mut App, label: &str) -> Pos2 {
        draw(app, vec![]);
        let rows = draw(app, vec![]);
        rows.iter()
            .find(|(value, _)| value == label)
            .unwrap_or_else(|| panic!("Missing {label} in {rows:?}"))
            .1
            .center()
    }

    fn pointer(app: &mut App, pos: Pos2, pressed: bool) {
        draw(
            app,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }

    fn click(app: &mut App, label: &str) {
        let pos = locate(app, label);
        pointer(app, pos, true);
        pointer(app, pos, false);
    }

    #[test]
    fn topics_open_native_search_and_back_restores_home() {
        let mut app = home();
        app.query = "current filter".into();
        app.sort = Sort::Popular;
        app.selected = Some(0);
        click(&mut app, "The finals");
        assert_eq!(app.desk, Desk::Discover);
        assert!(app.discover.is_from_post());
        app.leave_workspace();
        assert_eq!(app.desk, Desk::Feed);
        assert_eq!(app.query, "current filter");
        assert_eq!(app.sort, Sort::Popular);
        assert_eq!(app.selected, Some(0));
        assert_eq!(app.store.data.quick, "private draft");
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        assert!(app.x.surface.is_none());
    }

    #[test]
    fn selecting_a_suggestion_only_requests_the_profile() {
        let mut app = home();
        click(&mut app, "@Maya");
        assert_eq!(
            app.x.pane,
            Some(Pane::Author {
                handle: "Maya".into(),
                append: false
            })
        );
        assert!(app.browser_requests.is_empty() && app.follow_action.is_none());
        app.end_pane();
        app.remove_suggestion("MAYA");
        assert!(!draw(&mut app, vec![]).iter().any(|(s, _)| s == "@Maya"));
    }

    #[test]
    fn suppress_muted_content_and_stale_account_or_tab() {
        let mut app = home();
        app.store.data.filters.muted = "SPORTS, @maya".into();
        let rows = draw(&mut app, vec![]);
        assert!(!rows.iter().any(|(s, _)| s == "@Maya" || s == "The finals"));
        assert!(rows.iter().any(|(s, _)| s == "Trending"));
        app.store.data.filters.muted.clear();
        assert!(
            draw(&mut app, vec![])
                .iter()
                .any(|(s, _)| s == "The finals")
        );
        app.x.home_tab = Some("For you".into());
        assert!(draw(&mut app, vec![]).is_empty());
        app.x.home_tab = Some("Following".into());
        app.account.id = "78".into();
        assert!(draw(&mut app, vec![]).is_empty());
        app.account.id = "71".into();
        assert!(app.prepend_home(page("other")).is_err());
        assert!(app.alerts.suspended());
        assert!(draw(&mut app, vec![]).is_empty());
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn late_paint_can_complete_a_section_without_replacing_the_other_one() {
        let mut app = home();
        let mut late = Sidebar::default();
        late.trends.push(Trend {
            title: "New topic".into(),
            query: "New topic".into(),
            category: None,
            posts: None,
        });
        let held = locate(&mut app, "The finals");
        pointer(&mut app, held, true);
        app.receive_recommendations(late, false);
        pointer(&mut app, held, false);
        let rows = draw(&mut app, vec![]);
        assert!(rows.iter().any(|(s, _)| s == "New topic"));
        assert!(rows.iter().any(|(s, _)| s == "@Maya"));
        assert_eq!(app.desk, Desk::Feed);
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        app.receive_recommendations(Sidebar::default(), true);
        assert!(!draw(&mut app, vec![]).iter().any(|(s, _)| s == "@Maya"));
    }

    #[test]
    fn a_thread_uses_its_author_instead_of_suggested_people() {
        let mut app = home();
        app.view = View::Thread;
        app.lookup = "https://x.com/artist/status/42".into();
        let rows = draw(&mut app, vec![]);
        assert!(rows.iter().any(|(s, _)| s == "Relevant people"));
        assert!(!rows.iter().any(|(s, _)| s == "@Maya"));
        click(&mut app, "@artist");
        assert_eq!(
            app.x.pane,
            Some(Pane::Author {
                handle: "artist".into(),
                append: false
            })
        );
        assert!(app.browser_requests.is_empty() && app.follow_action.is_none());
    }

    #[test]
    fn no_rows_means_two_manual_shortcuts_and_no_request_on_render() {
        let mut app = home();
        app.receive_recommendations(Sidebar::default(), true);
        for label in ["Trending", "Who to follow"] {
            let _ = locate(&mut app, label);
            assert_eq!(app.desk, Desk::Feed);
            assert!(app.x.pane.is_none() && app.x.surface.is_none());
            click(&mut app, label);
            assert_eq!(app.desk, Desk::Discover);
            assert!(app.return_to_post());
        }
        assert!(app.browser_requests.is_empty());
    }
}
