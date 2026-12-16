//! Secondary workspaces sit over the feed so closing a tool keeps the user's
//! conversation, smart-feed filters and scroll position intact.
use super::*;
use zitter_api::actions::Service;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Desk {
    #[default]
    Feed,
    #[cfg(target_os = "macos")]
    Inbox,
    #[cfg(target_os = "macos")]
    Connections,
    #[cfg(target_os = "macos")]
    Discover,
    #[cfg(target_os = "macos")]
    Chat,
    Prompt,
    Analytics,
}

pub fn service_title(service: Service) -> &'static str {
    match service {
        Service::Home => "Home",
        Service::Profile => "Profile",
        Service::Post => "Post",
        Service::Compose => "New post",
        Service::Chat => "Chat",
        Service::Communities => "Communities",
        Service::Premium => "Premium",
        Service::Settings => "Settings",
        Service::Scheduled => "Scheduled",
        Service::Drafts => "Drafts",
        Service::Articles => "Articles",
        Service::CreatorStudio => "Creator Studio",
        Service::Search => "Search",
        Service::People => "People",
        Service::Trending => "Trending",
        Service::Videos => "Videos",
        Service::Grok => "Grok",
        Service::Analytics => "Analytics",
        Service::PostAnalytics => "Post analytics",
        Service::Explore => "Explore",
        Service::Notifications => "Notifications",
        Service::Bookmarks => "Bookmarks",
        Service::Lists => "Lists",
    }
}

impl App {
    pub(crate) fn workspace(&mut self, desk: Desk) {
        if desk == Desk::Prompt && !grok::AVAILABLE {
            return;
        }
        if desk == Desk::Prompt && self.desk != Desk::Prompt {
            self.grok_back = self.desk;
        }
        #[cfg(target_os = "macos")]
        {
            // A relationship list covers a profile. Keep the profile's own
            // search or notification history until it is explicitly left.
            if desk != Desk::Connections && !(self.desk == Desk::Connections && desk == Desk::Feed)
            {
                self.inbox_navigation(desk);
                self.discovery_navigation(desk);
            }
            if desk != Desk::Connections && desk != Desk::Prompt {
                self.connections = Default::default();
            }
        }
        #[cfg(target_os = "macos")]
        if self.desk == Desk::Chat && desk != Desk::Chat {
            if !self.chat.can_leave() {
                self.notify("Send unconfirmed. Check the chat before sending again.");
            }
            self.chat = Default::default();
        }
        #[cfg(target_os = "macos")]
        if self.desk == Desk::Prompt && desk != Desk::Prompt {
            self.grok.disconnect();
        }
        if desk != Desk::Feed {
            self.x.updates = Default::default();
        }
        self.desk = desk;
        self.search_active = false;
        self.ctx.memory_mut(|m| m.stop_text_input());
        self.ctx.request_repaint();
    }
    pub(crate) fn leave_workspace(&mut self) {
        #[cfg(target_os = "macos")]
        if self.desk == Desk::Discover && self.return_to_post() {
            return;
        }
        #[cfg(target_os = "macos")]
        if self.desk == Desk::Inbox && self.activity.unwind
            || self.desk == Desk::Discover && self.discover.unwind
        {
            self.workspace(Desk::Feed);
            self.back();
            return;
        }
        let grok = self.desk == Desk::Prompt;
        self.workspace(if grok { self.grok_back } else { Desk::Feed });
        if grok
            && let Some(id) = self.grok.draft_id.take()
            && let Some(draft) = self.store.data.drafts.iter().find(|d| d.id == id).cloned()
        {
            self.edit(draft);
        }
    }
    pub(crate) fn ask_post(&mut self, p: &Post) {
        if !crate::grok::AVAILABLE {
            return;
        }
        self.close_dialog();
        self.grok.for_post(p);
        self.workspace(Desk::Prompt);
    }
    pub(crate) fn ask_thread(&mut self) {
        if !crate::grok::AVAILABLE {
            return;
        }
        self.close_dialog();
        self.grok.for_thread(&self.posts);
        self.workspace(Desk::Prompt);
    }
    pub(crate) fn ask_draft(&mut self, text: &str) {
        if !crate::grok::AVAILABLE {
            return;
        }
        let draft_id = (self.dialog == Dialog::Editor).then_some(self.draft.id);
        self.close_dialog();
        self.grok.for_draft(text);
        self.grok.draft_id = draft_id;
        self.workspace(Desk::Prompt);
    }
    pub(super) fn in_results_list(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            matches!(self.desk, Desk::Inbox | Desk::Discover)
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
    pub(super) fn discover_target(&mut self, path: &str) {
        if !self.signed_in() || !zitter_api::account::valid_path(path) {
            self.error = Some("This account or post is unavailable.".into());
            return;
        }
        if let Some((_, id)) = path.split_once("/status/") {
            // Preserve the validated author permalink. Only ID-only sources
            // need X to resolve /i/status/<id> to a canonical post.
            self.open_account(
                Pane::Thread {
                    id: id.to_owned(),
                    append: false,
                },
                Ok(format!("https://x.com{path}")),
            );
        } else if let Some(handle) = path
            .strip_prefix('/')
            .filter(|h| !h.contains('/') && *h != "home")
        {
            if handle.eq_ignore_ascii_case(&self.account.handle)
                && !self.in_results_list()
                && !self.in_connections()
                && !matches!(self.view, View::Thread | View::Results)
            {
                self.navigate(View::Profile);
            } else {
                self.open_account(
                    Pane::Author {
                        handle: handle.into(),
                        append: false,
                    },
                    Service::Profile.url(Some(handle)),
                );
            }
        }
    }
    pub(crate) fn service(&mut self, service: Service, post: Option<&Post>) {
        use Service::*;
        match service {
            Grok => return self.grok_action(grok::Command::Open),
            Bookmarks => return self.navigate(View::Saved),
            Drafts => return self.navigate(View::Drafts),
            Settings => {
                self.dialog = Dialog::Filters;
                return;
            }
            Analytics | PostAnalytics => return self.workspace(Desk::Analytics),
            Compose => return self.edit(self.new_draft()),
            Home => return self.choose_feed(View::Timeline),
            _ => {}
        }
        if !self.signed_in() {
            #[cfg(target_os = "macos")]
            {
                if !matches!(service, Profile | Post) {
                    self.launch = Launch::Service(service);
                }
                self.dialog = Dialog::Account;
            }
            #[cfg(not(target_os = "macos"))]
            {
                let target = post.filter(|p| reader::real(p)).map(|p| {
                    if service == Profile {
                        p.author.handle.as_str()
                    } else {
                        p.id.as_str()
                    }
                });
                self.open_browser_url(service.url(target));
            }
            return;
        }
        match service {
            #[cfg(target_os = "macos")]
            Chat => self.open_chat(),
            #[cfg(target_os = "macos")]
            Lists => self.open_lists(),
            #[cfg(target_os = "macos")]
            Notifications => self.open_inbox(),
            #[cfg(target_os = "macos")]
            Search | Explore => self.open_discover("", actions::SearchTab::Top),
            #[cfg(target_os = "macos")]
            People => self.open_discover("", actions::SearchTab::People),
            #[cfg(target_os = "macos")]
            Videos => self.open_discover("filter:videos", actions::SearchTab::Top),
            #[cfg(target_os = "macos")]
            Trending => self.open_trending(),
            Profile | Post => {
                let Some(p) = post.filter(|p| reader::real(p)) else {
                    self.error = Some("Select a real post first.".into());
                    return;
                };
                let path = if service == Profile {
                    format!("/{}", p.author.handle)
                } else {
                    format!("/{}/status/{}", p.author.handle, p.id)
                };
                self.discover_target(&path);
            }
            _ => self.notify("This feature needs an authorized X integration."),
        }
    }
    pub(crate) fn grok_action(&mut self, command: grok::Command) {
        if !crate::grok::AVAILABLE {
            return;
        }
        match command {
            #[cfg(target_os = "macos")]
            grok::Command::Prepare => self.prepare_grok(),
            #[cfg(target_os = "macos")]
            grok::Command::Send => self.send_grok(),
            grok::Command::Back => self.leave_workspace(),
            grok::Command::Open => self.workspace(Desk::Prompt),
            grok::Command::CopyAndOpen(prompt) if !prompt.trim().is_empty() => {
                self.ctx.copy_text(prompt);
                self.notify("Prompt copied");
            }
            grok::Command::CopyAndOpen(_) => {}
        }
    }
    pub(super) fn search_current_view(&mut self) {
        // AppKit dispatches Find through the same command as the palette.
        // Searching must never navigate away from an editor or a pending send.
        match self.desk {
            Desk::Feed => self.search_active = true,
            #[cfg(target_os = "macos")]
            Desk::Discover => self.find_discovery(),
            #[cfg(target_os = "macos")]
            Desk::Chat => self.find_chat(),
            #[cfg(target_os = "macos")]
            Desk::Inbox => self.find_notification(),
            #[cfg(target_os = "macos")]
            Desk::Connections => self.find_connection(),
            Desk::Prompt | Desk::Analytics => return,
        }
        self.ctx.request_repaint();
    }

    pub(crate) fn open_palette(&mut self) {
        self.ctx.memory_mut(|m| m.stop_text_input());
        self.palette.open();
        self.dialog = Dialog::Palette;
    }
    pub(crate) fn palette_action(&mut self, action: palette::Command) {
        use palette::Command::*;
        self.close_dialog();
        self.ctx.memory_mut(|m| m.stop_text_input());
        match action {
            Close => {}
            Navigate(view) => {
                self.focus = false;
                self.choose_feed(view)
            }
            Search => self.search_current_view(),
            Prompt => self.workspace(Desk::Prompt),
            NewFeed => {
                self.edit_index = None;
                self.edit_feed = Feed::default();
                self.dialog = Dialog::Feed;
            }
            Analytics => self.workspace(Desk::Analytics),
            Post => self.edit(self.new_draft()),
            Focus if self.desk == Desk::Feed => self.focus = !self.focus,
            Focus => (),
            Account => self.dialog = Dialog::Account,
            Settings => self.dialog = Dialog::Filters,
            Open(s) => self.service(s, None),
        }
    }
}

impl App {
    pub fn tool_rail(&mut self, ui: &mut Ui, x: f32, w: f32, h: f32) {
        let left = x + 22.;
        let inner = w - 44.;
        let end = left + inner;
        let top = if cfg!(target_os = "macos") { 36. } else { 20. };
        let launch = rect(left, top, inner, 41.);
        let response = hit(ui, launch);
        if response.hovered() {
            box_fill(ui, launch, 22, SIDE);
        }
        border(ui, launch, 22, STROKE);
        glyph(ui, pos2(left + 22., top + 20.), I::Command, 17., GREY);
        text(ui, left + 42., top + 20., "Commands", 15., false, GREY);
        text(
            ui,
            end - 64.,
            top + 20.,
            if cfg!(target_os = "macos") {
                "Cmd K"
            } else {
                "Ctrl K"
            },
            13.,
            true,
            GREY,
        );
        if response.clicked() {
            self.open_palette();
        }
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect(left, top + 60., inner, h - top - 60.))
                .id_salt("x-services"),
        );
        ScrollArea::vertical().show(&mut child, |ui| {
            let (bounds, _) = ui.allocate_exact_size(vec2(inner, 570.), Sense::hover());
            let y = bounds.top();
            let sx = left + 18.;
            let grok = self.desk == Desk::Prompt;
            let mut cy = y + 28.;
            text(
                ui,
                sx,
                cy,
                if grok {
                    "Use a bookmark"
                } else {
                    "About this report"
                },
                18.,
                true,
                INK,
            );
            if grok {
                cy += 24.;
                let mut picked = None;
                for post in self.store.data.saved.iter().take(3) {
                    let row = rect(left + 8., cy, inner - 16., 62.);
                    let resp = hit(ui, row).on_hover_text("Ask Grok about this bookmark");
                    if resp.hovered() {
                        box_fill(ui, row, 12, LIGHT);
                    }
                    avatar(
                        ui,
                        &mut self.media,
                        &post.author,
                        pos2(sx + 16., cy + 30.),
                        32.,
                    );
                    text(
                        ui,
                        sx + 44.,
                        cy + 19.,
                        elide(
                            ui,
                            &format!("@{}", post.author.handle),
                            14.,
                            true,
                            inner - 83.,
                        ),
                        14.,
                        true,
                        INK,
                    );
                    text(
                        ui,
                        sx + 44.,
                        cy + 41.,
                        elide(ui, &post.text.replace('\n', " "), 14., false, inner - 83.),
                        14.,
                        false,
                        GREY,
                    );
                    if resp.clicked() {
                        picked = Some(post.clone());
                    }
                    cy += 62.;
                }
                if let Some(post) = picked {
                    self.ask_post(&post);
                }
                if self.store.data.saved.is_empty() {
                    text(
                        ui,
                        sx,
                        cy + 13.,
                        "Bookmark a post to use it",
                        14.,
                        false,
                        GREY,
                    );
                    text(ui, sx, cy + 34., "as context here.", 14., false, GREY);
                    cy += 48.;
                }
                if !self.store.data.quick.trim().is_empty() {
                    if pill(
                        ui,
                        rect(sx, cy + 10., inner - 36., 34.),
                        "Use quick draft",
                        false,
                    ) {
                        self.ask_draft(&self.store.data.quick.clone());
                    }
                    cy += 50.;
                }
            } else {
                cy += 34.;
                let lines = if self.demo() {
                    [
                        "This sample uses fictional",
                        "posts and counts. Sign in",
                        "to measure your own posts.",
                    ]
                } else if self.signed_in() {
                    [
                        "Only loaded posts count.",
                        "Add visible posts from your",
                        "profile to expand the sample.",
                    ]
                } else {
                    [
                        "This report covers posts",
                        "from your loaded feed.",
                        "Some sources omit counts.",
                    ]
                };
                for label in lines {
                    text(ui, sx, cy, label, 14., false, GREY);
                    cy += 21.;
                }
                line(ui, sx, cy + 4., inner - 36.);
                cy += 30.;
                for label in [
                    "Select a bar to see posts",
                    "published that day. For more",
                    "detail, open X Analytics.",
                ] {
                    text(ui, sx, cy, label, 14., false, GREY);
                    cy += 21.;
                }
                if !self.signed_in() && cfg!(target_os = "macos") {
                    if pill(
                        ui,
                        rect(sx, cy + 6., inner - 36., 34.),
                        "Sign in to X",
                        false,
                    ) {
                        self.launch = Launch::Analytics;
                        self.dialog = Dialog::Account;
                    }
                    cy += 50.;
                }
            }
            border(ui, rect(left, y, inner, cy - y + 13.), 17, LINE);
            let y = cy + 32.;
            text(ui, sx, y + 27., "Shortcuts", 18., true, INK);
            let mut cy = y + 67.;
            for (icon, service) in [
                (I::Bell, Service::Notifications),
                (I::Compass, Service::Explore),
                (I::Bookmark, Service::Bookmarks),
                (I::FileText, Service::Drafts),
                if grok {
                    (I::ChartNoAxesColumn, Service::Analytics)
                } else {
                    (I::Sparkles, Service::Grok)
                },
            ] {
                if service == Service::Grok && !grok::AVAILABLE {
                    continue;
                }
                let r = rect(left + 8., cy - 19., inner - 16., 38.);
                let resp = hit(ui, r);
                if resp.hovered() {
                    box_fill(ui, r, 10, LIGHT);
                }
                glyph(ui, pos2(sx + 9., cy), icon, 17., GREY);
                text(ui, sx + 30., cy, service_title(service), 15., false, INK);
                glyph(ui, pos2(end - 28., cy), I::ChevronRight, 16., GREY);
                if resp.clicked() {
                    self.service(service, None);
                }
                cy += 41.;
            }
            border(ui, rect(left, y, inner, cy - y - 7.), 17, LINE);
        });
    }
}
