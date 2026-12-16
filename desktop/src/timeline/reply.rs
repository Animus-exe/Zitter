//! A post's inline reply and the full composer edit the same local draft.
use super::*;
#[cfg(target_os = "macos")]
use crate::manual::editor::Stage;

#[cfg(target_os = "macos")]
const OPEN_DELAY: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(crate) struct Reply {
    // No guessing from the most recent reply. There can be other, unrelated
    // drafts for the same post in the library.
    drafts: HashMap<String, i64>,
    editor: Option<Editor>,
}

struct Editor {
    draft: Draft,
    focus: bool,
    changed: bool,
    #[cfg(target_os = "macos")]
    send_after: Instant,
}

#[cfg(target_os = "macos")]
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    Send,
    Photos,
}

fn matches_post(draft: &Draft, post: &Post) -> bool {
    !draft.quote
        && draft.card.is_none()
        && draft.parent() == Some(&post.id)
        && draft
            .reference
            .as_ref()
            .is_some_and(|p| conversation::same_post(p, post))
}

fn input_id(draft: &Draft) -> Id {
    Id::new(("thread-inline-reply", draft.id))
}

impl Reply {
    pub(crate) fn close(&mut self) {
        self.editor = None;
    }

    pub(crate) fn expanded(&self) -> bool {
        self.editor.is_some()
    }

    pub(super) fn retain_target(&mut self, id: Option<&str>, dialog: Dialog) {
        if self
            .editor
            .as_ref()
            .is_some_and(|e| e.draft.parent() != id || dialog == Dialog::Editor)
        {
            self.close();
        }
    }

    fn saved<'a>(&self, library: &'a Library, post: &Post) -> Option<&'a Draft> {
        if let Some(id) = self.drafts.get(&post.id)
            && let Some(draft) = library
                .drafts
                .iter()
                .find(|d| d.id == *id && matches_post(d, post))
        {
            return Some(draft);
        }
        // After relaunch the inline index is empty. Surface an unresolved
        // receipt only if this account has one unambiguous match.
        let mut pending = library
            .drafts
            .iter()
            .filter(|d| d.publication_pending && matches_post(d, post));
        let draft = pending.next()?;
        pending.next().is_none().then_some(draft)
    }

    pub(super) fn prompt<'a>(
        &'a mut self,
        who: &'a Author,
        post: &Post,
        library: &'a Library,
        local: bool,
        #[cfg(target_os = "macos")] stage: Option<Stage>,
    ) -> Prompt<'a> {
        if self
            .editor
            .as_ref()
            .is_some_and(|e| !matches_post(&e.draft, post))
        {
            self.close();
        }
        let saved = self.saved(library, post);
        Prompt {
            who,
            saved,
            local,
            editor: self.editor.as_mut(),
            #[cfg(target_os = "macos")]
            stage,
        }
    }

    // The rows borrow the library during layout. Commit before processing any
    // action in this frame, including navigation or opening the full editor.
    pub(super) fn save_if_changed(&mut self, library: &mut Library) -> bool {
        let Some(editor) = self.editor.as_mut() else {
            return false;
        };
        if !std::mem::take(&mut editor.changed) {
            return false;
        }
        let draft = &editor.draft;
        let Some(id) = draft.parent() else {
            return false;
        };
        if draft.is_empty() {
            self.drafts.remove(id);
        } else {
            self.drafts.insert(id.to_owned(), draft.id);
        }
        library.put(draft);
        true
    }
}

impl App {
    pub(super) fn reply_draft(&self, post: Post) -> Draft {
        let mut draft = self
            .reply
            .saved(&self.store.data, &post)
            .cloned()
            .unwrap_or_else(|| self.new_draft());
        draft.reply = true;
        draft.reference = Some(post);
        draft
    }

    pub(super) fn edit_reply(&mut self, draft: Draft) {
        // Remember the exact draft opened from this post, even when its
        // first edit will happen in the full composer.
        if let Some(parent) = draft.parent() {
            self.reply.drafts.insert(parent.to_owned(), draft.id);
        }
        self.reply.close();
        self.edit(draft);
    }

    pub(super) fn start_inline_reply(&mut self, post: Post) {
        #[cfg(target_os = "macos")]
        if self.inline_reply_busy() {
            return;
        }
        let draft = self.reply_draft(post);
        if draft.publication_pending {
            // Resolve the previous submission in the full editor before
            // offering to edit or submit another version of this reply.
            self.edit_reply(draft);
            return;
        }
        // Claim keyboard input on the click frame. The first letter typed
        // should go to the field even if it's also a timeline shortcut.
        self.ctx.memory_mut(|m| m.request_focus(input_id(&draft)));
        self.reply.editor = Some(Editor {
            draft,
            focus: true,
            changed: false,
            // A second click on the prompt or Continue must never publish.
            #[cfg(target_os = "macos")]
            send_after: Instant::now() + OPEN_DELAY,
        });
        #[cfg(target_os = "macos")]
        if self.signed_in() {
            self.ctx.request_repaint_after(OPEN_DELAY);
            self.checkpoint("Native reply editor opened");
            self.inspect_reply_control();
        }
        self.ctx.request_repaint();
    }

    #[cfg(target_os = "macos")]
    pub(super) fn advance_inline_reply(&mut self, post: Post, next: Next) {
        if self.dialog != Dialog::None
            || self.manual.editor.is_some()
            || self.view != View::Thread
            || !reader::real(&post)
            || reader::id_from_link(&self.lookup).as_deref() != Some(&post.id)
            || !self
                .posts
                .first()
                .is_some_and(|p| conversation::same_post(p, &post))
        {
            return;
        }
        if next == Next::Send
            && !self.reply.editor.as_ref().is_some_and(|editor| {
                editor.ready_to_send() && self.can_publish_draft(&editor.draft)
            })
        {
            return;
        }
        // Move the exact editor, even for a photo-only reply that hasn't
        // been saved yet. Never substitute another draft with this parent.
        let Some(editor) = self.reply.editor.take_if(|e| matches_post(&e.draft, &post)) else {
            return;
        };
        let mut draft = editor.draft;
        if next == Next::Send {
            self.reply.drafts.insert(post.id.clone(), draft.id);
            draft.reference = Some(post);
            self.submit_inline_reply(draft);
            return;
        }
        draft.reference = Some(post);
        self.edit_reply(draft);
        if self.can_publish_draft(&self.draft) && !self.draft.publication_pending {
            self.choose_photos();
        }
    }
}

pub(super) struct Prompt<'a> {
    who: &'a Author,
    saved: Option<&'a Draft>,
    local: bool,
    editor: Option<&'a mut Editor>,
    #[cfg(target_os = "macos")]
    stage: Option<Stage>,
}

impl<'a> Prompt<'a> {
    #[cfg(test)]
    pub(super) fn empty(who: &'a Author) -> Self {
        Self {
            who,
            saved: None,
            local: false,
            editor: None,
            #[cfg(target_os = "macos")]
            stage: None,
        }
    }

    pub(super) fn height(&self) -> f32 {
        if self.editor.is_some() { 182. } else { 76. }
    }

    pub(super) fn draw(
        self,
        ui: &mut Ui,
        media: &mut Media,
        post: &Post,
        area: Rect,
    ) -> Option<Action> {
        #[cfg(target_os = "macos")]
        if let Some(stage) = self.stage {
            let cy = area.center().y;
            line(ui, area.left(), area.top(), area.width());
            avatar(ui, media, self.who, pos2(area.left() + 39., cy), 40.);
            let x = area.left() + 74.;
            Spinner::new().paint_at(ui, rect(x, cy - 9., 18., 18.));
            let pressed = stage == Stage::Sending;
            let label = if pressed {
                "Waiting for X…"
            } else {
                "Sending reply…"
            };
            text(ui, x + 28., cy, label, 15., false, GREY);
            let cancel = rect(area.right() - 106., cy - 18., 88., 36.);
            return (!pressed && pill(ui, cancel, "Cancel", false)).then_some(Action::CancelReply);
        }
        if let Some(editor) = self.editor {
            line(ui, area.left(), area.top(), area.width());
            avatar(ui, media, self.who, area.min + vec2(39., 39.), 40.);
            return editor.draw(ui, post, area, self.local);
        }
        let response = hit(ui, area);
        let title = if self.saved.is_some_and(|d| d.publication_pending) {
            "Check reply"
        } else if self.saved.is_some() {
            "Continue"
        } else if self.local {
            "Draft reply"
        } else {
            "Reply"
        };
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, title));
        let cy = area.center().y;
        let active = response.hovered() || response.has_focus();
        if active {
            box_fill(ui, area, 0, SIDE);
        }
        line(ui, area.left(), area.top(), area.width());
        avatar(ui, media, self.who, pos2(area.left() + 39., cy), 40.);
        let w = if self.local || self.saved.is_some() {
            114.
        } else {
            86.
        };
        let button = rect(area.right() - 18. - w, cy - 18., w, 36.);
        let x = area.left() + 74.;
        if let Some(draft) = self.saved {
            let preview = wrapped(
                ui,
                &clip(&draft.body, 80),
                17.,
                22.,
                button.left() - x - 14.,
                1,
                BODY,
            );
            ui.painter()
                .galley(pos2(x, cy - 11.), preview, tone(ui, BODY));
        } else {
            let hint = if self.local {
                "Write a reply"
            } else {
                "Post your reply"
            };
            text(ui, x, cy, hint, 18., false, GREY);
        }
        box_fill(ui, button, 18, if active { PRESSED } else { INK });
        centered(ui, button.center(), title, 15., true, WHITE);
        response.clicked().then_some(Action::WriteInline)
    }
}

impl Editor {
    #[cfg(target_os = "macos")]
    fn ready_to_send(&self) -> bool {
        !self.focus
            && !self.changed
            && !self.draft.publication_pending
            && !self.draft.is_empty()
            && self.draft.body.chars().count() <= 280
            && Instant::now() >= self.send_after
    }

    fn draw(&mut self, ui: &mut Ui, post: &Post, area: Rect, local: bool) -> Option<Action> {
        let x = area.left() + 74.;
        let right = area.right() - 18.;
        let y = area.top() + 24.;
        let target = if post.author.handle.is_empty() {
            "Replying to this post".to_owned()
        } else {
            format!("Replying to @{}", post.author.handle)
        };
        text(ui, x, y, target, 14., false, GREY);
        let collapse = icon_button(
            ui,
            pos2(right - 14., y),
            I::ChevronUp,
            "Collapse reply (Esc)",
        );
        let field = rect(x, y + 19., right - x, 74.);
        let id = input_id(&self.draft);
        if std::mem::take(&mut self.focus) {
            ui.scroll_to_rect(area, None);
            ui.memory_mut(|m| m.request_focus(id));
        }
        let mut editor = ui.new_child(UiBuilder::new().max_rect(field).id_salt(id));
        editor.set_clip_rect(field.intersect(ui.clip_rect()));
        let input = ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut editor, |ui| {
                ui.add(
                    TextEdit::multiline(&mut self.draft.body)
                        .id(id)
                        .desired_width(f32::INFINITY)
                        .desired_rows(3)
                        .font(font(19., false))
                        .layouter(&mut crate::style::edit_layout(19.))
                        .frame(false)
                        .margin(0)
                        .hint_text(RichText::new("Write your reply").color(tone(ui, GREY))),
                )
            })
            .inner;
        self.changed |= input.changed();
        if collapse {
            input.surrender_focus();
            return Some(Action::CollapseReply);
        }
        let cy = area.bottom() - 30.;
        line(ui, x, cy - 26., right - x);
        let popup = Popup::is_any_open(ui.ctx());
        self.changed |= emoji_picker::button(ui, pos2(x + 11., cy), id, &mut self.draft.body);
        let live = cfg!(target_os = "macos") && !local && reader::real(post);
        #[cfg(target_os = "macos")]
        if live && icon_button(ui, pos2(x + 47., cy), I::Image, "Add photos to reply") && !popup {
            input.surrender_focus();
            return Some(Action::AdvanceReply(Next::Photos));
        }
        let count = self.draft.body.chars().count();
        let send = live && count <= 280;
        let (label, width) = if send {
            ("Reply", 88.)
        } else {
            ("Open draft", 132.)
        };
        let button = rect(right - width, cy - 18., width, 36.);
        ui.painter().text(
            pos2(button.left() - 15., cy),
            Align2::RIGHT_CENTER,
            format!("{count} / 280"),
            font(14., count > 280),
            tone(ui, if count > 280 { INK } else { GREY }),
        );
        let ready = !self.draft.is_empty() && !popup;
        #[cfg(target_os = "macos")]
        let ready = ready && (!send || self.ready_to_send());
        if !ready {
            box_fill(ui, button, 18, DIM);
            centered(ui, button.center(), label, 15., true, WHITE);
            if self.changed {
                ui.ctx().request_repaint();
            }
            return None;
        }
        // A press begun on another action, post or version of the text
        // cannot finish on the Reply button after a redraw.
        let action = id.with((label, &post.id, &post.author.handle, &self.draft.body));
        let response = ui
            .interact(button, action, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        box_fill(
            ui,
            button,
            18,
            if response.hovered() { PRESSED } else { INK },
        );
        centered(ui, button.center(), label, 15., true, WHITE);
        if response.clicked() {
            input.surrender_focus();
            #[cfg(target_os = "macos")]
            if send {
                return Some(Action::AdvanceReply(Next::Send));
            }
            return Some(Action::Reply);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::post_tests::post;

    fn app() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.posts = vec![post()];
        app.view = View::Thread;
        app.lookup = "https://x.com/terrain/status/197".into();
        app.store.data.quick = "An unrelated Home draft".into();
        app
    }

    fn frame(app: &mut App, events: Vec<Event>) -> FullOutput {
        let input = RawInput {
            screen_rect: Some(rect(0., 0., 560., 820.)),
            events,
            ..Default::default()
        };
        app.ctx.clone().run(input, |ctx| {
            app.shortcuts(ctx);
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                app.center(ui, ui.max_rect(), true);
            });
        })
    }

    fn click(app: &mut App, label: &str) {
        let pos = frame(app, vec![])
            .shapes
            .into_iter()
            .find_map(|shape| match shape.shape {
                Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() / 2.),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"));
        click_at(app, pos);
    }

    fn click_at(app: &mut App, pos: Pos2) {
        frame(app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                app,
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
    fn picker_edits_only_the_active_reply_and_enter_does_not_send() {
        let mut app = app();
        app.start_inline_reply(post());
        frame(&mut app, vec![Event::Text("Hello ".into())]);
        let editor = input_id(&app.store.data.drafts[0]);
        let picker = editor.with("emoji-picker");
        let button = app.ctx.read_response(picker.with("trigger")).unwrap().rect;
        click_at(&mut app, button.center());
        frame(&mut app, vec![]);
        assert!(Popup::is_id_open(&app.ctx, picker));
        frame(&mut app, vec![Event::Text("thumbsup".into())]);
        frame(
            &mut app,
            vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!Popup::is_any_open(&app.ctx));
        assert!(app.dialog == Dialog::None && app.reply.expanded());
        assert_eq!(app.reply_draft(post()).body, "Hello 👍");
        assert_eq!(app.store.data.quick, "An unrelated Home draft");
        assert!(app.browser_requests.is_empty() && app.job.is_none());
    }

    #[cfg(target_os = "macos")]
    fn press_at(
        ctx: &Context,
        pos: Pos2,
        mut draw: impl FnMut(&mut Ui) -> Option<Action>,
    ) -> Option<Action> {
        let mut result = None;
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
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        result = draw(ui);
                    });
                },
            );
        }
        result
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reply_sends_only_unchanged_text_and_keeps_photos_and_drafts_separate() {
        let app = app();
        let area = rect(0., 0., 430., 182.);
        let mut editor = Editor {
            draft: app.reply_draft(post()),
            focus: false,
            changed: false,
            send_after: Instant::now() + Duration::from_secs(60),
        };
        let press = |editor: &mut Editor, local, x, body: &str| {
            editor.draft.body = body.into();
            let pos = pos2(x, area.bottom() - 30.);
            press_at(&app.ctx, pos, |ui| editor.draw(ui, &post(), area, local))
        };
        assert_eq!(press(&mut editor, false, 340., "Saved reply"), None);
        editor.send_after = Instant::now();
        editor.changed = true;
        assert_eq!(press(&mut editor, false, 340., "Edited"), None);
        editor.changed = false;
        editor.draft.publication_pending = true;
        assert_eq!(press(&mut editor, false, 340., "Unconfirmed"), None);
        editor.draft.publication_pending = false;
        let stale = press_at(&app.ctx, pos2(340., area.bottom() - 30.), |ui| {
            if ui.input(|i| i.pointer.any_released()) {
                editor.draft.body = "Changed during press".into();
            }
            editor.draw(ui, &post(), area, false)
        });
        assert_eq!(stale, None);
        assert_eq!(
            press(&mut editor, false, 340., "Hello"),
            Some(Action::AdvanceReply(Next::Send))
        );
        assert_eq!(
            press(&mut editor, false, 121., ""),
            Some(Action::AdvanceReply(Next::Photos))
        );
        assert_eq!(press(&mut editor, false, 340., ""), None);
        assert_eq!(press(&mut editor, true, 121., "Hello"), None);
        assert_eq!(press(&mut editor, true, 340., "Hello"), Some(Action::Reply));
        assert_eq!(
            press(&mut editor, false, 340., &"a".repeat(281)),
            Some(Action::Reply)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn progress_replaces_the_prompt_and_only_offers_cancel_before_submission() {
        let mut app = app();
        let area = rect(0., 0., 430., 76.);
        let mut press = |stage, x| {
            press_at(&app.ctx, pos2(x, area.center().y), |ui| {
                let mut prompt = Prompt::empty(&app.account);
                prompt.stage = Some(stage);
                prompt.draw(ui, &mut app.media, &post(), area)
            })
        };
        assert_eq!(press(Stage::Inspecting, 195.), None);
        assert_eq!(press(Stage::Prepared, 365.), Some(Action::CancelReply));
        assert_eq!(press(Stage::Sending, 365.), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn handoff_preserves_photo_only_reply_and_rechecks_target_and_access() {
        let mut app = app();
        app.session = Session::SignedIn;
        app.start_inline_reply(post());
        let id = app.reply.editor.as_ref().unwrap().draft.id;
        let mut stale = post();
        stale.author.handle = "other".into();
        app.advance_inline_reply(stale, Next::Photos);
        assert!(app.reply.expanded() && app.dialog == Dialog::None);
        app.advance_inline_reply(post(), Next::Photos);
        assert_eq!(app.draft.id, id);
        assert_eq!(app.draft.parent(), Some("197"));
        assert!(app.dialog == Dialog::Editor && !app.confirming);
        assert!(!app.photos.busy() && !app.photo_access);
        app.draft.body = "New caption".into();
        app.close_dialog();
        let opened = Instant::now();
        app.start_inline_reply(post());
        let editor = app.reply.editor.as_mut().unwrap();
        assert!(editor.send_after >= opened + OPEN_DELAY);
        editor.focus = false;
        editor.send_after = Instant::now();
        assert!(editor.ready_to_send());
        app.advance_inline_reply(post(), Next::Send);
        let draft = &app.reply.editor.as_ref().unwrap().draft;
        assert_eq!(draft.id, id);
        assert_eq!(draft.body, "New caption");
        assert!(app.dialog == Dialog::None && !app.confirming);
        assert!(app.manual.editor.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn unconfirmed_inline_submission_resumes_only_in_the_full_editor() {
        let mut app = app();
        app.start_inline_reply(post());
        frame(&mut app, vec![Event::Text("Reply".into())]);
        let id = app.store.data.drafts[0].id;
        app.store.data.drafts[0].publication_pending = true;
        app.reply = Reply::default();
        let mut mismatch = post();
        mismatch.author.handle = "another".into();
        assert!(app.reply_draft(mismatch).is_empty());
        let mut second = app.store.data.drafts[0].clone();
        second.id += 1;
        app.store.data.drafts.push(second);
        assert!(app.reply_draft(post()).is_empty());
        app.store.data.drafts.pop();
        click(&mut app, "Check reply");
        assert!(app.dialog == Dialog::Editor && !app.confirming);
        assert!(app.draft.publication_pending && !app.reply.expanded());
        assert_eq!(app.draft.id, id);
        assert_eq!(app.draft.parent(), Some("197"));
    }

    #[test]
    fn first_keystroke_esc_and_open_draft_keep_the_same_local_reply() {
        let mut app = app();
        click(&mut app, "Write a reply");
        assert!(app.reply.expanded() && app.dialog == Dialog::None);
        frame(
            &mut app,
            vec![
                Event::Key {
                    key: Key::N,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                },
                Event::Text("Nice!".into()),
            ],
        );
        assert!(app.dialog == Dialog::None && app.save_at.is_some());
        assert_eq!(app.store.data.drafts.len(), 1);
        let id = app.store.data.drafts[0].id;
        assert_eq!(app.store.data.drafts[0].body, "Nice!");
        assert_eq!(app.store.data.drafts[0].parent(), Some("197"));
        frame(
            &mut app,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!app.reply.expanded());
        assert_eq!(app.view, View::Thread);
        click(&mut app, "Continue");
        click(&mut app, "Open draft");
        assert!(app.dialog == Dialog::Editor && !app.confirming);
        assert!(!app.reply.expanded());
        assert_eq!(app.draft.id, id);
        assert_eq!(app.draft.body, "Nice!");
        assert_eq!(app.draft.parent(), Some("197"));
        assert_eq!(app.store.data.quick, "An unrelated Home draft");
        assert!(app.browser_requests.is_empty() && app.job.is_none());
        #[cfg(target_os = "macos")]
        assert!(app.manual.editor.is_none());
    }

    #[test]
    fn reply_started_in_full_editor_resumes_from_post_actions_and_inline() {
        let mut app = app();
        let mut separate = app.reply_draft(post());
        separate.id = 7;
        separate.body = "Another reply in Drafts".into();
        app.store.data.put(&separate);

        app.write_about(post(), true);
        assert!(app.draft.is_empty());
        let id = app.draft.id;
        app.draft.body = "From the reply button".into();
        app.close_dialog();

        app.write_about(post(), true);
        assert_eq!(app.draft.id, id);
        assert_eq!(app.draft.body, "From the reply button");
        app.close_dialog();
        let mut mismatch = post();
        mismatch.author.handle = "another".into();
        assert!(app.reply_draft(mismatch).is_empty());

        click(&mut app, "Continue");
        let draft = &app.reply.editor.as_ref().unwrap().draft;
        assert_eq!(draft.id, id);
        assert_eq!(draft.body, "From the reply button");
        assert_eq!(draft.parent(), Some("197"));
        assert_eq!(app.store.data.drafts.len(), 2);
        assert_eq!(app.store.data.drafts[1].body, separate.body);
        assert_eq!(app.store.data.quick, "An unrelated Home draft");
    }

    #[test]
    fn opening_a_saved_reply_selects_that_draft_for_the_post_after_restart() {
        let mut app = app();
        let mut chosen = app.reply_draft(post());
        chosen.id = 11;
        chosen.body = "Selected reply".into();
        app.store.data.put(&chosen);
        let mut other = chosen.clone();
        other.id = 12;
        other.body = "Another reply".into();
        app.store.data.put(&other);
        app.reply = Reply::default();
        assert!(app.reply_draft(post()).is_empty());
        app.view = View::Drafts;
        click(&mut app, "Selected reply");
        assert!(app.dialog == Dialog::Editor && !app.confirming);
        assert_eq!(app.draft.id, chosen.id);
        app.draft.body = "Edited from Drafts".into();
        app.close_dialog();

        // A card for the same post must not replace the selected reply.
        let mut card = chosen.clone();
        card.id = 13;
        card.card = Some("Local card".into());
        app.store.data.put(&card);
        click(&mut app, "Local card");
        app.close_dialog();
        app.view = View::Thread;
        click(&mut app, "Continue");
        let draft = &app.reply.editor.as_ref().unwrap().draft;
        assert_eq!(draft.id, chosen.id);
        assert_eq!(draft.body, "Edited from Drafts");
        assert_eq!(app.store.data.drafts.len(), 3);
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn choosing_a_pending_reply_from_drafts_keeps_its_exact_warning() {
        let mut app = app();
        let mut pending = app.reply_draft(post());
        pending.id = 14;
        pending.body = "Unconfirmed reply".into();
        pending.publication_pending = true;
        app.store.data.put(&pending);
        let mut other = pending.clone();
        other.id = 15;
        other.body = "Another unconfirmed reply".into();
        app.store.data.put(&other);
        assert!(app.reply_draft(post()).is_empty());
        app.view = View::Drafts;
        click(&mut app, "Unconfirmed reply");
        app.close_dialog();
        app.view = View::Thread;
        click(&mut app, "Check reply");
        assert!(app.dialog == Dialog::Editor && !app.confirming);
        assert!(app.draft.publication_pending && !app.reply.expanded());
        assert_eq!(app.draft.id, pending.id);
        assert!(app.browser_requests.is_empty());
    }

    #[test]
    fn nested_post_and_back_restore_only_their_own_reply() {
        let mut app = app();
        click(&mut app, "Draft reply");
        frame(&mut app, vec![Event::Text("For the parent".into())]);
        let mut child = post();
        child.id = "198".into();
        child.reply_to = Some("197".into());
        child.author.handle = "indigo".into();
        app.show_lookup(
            "https://x.com/indigo/status/198".into(),
            Page {
                posts: vec![child.clone()],
                next: None,
            },
            false,
        );
        click(&mut app, "Write a reply");
        frame(&mut app, vec![Event::Text("For the child".into())]);
        assert_eq!(app.store.data.drafts.len(), 2);
        assert_eq!(app.reply_draft(child).body, "For the child");
        app.back();
        click(&mut app, "Continue");
        assert_eq!(
            app.reply.editor.as_ref().unwrap().draft.body,
            "For the parent"
        );
        let mut stale = post();
        stale.author.handle = "other".into();
        assert!(app.reply_draft(stale).is_empty());
        app.write_about(post(), true);
        assert_eq!(app.draft.body, "For the parent");
        assert_eq!(app.draft.parent(), Some("197"));
        assert_eq!(app.store.data.quick, "An unrelated Home draft");
    }

    #[test]
    fn clearing_inline_text_removes_only_its_draft_and_reset_detaches() {
        let mut app = app();
        let mut separate = app.reply_draft(post());
        separate.body = "Different reply to same post".into();
        app.store.data.put(&separate);
        app.start_inline_reply(post());
        frame(&mut app, vec![Event::Text("A".into())]);
        assert_eq!(app.store.data.drafts.len(), 2);
        frame(
            &mut app,
            vec![Event::Key {
                key: Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(app.store.data.drafts.len(), 1);
        assert_eq!(app.store.data.drafts[0].id, separate.id);
        click(&mut app, "Open draft");
        assert!(app.dialog == Dialog::None);
        click(&mut app, "Write your reply");
        frame(&mut app, vec![Event::Text("B".into())]);
        assert_eq!(app.store.data.drafts.len(), 2);
        app.reply = Reply::default();
        assert!(app.reply_draft(post()).is_empty());
    }
}
