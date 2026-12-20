use super::*;
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use zitter_api::actions::Service;

mod live_alerts;

struct Art {
    rgba: ColorImage,
    png: Vec<u8>,
}
#[derive(Default)]
pub struct Preview {
    config: Option<(String, String, usize)>,
    render_after: Option<Instant>,
    texture: Option<TextureHandle>,
    bytes: Option<Vec<u8>>,
    error: Option<String>,
    rx: Option<ResultRx<Art>>,
}
impl Preview {
    pub fn texture(&self) -> Option<&TextureHandle> {
        self.texture.as_ref()
    }
    pub fn png(&self) -> Option<&[u8]> {
        self.bytes.as_deref()
    }
    fn refresh(&mut self, ctx: &Context, d: &Draft) {
        let config = (d.card.clone().unwrap_or_default(), d.brand.clone(), d.theme);
        if self.config.as_ref() != Some(&config) {
            self.config = Some(config.clone());
            self.render_after = Some(Instant::now() + Duration::from_millis(200));
            self.error = None;
            self.bytes = None;
            ctx.request_repaint_after(Duration::from_millis(205));
        }
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(res) => {
                    self.rx = None;
                    if self.render_after.is_none() {
                        match res {
                            Ok(art) => {
                                self.texture = Some(ctx.load_texture(
                                    "card",
                                    art.rgba,
                                    TextureOptions::LINEAR,
                                ));
                                self.bytes = Some(art.png);
                            }
                            Err(e) => {
                                self.error = Some(e);
                                self.texture = None;
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => {
                    self.rx = None;
                    self.error = Some("Unable to generate preview.".into());
                }
            }
        }
        if self.render_after.is_some_and(|t| Instant::now() >= t) {
            self.render_after = None;
            let (content, brand, theme) = config;
            if content.trim().is_empty() {
                self.texture = None;
                return;
            }
            self.rx = Some(worker(ctx, move || {
                let img = card::render(&content, &brand, theme)?;
                let mut png = Vec::new();
                PngEncoder::new(&mut png)
                    .write_image(&img, img.width(), img.height(), ExtendedColorType::Rgba8)
                    .map_err(|e| e.to_string())?;
                let small =
                    image::imageops::resize(&img, 960, 540, image::imageops::FilterType::Triangle);
                Ok(Art {
                    rgba: ColorImage::from_rgba_unmultiplied([960, 540], &small),
                    png,
                })
            }));
        }
    }
}

pub(super) fn row(ui: &mut Ui, h: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover())
        .0
}
pub(super) fn note(ui: &mut Ui, t: impl Into<String>) {
    ui.add(
        Label::new(
            RichText::new(t)
                .color(tone(ui, GREY))
                .font(font(14., false)),
        )
        .wrap(),
    );
}
pub(super) fn subtitle(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t).color(tone(ui, INK)).font(font(16., true)));
}
pub(super) fn divider(ui: &mut Ui) {
    let r = row(ui, 7.);
    line(ui, r.left(), r.center().y, r.width());
}
pub(super) fn command(ui: &mut Ui, i: I, label: &str) -> bool {
    let r = row(ui, 36.);
    let resp = hit(ui, r);
    if resp.hovered() {
        box_fill(ui, r, 10, LIGHT);
    }
    glyph(ui, pos2(r.left() + 17., r.center().y), i, 18., INK);
    text(ui, r.left() + 38., r.center().y, label, 15., false, INK);
    resp.clicked()
}
// AVKit sits above every egui layer. Use the clipped video rectangle,
// so a partly scrolled player only reserves its visible portion.
fn message_placement(
    screen: Rect,
    tile: Option<Rect>,
    measure: impl Fn(f32) -> Vec2,
) -> (Vec2, f32) {
    let width = 530_f32.min(screen.width() - 72.).max(1.);
    let default = (vec2(0., -24.), width);
    let Some(tile) = tile.filter(|r| r.intersects(screen)) else {
        return default;
    };
    let video = tile.intersect(screen).expand(12.);
    let size = measure(width);
    let original = Align2::CENTER_BOTTOM.anchor_size(screen.center_bottom() + default.0, size);
    if !original.intersects(video) {
        return default;
    }
    if video.top() - screen.top() >= size.y + 16. {
        return (vec2(0., video.top() - screen.bottom()), width);
    }
    // A tall player may leave more room to the side than above it.
    let left = video.left() - screen.left();
    let right = screen.right() - video.right();
    let space = left.max(right);
    let side_width = width.min(space - 48.);
    if side_width >= 96. && measure(side_width).y <= screen.height() - 40. {
        let offset = (screen.width() - space + 16.) * 0.5;
        return (
            vec2(if left > right { -offset } else { offset }, -24.),
            side_width,
        );
    }
    // If no full-width position fits, keep the message at the upper
    // edge where the timeline header leaves the most room.
    (vec2(0., (size.y + 8. - screen.height()).min(0.)), width)
}

fn disabled(ui: &Ui, r: Rect, label: &str) {
    box_fill(ui, r, (r.height() / 2.).ceil() as u8, LIGHT);
    centered(ui, r.center(), label, 15., true, DIM);
}

// A press belongs to the exact draft and action that received it, even
// when the next editor state places another button in the same spot.
fn editor_action(ui: &Ui, r: Rect, draft: &Draft, label: &str, enabled: bool) -> bool {
    if !enabled {
        disabled(ui, r, label);
        return false;
    }
    let target = draft
        .reference
        .as_ref()
        .map(|post| (&post.id, &post.author.handle));
    let id = ui
        .id()
        .with(("editor-action", draft.id, target, &draft.body, label));
    let response = ui
        .interact(r, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    box_fill(ui, r, 21, if response.hovered() { PRESSED } else { INK });
    centered(ui, r.center(), label, 15., true, WHITE);
    if response.has_focus() {
        border(ui, r.expand(2.), 23, INK);
    }
    response.clicked()
}
fn editor_field(ui: &mut Ui, id: &str, value: &mut String, placeholder: &str, h: f32) -> Response {
    let r = row(ui, h);
    field(ui, r, id, value, placeholder, if h > 45. { 3 } else { 1 })
}

pub(super) fn identity(ui: &mut Ui, media: &mut Media, account: &Author) -> Rect {
    let r = row(ui, 44.);
    avatar(ui, media, account, pos2(r.left() + 21., r.center().y), 42.);
    let name = elide(ui, &account.name, 16., true, r.width() - 160.);
    text(ui, r.left() + 54., r.top() + 12., name, 16., true, INK);
    text(
        ui,
        r.left() + 54.,
        r.bottom() - 11.,
        format!("@{}", account.handle),
        14.,
        false,
        GREY,
    );
    r
}

fn provider_tab(ui: &mut Ui, r: Rect, label: &str, selected: bool) -> bool {
    let response = hit(ui, r);
    if response.hovered() {
        box_fill(ui, r, 8, LIGHT);
    }
    centered(
        ui,
        r.center(),
        label,
        15.,
        selected,
        if selected { INK } else { GREY },
    );
    if selected {
        let width = ui
            .painter()
            .layout_no_wrap(label.into(), font(15., true), tone(ui, INK))
            .size()
            .x;
        box_fill(
            ui,
            rect(r.center().x - width / 2., r.bottom() - 3., width, 3.),
            2,
            INK,
        );
    }
    response.clicked()
}

fn length_indicator(ui: &Ui, r: Rect, count: usize) {
    let center = r.right_center() - vec2(10., 0.);
    ui.painter()
        .circle_stroke(center, 8.5, Stroke::new(2., tone(ui, LINE)));
    if count > 0 {
        let arc = std::f32::consts::TAU * count.min(280) as f32 / 280.;
        let points = (0..=36)
            .map(|i| {
                center + Vec2::angled(arc * i as f32 / 36. - std::f32::consts::FRAC_PI_2) * 8.5
            })
            .collect();
        ui.painter().add(Shape::line(
            points,
            Stroke::new(if count > 280 { 3. } else { 2. }, tone(ui, INK)),
        ));
    }
    ui.painter().text(
        center - vec2(19., 0.),
        Align2::RIGHT_CENTER,
        format!("{count} / 280"),
        font(14., false),
        tone(ui, if count > 280 { INK } else { GREY }),
    );
}

// Only the words being composed belong in the prompt. References and signatures stay private.
fn draft_context(draft: &Draft) -> String {
    let caption = draft.body.trim();
    let card = draft.card.as_deref().unwrap_or_default().trim();
    match (card, caption) {
        ("", body) => body.to_owned(),
        (content, "") => content.to_owned(),
        _ => format!("Card text\n{card}\n\nCaption\n{caption}"),
    }
}

fn download(bytes: &[u8]) -> Result<String, String> {
    use std::{fs::OpenOptions, io::Write};
    let home = directories::UserDirs::new().ok_or("Couldn't locate your home folder.")?;
    let dir = home.download_dir().unwrap_or_else(|| home.home_dir());
    let name = format!(
        "Zitter-{}.png",
        chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
    );
    let path = dir.join(name);
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)
        .and_then(|mut f| f.write_all(bytes))
        .map_err(|e| format!("Could not export the PNG. {e}"))?;
    Ok(format!("Saved {}", path.display()))
}

impl App {
    pub fn dialogs(&mut self, ctx: &Context) {
        let current = self.dialog;
        let (title, width) = match current {
            Dialog::None | Dialog::Palette => return,
            Dialog::Alerts => ("Desktop notifications", 442.),
            Dialog::More => ("More", 472.),
            Dialog::Forget => ("Sign out of Zitter?", 412.),
            Dialog::Keys => ("Keyboard shortcuts", 434.),
            Dialog::Account => (
                if self.signed_in() {
                    "Account"
                } else {
                    "Account and public feeds"
                },
                480.,
            ),
            Dialog::Filters => ("Settings", 448.),
            Dialog::Feed => (
                if self.edit_index.is_some() {
                    "Edit smart feed"
                } else {
                    "New smart feed"
                },
                455.,
            ),
            Dialog::Repost => {
                #[cfg(target_os = "macos")]
                if self.signed_in() {
                    (self.share_title(), 434.)
                } else {
                    ("Repost", 405.)
                }
                #[cfg(not(target_os = "macos"))]
                {
                    ("Repost", 405.)
                }
            }
            Dialog::PostMenu => ("Post", 510.),
            Dialog::Link => ("Link details", 466.),
            Dialog::Image => ("Image", (ctx.content_rect().width() - 140.).min(1100.)),
            Dialog::DeleteDraft => ("Delete draft?", 385.),
            Dialog::Editor => (
                if self.signed_in() && self.draft.publication_pending && !self.confirming {
                    "Check publication"
                } else if self.confirming && self.demo() {
                    "Review demo post"
                } else if self.draft.quote && self.draft.card.is_none() {
                    if self.confirming {
                        "Review quote"
                    } else {
                        "Quote"
                    }
                } else if self.can_publish_draft(&self.draft) && self.draft.card.is_none() {
                    if self.draft.reply {
                        "Reply"
                    } else if self.confirming {
                        "Review post"
                    } else {
                        "New post"
                    }
                } else if self.draft.reply {
                    "Draft reply"
                } else if self.draft.card.is_some() {
                    "Image card"
                } else {
                    "Draft"
                },
                536.,
            ),
        };
        let modal_id = Id::new(("modal", current as u8));
        #[cfg(target_os = "macos")]
        let can_close = current != Dialog::Editor
            || !self.draft.reply
            || self.review_stage() != manual::editor::Stage::Sending;
        #[cfg(not(target_os = "macos"))]
        let can_close = true;
        let visuals = &ctx.style().visuals;
        let scrim = if visuals.dark_mode {
            visuals.panel_fill.gamma_multiply(0.57)
        } else {
            visuals.text_color().gamma_multiply(0.32)
        };
        let height = ctx.content_rect().height();
        let max_body = (height - if self.error.is_some() { 188. } else { 138. }).max(120.);
        let modal = Modal::new(modal_id)
            .area(Modal::default_area(modal_id).default_size(vec2(width + 48., height - 40.)))
            .backdrop_color(scrim)
            .frame(Frame::NONE
                .fill(visuals.window_fill)
                .stroke(visuals.window_stroke)
                .shadow(visuals.popup_shadow)
                .corner_radius(21)
                .inner_margin(Margin { left: 24, right: 24, top: 12, bottom: 22 }))
            .show(ctx, |ui| {
                ui.set_width(width);
                let r = row(ui, 40.);
                text(ui, r.left(), r.center().y, title, 21., true, INK);
                if can_close && icon_button(ui, pos2(r.right() - 10., r.center().y), I::X, "Close (Esc)")
                {
                    self.close_dialog();
                    return;
                }
                line(ui, r.left() - 24., r.bottom() + 8., width + 48.);
                ui.add_space(18.);
                ScrollArea::vertical()
                    .min_scrolled_height(max_body)
                    .max_height(max_body)
                    .show(ui, |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = 8.;
                        match current {
                            Dialog::Keys => {
                                for (k, v) in [
                                    (if cfg!(target_os = "macos") { "Cmd K" } else { "Ctrl K" }, "Open the command palette"),
                                    (if cfg!(target_os = "macos") {"Cmd 1–9"}else{"Ctrl 1–9"}, "Open a sidebar destination"),
                                    #[cfg(target_os = "macos")]
                                    ("Opt Cmd 1 / 2", "For you / Following on Home"),
                                    #[cfg(target_os = "macos")]
                                    ("Cmd 0", "Open your X Lists"),
                                    (if cfg!(target_os = "macos") {"Cmd ,"}else{"Ctrl ,"}, "Settings"),
                                    ("N", "New draft"),
                                    ("/", "Search this view"),
                                    ("J  /  K", "Next or previous post"),
                                    #[cfg(target_os = "macos")]
                                    ("J at end", "Load older posts on Home"),
                                    #[cfg(target_os = "macos")]
                                    ("Pg↓ / Pg↑", "Scroll Home by one screen"),
                                    #[cfg(target_os = "macos")]
                                    ("U", "Open the selected author’s profile"),
                                    #[cfg(target_os = "macos")]
                                    ("V", "Play or stop selected video or GIF"),
                                    ("Enter", "Open selected post"),
                                    ("B", "Bookmark the selected post"),
                                    ("A", "Open analytics"),
                                    ("F", "Toggle focus mode"),
                                    ("R", "Refresh timeline or notifications"),
                                    ("Esc", "Close, clear search or leave focus mode"),
                                ] {
                                    let r = row(ui, 33.);
                                    let cap = rect(r.right() - 64., r.center().y - 14., 64., 28.);
                                    box_fill(ui, cap, 7, SIDE);
                                    border(ui, cap, 7, LINE);
                                    centered(ui, cap.center(), k, 13., true, INK);
                                    text(ui, r.left(), r.center().y, v, 15., false, BODY);
                                }
                            }
                            Dialog::Alerts => self.notification_settings(ui),
                            Dialog::More => self.more_menu(ui),
                            Dialog::Forget => {
                                note(ui, "This removes your X session from Zitter and stops alerts on this Mac. It leaves your other devices signed in.");
                                note(ui, if self.account.id.is_empty() && self.signed_in(){
                                    "X didn’t provide a numeric ID. Copy any drafts you need before signing out. You won’t be able to reopen this library."
                                }else{"Your local drafts and bookmarks stay on this Mac."});
                                let r=row(ui,42.);
                                if pill(ui,r,"Sign out",true){self.forget_login();return;}
                                let r=row(ui,42.);
                                if pill(ui,r,"Cancel",false){self.dialog=Dialog::Account;}
                            }
                            Dialog::Account => self.account_dialog(ui),
                            Dialog::Filters => self.settings(ui),
                            Dialog::Feed => self.feed_dialog(ui),
                            Dialog::Editor => self.composer(ui),
                            Dialog::Repost => {
                                #[cfg(target_os = "macos")]
                                if self.signed_in() {
                                    self.share_dialog(ui);
                                    return;
                                }
                                if let Some(post) = self.target.clone() {
                                    if reader::real(&post) || !self.demo() {
                                        note(ui, "Reposting is unavailable. You can copy the post link instead.");
                                        if let Ok(link) = actions::thread(&post.id)
                                            && command(ui, I::Copy, "Copy post link")
                                        {
                                            self.ctx.copy_text(link);
                                            self.notify("Post link copied");
                                            self.close_dialog();
                                        }
                                        return;
                                    }
                                    let verb=if self.reposted.contains(&post.id){"Undo repost"}else{"Repost"};
                                    note(ui, "Demo only");
                                    ui.label(format!(
                                        "@{}  {}",
                                        post.author.handle,
                                        clip(&post.text, 160)
                                    ));
                                    let r = row(ui, 40.);
                                    if pill(ui, r, verb, true) {
                                        self.react(&post, Reaction::Repost);
                                        self.close_dialog();
                                    }
                                }
                            }
                            Dialog::DeleteDraft => {
                                note(ui, clip(self.draft.title(), 160));
                                let r = row(ui, 39.);
                                if pill(ui, r, "Delete this draft", true) {
                                    self.store.data.drafts.retain(|d| d.id != self.draft.id);
                                    self.store.save();
                                    self.close_dialog();
                                }
                            }
                            Dialog::PostMenu => self.post_details(ui),
                            Dialog::Link => self.link_details(ui),
                            Dialog::Image => self.photo_dialog(ui),
                            Dialog::None | Dialog::Palette => {}
                        }
                    });
                if let Some(error) = &self.error {
                    ui.add_space(8.);
                    ui.colored_label(tone(ui, INK), error);
                }
            });
        if modal.should_close() && current == self.dialog {
            self.close_dialog();
        }
    }

    fn account_dialog(&mut self, ui: &mut Ui) {
        if self.requesting(Request::Connect) {
            ui.spinner();
            note(
                ui,
                "Loading public feeds. Some accounts can take 30 seconds or more.",
            );
            let r = row(ui, 40.);
            if pill(ui, r, "Cancel", false) {
                self.close_dialog();
            }
            return;
        }
        if self.login.clearing() {
            ui.spinner();
            note(ui, "Removing this Mac’s saved login…");
            return;
        }
        if let Some(error) = &self.login.fault {
            note(ui, error);
        }
        if self.login.erasing() {
            let r = row(ui, 42.);
            if pill(ui, r, "Retry removing login", true) {
                self.forget_login();
            }
            return;
        }
        if self.signed_in() {
            identity(ui, &mut self.media, &self.account);
            note(
                ui,
                if self.x.profile.is_some() {
                    "You’ll stay signed in on this Mac until you sign out or X expires your session."
                } else if self.account.id.is_empty() {
                    "Private session. Your login, local drafts and bookmarks last until you sign out or quit."
                } else {
                    "Private session. Your login ends when you sign out or quit. Local drafts and bookmarks stay on this Mac."
                },
            );
            divider(ui);
            if command(ui, I::UserRound, "My profile") {
                self.close_dialog();
                self.navigate(View::Profile);
                return;
            }
            if command(ui, I::Bell, "Desktop notifications") {
                self.show_alert_settings();
                return;
            }
            if command(ui, I::Settings, "Settings") {
                self.dialog = Dialog::Filters;
                return;
            }
            divider(ui);
            let r = row(ui, 41.);
            if pill(ui, r, "Sign out of Zitter", false) {
                self.dialog = Dialog::Forget;
            }
            return;
        }
        let browser = self.browser();
        if !browser && command(ui, I::BookOpen, "Local reading list") {
            self.enter_browser(Store::open("browser"));
            return;
        }
        if browser {
            if command(ui, I::Bell, "Desktop notifications") {
                self.show_alert_settings();
                return;
            }
            if command(ui, I::LogOut, "Leave reading list") {
                self.switch(None, demo_user(), Vec::new());
                return;
            }
        }
        divider(ui);
        #[cfg(target_os = "macos")]
        {
            let saved = self.login.profile().is_some();
            match self.launch {
                Launch::Service(s) => {
                    subtitle(ui, &format!("Sign in for {}", workspace::service_title(s)))
                }
                Launch::Alerts => subtitle(ui, "Sign in for desktop notifications"),
                _ => subtitle(ui, "Sign in inside Zitter"),
            }
            if saved {
                note(ui, "Verify your saved account and resume your timeline.");
            } else {
                note(
                    ui,
                    "Use an X password or Apple to load your Home timeline and check unread badges inside Zitter.",
                );
                if self.login.can_save() {
                    let r = row(ui, 34.);
                    toggle(
                        ui,
                        r,
                        "Stay signed in on this Mac",
                        I::LockKeyhole,
                        &mut self.login.remember,
                    );
                }
            }
            let r = row(ui, 44.);
            if pill(
                ui,
                r,
                if saved {
                    "Resume X session"
                } else {
                    "Sign in to X"
                },
                true,
            ) {
                self.begin_sign_in();
                return;
            }
            if saved && command(ui, I::Trash2, "Forget saved login") {
                self.close_dialog();
                self.dialog = Dialog::Forget;
                return;
            }
            divider(ui);
        }
        ui.label(
            RichText::new("Public feeds")
                .color(tone(ui, INK))
                .font(font(18., true)),
        );
        note(
            ui,
            "Read accounts without signing in. Zitter sends their handles to the provider you choose.",
        );
        let r = row(ui, 42.);
        line(ui, r.left(), r.bottom(), r.width());
        let w = r.width() / 2.;
        if provider_tab(
            ui,
            rect(r.left(), r.top(), w, r.height()),
            "FxTwitter · No key",
            !self.keyed,
        ) {
            self.keyed = false;
            self.api_key.zeroize();
        }
        if provider_tab(
            ui,
            rect(r.center().x, r.top(), w, r.height()),
            "TwitterAPI.io",
            self.keyed,
        ) {
            self.keyed = true;
        }
        ui.add_space(6.);
        subtitle(ui, "Accounts to follow here");
        editor_field(ui, "handles", &mut self.handles, "@ESA, @rustlang", 68.);
        note(
            ui,
            if browser && !self.keyed {
                "Enter up to eight public handles to refresh your reading list."
            } else {
                "Enter up to eight handles. The first account sets Profile and Mentions. This won’t change who you follow on X."
            },
        );
        if self.keyed {
            subtitle(ui, "TwitterAPI.io key");
            let r = row(ui, 42.);
            let id = ui.make_persistent_id("provider-key");
            let active = ui.memory(|m| m.has_focus(id));
            box_fill(ui, r, 10, SIDE);
            border(ui, r, 10, if active { INK } else { LINE });
            ui.place(
                r.shrink2(vec2(12., 6.)),
                TextEdit::singleline(&mut self.api_key)
                    .id(id)
                    .password(true)
                    .font(font(16., false))
                    .frame(false)
                    .margin(0)
                    .desired_width(f32::INFINITY)
                    .hint_text(
                        RichText::new("Provider key for this session").color(tone(ui, GREY)),
                    ),
            );
            note(
                ui,
                "Search, timelines and profiles may use paid credits. Pressing Enter on a search sends it to TwitterAPI.io. The key stays in memory.",
            );
        } else if !browser {
            note(
                ui,
                "FxTwitter shows cached public posts. Mentions come from these feeds. Open any post to read its conversation.",
            );
        }
        if !self.demo() {
            note(
                ui,
                "Switching to demo keeps your public feed bookmarks and drafts on this device.",
            );
        }
        let r = row(ui, 42.);
        if !self.demo() && pill(ui, rect(r.left(), r.top(), 140., 42.), "Use demo", false) {
            self.switch(None, demo_user(), Vec::new());
            return;
        }
        let w = if !self.demo() {
            r.width() - 153.
        } else {
            r.width()
        };
        if pill(
            ui,
            rect(r.right() - w, r.top(), w, 42.),
            "Load live feeds",
            true,
        ) {
            self.connect();
        }
        divider(ui);
        note(
            ui,
            if browser {
                "Use Paste posts on Home to add to your reading list."
            } else {
                "To read a thread without a key, paste an X post link into Search and press Enter."
            },
        );
    }
    fn settings(&mut self, ui: &mut Ui) {
        let r = row(ui, 36.);
        if toggle(ui, r, "Dark mode", I::Moon, &mut self.store.data.dark) {
            self.store.save();
            ui.ctx().request_repaint();
        }
        divider(ui);
        if command(ui, I::Bell, "Desktop notifications") {
            self.show_alert_settings();
            return;
        }
        divider(ui);
        #[cfg(target_os = "macos")]
        if self.signed_in() {
            self.script_settings(ui);
            if !self.signed_in() {
                return;
            }
            divider(ui);
        }
        subtitle(ui, "Timeline");
        #[cfg(target_os = "macos")]
        if self.signed_in() {
            let r = row(ui, 34.);
            if toggle(
                ui,
                r,
                "Autoplay GIFs",
                I::CirclePlay,
                &mut self.store.data.autoplay_gifs,
            ) {
                self.store.save();
                ui.ctx().request_repaint();
            }
        }
        if self.signed_in() {
            let r = row(ui, 34.);
            if toggle(
                ui,
                r,
                "Check for new posts on Home",
                I::RefreshCw,
                &mut self.store.data.check_home,
            ) {
                self.x.updates = Default::default();
                self.store.save();
            }
            note(
                ui,
                "Check every two minutes while you’re reading Home. New posts wait until you choose to show them.",
            );
        }
        let f = &mut self.store.data.filters;
        let mut changed = false;
        for (label, i, state) in [
            ("Hide reposts", I::Repeat2, &mut f.no_reposts),
            ("Hide replies", I::MessageCircle, &mut f.no_replies),
            ("Hide metrics", I::ChartNoAxesColumn, &mut f.no_metrics),
        ] {
            let r = row(ui, 34.);
            changed |= toggle(ui, r, label, i, state);
        }
        ui.add_space(4.);
        subtitle(ui, "Muted words and accounts");
        changed |=
            editor_field(ui, "mute", &mut f.muted, "Giveaway, spoilers, @handle", 68.).changed();
        note(
            ui,
            "Separate terms with commas. Filters apply on this device and leave your bookmarks intact.",
        );
        if changed {
            self.save_soon();
            self.reset_selection();
        }
        divider(ui);
        if command(
            ui,
            I::AtSign,
            if self.signed_in() {
                "Account"
            } else {
                "Account and public feeds"
            },
        ) {
            self.dialog = Dialog::Account;
        }
        if command(ui, I::Keyboard, "Keyboard shortcuts") {
            self.dialog = Dialog::Keys;
        }
        ui.add_space(4.);
        let r = row(ui, 42.);
        if pill(ui, r, "Done", true) {
            self.store.save();
            self.close_dialog();
        }
    }

    fn feed_dialog(&mut self, ui: &mut Ui) {
        note(
            ui,
            "Group posts from Home by topic or account. A post matches if it contains any of the terms below.",
        );
        subtitle(ui, "Name");
        editor_field(ui, "name", &mut self.edit_feed.name, "Photography", 40.);
        subtitle(ui, "Keywords or handles");
        editor_field(
            ui,
            "terms",
            &mut self.edit_feed.terms,
            "photo, lens, @terrain",
            73.,
        );
        note(ui, "Separate terms with commas. Matching ignores case.");
        let r = row(ui, 39.);
        let btn = rect(r.right() - 146., r.top(), 146., 39.);
        if self.edit_feed.name.trim().is_empty() || keywords(&self.edit_feed.terms).is_empty() {
            disabled(ui, btn, "Save feed");
        } else if pill(ui, btn, "Save feed", true) {
            let feeds = &mut self.store.data.feeds;
            let i = self.edit_index.unwrap_or(feeds.len());
            let mut f = std::mem::take(&mut self.edit_feed);
            f.name = f.name.trim().to_owned();
            if i == feeds.len() {
                feeds.push(f);
            } else {
                feeds[i] = f;
            }
            self.store.save();
            self.navigate(View::Feed(i));
            self.close_dialog();
        }
        if let Some(idx) = self.edit_index
            && pill(ui, rect(r.left(), r.top(), 125., 39.), "Remove feed", false)
        {
            self.store.data.feeds.remove(idx);
            self.store.save();
            self.navigate(View::Timeline);
            self.close_dialog();
        }
    }
    fn photo_dialog(&mut self, ui: &mut Ui) {
        if let Some(post) = self.target.as_ref() {
            photo_viewer::show(
                ui,
                &mut self.media,
                &mut self.photo,
                &post.photos,
                &post.photo_descriptions,
            );
        } else {
            let photos = self.profile_photos();
            if photos.is_empty() {
                self.close_dialog();
                return;
            }
            photo_viewer::show(ui, &mut self.media, &mut self.photo, &photos, &[]);
        }
    }
    fn post_details(&mut self, ui: &mut Ui) {
        let Some(post) = self.target.clone() else {
            return;
        };
        let r = row(ui, 45.);
        avatar(
            ui,
            &mut self.media,
            &post.author,
            pos2(r.left() + 20., r.center().y),
            40.,
        );
        text(
            ui,
            r.left() + 52.,
            r.top() + 12.,
            clip(&post.author.name, 36),
            16.5,
            true,
            INK,
        );
        text(
            ui,
            r.left() + 52.,
            r.bottom() - 11.,
            format!(
                "@{}  ·  {}",
                post.author.handle,
                post.created_at
                    .with_timezone(&chrono::Local)
                    .format("%b %-d, %Y at %-I:%M %p")
            ),
            14.,
            false,
            GREY,
        );
        ui.add(
            Label::new(
                RichText::new(&post.text)
                    .color(tone(ui, BODY))
                    .font(font(17., false)),
            )
            .selectable(true)
            .wrap(),
        );
        if !post.photos.is_empty() && command(ui, I::Image, "View image") {
            self.photo = 0;
            self.dialog = Dialog::Image;
        }
        if reader::real(&post) {
            if !self.browser()
                && let Ok(link) = actions::thread(&post.id)
                && command(ui, I::MessagesSquare, "Read conversation in Zitter")
            {
                self.close_dialog();
                self.lookup(link, false);
                return;
            }
            if let Ok(link) = actions::thread(&post.id)
                && command(ui, I::Link, "Copy post link")
            {
                self.ctx.copy_text(link);
                self.notify("Post link copied");
                self.close_dialog();
                return;
            }
            if !post.author.handle.is_empty()
                && command(ui, I::Search, "Filter this feed by author")
            {
                self.close_dialog();
                self.query = format!("@{}", post.author.handle);
                self.reset_selection();
                return;
            }
        }
        divider(ui);
        if crate::grok::AVAILABLE && command(ui, I::Sparkles, "Prepare a prompt about this post") {
            self.ask_post(&post);
            return;
        }
        if self.view == View::Thread
            && self.posts.iter().any(|p| p.id == post.id)
            && crate::grok::AVAILABLE
            && command(ui, I::MessagesSquare, "Prepare a prompt about this thread")
        {
            self.ask_thread();
            return;
        }
        if command(ui, I::Reply, "Draft a reply") {
            self.write_about(post.clone(), true);
        }
        if command(ui, I::FilePenLine, "Draft with this post as a reference") {
            self.write_about(post.clone(), false);
        }
        let label = if self.store.data.saved(&post.id) {
            "Remove local bookmark"
        } else {
            "Bookmark on this device"
        };
        if command(ui, I::Bookmark, label) {
            self.save_locally(&post);
            self.close_dialog();
            return;
        }
        #[cfg(target_os = "macos")]
        if self.allow_x_bookmarks()
            && reader::real(&post)
            && command(
                ui,
                I::Bookmark,
                if self.x_bookmarks.contains(&post.id) {
                    "Remove from X bookmarks"
                } else {
                    "Bookmark on X"
                },
            )
        {
            self.open_share_action(post, sharing::Kind::Bookmark);
            return;
        }
        if command(ui, I::Copy, "Copy post text") {
            self.ctx.copy_text(post.text.clone());
            self.notify("Post text copied");
            self.close_dialog();
        }
        if command(
            ui,
            I::VolumeX,
            &format!("Mute @{} locally", post.author.handle),
        ) {
            let muted = &mut self.store.data.filters.muted;
            if !muted.is_empty() {
                muted.push_str(", ");
            }
            muted.push_str(&format!("@{}", post.author.handle));
            self.store.save();
            self.close_dialog();
            self.notify("Account muted. Edit muted words in Settings.");
        }
    }
    fn composer(&mut self, ui: &mut Ui) {
        let demo = self.demo() && !self.draft.reference.as_ref().is_some_and(reader::real);
        let quote = self.draft.quote;
        let quoted_text = self
            .draft
            .reference
            .as_ref()
            .filter(|_| quote && !self.draft.reply)
            .and_then(|post| {
                zitter_api::manual::quote_text(
                    self.draft.body.trim(),
                    (&post.id, &post.author.handle),
                )
                .ok()
            });
        let quote_link = quoted_text
            .as_deref()
            .and_then(|s| s.rsplit_once('\n'))
            .map(|(_, url)| url);
        let user = if demo || self.signed_in() {
            identity(ui, &mut self.media, &self.account)
        } else {
            let user = row(ui, 38.);
            glyph(
                ui,
                pos2(user.left() + 12., user.center().y),
                I::FilePenLine,
                20.,
                GREY,
            );
            text(
                ui,
                user.left() + 35.,
                user.center().y,
                "Drafts",
                15.,
                true,
                INK,
            );
            user
        };
        let live = self.can_publish_draft(&self.draft)
            && self.draft.card.is_none()
            && (!quote || quote_link.is_some());
        #[cfg(target_os = "macos")]
        let previous_photo_count = self.photos.len();
        #[cfg(target_os = "macos")]
        if self.dialog == Dialog::Editor && !self.confirming && !self.draft.publication_pending {
            self.photo_input(ui);
        }
        #[cfg(target_os = "macos")]
        let attachments = self.photos.len() > 0 || self.photos.busy();
        #[cfg(not(target_os = "macos"))]
        let attachments = false;
        let status = if demo {
            "Demo only"
        } else if live && quote {
            "Quote"
        } else if live && self.draft.reply {
            "Reply"
        } else if live && attachments {
            "Photo post"
        } else if live {
            "Post"
        } else if self.signed_in() && self.x.profile.is_none() && self.account.id.is_empty() {
            "Temporary"
        } else {
            "Local draft"
        };
        ui.painter().text(
            user.right_center(),
            Align2::RIGHT_CENTER,
            status,
            font(14., false),
            tone(ui, GREY),
        );
        ui.add_space(4.);
        if let Some(parent) = &self.draft.reference {
            let lead = if quote {
                "Quoting"
            } else if self.draft.reply {
                "Replying to"
            } else {
                "Private reference from"
            };
            Frame::NONE
                .stroke(Stroke::new(1., tone(ui, LINE)))
                .corner_radius(14)
                .inner_margin(Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 4.;
                    ui.label(
                        RichText::new(format!("{lead} @{}", parent.author.handle))
                            .font(font(14., true))
                            .color(tone(ui, INK)),
                    );
                    if !parent.text.is_empty() {
                        note(ui, clip(&parent.text, 130));
                    }
                    if !self.confirming
                        && let Some(url) = quote_link
                    {
                        ui.add(
                            Label::new(
                                RichText::new(url)
                                    .font(font(13., false))
                                    .color(tone(ui, BODY)),
                            )
                            .selectable(true)
                            .wrap(),
                        );
                    }
                });
        }
        if quote && quote_link.is_none() {
            note(
                ui,
                "The original post is unavailable. Remove the quote to continue.",
            );
        } else if quote && !self.confirming {
            note(
                ui,
                "Your post will include this link. X decides whether to show a quote card.",
            );
        }
        let card = self.draft.card.is_some();
        let mut changed = false;
        #[cfg(target_os = "macos")]
        if (self.confirming || self.draft.publication_pending) && self.signed_in() {
            self.post_review(ui, quoted_text.as_deref());
            return;
        }
        #[cfg(target_os = "macos")]
        if self.signed_in() && !self.allow_draft(&self.draft) && !card {
            note(
                ui,
                if quote {
                    "To publish, turn on “Quote” in Settings → Access to X."
                } else if self.draft.reply {
                    "To publish, turn on “Reply” in Settings → Access to X."
                } else {
                    "To publish, turn on “Post” in Settings → Access to X."
                },
            );
        }
        if demo && self.confirming {
            if !self.draft.body.is_empty() {
                ui.add(
                    Label::new(
                        RichText::new(&self.draft.body)
                            .font(font(19., false))
                            .color(tone(ui, BODY)),
                    )
                    .wrap(),
                );
            }
            if let Some(t) = self.preview.texture() {
                let r = row(ui, ui.available_width() * 0.5625);
                image_at(ui, t, r, 12, false);
            }
            divider(ui);
            note(
                ui,
                "This post will appear only in your local demo timeline.",
            );
            let r = row(ui, 42.);
            if pill(ui, rect(r.left(), r.top(), 95., 42.), "Edit", false) {
                self.confirming = false;
            }
            if pill(
                ui,
                rect(r.right() - 155., r.top(), 155., 42.),
                "Post to demo",
                true,
            ) {
                self.publish();
            }
            return;
        }
        if let Some(content) = &mut self.draft.card {
            let input = editor_field(ui, "content", content, "Text on the card", 76.);
            if self.draft_focus {
                input.request_focus();
                self.draft_focus = false;
            }
            changed |= input.changed();
            let r = row(ui, 36.);
            let w = (r.width() - 16.) / 3.;
            for (idx, theme) in card::THEMES.iter().enumerate() {
                let item = rect(r.left() + (w + 8.) * idx as f32, r.top(), w, r.height());
                if pill(ui, item, theme, self.draft.theme == idx) {
                    self.draft.theme = idx;
                    changed = true;
                }
            }
            self.preview.refresh(ui.ctx(), &self.draft);
            let max_h =
                (ui.ctx().content_rect().height() * 0.31).min(ui.available_width() * 0.5625);
            let area = row(ui, max_h);
            let pic = Rect::from_center_size(area.center(), vec2(max_h / 0.5625, max_h));
            if let Some(t) = self.preview.texture() {
                image_at(ui, t, pic, 12, false);
            } else {
                box_fill(ui, pic, 12, SIDE);
                border(ui, pic, 12, LINE);
                centered(
                    ui,
                    pic.center(),
                    if self.preview.rx.is_some() || self.preview.render_after.is_some() {
                        "Rendering…"
                    } else {
                        "Write something to preview your card"
                    },
                    15.,
                    false,
                    GREY,
                );
            }
            if let Some(e) = &self.preview.error {
                ui.colored_label(tone(ui, INK), e);
            }
            let r = row(ui, 39.);
            let sign = rect(r.left(), r.top(), r.width() - 264., 39.);
            changed |= field(
                ui,
                sign,
                "brand",
                &mut self.draft.brand,
                "Optional signature",
                1,
            )
            .changed();
            let btn = rect(r.right() - 123., r.top(), 123., 39.);
            let copy = rect(sign.right() + 8., r.top(), 125., 39.);
            if let Some(png) = self.preview.png()
                && !changed
            {
                if pill(ui, copy, "Copy image", false) {
                    match image::load_from_memory(png) {
                        Ok(img) => {
                            self.ctx.copy_image(ColorImage::from_rgba_unmultiplied(
                                [img.width() as usize, img.height() as usize],
                                &img.into_rgba8(),
                            ));
                            self.notify("Image copied");
                        }
                        Err(_) => self.error = Some("Unable to copy this image.".into()),
                    }
                } else if pill(ui, btn, "Export PNG", false) {
                    match download(png) {
                        Ok(msg) => self.notify(msg),
                        Err(e) => self.error = Some(e),
                    }
                }
            } else {
                disabled(ui, copy, "Copy image");
                disabled(ui, btn, "Export PNG");
            }
        }
        let prompt = if card || attachments {
            "Optional caption"
        } else if quote {
            "Add your comment"
        } else if self.draft.reply {
            "Write your reply"
        } else {
            "What’s happening?"
        };
        let input = if card {
            editor_field(ui, "body", &mut self.draft.body, prompt, 64.)
        } else {
            let input_id = ui.make_persistent_id("body");
            ScrollArea::vertical()
                .id_salt("post-body")
                .max_height(150.)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::multiline(&mut self.draft.body)
                            .layouter(&mut crate::style::edit_layout(20.))
                            .id(input_id)
                            .font(font(20., false))
                            .text_color(tone(ui, BODY))
                            .frame(false)
                            .margin(0)
                            .desired_rows(if attachments { 3 } else { 6 })
                            .desired_width(f32::INFINITY)
                            .hint_text(RichText::new(prompt).color(tone(ui, GREY))),
                    )
                })
                .inner
        };
        changed |= input.changed();
        if self.draft_focus {
            input.request_focus();
            self.draft_focus = false;
        }
        #[cfg(target_os = "macos")]
        if attachments {
            self.photo_grid(ui, false);
        }
        let r = row(ui, 38.);
        line(ui, r.left(), r.top() - 4., r.width());
        let can_attach = live && !quote;
        #[cfg(target_os = "macos")]
        if can_attach {
            self.add_photo_button(ui, r);
        }
        let tools_width = if can_attach { 155. } else { 0. } + if attachments { 0. } else { 176. };
        let had_popup = Popup::is_any_open(ui.ctx());
        changed |= emoji_picker::button(
            ui,
            r.left_center() + vec2(tools_width + 20., 0.),
            input.id,
            &mut self.draft.body,
        );
        let count = if let Some(url) = quote_link {
            self.draft.body.trim().chars().count() + 1 + url.len()
        } else {
            self.draft.body.chars().count()
        };
        if !attachments {
            let btn = rect(
                r.left() + if can_attach { 155. } else { 0. },
                r.top(),
                176.,
                r.height(),
            );
            let resp = hit(ui, btn);
            if resp.hovered() {
                box_fill(ui, btn, 19, LIGHT);
            }
            glyph(
                ui,
                pos2(btn.left() + 16., btn.center().y),
                if card {
                    I::FileText
                } else if quote {
                    I::X
                } else {
                    I::ImagePlus
                },
                18.,
                INK,
            );
            text(
                ui,
                btn.left() + 34.,
                btn.center().y,
                if card {
                    "Convert to text"
                } else if quote {
                    "Remove quote"
                } else {
                    "Create image card"
                },
                15.,
                true,
                INK,
            );
            if resp.clicked() {
                if let Some(content) = self.draft.card.take() {
                    self.draft.body = format!("{}\n{}", self.draft.body, content)
                        .trim()
                        .to_owned();
                    self.preview = Default::default();
                } else if quote {
                    self.draft.quote = false;
                    self.draft.reference = None;
                    self.draft.reply = false;
                } else {
                    self.draft.card = Some(std::mem::take(&mut self.draft.body));
                }
                self.draft_focus = true;
                changed = true;
            }
        }
        #[cfg(target_os = "macos")]
        self.photo_permission(ui);
        length_indicator(ui, r, count);
        if changed {
            self.store.data.put(&self.draft);
            self.save_soon();
        }
        let popup = had_popup || Popup::is_any_open(ui.ctx());
        #[cfg(target_os = "macos")]
        if live && self.draft.reply && attachments {
            note(ui, "Reply uploads the attached photos to X.");
        }
        let r = row(ui, 41.);
        let prompt = rect(r.left(), r.top(), 128., 41.);
        let copy = rect(prompt.right() + 10., r.top(), 128., 41.);
        let save = rect(r.right() - 126., r.top(), 126., 41.);
        let copy_label = if card {
            "Copy caption"
        } else if quote {
            "Copy quote"
        } else {
            "Copy text"
        };
        if attachments {
            disabled(ui, prompt, "Grok prompt");
            if self.draft.body.trim().is_empty() {
                disabled(ui, save, "Save text");
            } else if pill(ui, save, "Save text", false) {
                self.store.data.put(&self.draft);
                self.store.save();
                self.draft_saved_notice();
                return;
            }
        } else if self.draft.is_empty() {
            disabled(ui, prompt, "Grok prompt");
            disabled(ui, save, "Save draft");
        } else if pill(ui, save, "Save draft", !demo && !live) {
            self.close_dialog();
            self.draft_saved_notice();
            return;
        } else if !crate::grok::AVAILABLE {
            disabled(ui, prompt, "Grok locked");
        } else if pill(ui, prompt, "Grok prompt", false) {
            self.ask_draft(&draft_context(&self.draft));
            return;
        }
        if self.draft.body.trim().is_empty() || quote && (changed || quoted_text.is_none()) {
            disabled(ui, copy, copy_label);
        } else if pill(ui, copy, copy_label, false) {
            self.ctx
                .copy_text(quoted_text.unwrap_or_else(|| self.draft.body.clone()));
            self.notify(if card {
                "Caption copied"
            } else if quote {
                "Comment and link copied"
            } else {
                "Text copied"
            });
        }
        #[cfg(target_os = "macos")]
        if live {
            let review = rect(
                copy.right() + 9.,
                r.top(),
                save.left() - copy.right() - 18.,
                41.,
            );
            let blocked = count > 280
                || self.photos.busy()
                || self.draft.body.trim().is_empty() && self.photos.len() == 0
                || changed;
            if self.draft.reply {
                let eligible = !blocked
                    && !popup
                    && previous_photo_count == self.photos.len()
                    && (!attachments || self.allow_photos())
                    && self.draft.reference.as_ref().is_some_and(|post| {
                        !post.author.handle.eq_ignore_ascii_case("i")
                            && zitter_api::account::valid_path(&format!(
                                "/{}/status/{}",
                                post.author.handle, post.id
                            ))
                    })
                    && !self
                        .draft
                        .body
                        .trim()
                        .replace("\r\n", "\n")
                        .chars()
                        .any(|c| c.is_control() && c != '\n')
                    && self.reply_button_ready();
                if editor_action(ui, review, &self.draft, "Reply", eligible) {
                    self.submit_reply();
                }
            } else if blocked {
                disabled(ui, review, "Review");
            } else if pill(ui, review, "Review", true) {
                self.start_review();
            }
        }
        #[cfg(target_os = "macos")]
        if card && self.can_publish_draft(&self.draft) && self.allow_photos() {
            let attach = rect(
                copy.right() + 9.,
                r.top(),
                save.left() - copy.right() - 18.,
                41.,
            );
            if let Some(png) = self.preview.png()
                && !changed
            {
                if pill(ui, attach, "Use in post", true) {
                    self.compose_card(png.to_vec());
                }
            } else {
                disabled(ui, attach, "Use in post");
            }
        }
        if demo {
            let review = rect(
                copy.right() + 10.,
                r.top(),
                save.left() - copy.right() - 20.,
                41.,
            );
            let blocked = self.draft.is_empty()
                || count > 280
                || self.draft.card.is_some() && self.preview.png().is_none()
                || changed;
            if self.draft.reply {
                if editor_action(
                    ui,
                    review,
                    &self.draft,
                    "Reply",
                    !blocked && !popup && self.draft.parent().is_some(),
                ) {
                    self.publish();
                }
            } else if blocked {
                disabled(ui, review, "Review demo");
            } else if pill(ui, review, "Review demo", true) {
                self.confirming = true;
            }
        }
    }
    #[cfg(target_os = "macos")]
    fn reply_progress(&mut self, ui: &mut Ui, stage: manual::editor::Stage) {
        use manual::editor::Stage::*;
        let caption = match stage {
            Inspecting => "Checking the post and your account…",
            Expandable | Opening => "Opening the reply field…",
            Ready | Preparing => "Preparing your reply on X…",
            Uploading => "Uploading and checking your photos…",
            Prepared => "Getting ready to send…",
            Sending => "Waiting for X to confirm your reply. Don’t send it again.",
            Failed if self.photos.len() > 0 => "Your photos stay here while this editor is open.",
            Failed => "Your reply is still in Drafts.",
        };
        note(ui, caption);
        let r = row(ui, 42.);
        if stage != Failed {
            Spinner::new().paint_at(
                ui,
                Rect::from_center_size(r.right_center() - vec2(16., 0.), Vec2::splat(19.)),
            );
        }
        let label = if stage == Failed {
            "Edit reply"
        } else {
            "Cancel"
        };
        if stage != Sending && pill(ui, rect(r.left(), r.top(), 112., 42.), label, false) {
            self.cancel_review();
            self.delay_reply_button();
            self.draft_focus = true;
        }
    }

    #[cfg(target_os = "macos")]
    fn post_review(&mut self, ui: &mut Ui, quoted_text: Option<&str>) {
        use manual::editor::Stage::*;
        let stage = self.review_stage();
        let photos = self.photos.len() > 0;
        if !self.draft.body.is_empty() {
            ui.add(
                Label::new(
                    RichText::new(quoted_text.unwrap_or(&self.draft.body))
                        .font(font(19., false))
                        .color(tone(ui, BODY)),
                )
                .wrap(),
            );
        }
        if photos {
            self.photo_grid(ui, true);
        }
        divider(ui);
        let reply = self.draft.reply;
        let quote = self.draft.quote;
        if self.draft.publication_pending && self.manual.editor.is_none() {
            if self.error.is_none() {
                subtitle(ui, "Publication unconfirmed");
            }
            note(
                ui,
                if reply {
                    "This reply may already be on X. Check your Replies before sending it again."
                } else {
                    "This post may already be on X. Check your Posts before sending it again."
                },
            );
            if photos {
                note(
                    ui,
                    "Leaving this editor removes the attached photos. Only the text stays in Drafts.",
                );
            }
            let r = row(ui, 42.);
            let check = rect(r.left(), r.top(), 210., 42.);
            let label = match (photos, reply) {
                (true, _) => "Close and check",
                (_, true) => "Check my replies",
                (_, false) => "Check my posts",
            };
            if !self.thread_session() || self.x.pane.is_some() || self.chat.protects_draft() {
                disabled(ui, check, label);
            } else if pill(ui, check, label, true) {
                self.close_dialog();
                self.check_my_publications(reply);
                return;
            }
            if pill(
                ui,
                rect(r.right() - 214., r.top(), 214., 42.),
                "I checked · Resume editing",
                false,
            ) {
                self.mark_publication_pending(false);
                if reply && !self.draft.is_empty() && self.store.error.is_some() {
                    self.draft.publication_pending = true;
                    self.store.data.put(&self.draft);
                    return;
                }
                self.cancel_review();
                if reply {
                    self.delay_reply_button();
                }
                self.draft_focus = true;
            }
            return;
        }
        if reply {
            self.reply_progress(ui, stage);
            return;
        }
        if quote {
            note(
                ui,
                "The post includes the link above. X may display it as a quote card.",
            );
        }
        let caption = match stage {
            Inspecting if quote => "Checking the original post and your account…",
            Inspecting | Expandable | Opening => "Checking your account and the composer…",
            Ready if photos => {
                "Prepare on X uploads these photos and any caption. X may retain uploads even if you cancel. You confirm publication separately."
            }
            Ready => {
                "Prepare on X sends this text to your signed-in X composer. You’ll still need to confirm before it goes live."
            }
            Preparing if photos => "Preparing photos on X…",
            Preparing => "Preparing this text on X…",
            Uploading => "Waiting for X to finish uploading and checking the photos…",
            Prepared if photos => "Publish these photos from the account above?",
            Prepared if quote => "Post this comment and link from the account above?",
            Prepared => "Post this text from the account above?",
            Sending => "Waiting for X to confirm. Don’t send this again.",
            Failed if photos => {
                "Your photos stay here while the editor is open. Nothing is retried automatically."
            }
            Failed => "Your draft is still here.",
        };
        note(ui, caption);
        let r = row(ui, 42.);
        if stage != Sending && pill(ui, rect(r.left(), r.top(), 107., 42.), "Edit", false) {
            self.cancel_review();
            self.error = None;
            self.draft_focus = true;
            return;
        }
        let button = rect(r.right() - 177., r.top(), 177., 42.);
        match stage {
            Ready | Prepared => {
                let label = match stage {
                    Ready => "Prepare on X",
                    _ if quote => "Post quote",
                    _ => "Post",
                };
                if editor_action(ui, button, &self.draft, label, self.may_continue_review()) {
                    if stage == Ready {
                        self.prepare_review();
                    } else {
                        self.send_review();
                    }
                }
            }
            Failed if photos => {}
            Failed => {
                if pill(ui, button, "Save draft", true) {
                    self.close_dialog();
                    self.draft_saved_notice();
                }
            }
            _ => Spinner::new().paint_at(
                ui,
                Rect::from_center_size(button.center(), Vec2::splat(19.)),
            ),
        }
    }

    pub fn messages(&mut self, ctx: &Context) {
        if self
            .toast
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.toast = None;
        }
        #[cfg(target_os = "macos")]
        if self.publication_notice(ctx) {
            return;
        }
        let error = self
            .store
            .error
            .as_ref()
            .or(self.error.as_ref().filter(|_| self.dialog == Dialog::None));
        let Some(msg) = error.or_else(|| self.toast.as_ref().map(|t| &t.0)) else {
            return;
        };
        #[cfg(target_os = "macos")]
        let tile = self
            .inline_video
            .as_ref()
            .and_then(|video| video.tile.map(|(_, visible)| visible));
        #[cfg(not(target_os = "macos"))]
        let tile = None;
        let (offset, width) = message_placement(ctx.content_rect(), tile, |width| {
            let icon = if error.is_some() { 28. } else { 0. };
            let text = ctx.fonts_mut(|fonts| {
                fonts.layout(msg.clone(), font(14., true), WHITE, (width - icon).max(1.))
            });
            vec2(text.size().x + icon + 32., text.size().y.max(26.) + 24.)
        });
        let mut dismiss = false;
        Area::new(Id::new("message"))
            .anchor(Align2::CENTER_BOTTOM, offset)
            .order(Order::Tooltip)
            .show(ctx, |ui| {
                let message = Frame::NONE
                    .fill(tone(ui, INK))
                    .corner_radius(20)
                    .inner_margin(Margin::symmetric(16, 11))
                    .shadow(ui.visuals().popup_shadow)
                    .show(ui, |ui| {
                        ui.set_max_width(width);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.;
                            if error.is_some() {
                                let (r, _) =
                                    ui.allocate_exact_size(Vec2::splat(18.), Sense::hover());
                                glyph(ui, r.center(), I::CircleAlert, 18., WHITE);
                            }
                            ui.add(
                                Label::new(
                                    RichText::new(msg)
                                        .color(tone(ui, WHITE))
                                        .font(font(14., true)),
                                )
                                .selectable(false)
                                .wrap(),
                            );
                        });
                    });
                dismiss = hit(ui, message.response.rect).clicked();
            });
        if dismiss {
            self.error = None;
            self.toast = None;
            self.store.error = None;
        }
    }
}

impl App {
    // Only the explicit Allow button may return a permission request. The
    // monitoring and delivery switches never ask the OS for access.
    fn mac_alert_access(&mut self, ui: &mut Ui, status: desktop_notifications::Status) -> bool {
        use desktop_notifications::Status;
        match status {
            Status::Authorized => {
                let r = row(ui, 34.);
                text(
                    ui,
                    r.left(),
                    r.center().y,
                    "Allowed on this Mac",
                    14.,
                    true,
                    INK,
                );
                let test = rect(r.right() - 192., r.top(), 192., r.height());
                if pill(ui, test, "Send test notification", false) {
                    let prefs = self.store.data.notices;
                    self.test_notification(
                        self.signed_in()
                            && prefs.enabled
                            && prefs.system
                            && prefs.sound
                            && !prefs.snoozed(),
                    );
                }
                if let Some(message) = self.alerts.preview_status {
                    note(ui, message);
                }
            }
            Status::NotDetermined => {
                let r = row(ui, 34.);
                text(
                    ui,
                    r.left(),
                    r.center().y,
                    "Permission required",
                    14.,
                    true,
                    INK,
                );
                return pill(
                    ui,
                    rect(r.right() - 164., r.top(), 164., r.height()),
                    "Allow on this Mac",
                    true,
                );
            }
            Status::Denied => {
                note(
                    ui,
                    "Allow notifications for Zitter in System Settings to use Notification Center.",
                );
                let r = row(ui, 34.);
                #[cfg(target_os = "macos")]
                if pill(
                    ui,
                    rect(r.left(), r.top(), 224., r.height()),
                    "Open notification settings",
                    true,
                ) {
                    self.open_notification_settings();
                }
                if pill(
                    ui,
                    rect(r.right() - 208., r.top(), 208., r.height()),
                    "Check permission again",
                    false,
                ) || ui.input(|i| i.events.contains(&Event::WindowFocused(true)))
                {
                    self.alerts.refresh();
                }
            }
            Status::Checking => {
                note(ui, "Checking macOS notification settings…");
                ui.ctx().request_repaint_after(Duration::from_millis(350));
            }
            Status::Unsupported => note(ui, "Open Zitter.app on macOS to use Notification Center."),
        }
        false
    }

    fn notification_settings(&mut self, ui: &mut Ui) {
        let status = self.alerts.status();
        if self.alert_options(ui, status)
            && let Some(center) = self.alerts.center.as_mut()
        {
            center.request();
        }
    }

    fn alert_options(&mut self, ui: &mut Ui, status: desktop_notifications::Status) -> bool {
        use desktop_notifications::Status;
        let previous = self.store.data.notices;
        let mut prefs = previous;
        ui.spacing_mut().item_spacing.y = 4.;
        if !self.signed_in() {
            let r = row(ui, 64.);
            box_fill(ui, r, 16, SIDE);
            border(ui, r, 16, LINE);
            brand(ui, pos2(r.left() + 28., r.center().y), 23.);
            text(
                ui,
                r.left() + 54.,
                r.top() + 21.,
                "Example banner",
                15.,
                true,
                INK,
            );
            let sample = prefs.example_activity(status);
            text(ui, r.left() + 54., r.top() + 43., sample, 14., false, GREY);
            let preview = rect(r.right() - 109., r.center().y - 17., 97., 34.);
            if pill(ui, preview, "Preview", false) {
                self.preview_banner();
                return false;
            }
            note(
                ui,
                "Preview stays in Zitter. Chat alerts never show message text.",
            );
            ui.add_space(4.);
            let r = row(ui, 40.);
            if pill(ui, r, "Sign in to set up alerts", true) {
                self.launch = Launch::Alerts;
                self.dialog = Dialog::Account;
                return false;
            }
            if cfg!(target_os = "macos") {
                divider(ui);
                subtitle(ui, "Test Mac notifications");
                note(
                    ui,
                    "You can test Notification Center without connecting an X account.",
                );
                let allow = self.mac_alert_access(ui, status);
                if let Some(e) = self.alerts.problem.as_deref() {
                    note(ui, e);
                }
                return allow;
            }
            return false;
        }

        if self.live_alerts(ui, status) {
            return false;
        }
        #[cfg(target_os = "macos")]
        self.muted_activity_options(ui);
        let r = row(ui, 32.);
        toggle(
            ui,
            r,
            "Monitor unread activity",
            I::Bell,
            &mut prefs.enabled,
        );
        if prefs.enabled {
            note(
                ui,
                "Badges update while Zitter is open, even with banners off.",
            );
            let r = row(ui, 32.);
            let half = (r.width() - 30.) / 2.;
            toggle(
                ui,
                rect(r.left(), r.top(), half, r.height()),
                "Activity on X",
                I::AtSign,
                &mut prefs.activity,
            );
            toggle(
                ui,
                rect(r.right() - half, r.top(), half, r.height()),
                "Chat",
                I::MessageCircle,
                &mut prefs.chat,
            );
            let r = row(ui, 32.);
            toggle(
                ui,
                r,
                "Show unread count in the Dock",
                I::LayoutDashboard,
                &mut prefs.dock,
            );
            divider(ui);

            let r = row(ui, 32.);
            toggle(ui, r, "In-app banners", I::PanelTop, &mut prefs.in_app);
            note(
                ui,
                "Show banners while Zitter is focused. No Mac permission needed.",
            );
            let r = row(ui, 32.);
            toggle(ui, r, "macOS notifications", I::Monitor, &mut prefs.system);
            if prefs.system {
                note(
                    ui,
                    if prefs.in_app {
                        "Use Notification Center when Zitter is in the background."
                    } else {
                        "Send alerts through Notification Center."
                    },
                );
            }
        } else {
            note(
                ui,
                "In-app banners and unread badges work without Mac permission.",
            );
            divider(ui);
            subtitle(ui, "Test Mac notifications");
            note(ui, "Testing Notification Center leaves monitoring off.");
        }

        let mut allow = false;
        if prefs.system || !prefs.enabled {
            allow = ui
                .push_id("mac-alert-access", |ui| self.mac_alert_access(ui, status))
                .inner;
            if self.preview_pending && self.check_session {
                note(
                    ui,
                    "Zitter will send a silent test after permission is granted. Close this window to skip it.",
                );
            }
        }
        if prefs.enabled {
            if prefs.in_app || prefs.system || prefs.snoozed() {
                let r = row(ui, 34.);
                let cy = r.center().y;
                glyph(ui, pos2(r.left() + 9., cy), I::BellOff, 17., GREY);
                if prefs.snoozed() {
                    let until = i64::try_from(prefs.snoozed_until)
                        .ok()
                        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                        .map(|t| {
                            format!(
                                "Muted until {}",
                                t.with_timezone(&chrono::Local).format("%-I:%M %p")
                            )
                        })
                        .unwrap_or_else(|| "Banners muted".to_string());
                    text(ui, r.left() + 28., cy, until, 15., false, BODY);
                    if pill(
                        ui,
                        rect(r.right() - 92., r.top(), 92., r.height()),
                        "Resume",
                        true,
                    ) {
                        prefs.snooze(0);
                    }
                    ui.ctx().request_repaint_after(Duration::from_secs(30));
                } else {
                    text(
                        ui,
                        r.left() + 28.,
                        cy,
                        "Mute banners and sound",
                        15.,
                        false,
                        BODY,
                    );
                    for (i, (label, minutes)) in
                        [("1 hour", 60), ("8 hours", 480)].into_iter().enumerate()
                    {
                        let button =
                            rect(r.right() - 172. + 90. * i as f32, r.top(), 82., r.height());
                        if pill(ui, button, label, false) {
                            prefs.snooze(minutes);
                        }
                    }
                }
            }
            if prefs.system && status == Status::Authorized {
                let r = row(ui, 32.);
                toggle(
                    ui,
                    r,
                    "Play a sound for Mac alerts",
                    I::Volume2,
                    &mut prefs.sound,
                );
            }
            if prefs.in_app || prefs.system {
                divider(ui);
                let r = row(ui, 32.);
                toggle(
                    ui,
                    r,
                    "Hide counts and details in banners",
                    I::LockKeyhole,
                    &mut prefs.hide_counts,
                );
            }
            if prefs.activity && !prefs.hide_counts {
                if prefs.system && status == Status::Authorized {
                    let r = row(ui, 32.);
                    if toggle(
                        ui,
                        r,
                        "Show names and activity",
                        I::UserRound,
                        &mut prefs.activity_details,
                    ) && !prefs.activity_details
                    {
                        prefs.post_preview = false;
                    }
                    if prefs.activity_details {
                        let r = row(ui, 32.);
                        toggle(
                            ui,
                            r,
                            "Include post text",
                            I::FileText,
                            &mut prefs.post_preview,
                        );
                    }
                    note(
                        ui,
                        "For details, Zitter checks X Notifications at startup and when unread counts rise, at most once every five minutes. X may mark items as read. Names and post text can appear on the lock screen.",
                    );
                } else if prefs.activity_details {
                    note(
                        ui,
                        "Mac banner details are paused until macOS notifications are on and allowed.",
                    );
                }
                #[cfg(target_os = "macos")]
                if prefs.in_app
                    && !(prefs.system && prefs.activity_details && status == Status::Authorized)
                {
                    let r = row(ui, 32.);
                    toggle(
                        ui,
                        r,
                        "Show names in Zitter",
                        I::UserRound,
                        &mut prefs.window_names,
                    );
                    note(
                        ui,
                        "Show names and actions only in the active window. Zitter checks X Notifications once, then when unread counts rise, at most once every five minutes. X may mark items as read.",
                    );
                }
            }
            divider(ui);
            if !prefs.activity && !prefs.chat {
                note(ui, "Select an activity type to update badges and alerts.");
            } else if let Some(error) = &self.alerts.problem {
                note(ui, error);
            }
        }
        if previous != prefs {
            self.store.data.notices = prefs;
            self.alerts.preferences_changed(previous, prefs);
            self.store.save();
            ui.ctx().request_repaint();
        }
        let r = row(ui, 38.);
        if pill(
            ui,
            rect(r.right() - 100., r.top(), 100., r.height()),
            "Done",
            true,
        ) {
            self.close_dialog();
        }
        allow
    }

    fn more_menu(&mut self, ui: &mut Ui) {
        use palette::Command::*;
        let signed = self.signed_in();
        let mut action = None;
        subtitle(ui, "Library");
        ui.columns(2, |cols| {
            for (index, (icon, label, target)) in [
                (I::FilePenLine, "Drafts", Navigate(View::Drafts)),
                (I::Bookmark, "Bookmarks", Navigate(View::Saved)),
                (I::Search, "Search this view", Search),
                (I::Plus, "New smart feed", NewFeed),
                (I::ChartNoAxesColumn, "Analytics", Analytics),
            ]
            .into_iter()
            .enumerate()
            {
                if command(&mut cols[index % 2], icon, label) {
                    action = Some(target);
                }
            }
        });
        if signed {
            divider(ui);
            subtitle(ui, "Activity");
            ui.columns(2, |cols| {
                for (index, (icon, label, target)) in [
                    (I::Bell, "Notifications", Open(Service::Notifications)),
                    (I::MessageCircle, "Chat", Open(Service::Chat)),
                    (I::AtSign, "Mentions", Navigate(View::Mentions)),
                    (I::Compass, "Explore", Open(Service::Explore)),
                    (I::List, "Lists", Open(Service::Lists)),
                ]
                .into_iter()
                .enumerate()
                {
                    if command(&mut cols[index % 2], icon, label) {
                        action = Some(target);
                    }
                }
            });
        }
        divider(ui);
        ui.columns(2, |cols| {
            if command(&mut cols[0], I::Settings, "Settings") {
                action = Some(Settings);
            }
            if command(&mut cols[1], I::CircleUserRound, "Account") {
                action = Some(Account);
            }
            if command(&mut cols[0], I::Bell, "Desktop notifications") {
                self.show_alert_settings();
            }
            if command(&mut cols[1], I::Keyboard, "Keyboard shortcuts") {
                self.dialog = Dialog::Keys;
            }
        });
        if let Some(action) = action {
            self.palette_action(action);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use desktop_notifications::Status;

    #[test]
    fn messages_move_only_when_the_visible_player_would_cover_them() {
        let screen = rect(0., 0., 1280., 800.);
        let size = |_| vec2(220., 50.);
        for tile in [
            None,
            Some(rect(400., 80., 540., 320.)),
            Some(rect(16., 700., 320., 100.)),
        ] {
            assert_eq!(
                message_placement(screen, tile, size),
                (vec2(0., -24.), 530.)
            );
        }
        let player = rect(410., 530., 500., 270.);
        let (offset, width) = message_placement(screen, Some(player), size);
        let toast = Align2::CENTER_BOTTOM.anchor_size(screen.center_bottom() + offset, size(width));
        assert_eq!(toast.bottom(), player.top() - 12.);
        assert!(screen.contains_rect(toast));
    }

    #[test]
    fn a_long_error_wraps_beside_a_tall_player_on_either_side() {
        let screen = rect(12., 24., 700., 600.);
        let size = |width: f32| vec2(width + 32., (1600. / width).ceil() * 18. + 24.);
        for left in [25., 237.] {
            let player = rect(left, 90., 460., 530.);
            let (offset, width) = message_placement(screen, Some(player), size);
            let toast =
                Align2::CENTER_BOTTOM.anchor_size(screen.center_bottom() + offset, size(width));
            assert!(screen.contains_rect(toast));
            assert!(!player.intersects(toast));
            assert!(width < 530.);
        }
    }

    fn alert_fixture() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.dialog = Dialog::Alerts;
        app.session = Session::SignedIn;
        app
    }

    // Render only the native form with a synthetic permission status. Tests
    // receive the intent to request access, never an actual macOS center.
    fn options(app: &mut App, status: Status, events: Vec<Event>) -> (HashMap<String, Rect>, bool) {
        let mut allow = false;
        let area = rect(0., 0., 442., 1000.);
        let input = RawInput {
            screen_rect: Some(area),
            events,
            ..Default::default()
        };
        let output = app.ctx.clone().run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                allow |= app.alert_options(ui, status);
            });
        });
        assert!(app.alerts.center.is_none() && app.browser_requests.is_empty());
        assert!(output.platform_output.commands.is_empty());
        let labels = output
            .shapes
            .into_iter()
            .filter_map(|item| match item.shape {
                Shape::Text(text) => {
                    let r = text.visual_bounding_rect();
                    assert!(area.expand(1.).contains_rect(r), "{r:?}");
                    Some((text.galley.text().to_string(), r))
                }
                _ => None,
            })
            .collect();
        (labels, allow)
    }

    fn press_option(app: &mut App, status: Status, label: &str) -> bool {
        let (labels, allow) = options(app, status, vec![]);
        assert!(!allow);
        let pos = labels[label].center();
        assert!(!options(app, status, vec![Event::PointerMoved(pos)]).1);
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert!(!options(app, status, vec![press(true)]).1);
        options(app, status, vec![press(false)]).1
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn unmute_is_available_with_monitoring_off_and_needs_no_mac_permission() {
        let mut app = alert_fixture();
        let status = Status::NotDetermined;
        let prefs = app.store.data.notices;
        app.ctx.style_mut(|style| style.animation_time = 0.);
        app.account.handle = "reader".into();
        app.mute_activity("Ada");
        assert!(!press_option(&mut app, status, "Muted accounts (1)"));
        let (labels, _) = options(&mut app, status, vec![]);
        assert!(labels.contains_key("@Ada"));
        assert!(!press_option(&mut app, status, "Unmute"));
        assert!(app.store.data.muted_activity.is_empty());
        assert!(app.store.data.notices == prefs);
    }

    #[test]
    fn monitoring_and_banner_switches_never_request_mac_permission() {
        let mut app = alert_fixture();
        let status = Status::NotDetermined;
        assert!(!app.store.data.notices.enabled);
        assert!(!press_option(&mut app, status, "Monitor unread activity"));
        let (labels, _) = options(&mut app, status, vec![]);
        for label in [
            "Monitor unread activity",
            "Activity on X",
            "Chat",
            "In-app banners",
            "macOS notifications",
            "Allow on this Mac",
            "1 hour",
            "8 hours",
        ] {
            // All primary controls are above the fold even at 700 by 600.
            assert!(labels[label].bottom() < 462., "{label} {:?}", labels[label]);
        }
        assert!(!press_option(&mut app, status, "macOS notifications"));
        let prefs = app.store.data.notices;
        assert!(prefs.enabled && prefs.in_app && !prefs.system);
        let (labels, _) = options(&mut app, status, vec![]);
        assert!(!labels.contains_key("Allow on this Mac"));
        assert!(!press_option(&mut app, status, "In-app banners"));
        let prefs = app.store.data.notices;
        assert!(prefs.enabled && !prefs.in_app && !prefs.system && prefs.dock);
        assert!(!press_option(&mut app, status, "macOS notifications"));
        let before = app.store.data.notices;
        assert!(press_option(&mut app, status, "Allow on this Mac"));
        assert!(before == app.store.data.notices);
    }

    #[test]
    fn notification_switches_and_mute_controls_fit_the_smallest_window() {
        let mut app = alert_fixture();
        app.store.data.notices.enabled = true;
        let screen = rect(0., 0., 700., 600.);
        let ctx = app.ctx.clone();
        let draw = |app: &mut App| {
            ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| app.dialogs(ctx),
            )
        };
        // Let the modal measure its contents before inspecting the visible clip.
        let _ = draw(&mut app);
        let frame = draw(&mut app);
        for name in [
            "Notifications",
            "Chat inbox",
            "Monitor unread activity",
            "In-app banners",
            "macOS notifications",
            "1 hour",
            "8 hours",
        ] {
            assert!(
                frame.shapes.iter().any(|s| {
                    matches!(&s.shape, Shape::Text(t) if t.galley.text() == name
                    && screen.intersect(s.clip_rect).contains_rect(t.visual_bounding_rect()))
                }),
                "{name}"
            );
        }
    }

    #[test]
    fn mute_and_resume_leave_unread_preferences_unchanged() {
        let mut app = alert_fixture();
        app.store.data.notices.enabled = true;
        let before = app.store.data.notices;
        for (label, hours) in [("1 hour", 1), ("8 hours", 8)] {
            let now = Utc::now().timestamp() as u64;
            assert!(!press_option(&mut app, Status::Denied, label));
            let prefs = app.store.data.notices;
            assert!(prefs.snoozed() && prefs.enabled && prefs.dock && prefs.chat && prefs.activity);
            let elapsed = Utc::now().timestamp() as u64 - now;
            let expected = now + hours * 3600;
            assert!((expected..=expected + elapsed).contains(&prefs.snoozed_until));
            assert!(!press_option(&mut app, Status::Denied, "Resume"));
            assert!(before == app.store.data.notices);
        }
    }

    #[test]
    fn detailed_delivery_requires_mac_access_and_respects_privacy_switches() {
        let mut app = alert_fixture();
        app.store.data.notices.enabled = true;
        let allowed = Status::Authorized;
        assert!(!press_option(&mut app, allowed, "Show names and activity"));
        assert!(!press_option(&mut app, allowed, "Include post text"));
        assert!(
            app.store.data.notices.system_details(allowed) && app.store.data.notices.post_preview
        );
        assert!(
            !options(&mut app, allowed, vec![])
                .0
                .contains_key("Example banner")
        );
        for status in [
            Status::Denied,
            Status::NotDetermined,
            Status::Checking,
            Status::Unsupported,
        ] {
            let (labels, allow) = options(&mut app, status, vec![]);
            assert!(!allow && !app.store.data.notices.system_details(status));
            assert!(!labels.contains_key("Show names and activity"));
        }
        assert!(!press_option(
            &mut app,
            allowed,
            "Hide counts and details in banners"
        ));
        let (labels, _) = options(&mut app, allowed, vec![]);
        assert!(labels.contains_key("Counts hidden"));
        assert!(!app.store.data.notices.system_details(allowed));
        assert!(!press_option(
            &mut app,
            allowed,
            "Hide counts and details in banners"
        ));
        assert!(!press_option(&mut app, allowed, "macOS notifications"));
        let (labels, _) = options(&mut app, allowed, vec![]);
        assert!(!labels.contains_key("Show names and activity"));
        assert!(!app.store.data.notices.system_details(allowed) && app.store.data.notices.in_app);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn local_names_are_opt_in_and_never_grant_mac_permission_or_post_preview() {
        let mut app = alert_fixture();
        let denied = Status::Denied;
        app.store.data.notices.enabled = true;
        let (initial, allow) = options(&mut app, denied, vec![]);
        assert!(!allow && initial.contains_key("Show names in Zitter"));
        assert!(initial.contains_key("Waiting for Home") && !app.store.data.notices.window_names);
        assert!(!press_option(&mut app, denied, "Show names in Zitter"));
        let after = app.store.data.notices;
        assert!(after.window_names && !after.activity_details && !after.post_preview);
        assert!(!after.system_details(Status::Authorized));
        let (labels, allow) = options(&mut app, denied, vec![]);
        assert!(!allow && labels.contains_key("Mac alerts blocked") && after.detailed());
        assert!(!labels.contains_key("Include post text"));
        assert!(!press_option(&mut app, denied, "macOS notifications"));
        assert!(app.store.data.notices.detailed());
        assert!(!press_option(&mut app, denied, "In-app banners"));
        let (labels, _) = options(&mut app, denied, vec![]);
        assert!(!app.store.data.notices.detailed() && !labels.contains_key("Show names in Zitter"));
        assert!(app.alerts.center.is_none());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_live_summary_opens_only_the_selected_native_inbox() {
        for (label, target) in [("Chat inbox", Desk::Chat), ("Notifications", Desk::Inbox)] {
            let mut app = alert_fixture();
            app.account.handle = "reader".into();
            app.login.grant_for_test(false);
            app.store.data.notices.enabled = true;
            let prefs = app.store.data.notices;
            assert!(!press_option(&mut app, Status::Denied, label));
            assert!(app.desk == target && app.dialog == Dialog::None);
            assert!(app.store.data.notices == prefs && app.x.pane.is_none());
            assert!(app.browser_requests.is_empty());
        }
    }

    #[test]
    fn account_settings_show_only_observed_counts_and_never_trigger_a_visit() {
        use zitter_api::alerts::{Badge, Snapshot};
        let mut app = alert_fixture();
        app.account.handle = "reader".into();
        app.account.id.clear();
        let (off, _) = options(&mut app, Status::Denied, vec![]);
        assert!(off.contains_key("Monitoring off") && !off.contains_key("Preview"));
        app.store.data.notices.enabled = true;
        let (waiting, _) = options(&mut app, Status::Denied, vec![]);
        assert!(waiting.contains_key("Checking…") && !waiting.contains_key("All clear"));
        app.receive_badges(
            Snapshot {
                handle: "reader".into(),
                owner_id: None,
                notifications: Some(Badge::Count(0)),
                chat: Some(Badge::AtLeast(9)),
            },
            true,
        )
        .unwrap();
        let (active, _) = options(&mut app, Status::Denied, vec![]);
        for label in [
            "All clear",
            "9+ unread",
            "Mac alerts blocked",
            "Checked just now",
        ] {
            assert!(active.contains_key(label), "{label}");
        }
        app.store.data.notices.hide_counts = true;
        let (hidden, _) = options(&mut app, Status::Authorized, vec![]);
        assert!(hidden.contains_key("Counts hidden") && !hidden.contains_key("9+ unread"));
        app.alerts.suspend();
        let (paused, _) = options(&mut app, Status::Denied, vec![]);
        assert!(paused.contains_key("Account check needed") && !paused.contains_key("9+ unread"));
        assert!(app.x.pane.is_none());
        #[cfg(target_os = "macos")]
        assert!(!app.inbox_busy());
    }

    #[test]
    fn demo_preview_stays_local_and_does_not_enable_monitoring() {
        let mut app = alert_fixture();
        app.session = Session::Demo;
        let before = app.store.data.notices;
        assert!(!press_option(&mut app, Status::NotDetermined, "Preview"));
        assert!(app.dialog == Dialog::None);
        assert!(before == app.store.data.notices && !before.enabled);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn notification_recovery_controls_follow_mac_permission() {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        let mut render = |status| {
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(rect(0., 0., 458., 300.)),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| app.mac_alert_access(ui, status));
                },
            );
            assert!(out.platform_output.commands.is_empty());
            out.shapes
                .into_iter()
                .filter_map(|item| match item.shape {
                    Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        let denied = render(Status::Denied);
        assert!(denied.contains("Open notification settings"));
        assert!(denied.contains("Check permission again"));
        assert!(!denied.contains("Send test notification"));
        let allowed = render(Status::Authorized);
        assert!(allowed.contains("Send test notification"));
        assert!(!allowed.contains("Open notification settings"));
        assert!(render(Status::NotDetermined).contains("Allow on this Mac"));
        assert!(!app.store.data.notices.enabled && app.browser_requests.is_empty());
    }

    fn reply_editor(session: Session) -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = session;
        app.account.id.clear();
        let mut draft = Draft::blank("Private card signature".into());
        let mut parent = examples()[0].clone();
        if !app.demo() {
            parent.id = "123456".into();
        }
        app.posts = vec![parent.clone()];
        draft.reference = Some(parent);
        draft.reply = true;
        draft.body = "Thanks for sharing this.".into();
        app.edit(draft);
        app
    }

    fn editor_click(app: &mut App, label: &str) -> Vec<OutputCommand> {
        let frame = |app: &mut App, events| {
            app.ctx.clone().run(
                RawInput {
                    screen_rect: Some(rect(0., 0., 960., 800.)),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| app.dialogs(ctx),
            )
        };
        frame(app, vec![]);
        let mut pos = None;
        for shape in frame(app, vec![]).shapes {
            if let Shape::Text(text) = shape.shape {
                assert!(!matches!(
                    text.galley.text(),
                    "Review post"
                        | "Open composer"
                        | "Post to demo"
                        | "Review demo"
                        | "Review reply"
                        | "Prepare on X"
                        | "Open reply field"
                ));
                if text.galley.text() == label {
                    pos = Some(text.visual_bounding_rect().center());
                }
            }
        }
        let pos = pos.expect("visible draft action");
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(app, vec![Event::PointerMoved(pos)]);
        frame(app, vec![button(true)]);
        frame(app, vec![button(false)]).platform_output.commands
    }

    #[test]
    fn demo_reply_sends_once_to_its_local_parent_without_a_review() {
        let mut app = reply_editor(Session::Demo);
        let before = app.posts[0].replies;
        let draft = app.draft.clone();
        for invalid in [" ".to_owned(), "a".repeat(281)] {
            app.draft.body = invalid;
            assert!(editor_click(&mut app, "Reply").is_empty());
            assert!(app.dialog == Dialog::Editor && app.store.data.demo_posts.is_empty());
        }
        app.draft.body.clone_from(&draft.body);
        assert!(editor_click(&mut app, "Reply").is_empty());
        assert!(app.dialog == Dialog::None && !app.confirming);
        assert_eq!(app.store.data.demo_posts.len(), 1);
        assert_eq!(app.posts[0].reply_to.as_deref(), draft.parent());
        assert_eq!(app.posts[0].text, draft.body);
        assert_eq!(app.posts[1].replies, before + 1);
        assert!(app.store.data.drafts.is_empty() && app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn resuming_a_pending_reply_returns_to_editing_without_dispatching() {
        let mut app = reply_editor(Session::SignedIn);
        app.mark_publication_pending(true);
        let draft = app.draft.clone();
        app.store.error = Some("Storage unavailable".into());
        assert!(editor_click(&mut app, "I checked · Resume editing").is_empty());
        assert!(app.draft.publication_pending && app.store.data.drafts[0].publication_pending);
        app.store.error = None;
        assert!(editor_click(&mut app, "I checked · Resume editing").is_empty());
        assert!(app.dialog == Dialog::Editor && !app.confirming);
        assert_eq!(app.draft.id, draft.id);
        assert_eq!(app.draft.body, draft.body);
        assert!(!app.draft.publication_pending && !app.store.data.drafts[0].publication_pending);
        assert!(!app.reply_button_ready() && app.manual.editor.is_none());
        assert!(app.browser_requests.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reply_progress_only_offers_cancel_until_submission() {
        use manual::editor::Stage::*;
        let mut app = reply_editor(Session::SignedIn);
        app.confirming = true;
        for stage in [
            Inspecting, Expandable, Opening, Ready, Preparing, Uploading, Prepared, Sending,
        ] {
            let out = app.ctx.clone().run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| app.reply_progress(ui, stage));
            });
            let labels: Vec<_> = out
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
            assert_eq!(labels.iter().any(|s| s == "Cancel"), stage != Sending);
            assert!(
                !labels
                    .iter()
                    .any(|s| matches!(s.as_str(), "Reply" | "Prepare on X" | "Open reply field"))
            );
        }
        assert!(app.manual.editor.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn signed_in_reply_only_copies_the_body_and_saves_the_local_draft() {
        let mut app = reply_editor(Session::SignedIn);
        let draft = app.draft.clone();
        let commands = editor_click(&mut app, "Copy text");
        assert!(
            matches!(commands.as_slice(), [OutputCommand::CopyText(body)] if body == &draft.body)
        );
        assert!(app.dialog == Dialog::Editor && !app.confirming);
        assert!(editor_click(&mut app, "Save draft").is_empty());
        assert!(app.dialog == Dialog::None && app.x.pane.is_none());
        assert!(app.browser_requests.is_empty());
        assert_eq!(app.store.data.drafts.len(), 1);
        assert_eq!(app.store.data.drafts[0].body, draft.body);
        assert_eq!(app.store.data.drafts[0].parent(), Some("123456"));
        assert_eq!(app.toast.unwrap().0, "Draft kept for this session");
    }

    #[test]
    fn public_feed_tabs_mask_and_clear_the_key_in_both_themes() {
        let ctx = Context::default();
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.dialog = Dialog::Account;
        for dark in [false, true] {
            theme(&ctx, dark);
            app.keyed = true;
            app.api_key = "test-key".into();
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(700., 600.));
            let mut frame = |events| {
                ctx.run(
                    RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ctx| app.dialogs(ctx),
                )
            };
            frame(vec![]);
            let painted = frame(vec![]);
            let mut tab = None;
            for item in painted.shapes {
                if let Shape::Text(label) = item.shape {
                    assert!(!label.galley.text().contains("test-key"));
                    if label.galley.text() == "FxTwitter · No key" {
                        tab = Some(label.visual_bounding_rect().center());
                    }
                }
            }
            let pos = tab.unwrap();
            assert!(screen.contains(pos));
            frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
            assert!(!app.keyed && app.api_key.is_empty());
        }
    }

    #[test]
    fn grok_preview_leaves_out_the_reference_and_signature() {
        let mut draft = Draft::blank("Private signature".into());
        draft.reference = Some(examples()[0].clone());
        draft.reply = true;
        draft.body = "A day outdoors".into();
        assert_eq!(draft_context(&draft), "A day outdoors");
        draft.card = Some("Walk slowly".into());
        assert_eq!(
            draft_context(&draft),
            "Card text\nWalk slowly\n\nCaption\nA day outdoors"
        );
        draft.body.clear();
        assert_eq!(draft_context(&draft), "Walk slowly");
    }
}
