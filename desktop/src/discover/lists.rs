//! Lists reuse the foreground Explore column. Directory names, filters and
//! selection are local to its account-bound, in-memory navigation history.
use super::*;

#[derive(Default)]
pub(super) struct ListView {
    pub(super) suggestions: Vec<Card>,
    name: Option<String>,
    cover: Option<String>,
    detail: String,
    filter: String,
    pub(super) selection: Option<Target>,
}

impl Drop for ListView {
    fn drop(&mut self) {
        self.filter.zeroize();
        self.detail.zeroize();
        self.name.zeroize();
    }
}

impl Discover {
    pub(crate) fn list_authors(&self, muted: &[String]) -> Vec<Author> {
        let mut authors = Vec::with_capacity(4);
        if let Some(Ok(cards)) = &self.result {
            let filter = self.list.filter.trim().to_lowercase();
            for card in cards {
                if let Some(author) = &card.author
                    && visible(card, &filter, muted)
                    && !authors
                        .iter()
                        .any(|known: &Author| known.handle.eq_ignore_ascii_case(&author.handle))
                {
                    authors.push(author.clone());
                    if authors.len() == 4 {
                        break;
                    }
                }
            }
        }
        authors
    }

    pub(crate) fn is_list(&self) -> bool {
        matches!(self.page, Destination::Lists | Destination::List(_))
    }

    pub(super) fn list_destination(&self, dest: &Destination) -> ListView {
        let mut view = ListView::default();
        if let Destination::List(id) = dest
            && let Some(Ok(cards)) = &self.result
            && let Some(card) = cards
                .iter()
                .chain(&self.list.suggestions)
                .find(|c| c.kind == Kind::List && matches!(&c.target, Target::List(i) if i == id))
        {
            view.name = Some(card.title.clone());
            view.detail.clone_from(&card.body);
            view.cover.clone_from(&card.preview);
        }
        view
    }

    fn filter_id(&self) -> Id {
        Id::new(("list-filter", self.owner, self.revision))
    }

    pub(super) fn dismiss_list_filter(&mut self, ctx: &Context) -> bool {
        if !self.is_list() {
            return false;
        }
        let id = self.filter_id();
        if self.list.filter.is_empty() && !ctx.memory(|m| m.has_focus(id)) {
            return false;
        }
        self.list.filter.zeroize();
        self.list.selection = None;
        self.scroll = 0.;
        self.focus = false;
        self.editor = None;
        ctx.request_repaint();
        true
    }

    fn list_heading(&mut self, ui: &mut Ui, area: Rect) -> Option<Action> {
        let cy = area.top() + 56.;
        let left = area.left();
        let right = area.right();
        if icon_button(ui, pos2(left + 29., cy), I::ArrowLeft, "Back") {
            return Some(Action::Back);
        }
        let directory = self.page == Destination::Lists;
        let title = if directory {
            "Your Lists"
        } else {
            self.list.name.as_deref().unwrap_or("List")
        };
        let label = elide(ui, title, 20., true, area.width() - 174.);
        text(ui, left + 60., cy, label, 20., true, INK);
        if !directory
            && icon_button(ui, pos2(right - 72., cy), I::Link, "Copy list link")
            && let Ok(url) = self.page.url()
        {
            ui.ctx().copy_text(url);
        }
        let refresh = pos2(right - 30., cy);
        if self.result.is_none() {
            Spinner::new().paint_at(ui, Rect::from_center_size(refresh, Vec2::splat(19.)));
        } else if icon_button(
            ui,
            refresh,
            I::RefreshCw,
            if directory {
                "Refresh lists"
            } else {
                "Refresh list"
            },
        ) {
            return Some(Action::Load(self.page.clone()));
        }
        let id = self.filter_id();
        let bar = rect(
            left + 17.,
            cy + 31.,
            area.width() - 34. - if directory { 120. } else { 0. },
            41.,
        );
        let focused = ui.memory(|m| m.has_focus(id));
        box_fill(ui, bar, 21, if focused { WHITE } else { SIDE });
        border(ui, bar, 21, if focused { INK } else { LINE });
        glyph(
            ui,
            pos2(bar.left() + 21., bar.center().y),
            I::Search,
            17.,
            GREY,
        );
        let mut input = ui.new_child(UiBuilder::new().max_rect(bar.shrink2(vec2(40., 10.))));
        self.editor
            .get_or_insert_with(|| Editor(ui.ctx().clone(), id));
        let response = input.add(
            TextEdit::singleline(&mut self.list.filter)
                .id(id)
                .font(font(15.5, false))
                .char_limit(160)
                .frame(false)
                .desired_width(f32::INFINITY)
                .margin(0)
                .hint_text(
                    RichText::new(if directory {
                        "Find a list or paste a list link"
                    } else {
                        "Filter loaded posts"
                    })
                    .color(tone(ui, GREY)),
                ),
        );
        if std::mem::take(&mut self.focus) {
            response.request_focus();
        }
        if response.changed() {
            self.list.selection = None;
            self.scroll = 0.;
        }
        if !self.list.filter.is_empty()
            && icon_button(
                ui,
                pos2(bar.right() - 21., bar.center().y),
                I::X,
                "Clear filter",
            )
        {
            self.list.filter.zeroize();
            self.list.selection = None;
            self.scroll = 0.;
            response.request_focus();
        }
        if directory {
            let query = self.list.filter.trim();
            let link = zitter_api::links::list_id(query);
            let label = if link.is_some() {
                "Open list"
            } else {
                "Search X"
            };
            let button = rect(right - 125., bar.top(), 108., 41.);
            if query.is_empty() {
                border(ui, button, 21, LINE);
                centered(ui, button.center(), label, 14.5, true, DIM);
            } else if pill(ui, button, label, true)
                || link.is_some()
                    && response.lost_focus()
                    && ui.input(|i| i.key_pressed(Key::Enter))
            {
                return Some(Action::Load(if let Some(id) = link {
                    Destination::List(id)
                } else {
                    Destination::Search(query.to_owned(), SearchTab::Lists)
                }));
            }
        }
        None
    }

    pub(super) fn show_lists(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        media: &mut Media,
        muted: &str,
    ) -> Option<Action> {
        if let Some(action) = self.list_heading(ui, area) {
            return Some(action);
        }
        let top = area.top() + 143.;
        let panel = Rect::from_min_max(pos2(area.left() + 1., top + 1.), area.max - vec2(1., 0.));
        line(ui, panel.left(), top, panel.width());
        let directory = self.page == Destination::Lists;
        let mut body = ui.new_child(
            UiBuilder::new()
                .id_salt(("lists", self.owner, self.revision))
                .max_rect(panel)
                .layout(Layout::top_down(Align::Min)),
        );
        body.set_clip_rect(panel.intersect(ui.clip_rect()));
        body.spacing_mut().item_spacing.y = 0.;
        let cards = match &self.result {
            Some(Ok(rows)) => rows,
            Some(Err(error)) => {
                notice(
                    &mut body,
                    if directory {
                        "Lists unavailable"
                    } else {
                        "List unavailable"
                    },
                    error,
                );
                let retry = rect(panel.center().x - 65., top + 196., 130., 38.);
                return pill(&mut body, retry, "Try again", false)
                    .then(|| Action::Load(self.page.clone()));
            }
            None if self.visit.as_ref().is_some_and(Visit::paused) => {
                notice(
                    &mut body,
                    "Loading paused",
                    if directory {
                        "Bring Zitter to the front to continue. You can still search or open a list link."
                    } else {
                        "Bring Zitter to the front to continue loading this list."
                    },
                );
                return None;
            }
            None => {
                for i in 0..5 {
                    let y = top + 88. * i as f32;
                    box_fill(
                        &body,
                        rect(panel.left() + 18., y + 18., 50., 50.),
                        if directory { 12 } else { 25 },
                        LIGHT,
                    );
                    box_fill(
                        &body,
                        rect(panel.left() + 83., y + 25., panel.width() * 0.32, 12.),
                        6,
                        LIGHT,
                    );
                    box_fill(
                        &body,
                        rect(panel.left() + 83., y + 50., panel.width() * 0.58, 10.),
                        5,
                        LIGHT,
                    );
                    line(&body, panel.left(), y + 88., panel.width());
                }
                return None;
            }
        };
        let suggestions = directory && cards.is_empty() && !self.list.suggestions.is_empty();
        if cards.is_empty() && !suggestions {
            let (title, detail) = if directory {
                (
                    "No lists yet",
                    "Find a public list by typing a topic above and choosing Search X.",
                )
            } else {
                (
                    "No posts yet",
                    "Posts from accounts on this list will appear here when available.",
                )
            };
            glyph(&body, pos2(panel.center().x, top + 48.), I::List, 30., GREY);
            notice(&mut body, title, detail);
            return None;
        }
        let terms = model::keywords(muted);
        let query = self.list.filter.trim().to_lowercase();
        let source = if suggestions {
            &self.list.suggestions
        } else {
            cards
        };
        let rows: Vec<_> = source
            .iter()
            .filter(|row| visible(row, &query, &terms))
            .collect();
        let mut jump = false;
        if !ui.ctx().wants_keyboard_input() && !rows.is_empty() && body.is_enabled() {
            let current = rows
                .iter()
                .position(|r| Some(&r.target) == self.list.selection.as_ref());
            let key = |key| ui.ctx().input_mut(|i| i.consume_key(Modifiers::NONE, key));
            if key(Key::J) || key(Key::ArrowDown) {
                let index = current.map_or(0, |i| (i + 1).min(rows.len() - 1));
                self.list.selection = Some(rows[index].target.clone());
                jump = true;
            } else if key(Key::K) || key(Key::ArrowUp) {
                let index = current.map_or(0, |i| i.saturating_sub(1));
                self.list.selection = Some(rows[index].target.clone());
                jump = true;
            } else if let Some(i) = current
                && key(Key::Enter)
            {
                return Some(Action::from_target(&rows[i].target));
            }
        }
        let response = ScrollArea::vertical()
            .id_salt("list-rows")
            .vertical_scroll_offset(self.scroll)
            .auto_shrink([false, false])
            .show(&mut body, |ui| {
                if suggestions {
                    let width = ui.available_width();
                    let (r, _) = ui.allocate_exact_size(vec2(width, 112.), Sense::hover());
                    text(
                        ui,
                        r.left() + 19.,
                        r.top() + 28.,
                        "No lists yet",
                        20.,
                        true,
                        INK,
                    );
                    text(
                        ui,
                        r.left() + 19.,
                        r.top() + 54.,
                        "Lists you create or follow will appear here.",
                        15.,
                        false,
                        GREY,
                    );
                    line(ui, r.left(), r.top() + 78., width);
                    text(
                        ui,
                        r.left() + 19.,
                        r.top() + 100.,
                        "Discover new Lists",
                        18.,
                        true,
                        INK,
                    );
                }
                if !directory && query.is_empty() && self.list.name.is_some() {
                    self.list.summary(ui, media);
                }
                let mut action = None;
                if rows.is_empty() {
                    let (heading, help) = if query.is_empty() {
                        ("Nothing to show", "Your muted terms hide the loaded rows.")
                    } else if directory {
                        (
                            "No matching lists",
                            "Try another name or choose Search X to find public lists.",
                        )
                    } else {
                        ("No matching posts", "Try another word or an account name.")
                    };
                    notice(ui, heading, help);
                }
                for row in rows {
                    let selected = self.list.selection.as_ref() == Some(&row.target);
                    let picked = if directory {
                        list_card(ui, media, row, selected, jump)
                    } else {
                        post_row(ui, media, row, selected, jump)
                    };
                    action = action.or(picked);
                }
                if suggestions {
                    action
                } else {
                    action.or_else(|| results::footer(ui, self.more, &self.page))
                }
            });
        self.scroll = response.state.offset.y;
        response.inner
    }
}

fn visible(card: &Card, query: &str, terms: &[String]) -> bool {
    if query.is_empty() && terms.is_empty() {
        return true;
    }
    let handle = card.author.as_ref().map_or("", |a| a.handle.as_str());
    let haystack = format!("{} @{} {}", card.title, handle, card.body).to_lowercase();
    haystack.contains(query) && !terms.iter().any(|t| haystack.contains(t))
}

impl ListView {
    fn summary(&self, ui: &mut Ui, media: &mut Media) {
        let width = ui.available_width();
        if let Some(url) = &self.cover {
            let (r, _) = ui.allocate_exact_size(vec2(width, width / 3.), Sense::hover());
            if ui.is_rect_visible(r) {
                box_fill(ui, r, 0, LIGHT);
                if let Some(t) = media.get(ui.ctx(), url) {
                    image_at(ui, &t, r, 0, true);
                }
            }
        }
        if !self.detail.is_empty() {
            let line_text = timeline::wrapped(ui, &self.detail, 15., 21., width - 40., 4, GREY);
            let (r, _) =
                ui.allocate_exact_size(vec2(width, line_text.size().y + 30.), Sense::hover());
            ui.painter()
                .galley(r.min + vec2(20., 15.), line_text, tone(ui, GREY));
            line(ui, r.left(), r.bottom(), width);
        }
    }
}

fn entry(ui: &mut Ui, card: &Card, h: f32, selected: bool, jump: bool) -> Option<(Rect, Response)> {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    if selected && jump {
        ui.scroll_to_rect(r, None);
    }
    if !ui.is_rect_visible(r) {
        return None;
    }
    let response = ui
        .interact(
            r,
            ui.make_persistent_id(("list-entry", &card.target)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &card.title));
    if response.hovered() || selected || response.has_focus() {
        box_fill(ui, r, 0, SIDE);
    }
    if selected {
        box_fill(ui, rect(r.left(), r.top(), 3., r.height()), 1, INK);
    }
    line(ui, r.left(), r.bottom(), r.width());
    Some((r, response))
}

pub(super) fn directory_row(ui: &mut Ui, media: &mut Media, row: &Card) -> Option<Action> {
    list_card(ui, media, row, false, false)
}

fn list_card(
    ui: &mut Ui,
    media: &mut Media,
    row: &Card,
    selected: bool,
    jump: bool,
) -> Option<Action> {
    let (r, response) = entry(ui, row, 88., selected, jump)?;
    let thumb = rect(r.left() + 18., r.top() + 18., 52., 52.);
    box_fill(ui, thumb, 12, LIGHT);
    if let Some(t) = row
        .preview
        .as_ref()
        .and_then(|url| media.get(ui.ctx(), url))
    {
        image_at(ui, &t, thumb, 12, true);
    } else {
        glyph(ui, thumb.center(), I::List, 24., INK);
    }
    let x = thumb.right() + 14.;
    let width = r.right() - x - 46.;
    let y = r.center().y;
    let title = elide(ui, &row.title, 16.5, true, width);
    text(
        ui,
        x,
        y - if row.body.is_empty() { 0. } else { 11. },
        title,
        16.5,
        true,
        INK,
    );
    if !row.body.is_empty() {
        text(
            ui,
            x,
            y + 12.,
            elide(ui, &row.body, 14., false, width),
            14.,
            false,
            GREY,
        );
    }
    glyph(ui, pos2(r.right() - 24., y), I::ChevronRight, 17., DIM);
    response
        .on_hover_text(&row.title)
        .clicked()
        .then(|| Action::from_target(&row.target))
}

fn post_row(
    ui: &mut Ui,
    media: &mut Media,
    row: &Card,
    selected: bool,
    jump: bool,
) -> Option<Action> {
    let author = row.author.as_ref()?;
    let width = ui.available_width() - 88.;
    let body =
        (!row.body.is_empty()).then(|| timeline::wrapped(ui, &row.body, 16., 22., width, 10, BODY));
    let h = body.as_ref().map_or(0., |b| b.size().y);
    let photo = if row.preview.is_some() {
        width * 0.56 + 12.
    } else {
        0.
    };
    let (r, response) = entry(ui, row, (h + photo + 60.).max(80.), selected, jump)?;
    let icon = pos2(r.left() + 37., r.top() + 35.);
    avatar(ui, media, author, icon, 42.);
    let left = r.left() + 69.;
    let y = r.top() + 23.;
    let name = text(
        ui,
        left,
        y,
        elide(ui, &row.title, 16., true, width * 0.55),
        16.,
        true,
        INK,
    );
    let mut meta = format!("@{}", author.handle);
    if let Some(time) = row.time {
        meta.push_str(&time.format(" · %b %-d").to_string());
    }
    text(
        ui,
        name.right() + 7.,
        y,
        elide(ui, &meta, 14., false, left + width - name.right() - 8.),
        14.,
        false,
        GREY,
    );
    let profile =
        hit(ui, Rect::from_center_size(icon, Vec2::splat(42.))).on_hover_text("View profile");
    let byline = hit(ui, rect(left, y - 12., width, 24.)).on_hover_text("View profile");
    if profile.clicked() || byline.clicked() {
        return Some(Action::Open(format!("/{}", author.handle)));
    }
    if let Some(body) = body {
        ui.painter()
            .galley(pos2(left, y + 16.), body, tone(ui, BODY));
    }
    if let Some(url) = &row.preview {
        let frame = rect(left, y + 27. + h, width, photo - 12.);
        if ui.is_rect_visible(frame) {
            box_fill(ui, frame, 14, LIGHT);
            if let Some(t) = media.get(ui.ctx(), url) {
                image_at(ui, &t, frame, 14, true);
            }
        }
    }
    response.clicked().then(|| Action::from_target(&row.target))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{click, filtered_results, frame, open_result};
    use super::*;
    use serde_json::json;

    fn rows(state: &mut Discover, path: &str, data: serde_json::Value) {
        let raw = json!({"path":path, "handle":"reader", "empty":data.as_array().unwrap().is_empty(), "rows":data});
        state.result = Some(Ok(state
            .page
            .parse(&raw.to_string(), "reader")
            .unwrap()
            .unwrap()));
        state.loaded = Some(Instant::now());
    }

    fn directory() -> App {
        let mut app = filtered_results();
        app.leave_workspace();
        app.service(actions::Service::Lists, None);
        assert_eq!(app.desk, Desk::Discover);
        assert_eq!(app.discover.page, Destination::Lists);
        rows(
            &mut app.discover,
            "/i/lists",
            json!([
                {"kind":"List","title":"Music","body":"Artists","path":"/i/lists/77"},
                {"kind":"List","title":"Design","body":"By Reader","path":"/i/lists/95"}
            ]),
        );
        app
    }

    #[test]
    fn list_directory_to_post_and_back_preserves_the_exact_filtered_view() {
        let mut app = directory();
        let ctx = app.ctx.clone();
        app.discover.list.filter = "Des".into();
        let action = click(&ctx, &mut app.discover, pos2(144., 180.));
        assert_eq!(action, Some(Action::Load(Destination::List("95".into()))));
        app.discover.scroll = 186.;
        app.show_discovery(Destination::List("95".into()));
        assert_eq!(app.discover.list.name.as_deref(), Some("Design"));
        assert!(app.discover.list.filter.is_empty());
        rows(
            &mut app.discover,
            "/i/lists/95",
            json!([
                {"kind":"Post","title":"Writer","body":"New post","path":"/writer/status/42"}
            ]),
        );
        assert_eq!(
            click(&ctx, &mut app.discover, pos2(38., 234.)),
            Some(Action::Open("/writer".into()))
        );
        assert_eq!(
            click(&ctx, &mut app.discover, pos2(113., 245.)),
            Some(Action::Open("/writer/status/42".into()))
        );
        app.discover.scroll = 84.;
        open_result(&mut app);
        app.back();
        assert_eq!(app.discover.page, Destination::List("95".into()));
        assert_eq!(app.discover.scroll, 84.);
        app.discovery_back();
        assert_eq!(app.discover.page, Destination::Lists);
        assert_eq!(app.discover.list.filter, "Des");
        assert_eq!(app.discover.scroll, 186.);
        app.discovery_back();
        assert_eq!(app.desk, Desk::Feed);
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn empty_directory_names_suggestions_separately_and_does_not_page_them() {
        let mut app = directory();
        let ctx = app.ctx.clone();
        let state = &mut app.discover;
        let raw = json!({"handle":"reader","path":"/reader/lists","empty":true,"rows":[],
            "directory_suggestions":[{"kind":"List","title":"Cycling","body":"Clubs","path":"/i/lists/81"}]});
        let (owned, suggested) = state
            .page
            .parse_with_suggestions(&raw.to_string(), "reader")
            .unwrap()
            .unwrap();
        assert!(owned.is_empty());
        state.result = Some(Ok(owned));
        state.list.suggestions = suggested;
        assert_eq!(click(&ctx, state, pos2(170., 187.)), None);
        assert_eq!(
            click(&ctx, state, pos2(170., 295.)),
            Some(Action::Load(Destination::List("81".into())))
        );
        assert_eq!(click(&ctx, state, pos2(280., 380.)), None);
        state.visit_page(Destination::List("81".into()));
        assert_eq!(state.list.name.as_deref(), Some("Cycling"));
        assert!(state.list.suggestions.is_empty());
        app.discovery_back();
        assert_eq!(app.discover.list.suggestions.len(), 1);
        app.show_discovery(Destination::Lists);
        assert!(app.discover.list.suggestions.is_empty());
    }

    #[test]
    fn relevant_people_only_use_unmuted_distinct_authors_from_this_list() {
        let mut app = directory();
        let state = &mut app.discover;
        state.visit_page(Destination::List("95".into()));
        rows(
            state,
            "/i/lists/95",
            json!([
                {"kind":"Post","title":"Writer","body":"Post one","path":"/writer/status/42"},
                {"kind":"Post","title":"Writer","body":"Post two","path":"/Writer/status/43"},
                {"kind":"Post","title":"Editor","body":"Game","path":"/editor/status/44"}
            ]),
        );
        assert_eq!(state.list_authors(&[]).len(), 2);
        assert_eq!(state.list_authors(&["game".into()]).len(), 1);
        state.list.filter = "Game".into();
        assert_eq!(state.list_authors(&[])[0].handle, "editor");
        assert!(state.list_authors(&["editor".into()]).is_empty());
    }

    #[test]
    fn local_filter_is_not_an_x_search_unless_requested() {
        let mut app = directory();
        let ctx = app.ctx.clone();
        let state = &mut app.discover;
        assert_eq!(click(&ctx, state, pos2(122., 110.)), None);
        assert_eq!(
            frame(&ctx, state, vec![Event::Text("Private notes".into())]),
            None
        );
        assert_eq!(state.list.filter, "Private notes");
        assert_eq!(click(&ctx, state, pos2(183., 181.)), None);
        assert!(state.history.is_empty() && state.visit.is_none());
        assert_eq!(
            click(&ctx, state, pos2(487., 108.)),
            Some(Action::Load(Destination::Search(
                "Private notes".into(),
                SearchTab::Lists
            )))
        );
        state.list.filter = "https://x.com/i/lists/928?s=123".into();
        assert_eq!(
            click(&ctx, state, pos2(487., 108.)),
            Some(Action::Load(Destination::List("928".into())))
        );
        assert!(state.dismiss_list_filter(&ctx));
        assert!(state.list.filter.is_empty());
        assert_eq!(click(&ctx, state, pos2(487., 108.)), None);
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn validated_links_route_natively_and_revocation_discards_the_directory() {
        let mut app = directory();
        app.discovery_back();
        app.lookup("https://x.com/i/lists/99?t=tracking".into(), false);
        assert!(app.discover.is_from_post());
        assert_eq!(app.discover.page, Destination::List("99".into()));
        app.discovery_back();
        assert_eq!(app.desk, Desk::Feed);
        app.open_inline_target(zitter_api::links::Target::List("99/members".into()));
        assert_eq!(app.desk, Desk::Feed);
        app.alerts.suspend();
        app.service(actions::Service::Lists, None);
        assert!(app.discover.owner.is_none());
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn find_stays_in_lists_and_keeps_the_loaded_directory() {
        let mut app = directory();
        app.palette_action(palette::Command::Search);
        assert_eq!(app.desk, Desk::Discover);
        assert_eq!(app.discover.page, Destination::Lists);
        let ctx = app.ctx.clone();
        frame(&ctx, &mut app.discover, vec![]);
        frame(&ctx, &mut app.discover, vec![Event::Text("music".into())]);
        assert_eq!(app.discover.list.filter, "music");
        assert!(!app.search_active && app.discover.visit.is_none());
        assert!(app.discover.result.is_some());
    }

    #[test]
    fn list_filter_and_keyboard_selection_are_scoped_to_loaded_rows() {
        let mut app = directory();
        let ctx = app.ctx.clone();
        let state = &mut app.discover;
        let cards = state.result.as_ref().unwrap().as_ref().unwrap();
        assert!(!visible(&cards[0], "", &["artist".into()]));
        assert!(visible(&cards[1], "design", &["artist".into()]));
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(&ctx, state, vec![key(Key::J)]), None);
        assert_eq!(state.list.selection, Some(Target::List("77".into())));
        state.list.filter = "Design".into();
        assert_eq!(frame(&ctx, state, vec![key(Key::Enter)]), None);
        assert_eq!(frame(&ctx, state, vec![key(Key::J)]), None);
        assert_eq!(
            frame(&ctx, state, vec![key(Key::Enter)]),
            Some(Action::Load(Destination::List("95".into())))
        );
        state.clear_page(Destination::Lists);
        assert!(state.list.selection.is_none() && state.list.filter.is_empty());
    }
}
