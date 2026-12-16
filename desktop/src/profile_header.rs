//! Profile details are scoped to the current X account and requested route.
use super::*;
use zitter_api::account::Profile;

pub(super) struct Header {
    author: Author,
    loaded: usize,
    mine: bool,
    pub(super) details: Option<Profile>,
}

impl App {
    /// Profile photos are not posts. Derive the gallery from the visible
    /// profile and reuse its textures without inventing a post or URL.
    pub(crate) fn profile_photos(&self) -> Vec<String> {
        if self.desk != Desk::Feed || self.x.pane.is_some() {
            return Vec::new();
        }
        let Some(header) = Header::current(self) else {
            return Vec::new();
        };
        header
            .author
            .avatar
            .into_iter()
            .chain(header.details.and_then(|details| details.banner))
            .collect()
    }
}

impl Header {
    pub(super) fn current(app: &App) -> Option<Self> {
        let handle = match app.view {
            View::Profile => &app.account.handle,
            View::Results if app.signed_in() => app.lookup.strip_prefix('@')?,
            _ => return None,
        };
        if handle.is_empty()
            || handle.len() > 15
            || !handle
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return None;
        }
        // A profile can open on a repost by somebody else. Match the handle
        // explicitly, and prefer account details over the clicked byline.
        let account = app.account.handle.eq_ignore_ascii_case(handle);
        let details = if account {
            &app.x.own_profile
        } else {
            &app.x.author_profile
        };
        if app.signed_in()
            && let Some(profile) = details
                .as_ref()
                .filter(|p| p.author.handle.eq_ignore_ascii_case(handle))
        {
            return Some(Self {
                author: profile.author.clone(),
                loaded: app.posts.len(),
                mine: account,
                details: Some(profile.clone()),
            });
        }
        let mut author = account.then(|| app.account.clone());
        for byline in app
            .posts
            .iter()
            .chain(
                app.cache
                    .get(&app.source)
                    .into_iter()
                    .flat_map(|p| &p.posts),
            )
            .map(|p| &p.author)
            .filter(|a| a.handle.eq_ignore_ascii_case(handle))
        {
            let who = author.get_or_insert_with(|| byline.clone());
            if !who.id.is_empty() && !byline.id.is_empty() && who.id != byline.id {
                continue;
            }
            if who.name.is_empty() || who.name.eq_ignore_ascii_case(handle) {
                who.name.clone_from(&byline.name);
            }
            if who.avatar.is_none() {
                who.avatar.clone_from(&byline.avatar);
            }
            who.verified |= byline.verified;
            if who.verified && who.avatar.is_some() && !who.name.eq_ignore_ascii_case(handle) {
                break;
            }
        }
        Some(Self {
            author: author.unwrap_or_else(|| reader::public_profile(handle)),
            loaded: app.posts.len(),
            mine: account && (app.signed_in() || app.demo()),
            details: None,
        })
    }

    pub(super) fn title(&self, ui: &Ui, origin: Pos2, width: f32) {
        let label = if self.details.is_some() {
            &self.author.name
        } else {
            "Profile"
        };
        text(
            ui,
            origin.x,
            origin.y - 8.,
            elide(ui, label, 20., true, width),
            20.,
            true,
            INK,
        );
        let subtitle =
            if let Some(total) = self.details.as_ref().and_then(|p| p.post_count.as_deref()) {
                let noun = if total == "1" { "post" } else { "posts" };
                format!("{total} {noun}")
            } else {
                let noun = if self.loaded == 1 { "post" } else { "posts" };
                format!("{} {noun} loaded", self.loaded)
            };
        text(
            ui,
            origin.x,
            origin.y + 13.,
            elide(ui, &subtitle, 13., false, width),
            13.,
            false,
            GREY,
        );
    }

    fn photo_button(&self, app: &mut App, ui: &Ui, area: Rect, banner: bool) {
        if app.dialog != Dialog::None || app.x.pane.is_some() || app.desk != Desk::Feed {
            return;
        }
        let hint = if banner {
            "View banner"
        } else {
            "View profile photo"
        };
        let id = ui.make_persistent_id(("profile-image", &self.author.handle, banner));
        let response = ui
            .interact(area, id, Sense::click())
            .on_hover_cursor(CursorIcon::ZoomIn)
            .on_hover_text(hint);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, hint));
        if response.has_focus() {
            border(
                ui,
                area,
                if banner { 0 } else { (area.width() / 2.) as u8 },
                INK,
            );
        }
        if response.clicked() {
            app.target = None;
            app.photo = usize::from(banner && self.author.avatar.is_some());
            app.dialog = Dialog::Image;
            app.ctx.memory_mut(|m| m.stop_text_input());
            app.ctx.request_repaint();
        }
    }

    pub(super) fn show(&self, app: &mut App, ui: &mut Ui, area: Rect, top: f32) -> f32 {
        // Leave room for several posts on a small display or in focus mode.
        let rich = self.details.is_some();
        let compact = !rich && (app.focus || area.height() < 690. || area.width() < 510.);
        let inset = area.left() + 22.;
        let (center, diameter, baseline, height) = if compact {
            line(ui, area.left(), top, area.width());
            (pos2(inset + 28., top + 46.), 56., top + 46., 92.)
        } else {
            let banner = self.details.as_ref().and_then(|p| p.banner.as_deref());
            let height = if banner.is_some() {
                (area.width() / 3.).clamp(98., 230.)
            } else if rich {
                (area.width() * 0.19).clamp(78., 122.)
            } else {
                68.
            };
            let cover = rect(area.left(), top, area.width(), height);
            if ui.is_rect_visible(cover) {
                if let Some(texture) = banner.and_then(|url| app.media.get(ui.ctx(), url)) {
                    image_at(ui, &texture, cover, 0, true);
                    self.photo_button(app, ui, cover, true);
                } else {
                    backdrop(ui, cover);
                }
            }
            let diameter = if rich {
                (area.width() * 0.2).clamp(80., 128.)
            } else {
                86.
            };
            let center = pos2(inset + diameter * 0.5, cover.bottom());
            ui.painter()
                .circle_filled(center, diameter * 0.5 + 4., tone(ui, WHITE));
            (center, diameter, cover.bottom() + 29., 175.)
        };
        avatar(ui, &mut app.media, &self.author, center, diameter);
        let avatar_bounds = Rect::from_center_size(center, Vec2::splat(diameter));
        if ui.is_rect_visible(avatar_bounds)
            && self
                .author
                .avatar
                .as_deref()
                .and_then(|s| app.media.cached(ui.ctx(), s))
                .is_some()
        {
            self.photo_button(app, ui, avatar_bounds, false);
        }
        let right = area.right() - 21.;
        #[cfg(not(target_os = "macos"))]
        let tools_right = right;
        #[cfg(target_os = "macos")]
        let tools_right = if !self.mine
            && let Some(profile) = &self.details
            && let Some(control) = &profile.follow
        {
            let button = rect(right - 112., baseline - 17., 112., 34.);
            app.profile_follow_button(ui, profile, control, button);
            button.left() - 10.
        } else {
            right
        };
        let narrow = area.width() < 510. || tools_right < right;
        let action_width = if narrow { 34. } else { 120. };
        let primary = rect(
            tools_right - action_width,
            baseline - 17.,
            action_width,
            34.,
        );
        let copy = rect(primary.left() - 44., baseline - 17., 34., 34.);
        let x = if compact { center.x + 43. } else { inset };
        let y = if compact {
            center.y - 11.
        } else {
            center.y + diameter * 0.5 + 21.
        };
        let width = if compact {
            copy.left() - 14. - x
        } else {
            right - x
        };
        let size = if compact { 19. } else { 22. };
        let label = if self.author.name.is_empty() {
            &self.author.handle
        } else {
            &self.author.name
        };
        let room = if self.author.verified {
            width - 23.
        } else {
            width
        };
        let name = elide(ui, label, size, true, room);
        let shown = text(ui, x, y, name, size, true, INK);
        if self.author.verified {
            verify(ui, pos2(shown.right() + 13., y));
        }
        let tag = format!("@{}", self.author.handle);
        let shown_tag = text(
            ui,
            x,
            y + 24.,
            elide(ui, &tag, 15., false, width),
            15.,
            false,
            GREY,
        );
        if !self.mine
            && self.details.as_ref().is_some_and(|p| p.follows_you)
            && shown_tag.right() + 100. < right
        {
            let badge = rect(shown_tag.right() + 8., y + 14., 88., 20.);
            box_fill(ui, badge, 5, LIGHT);
            centered(ui, badge.center(), "Follows you", 12., false, BODY);
        }

        let (icon, tip) = if app.demo() {
            (I::Copy, "Copy handle")
        } else {
            (I::Link, "Copy profile link")
        };
        border(ui, copy, 17, STROKE);
        if icon_button(ui, copy.center(), icon, tip) {
            if app.demo() {
                app.ctx.copy_text(tag.clone());
                app.notify("Handle copied");
            } else if let Ok(url) = Service::Profile.url(Some(&self.author.handle)) {
                app.ctx.copy_text(url);
                app.notify("Profile link copied");
            }
        }
        let (icon, label) = if self.mine {
            (I::ChartNoAxesColumn, "Analytics")
        } else {
            (I::AtSign, "Draft mention")
        };
        let clicked = if narrow {
            border(ui, primary, 17, STROKE);
            icon_button(ui, primary.center(), icon, label)
        } else {
            pill(ui, primary, label, true)
        };
        if clicked {
            if self.mine {
                app.analytics.use_profile();
                app.workspace(Desk::Analytics);
            } else {
                let mut draft = app.new_draft();
                draft.body = format!("{tag} ");
                app.edit(draft);
            }
        }
        if let Some(profile) = &self.details {
            let end = facts(app, ui, profile, inset, y + 47., right - inset);
            #[cfg(target_os = "macos")]
            let end = app.profile_follow_note(ui, profile, inset, end, right - inset);
            return end - top;
        }
        height
    }

    // Let a long bio and cover scroll out of the way together with the posts.
    pub(super) fn scroll(&self, app: &mut App, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        let height = self.show(app, ui, area, area.top());
        ui.add_space(height);
        let bar = ui
            .allocate_exact_size(vec2(ui.available_width(), 50.), Sense::hover())
            .0;
        use profile_tabs::Tab;
        let live = app.live_profile();
        let mut tabs = vec![("Posts", Tab::Posts, Sort::Following, "As shown on X")];
        if live {
            tabs.push((
                "Replies",
                Tab::Replies,
                Sort::Following,
                "Posts and replies on X",
            ));
        }
        tabs.push((
            "Popular",
            Tab::Posts,
            Sort::Popular,
            "Most interactions among loaded posts",
        ));
        tabs.push((
            "Media",
            Tab::Media,
            if live { Sort::Following } else { Sort::Media },
            "Photos, videos and GIFs",
        ));
        if live && self.mine {
            tabs.push((
                "Likes",
                Tab::Likes,
                Sort::Following,
                "Only you can see your Likes",
            ));
        }
        let width = bar.width() / tabs.len() as f32;
        for (n, (label, tab, sort, hint)) in tabs.into_iter().enumerate() {
            let cell = rect(
                bar.left() + width * n as f32,
                bar.top(),
                width,
                bar.height(),
            );
            let response = hit(ui, cell).on_hover_text(hint);
            if response.hovered() {
                box_fill(ui, cell, 0, SIDE);
            }
            let active = app.sort == sort && (!live || app.profile_tab() == tab);
            centered(
                ui,
                cell.center(),
                label,
                15.5,
                active,
                if active { INK } else { GREY },
            );
            if active {
                let w = ui
                    .painter()
                    .layout_no_wrap(label.into(), font(15.5, true), INK)
                    .size()
                    .x;
                box_fill(
                    ui,
                    rect(cell.center().x - w * 0.5, cell.bottom() - 4., w, 4.),
                    3,
                    INK,
                );
            }
            if response.clicked() {
                if live {
                    app.choose_profile_tab(tab, sort);
                } else {
                    app.sort = sort;
                    app.reset_selection();
                }
            }
        }
        line(ui, bar.left(), bar.bottom(), bar.width());
    }
}

fn facts(app: &mut App, ui: &Ui, profile: &Profile, x: f32, mut y: f32, width: f32) -> f32 {
    if let Some(bio) = &profile.bio {
        // No hidden profile destination is trusted. Only complete tokens
        // in the visible biography are interactive.
        let links = zitter_api::links::scan(bio);
        let body = inline_links::bio(ui, &profile.author.handle, bio, &links, width);
        if let Some(target) = body.draw(ui, pos2(x, y)) {
            app.open_inline_target(target);
        }
        y += body.galley.size().y + 10.;
    }
    let mut start = x;
    let website = profile.website.as_ref();
    for (icon, value, link) in [
        (I::MapPin, profile.location.as_deref(), None),
        (I::Link, website.map(|w| w.label.as_str()), website),
        (I::CalendarDays, profile.joined.as_deref(), None),
    ] {
        let Some(value) = value else { continue };
        let label = elide(ui, value, 14., link.is_some(), width - 22.);
        let size = ui
            .painter()
            .layout_no_wrap(label.clone(), font(14., link.is_some()), INK)
            .size()
            .x;
        if start > x && start + 22. + size > x + width {
            start = x;
            y += 22.;
        }
        glyph(ui, pos2(start + 8., y + 9.), icon, 16., GREY);
        let printed = text(
            ui,
            start + 21.,
            y + 9.,
            label,
            14.,
            link.is_some(),
            if link.is_some() { INK } else { GREY },
        );
        if let Some(site) = link {
            let id =
                ui.make_persistent_id(("profile-website", &profile.author.handle, &site.target));
            let bounds = Rect::from_min_max(pos2(start, printed.top()), printed.max);
            let response = ui
                .interact(bounds.expand(2.), id, Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(value);
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, value));
            if response.hovered() || response.has_focus() {
                ui.painter().hline(
                    printed.x_range(),
                    printed.bottom(),
                    Stroke::new(1., tone(ui, INK)),
                );
            }
            if response.clicked() {
                app.open_inline_target(site.target.clone());
            }
        }
        start = printed.right() + 17.;
    }
    if start > x {
        y += 27.;
    }
    start = x;
    for (value, label) in [
        (&profile.following, "Following"),
        (&profile.followers, "Followers"),
    ] {
        let Some(value) = value else { continue };
        let size = ui
            .painter()
            .layout_no_wrap(value.clone(), font(14., true), INK)
            .size()
            .x;
        if start > x && start + size + 85. > x + width {
            start = x;
            y += 22.;
        }
        let number = text(ui, start, y + 9., value, 14., true, INK);
        let label = if value == "1" && label == "Followers" {
            "Follower"
        } else {
            label
        };
        let caption = text(ui, number.right() + 5., y + 9., label, 14., false, GREY);
        #[cfg(target_os = "macos")]
        if app.signed_in() && app.login.scripting_allowed() && !app.alerts.suspended() {
            use zitter_api::connections::Kind;
            let kind = if label == "Following" {
                Kind::Following
            } else {
                Kind::Followers
            };
            let bounds = number.union(caption);
            let id = ui.make_persistent_id(("profile-people", &profile.author.handle, kind));
            let response = ui
                .interact(bounds.expand2(vec2(4., 2.)), id, Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Button, true, format!("{value} {label}"))
            });
            if response.hovered() || response.has_focus() {
                ui.painter().hline(
                    bounds.x_range(),
                    bounds.bottom(),
                    Stroke::new(1., tone(ui, INK)),
                );
            }
            if response.clicked() {
                app.open_connections(&profile.author.handle, kind);
            }
        }
        start = caption.right() + 21.;
    }
    if start > x {
        y += 26.;
    }
    y
}

// Use a neutral local background while loading or when no cover is present.
fn backdrop(ui: &Ui, area: Rect) {
    let paint = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    paint.rect_filled(area, 0, tone(ui, LIGHT));
    let center = pos2(
        area.right() - area.width() * 0.17,
        area.bottom() + area.width() * 0.28,
    );
    for i in 0..15 {
        let radius = area.width() * (0.29 + i as f32 * 0.021);
        paint.circle_stroke(
            center,
            radius,
            Stroke::new(1., tone(ui, STROKE).gamma_multiply(0.55)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.navigate(View::Profile);
        app
    }

    #[test]
    fn author_headers_match_only_the_requested_profile() {
        let mut app = app();
        app.view = View::Results;
        app.lookup = "@Writer".into();
        // A public text query resembling a handle is still a search.
        assert!(Header::current(&app).is_none());
        app.session = Session::SignedIn;
        let mut rows = examples();
        rows.truncate(2);
        rows[0].author = demo_user();
        rows[0].reposted_by = Some("Writer".into());
        rows[1].author = Author {
            handle: "writer".into(),
            name: "Riley Chen".into(),
            avatar: Some("terrain".into()),
            id: "100".into(),
            verified: true,
        };
        app.posts = rows;
        let info = Header::current(&app).unwrap();
        assert_eq!(info.loaded, 2);
        assert_eq!(info.author.name, "Riley Chen");
        assert_eq!(info.author.avatar.as_deref(), Some("terrain"));
        assert!(info.author.verified && !info.mine);
        app.posts.pop();
        let unknown = Header::current(&app).unwrap();
        assert_eq!(unknown.author.handle, "Writer");
        assert!(!unknown.author.verified && unknown.author.avatar.is_none());
        app.lookup = "@writer with terms".into();
        assert!(Header::current(&app).is_none());
    }

    #[test]
    fn a_readable_profile_can_show_its_details_and_empty_state_without_any_byline() {
        let mut app = app();
        app.session = Session::SignedIn;
        app.posts.clear();
        let mut details = zitter_api::account::parse_snapshot(
            &serde_json::json!({
                "path":"/artist", "account":{"handle":"reader"}, "posts":[],
                "profile":{"handle":"artist", "name":"River Park", "bio":"Live on Fridays",
                    "location":"Sydney", "joined":"Joined June 2014",
                    "following":"0 Following", "followers":"1.7K Followers"}
            })
            .to_string(),
        )
        .unwrap()
        .profile
        .unwrap();
        // Only the bundled textures are used in this headless rendering test.
        details.banner = Some("dusk".into());
        details.author.avatar = Some("terrain".into());
        app.x.author_profile = Some(details);
        app.view = View::Results;
        app.lookup = "@other".into();
        assert!(Header::current(&app).unwrap().details.is_none());
        app.lookup = "@ARTIST".into();
        let ctx = app.ctx.clone();
        for (width, height) in [(410., 600.), (630., 805.)] {
            let area = rect(0., 0., width, height);
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(area),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        app.center(ui, area, true);
                    });
                },
            );
            let bounds = |label: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == label => {
                            Some(t.visual_bounding_rect())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("Missing {label}"))
            };
            for label in [
                "River Park",
                "@artist",
                "Live on Fridays",
                "Sydney",
                "Joined June 2014",
                "0",
                "Following",
                "1.7K",
                "Followers",
                "Posts",
                "Popular",
                "Media",
                "No posts visible",
            ] {
                let r = bounds(label);
                assert!(r.left() >= 0. && r.right() <= width, "{label} at {r:?}");
            }
            assert!(bounds("Live on Fridays").bottom() < bounds("Sydney").top());
            assert!(bounds("Joined June 2014").bottom() < bounds("Followers").top());
            assert!(bounds("Followers").bottom() < bounds("Posts").top());
            assert!(bounds("Posts").bottom() < bounds("No posts visible").top());
        }
        assert!(app.browser_requests.is_empty() && app.x.pane.is_none());
    }

    #[test]
    fn verified_profile_details_and_image_actions_stay_in_zitter() {
        let mut app = app();
        app.session = Session::SignedIn;
        app.view = View::Results;
        app.lookup = "@artist".into();
        let mut profile = zitter_api::account::parse_snapshot(
            &serde_json::json!({
                "path":"/artist","account":{"handle":"reader"},"posts":[],
                "profile":{"handle":"artist","name":"River Park", "post_count":"3.8K posts",
                "follows_you":true,"location":"Sydney","joined":"Joined January 2023",
                "website":{"label":"example.org/music","href":"https://example.org/music"}}
            })
            .to_string(),
        )
        .unwrap()
        .profile
        .unwrap();
        profile.author.avatar = Some("terrain".into());
        profile.banner = Some("dusk".into());
        app.x.author_profile = Some(profile);
        let ctx = app.ctx.clone();
        let mut destination = None;
        for width in [360., 600.] {
            let area = rect(0., 0., width, 980.);
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(area),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        let header = Header::current(&app).unwrap();
                        header.title(ui, pos2(25., 56.), 260.);
                        header.show(&mut app, ui, area, 85.);
                    });
                },
            );
            let bounds = |label: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == label => {
                            Some(t.visual_bounding_rect())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("Missing {label}"))
            };
            for label in [
                "3.8K posts",
                "Follows you",
                "Sydney",
                "example.org/music",
                "Joined January 2023",
            ] {
                let r = bounds(label);
                assert!(r.left() >= 0. && r.right() <= width, "{label} {r:?}");
            }
            let site = bounds("example.org/music");
            assert!(!site.intersects(bounds("Joined January 2023")));
            assert!(!site.intersects(bounds("Sydney")));
            destination = Some((area, site.center()));
        }
        let (area, site) = destination.unwrap();
        assert!(click(&mut app, area, site).is_empty());
        assert!(
            app.dialog == Dialog::Link && app.link.as_deref() == Some("https://example.org/music")
        );
        app.close_dialog();
        for (position, index) in [(pos2(325., 145.), 1), (pos2(82., 270.), 0)] {
            assert!(click(&mut app, area, position).is_empty());
            assert!(app.dialog == Dialog::Image && app.target.is_none());
            assert_eq!(app.profile_photos(), ["terrain", "dusk"]);
            assert_eq!(app.photo, index);
            app.close_dialog();
        }
        app.lookup = "@other".into();
        assert!(app.profile_photos().is_empty());
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn a_reused_handle_cannot_override_the_account_identity() {
        let mut app = app();
        app.account.avatar = None;
        let mut row = examples().remove(0);
        row.author = demo_user();
        row.author.id = "unrelated".into();
        row.author.verified = true;
        app.posts = vec![row];
        let info = Header::current(&app).unwrap();
        assert!(info.mine && !info.author.verified && info.author.avatar.is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn counts_and_captions_open_the_correct_native_people_tab_with_permission() {
        for (mine, label, tab) in [
            (true, "128", "Following"),
            (false, "Following", "Following"),
            (true, "1", "Followers"),
            (false, "Follower", "Followers"),
        ] {
            let mut app = app();
            app.session = Session::SignedIn;
            app.account.handle = "reader".into();
            let handle = if mine { "reader" } else { "artist" };
            let profile = Profile {
                author: reader::public_profile(handle),
                following: Some("128".into()),
                followers: Some("1".into()),
                bio: None,
                location: None,
                website: None,
                post_count: None,
                follows_you: false,
                joined: None,
                banner: None,
                follow: None,
            };
            if mine {
                app.x.own_profile = Some(profile);
            } else {
                app.view = View::Results;
                app.lookup = "@artist".into();
                app.x.author_profile = Some(profile);
            }
            let area = rect(0., 0., 550., 805.);
            let ctx = app.ctx.clone();
            let draw = |app: &mut App| {
                ctx.run(
                    RawInput {
                        screen_rect: Some(area),
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                            if app.desk == Desk::Connections {
                                app.connections_page(ui, area);
                            } else {
                                Header::current(app).unwrap().show(app, ui, area, 85.);
                            }
                        });
                    },
                )
            };
            let point = draw(&mut app)
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .unwrap();
            click(&mut app, area, point);
            assert_eq!(app.desk, Desk::Feed);
            app.login.grant_for_test(false);
            click(&mut app, area, point);
            assert_eq!(app.desk, Desk::Connections);
            let output = draw(&mut app);
            assert!(output.shapes.iter().any(|shape| {
                matches!(&shape.shape, Shape::Text(t) if t.galley.text() == tab
                    && t.galley.job.sections[0].format.font_id == font(15., true))
            }));
            assert!(output.shapes.iter().any(|shape| {
                matches!(&shape.shape, Shape::Text(t) if t.galley.text() == format!("@{handle}"))
            }));
            assert!(
                app.x.surface.is_none() && app.x.pane.is_none() && app.browser_requests.is_empty()
            );
        }
    }

    fn click(app: &mut App, area: Rect, pos: Pos2) -> Vec<OutputCommand> {
        let ctx = app.ctx.clone();
        let mut commands = vec![];
        for pressed in [None, Some(true), Some(false)] {
            let mut events = vec![Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(area),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        let profile = Header::current(app).unwrap();
                        profile.title(ui, pos2(25., 56.), 260.);
                        let height = profile.show(app, ui, area, 85.);
                        assert!(height + 85. + 52. < area.height() - 200.);
                    });
                },
            );
            commands.extend(output.platform_output.commands);
        }
        commands
    }

    #[test]
    fn expanded_and_compact_profile_actions_stay_local() {
        let mut app = app();
        app.analytics.mine = false;
        click(&mut app, rect(0., 0., 600., 805.), pos2(520., 182.));
        assert_eq!(app.desk, Desk::Analytics);
        assert!(app.analytics.mine);

        app.workspace(Desk::Feed);
        app.session = Session::SignedIn;
        app.view = View::Results;
        app.lookup = "@writer".into();
        let area = rect(0., 0., 400., 600.);
        let commands = click(&mut app, area, pos2(318., 131.));
        assert!(
            matches!(commands.as_slice(), [OutputCommand::CopyText(link)] if link=="https://x.com/writer")
        );
        click(&mut app, area, pos2(362., 131.));
        assert!(app.dialog == Dialog::Editor);
        assert_eq!(app.draft.body, "@writer ");
        assert!(app.browser_requests.is_empty() && app.x.pane.is_none());
    }
}
