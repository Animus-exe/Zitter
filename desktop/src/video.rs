//! One timeline video at a time. A manual play always takes priority.
//! Only a manual play can request a single exact-post lookup.
//! Only the video is rendered. No account document is ever brought on screen.
use super::*;
use crate::{native_player::Player, webkit::Surface};
use zitter_api::{
    playback,
    video_frames::{Command, frame_script},
};
mod frames;
use frames::Stream;

mod transport;
use transport::{CHANGED, UNAVAILABLE};

mod gif;
pub(super) use gif::Gif;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceView {
    Primary,
    Home,
    Bookmarks,
    Detail,
}

enum State {
    Resolving,
    Native(Player),
    Stream(Box<Stream>),
}

pub(super) struct Playback {
    id: String,
    author: String,
    owner: Author,
    gif: bool,
    automatic: Option<Id>,
    view: View,
    target: SourceView,
    detail: Option<Surface>,
    state: State,
    pending: Option<ResultRx<String>>,
    play_sent: bool,
    next: Instant,
    deadline: Instant,
    pub(super) tile: Option<(Rect, Rect)>,
    first_frame: bool,
    frame_script: Option<String>,
    displayed: bool,
    motion_check: Option<(Instant, usize)>,
}

fn visible_tile(tile: Rect, clip: Rect) -> Option<(Rect, Rect)> {
    let visible = tile.intersect(clip);
    (tile.is_finite() && visible.is_finite() && visible.width() > 30. && visible.height() >= 24.)
        .then_some((tile, visible))
}

// AVKit draws the video independently. After startup egui only needs an
// occasional error check. Input and scrolling still update the tile directly.
fn native_check_interval(displayed: bool) -> Duration {
    if displayed {
        Duration::from_secs(4)
    } else {
        Duration::from_millis(500)
    }
}

impl Playback {
    fn paused(&self) -> bool {
        match &self.state {
            State::Native(player) => player.paused(),
            State::Stream(stream) => stream.pipeline.status.paused,
            State::Resolving => false,
        }
    }

    fn matches(&self, p: &Post) -> bool {
        p.id == self.id && p.author.handle.eq_ignore_ascii_case(&self.author)
    }

    pub(super) fn paint(&mut self, p: &Post, ui: &mut Ui, tile: Rect) -> bool {
        if !self.matches(p) {
            return false;
        }
        self.tile = visible_tile(tile, ui.clip_rect());
        match &mut self.state {
            State::Resolving => {
                ui.painter().rect_filled(tile, 14, Color32::BLACK);
                Spinner::new()
                    .color(Color32::WHITE)
                    .paint_at(ui, Rect::from_center_size(tile.center(), Vec2::splat(23.)));
                let stop =
                    Rect::from_center_size(tile.right_top() + vec2(-21., 21.), Vec2::splat(32.));
                ui.painter().text(
                    stop.center(),
                    Align2::CENTER_CENTER,
                    "×",
                    font(22., true),
                    Color32::WHITE,
                );
                if hit(ui, stop).on_hover_text("Cancel playback").clicked() {
                    self.tile = None;
                }
            }
            State::Native(_) => {
                ui.painter().rect_filled(tile, 14, Color32::BLACK);
            }
            State::Stream(stream) => stream.paint(ui, tile),
        }
        true
    }

    fn source<'a>(&'a self, app: &'a App) -> Option<&'a Surface> {
        match self.target {
            SourceView::Primary => app.x.surface.as_ref(),
            SourceView::Home => app.x.pages.home.as_ref().or(app.x.surface.as_ref()),
            SourceView::Bookmarks => app.x_bookmarks.web.as_ref(),
            SourceView::Detail => self.detail.as_ref(),
        }
    }

    fn command(&self, cmd: Command) -> Result<String, String> {
        frame_script(
            &self.owner.handle,
            &self.owner.id,
            &self.id,
            &self.author,
            cmd,
        )
    }

    fn stop(&self, app: &App) {
        // A dedicated page is destroyed on drop. A mounted feed survives,
        // so explicitly pause the exact selected player in that document.
        if matches!(self.state, State::Stream(_))
            && self.target != SourceView::Detail
            && let Some(web) = self.source(app)
            && let Ok(script) = self.command(Command::Stop)
        {
            web.evaluate(&script, |_| {});
        }
    }

    fn detail(&mut self, app: &App, frame: &eframe::Frame) -> Result<(), String> {
        if self.detail.is_some() || self.play_sent {
            return Err(UNAVAILABLE.into());
        }
        let web = app.x.surface.as_ref().ok_or(CHANGED)?.companion(frame)?;
        web.stage();
        web.load(&format!("https://x.com/{}/status/{}", self.author, self.id))?;
        self.target = SourceView::Detail;
        self.next = Instant::now() + Duration::from_millis(380);
        self.detail = Some(web);
        Ok(())
    }

    fn resolve(
        &mut self,
        app: &App,
        ctx: &Context,
        frame: &eframe::Frame,
        result: Option<String>,
    ) -> Result<(), String> {
        let now = Instant::now();
        if now >= self.deadline {
            return Err(UNAVAILABLE.into());
        }
        if let Some(value) = result {
            match value.as_str() {
                "blob" => {
                    app.checkpoint("Opened inline session video player");
                    self.frame_script = Some(self.command(Command::Frame)?);
                    self.state = State::Stream(Box::new(Stream::new(ctx)?));
                    self.next = now;
                    ctx.request_repaint();
                    return Ok(());
                }
                "account" if self.target == SourceView::Detail => {
                    self.next = now + Duration::from_millis(440)
                }
                "account" | "ambiguous" => return Err(CHANGED.into()),
                "pressed" => {
                    self.play_sent = true;
                    self.next = now + Duration::from_millis(250);
                }
                "pending" | "missing" => {
                    if self.target != SourceView::Detail {
                        self.detail(app, frame)?;
                    } else {
                        self.next = now + Duration::from_millis(390);
                    }
                }
                direct if playback::trusted_url(direct) => {
                    self.detail = None;
                    self.state = State::Native(Player::new(frame, direct, self.gif)?);
                    app.checkpoint("Opened inline native video player");
                    ctx.request_repaint();
                    return Ok(());
                }
                _ => return Err(UNAVAILABLE.into()),
            }
        }
        if self.next <= now && self.pending.is_none() {
            let detail = self.target == SourceView::Detail;
            if let Some(web) = self.source(app).filter(|w| {
                !w.loading()
                    && w.path()
                        .is_some_and(|p| zitter_api::account::profile_tab(&p).is_none())
            }) {
                if detail
                    && !web.path().is_some_and(|s| {
                        s.eq_ignore_ascii_case(&format!("/{}/status/{}", self.author, self.id))
                    })
                {
                    return Err(CHANGED.into());
                }
                let script = if detail && !self.play_sent {
                    playback::start_script
                } else {
                    playback::source_script
                };
                let js = script(&self.owner.handle, &self.owner.id, &self.id, &self.author)?;
                self.pending = Some(manual::observe(web, &js, ctx));
            } else if !detail {
                self.detail(app, frame)?;
            }
        }
        ctx.request_repaint_after(Duration::from_millis(130));
        Ok(())
    }

    fn poll(
        &mut self,
        app: &App,
        ctx: &Context,
        frame: &eframe::Frame,
        slot: (Rect, Rect),
    ) -> Result<(), String> {
        let now = Instant::now();
        let reply = if let Some(rx) = self.pending.take() {
            match rx.try_recv() {
                Ok(result) => Some(result.map_err(|_| UNAVAILABLE)?),
                Err(mpsc::TryRecvError::Empty) if now < self.deadline => {
                    self.pending = Some(rx);
                    ctx.request_repaint_after(self.deadline - now);
                    return Ok(());
                }
                _ => return Err(UNAVAILABLE.into()),
            }
        } else {
            None
        };
        match &mut self.state {
            State::Native(player) => {
                if player.failed() {
                    return Err(UNAVAILABLE.into());
                }
                if !self.displayed && player.displayed() {
                    app.checkpoint("Inline video displayed its first frame");
                    self.displayed = true;
                }
                if slot.0 == slot.1 {
                    player.show(slot.0, ctx.zoom_factor());
                } else {
                    player.show_clipped(slot.0, slot.1, ctx.zoom_factor());
                }
                ctx.request_repaint_after(native_check_interval(self.displayed));
            }
            State::Resolving => self.resolve(app, ctx, frame, reply)?,
            State::Stream(stream) => {
                if let Some(raw) = reply {
                    stream.pipeline.control(&raw)?;
                }
                if stream.pipeline.present(ctx, now)? {
                    if !self.displayed {
                        app.checkpoint("Session video displayed its first frame");
                        self.displayed = true;
                        if app.check_session {
                            self.motion_check = Some((now, 0));
                        }
                    }
                    if let Some((start, count)) = &mut self.motion_check {
                        *count += 1;
                        if now.duration_since(*start) >= Duration::from_secs(3) {
                            app.checkpoint(if *count >= 60 {
                                "Session video sustained at least 60 distinct frames in the opening sample"
                            } else {
                                "Session video opening sample had fewer than 60 distinct frames"
                            });
                            self.motion_check = None;
                        }
                    }
                    ctx.request_repaint();
                }
                if let Some(cmd) = stream.command.take() {
                    if matches!(cmd, Command::Pause | Command::Seek(_)) {
                        self.motion_check = None;
                    }
                    if cmd == Command::Stop {
                        self.tile = None;
                        return Ok(());
                    }
                    let web = self.source(app).ok_or(CHANGED)?;
                    let script = self.command(cmd)?;
                    self.pending = Some(manual::observe(web, &script, ctx));
                    self.deadline = now + Duration::from_secs(5);
                    ctx.request_repaint_after(Duration::from_secs(5));
                } else {
                    let web = match self.target {
                        SourceView::Primary => app.x.surface.as_ref(),
                        SourceView::Home => app.x.pages.home.as_ref().or(app.x.surface.as_ref()),
                        SourceView::Bookmarks => app.x_bookmarks.web.as_ref(),
                        SourceView::Detail => self.detail.as_ref(),
                    }
                    .ok_or(CHANGED)?;
                    stream.pipeline.capture(
                        web,
                        self.frame_script.as_deref().ok_or(UNAVAILABLE)?,
                        ctx,
                        now,
                    )?;
                }
            }
        }
        Ok(())
    }
}

impl App {
    pub(super) fn begin_video_frame(&mut self) {
        if self.welcome.is_some()
            || !self.can_interact()
            || self.ctx.input(|i| i.viewport().close_requested())
        {
            self.stop_video();
            self.gif = Gif::default();
        } else if let Some(video) = &mut self.inline_video {
            video.tile = None;
        }
        self.gif.begin(self.view);
    }

    pub(super) fn dismiss_video(&mut self) {
        if let Some(video) = &self.inline_video {
            self.gif.hold(&video.id);
        }
        self.stop_video();
    }

    // Resolve against the displayed order at keypress time. In a thread,
    // late replies can change the row number without changing the selection.
    fn selected_video(&self) -> Result<&Post, &'static str> {
        if self.profile_tab() == profile_tabs::Tab::Media {
            return Err("Open the post to play its video.");
        }
        let select = "Select a video post with J or K first.";
        if self.selected.is_none() || self.view == View::Drafts {
            return Err(select);
        }
        let posts = self.keyboard_posts();
        let post = posts[self.selection_index(&posts).ok_or(select)?];
        if post.video.is_none()
            || !reader::real(post)
            || self.browser_feed.pasted.contains(&post.id)
        {
            return Err("The selected post has no playable video.");
        }
        Ok(post)
    }

    pub(super) fn selected_video_action(&mut self) {
        if self.desk != Desk::Feed
            || self.dialog != Dialog::None
            || self.welcome.is_some()
            || self.view == View::Drafts
            || !self.can_interact()
            || !self.thread_session()
            || self.x.updates.switching_tabs()
            || self.x.updates.refreshing()
            || self.heart_in_flight()
            || self.sharing_in_flight()
            || self.follow_in_flight()
            || self.manual.editor.is_some()
            || !self.ctx.input(|i| {
                i.focused
                    && i.viewport().focused != Some(false)
                    && i.viewport().minimized != Some(true)
                    && !i.viewport().close_requested()
            })
        {
            return;
        }
        let post = match self.selected_video() {
            Ok(post) => post,
            Err(message) => return self.notify(message),
        };
        if self
            .inline_video
            .as_ref()
            .is_some_and(|video| video.view == self.view && video.matches(post))
        {
            self.checkpoint("Keyboard dismissed the selected clip");
            self.dismiss_video();
            self.ctx.request_repaint();
        } else {
            // Play uses the same account checks as a click. sync_video
            // requires a visible tile before it can resolve any source.
            let post = post.clone();
            self.checkpoint("Keyboard requested the selected clip");
            self.play_video(&post);
        }
    }

    pub(super) fn play_video(&mut self, p: &Post) {
        self.stop_video();
        let Some(video) = p.video.as_ref() else {
            return;
        };
        if !self.can_interact()
            || !reader::real(p)
            || playback::source_script(
                &self.account.handle,
                &self.account.id,
                &p.id,
                &p.author.handle,
            )
            .is_err()
        {
            self.notify("Sign in to play this video.");
            return;
        }
        self.inline_video =
            Some(self.video_selection(p.id.clone(), p.author.handle.clone(), video.gif));
        self.ctx.request_repaint();
    }

    pub(super) fn video_selection(&self, id: String, author: String, gif: bool) -> Playback {
        let target = if self.remote_bookmarks() {
            SourceView::Bookmarks
        } else if self.source == Source::Home && matches!(self.view, View::Timeline | View::Feed(_))
        {
            SourceView::Home
        } else {
            SourceView::Primary
        };
        let now = Instant::now();
        Playback {
            id,
            author,
            gif,
            automatic: None,
            owner: self.account.clone(),
            view: self.view,
            target,
            detail: None,
            state: State::Resolving,
            pending: None,
            play_sent: false,
            next: now,
            deadline: now + Duration::from_secs(14),
            tile: None,
            first_frame: true,
            displayed: false,
            motion_check: None,
            frame_script: None,
        }
    }

    pub(super) fn stop_video(&mut self) {
        self.gif.cancel_pending();
        if let Some(video) = self.inline_video.take() {
            if video.gif && video.paused() {
                self.gif.hold(&video.id);
            }
            video.stop(self);
        }
    }

    pub(super) fn sync_video(&mut self, ctx: &Context, frame: &eframe::Frame) {
        self.update_player(ctx, frame);
        // Selection has a layout frame before resolution. Resume here so
        // the first playback request reaches WebKit after the resume.
        if let Some(home) = self.x.pages.home.as_ref().or(self.x.surface.as_ref()) {
            let uses_home = self.inline_video.as_ref().is_some_and(|clip| {
                !matches!(clip.state, State::Native(_))
                    && clip.source(self).is_some_and(|web| std::ptr::eq(web, home))
            });
            let reading = self.signed_in() && self.x.pane.is_none();
            home.suspend_home_media(reading && !uses_home);
            if reading {
                // Keep the live source mounted while a control, playback,
                // or an opted-in new-post watcher needs a visible document.
                let needed = uses_home
                    || self.home_paging()
                    || self.x.updates.refreshing()
                    || self.heart_in_flight()
                    || self.sharing_in_flight()
                    || self.follow_in_flight()
                    || self.manual.editor.is_some()
                    || (self.store.data.check_home && self.x.pages.can_replace_home());
                home.idle_home(ctx, needed);
            }
        }
    }

    fn update_player(&mut self, ctx: &Context, frame: &eframe::Frame) {
        self.gif.finish(self.view);
        if !self.can_interact()
            || self.x.updates.switching_tabs()
            || self.desk != Desk::Feed
            || self.dialog != Dialog::None
            || self.welcome.is_some()
            || ctx.input(|i| i.viewport().minimized == Some(true) || i.viewport().close_requested())
        {
            self.stop_video();
            return;
        }
        let autoplay = self.store.data.autoplay_gifs
            && ctx.input(|i| i.focused && i.viewport().focused != Some(false));
        if let Some(selected) = &self.inline_video {
            if self.view != selected.view
                || !self
                    .account
                    .handle
                    .eq_ignore_ascii_case(&selected.owner.handle)
                || self.account.id != selected.owner.id
                || selected
                    .automatic
                    .is_some_and(|key| !autoplay || !self.gif.keep(key))
            {
                self.stop_video();
                ctx.request_repaint();
                return;
            }
        } else if autoplay {
            self.autoplay_gif(ctx, frame);
        } else {
            self.gif.cancel_pending();
        }
        let Some(mut selected) = self.inline_video.take() else {
            return;
        };
        if selected.first_frame {
            selected.first_frame = false;
            self.inline_video = Some(selected);
            ctx.request_repaint();
            return;
        }
        let Some(slot) = selected.tile else {
            selected.stop(self);
            ctx.request_repaint();
            return;
        };
        if let Err(error) = selected.poll(self, ctx, frame, slot) {
            selected.stop(self);
            if let Some(key) = selected.automatic {
                // Keep the poster and manual play action. Never open a page
                // or keep retrying an inaccessible automatic video.
                self.gif.failed(key, Instant::now());
                ctx.request_repaint();
                return;
            }
            self.checkpoint(match selected.state {
                _ if error == CHANGED => "Video selection changed or was unavailable",
                State::Native(_) => "Native video player could not continue",
                State::Stream(_) => "Session video player could not continue",
                State::Resolving if selected.play_sent => "No source after video activation",
                State::Resolving => "No playable video source found",
            });
            self.notify(error);
        } else if selected.tile.is_some() {
            self.inline_video = Some(selected);
        } else {
            if selected.gif {
                self.gif.hold(&selected.id);
            }
            selected.stop(self);
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selection() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.view = View::Timeline;
        app.posts = ["101", "102", "103"]
            .map(|id| {
                serde_json::from_value(serde_json::json!({
                    "id":id,"author":{"id":"123","handle":"writer","name":"Writer"},
                    "created_at":"2026-01-01T00:00:00Z","text":id,"replies":0,
                    "reposts":0,"likes":0,"photos":[],"video":{"gif":true}
                }))
                .unwrap()
            })
            .into();
        app.posts[1].video = None;
        app
    }

    #[test]
    fn keyboard_video_requires_an_explicit_playable_row_in_the_current_filter() {
        let mut app = selection();
        assert!(app.selected_video().is_err());
        app.selected = Some(1);
        assert!(app.selected_video().is_err());
        app.query = "103".into();
        assert!(app.selected_video().is_err());
        app.selected = Some(0);
        assert_eq!(app.selected_video().unwrap().id, "103");
        app.browser_feed.pasted.insert("103".into());
        assert!(app.selected_video().is_err());
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn keyboard_video_tracks_thread_ids_and_never_plays_a_replacement_row() {
        let mut app = selection();
        app.view = View::Thread;
        app.selected = Some(1);
        app.details.thread.selection = Some("103".into());
        assert_eq!(app.selected_video().unwrap().id, "103");
        app.posts.pop();
        assert!(app.selected_video().is_err());
        app.inline_video = Some(app.video_selection("101".into(), "writer".into(), true));
        app.dialog = Dialog::Editor;
        app.selected_video_action();
        assert_eq!(app.inline_video.unwrap().id, "101");
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn native_checks_slow_down_after_the_first_frame() {
        assert_eq!(native_check_interval(false), Duration::from_millis(500));
        assert_eq!(native_check_interval(true), Duration::from_secs(4));
    }

    #[test]
    fn clip_keeps_original_frame_and_releases_offscreen_players() {
        let tile = rect(60., 0., 480., 270.);
        let clip = rect(0., 80., 600., 500.);
        assert_eq!(
            visible_tile(tile, clip),
            Some((tile, rect(60., 80., 480., 190.)))
        );
        assert!(visible_tile(tile.translate(vec2(0., -300.)), clip).is_none());
        assert!(visible_tile(tile.translate(vec2(0., 580.)), clip).is_none());
    }
}
