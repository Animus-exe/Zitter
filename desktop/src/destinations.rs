//! A text link is a native navigation command. It can select a known
//! entity or display a URL. Merely laying out a post never opens a URL.
use super::*;
use zitter_api::links::Target;

impl App {
    pub(super) fn open_inline_target(&mut self, target: Target) {
        if self.dialog != Dialog::None || self.x.pane.is_some() || self.desk != Desk::Feed {
            return;
        }
        if let Target::Web(url) = target {
            // Even the short form can contain a private query. Keep it
            // inside the modal until the reader explicitly chooses Copy.
            if matches!(
                zitter_api::links::from_anchor(&url, &url),
                Some(Target::Web(_))
            ) {
                self.show_link(url);
            }
            return;
        }
        #[cfg(target_os = "macos")]
        if self.signed_in() && (!self.login.scripting_allowed() || self.alerts.suspended()) {
            self.notify("Verify your X account on Home before opening this link.");
            return;
        }
        match target {
            Target::Profile(handle) => {
                if handle.contains('/')
                    || handle.eq_ignore_ascii_case("home")
                    || !zitter_api::account::valid_path(&format!("/{handle}"))
                {
                    return;
                }
                if self.signed_in() {
                    if self
                        .profile_handle()
                        .is_some_and(|current| current.eq_ignore_ascii_case(&handle))
                    {
                        self.reset_selection();
                        return;
                    }
                    // Unlike the Profile rail button even a mention of the
                    // current account should leave a Back destination.
                    let url = actions::Service::Profile.url(Some(&handle));
                    self.open_account(
                        Pane::Author {
                            handle,
                            append: false,
                        },
                        url,
                    );
                } else {
                    self.local_filter(format!("@{handle}"));
                }
            }
            Target::Post(path) => {
                let Some((_, id)) = path.split_once("/status/") else {
                    return;
                };
                if id.len() < 2 || !zitter_api::account::valid_path(&path) {
                    return;
                }
                let url = format!("https://x.com{path}");
                if self.view == View::Thread
                    && reader::id_from_link(&self.lookup).as_deref() == Some(id)
                {
                    self.reset_selection();
                } else if self.details.previous_is(id) {
                    self.restore_detail();
                } else if self.signed_in() {
                    self.discover_target(&path);
                } else if matches!(self.session, Session::Reader(_)) {
                    self.lookup(url, false);
                } else {
                    self.show_link(url);
                }
            }
            Target::List(id) => {
                let page = zitter_api::discover::Page::List(id);
                let Ok(url) = page.url() else { return };
                #[cfg(target_os = "macos")]
                if self.signed_in() {
                    self.discover_from_feed(page);
                    return;
                }
                self.show_link(url);
            }
            Target::Search(term) => {
                if !term.starts_with(['#', '$'])
                    || term.chars().count() < 2
                    || term.chars().any(char::is_whitespace)
                    || actions::search(&term, actions::SearchTab::Top).is_err()
                {
                    return;
                }
                #[cfg(target_os = "macos")]
                if self.signed_in() {
                    self.search_from_post(&term);
                    return;
                }
                self.local_filter(term);
            }
            Target::Web(_) => unreachable!(),
        }
    }

    fn local_filter(&mut self, term: String) {
        self.query = term;
        self.search_active = true;
        self.reset_selection();
    }

    fn show_link(&mut self, url: String) {
        self.link = Some(url);
        self.dialog = Dialog::Link;
        self.ctx.memory_mut(|m| m.stop_text_input());
        self.ctx.request_repaint();
    }

    pub(super) fn link_details(&mut self, ui: &mut Ui) {
        use dialogs::{note, row};
        let Some(address) = self.link.as_deref() else {
            self.close_dialog();
            return;
        };
        let Ok(url) = reqwest::Url::parse(address) else {
            self.close_dialog();
            return;
        };
        let Some(host) = url.domain() else {
            self.close_dialog();
            return;
        };
        let r = row(ui, 48.);
        let c = pos2(r.left() + 19., r.center().y);
        ui.painter().circle_filled(c, 19., tone(ui, LIGHT));
        glyph(ui, c, I::Link, 19., INK);
        text(
            ui,
            r.left() + 50.,
            r.center().y,
            elide(ui, host, 17., true, r.width() - 56.),
            17.,
            true,
            INK,
        );
        ui.add_space(7.);
        note(
            ui,
            match host {
                "t.co" => "X shortened this link. Its final destination is unknown.",
                "x.com" => "Sign in to view this link in Zitter.",
                _ => "This link leads outside X. Zitter hasn’t visited the site.",
            },
        );
        ui.add_space(12.);
        Frame::NONE
            .fill(tone(ui, SIDE))
            .corner_radius(12)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    Label::new(
                        RichText::new(address)
                            .font(font(14., false))
                            .color(tone(ui, BODY)),
                    )
                    .wrap()
                    .selectable(true),
                );
            });
        ui.add_space(18.);
        let buttons = row(ui, 42.);
        let w = (buttons.width() - 12.) / 2.;
        if pill(
            ui,
            rect(buttons.right() - w, buttons.top(), w, 42.),
            "Copy link",
            true,
        ) {
            ui.ctx().copy_text(address.to_owned());
            self.close_dialog();
            self.notify("Link copied");
        } else if pill(
            ui,
            rect(buttons.left(), buttons.top(), w, 42.),
            "Close",
            false,
        ) {
            self.close_dialog();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::epaint::Shape;
    use zitter_api::links::{Link, scan};

    fn app() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.posts.truncate(1);
        app.posts[0].id = "417".into();
        app.posts[0].photos.clear();
        app.posts[0].text = "Hello 👩🏽‍💻 @writer #rust $RUST https://x.com/reader/status/654".into();
        app.posts[0].links = scan(&app.posts[0].text);
        app
    }

    #[cfg(target_os = "macos")]
    fn connected() -> App {
        let mut app = app();
        app.session = Session::SignedIn;
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.login.grant_for_test(false);
        app
    }

    fn frame(app: &mut App, events: Vec<Event>) -> FullOutput {
        let ctx = app.ctx.clone();
        let area = rect(0., 0., 620., 760.);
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
                app.dialogs(ctx);
            },
        )
    }

    fn click(app: &mut App, pos: Pos2) -> Vec<OutputCommand> {
        let mut out = vec![];
        frame(app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let output = frame(
                app,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
            out.extend(output.platform_output.commands);
        }
        out
    }

    #[cfg(target_os = "macos")]
    fn token(app: &mut App, needle: &str) -> Pos2 {
        frame(app, vec![]);
        let data = frame(app, vec![]);
        for item in &data.shapes {
            // The Apple emoji renderer groups the original text with
            // zero or more color glyphs in one shape.
            let shape = match &item.shape {
                Shape::Vec(shapes) => shapes.first(),
                shape => Some(shape),
            };
            if let Some(Shape::Text(t)) = shape
                && let Some(start) = t.galley.text().find(needle)
            {
                let offset = t.galley.text()[..start].chars().count() + 1;
                let mut skipped = 0;
                for row in &t.galley.rows {
                    if let Some(g) = row.glyphs.get(offset.saturating_sub(skipped)) {
                        return t.pos
                            + row.pos.to_vec2()
                            + vec2(g.pos.x + g.advance_width * 0.5, row.height() / 2.);
                    }
                    skipped += row.glyphs.len() + usize::from(row.ends_with_newline);
                }
            }
        }
        panic!("No visible {needle}");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn body_text_and_each_native_target_have_separate_clicks_even_after_emoji() {
        for (label, expected) in [
            ("Hello", "/terrain/status/417"),
            ("@writer", "/writer"),
            ("https://x.com", "/reader/status/654"),
            ("#rust", "/search"),
            ("$RUST", "/search"),
        ] {
            let mut app = connected();
            assert_eq!(app.posts[0].links.len(), 4);
            let pos = token(&mut app, label);
            let output = click(&mut app, pos);
            assert!(
                output
                    .iter()
                    .all(|cmd| !matches!(cmd, OutputCommand::OpenUrl(_)))
            );
            if expected == "/search" {
                assert!(
                    app.desk == Desk::Discover
                        && app.discover.is_from_post()
                        && app.x.pane.is_none(),
                    "{label}"
                );
                app.leave_workspace();
                assert!(app.desk == Desk::Feed && app.view == View::Timeline);
            } else {
                assert!(
                    app.x
                        .pane
                        .as_ref()
                        .is_some_and(|p| p.accepts(expected, "reader")),
                    "{label} {:?}",
                    app.x.pane
                );
            }
            assert!(app.browser_requests.is_empty() && app.job.is_none());
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn own_mention_returns_to_the_exact_thread_and_current_post_does_not_reload() {
        let mut app = connected();
        app.view = View::Thread;
        app.lookup = "https://x.com/terrain/status/417".into();
        app.open_inline_target(Target::Post("/terrain/status/417".into()));
        assert!(app.x.pane.is_none() && app.to_top);
        app.open_inline_target(Target::Profile("reader".into()));
        let pane = app.x.pane.clone().unwrap();
        assert!(matches!(pane, Pane::Author { append: false, .. }));
        let snapshot=zitter_api::account::parse_snapshot(r#"{"path":"/reader","account":{"id":"7","handle":"reader"},"profile":{"handle":"reader"},"posts":[]}"#).unwrap();
        app.import_page(pane, snapshot, false).unwrap();
        assert_eq!(app.profile_handle(), Some("reader"));
        app.back();
        assert_eq!(app.view, View::Thread);
        assert_eq!(app.posts[0].id, "417");
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        app.alerts.suspend();
        app.open_inline_target(Target::Search("#ignored".into()));
        app.open_inline_target(Target::Post("/someone/status/444".into()));
        app.open_inline_target(Target::Profile("reader".into()));
        assert!(app.x.pane.is_none() && app.desk == Desk::Feed && app.browser_requests.is_empty());
    }

    #[test]
    fn inspecting_an_external_link_never_contacts_the_destination_and_copy_is_explicit() {
        for url in ["https://example.org/read?id=99", "https://t.co/aBCdeF1234"] {
            let mut app = app();
            app.open_inline_target(Target::Web(url.into()));
            assert!(app.dialog == Dialog::Link && app.link.as_deref() == Some(url));
            for _ in 0..3 {
                let out = frame(&mut app, vec![]);
                assert!(out.platform_output.commands.is_empty());
            }
            let pos = frame(&mut app, vec![])
                .shapes
                .into_iter()
                .find_map(|item| {
                    if let Shape::Text(t) = item.shape
                        && t.galley.text() == "Copy link"
                    {
                        Some(t.visual_bounding_rect().center())
                    } else {
                        None
                    }
                })
                .unwrap();
            let out = click(&mut app, pos);
            assert!(matches!(out.as_slice(),[OutputCommand::CopyText(t)] if t==url));
            assert!(
                app.x.pane.is_none()
                    && app.dialog == Dialog::None
                    && app.link.is_none()
                    && app.job.is_none()
                    && app.browser_requests.is_empty()
            );
        }
    }

    #[test]
    fn library_reload_only_derives_links_from_saved_plain_text() {
        let path = std::env::temp_dir().join(format!(
            "zitter-span-{}.json",
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let mut local = Store::from_path(path.clone(), false);
        let mut post = examples().remove(0);
        post.text = "@writer #rust".into();
        post.links = vec![Link {
            range: 0..7,
            target: Target::Web("https://example.org/hidden".into()),
        }];
        local.data.saved.push(post);
        local.save();
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(!json.contains("hidden"));
        let restored = Store::from_path(path.clone(), false);
        let _ = std::fs::remove_file(path);
        assert_eq!(restored.data.saved[0].links, scan("@writer #rust"));
        assert_eq!(restored.data.saved[0].links.len(), 2);
    }

    #[test]
    fn stale_or_invalid_targets_and_offline_tags_do_not_launch_a_browser() {
        let mut app = app();
        for target in [
            Target::Profile("settings".into()),
            Target::Post("/reader/status/3/extra".into()),
            Target::Web("javascript:alert(0)".into()),
            Target::Web("https://x.com/home".into()),
            Target::Web("https://name:password@example.com/".into()),
        ] {
            app.open_inline_target(target);
            assert!(app.dialog == Dialog::None && app.query.is_empty() && app.link.is_none());
        }
        app.open_inline_target(Target::Search("#rust".into()));
        assert_eq!(app.query, "#rust");
        assert!(app.browser_requests.is_empty() && app.x.pane.is_none() && app.job.is_none());
    }
}
