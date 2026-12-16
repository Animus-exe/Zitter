//! Session-only native photo selection. The local text draft never contains
//! a photo, filename, or pointer to a file that could later change.
use super::*;
use crate::dialogs::{note, row};
use crate::session::Scripting;

impl App {
    pub(super) fn compose_card(&mut self, png: Vec<u8>) {
        if self.dialog != Dialog::Editor
            || self.confirming
            || self.draft.quote
            || self.draft.card.is_none()
            || !self.allow_draft(&self.draft)
            || !self.allow_photos()
            || self.manual.editor.is_some()
        {
            return;
        }
        // Keep the editable source card local. Only the rendered image
        // and the visible caption are copied into the new photo draft.
        self.store.data.put(&self.draft);
        self.store.save();
        let mut draft = self.new_draft();
        draft.body = self.draft.body.clone();
        draft.reply = self.draft.reply;
        draft.reference = self.draft.reference.clone();
        self.edit(draft);
        self.photos.attach_card(&self.ctx, png);
    }

    pub(super) fn clear_photos(&mut self) {
        self.photos = Default::default();
        self.photo_access = false;
    }

    fn editable_photos(&self) -> bool {
        self.dialog == Dialog::Editor
            && self.allow_draft(&self.draft)
            && !self.confirming
            && !self.draft.quote
            && self.draft.card.is_none()
            && self.manual.editor.is_none()
            && !self.photos.busy()
            && self.photos.len() < 4
    }

    pub(super) fn choose_photos(&mut self) {
        if !self.editable_photos() {
            return;
        }
        self.error = None;
        if self.allow_photos() {
            self.photo_access = false;
            self.photos.choose(&self.ctx);
        } else {
            self.photo_access = true;
        }
        self.ctx.request_repaint();
    }

    pub(super) fn photo_input(&mut self, ui: &mut Ui) {
        if let Some(message) = self.photos.poll(ui.ctx()) {
            self.error = Some(message);
        }
        if !self.editable_photos() {
            return;
        }
        // Handle only an explicit drop inside the editor. Ignore paths on
        // other screens, in reviews and while a selection is being decoded.
        let paths = ui.ctx().input_mut(|i| {
            if !i
                .pointer
                .latest_pos()
                .is_some_and(|p| ui.clip_rect().contains(p))
            {
                return Vec::new();
            }
            std::mem::take(&mut i.raw.dropped_files)
                .into_iter()
                .filter_map(|file| file.path)
                .collect::<Vec<_>>()
        });
        if !paths.is_empty() {
            self.error = None;
            if self.allow_photos() {
                self.photos.add_paths(ui.ctx(), paths);
            } else {
                // No delayed use of a path dropped before permission.
                self.photo_access = true;
            }
        }
    }

    pub(super) fn photo_permission(&mut self, ui: &mut Ui) {
        if !self.photo_access || !self.editable_photos() || self.allow_photos() {
            return;
        }
        Frame::NONE.inner_margin(14).stroke(Stroke::new(1., tone(ui, LINE)))
            .corner_radius(16).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            dialogs::subtitle(ui, "Allow photo uploads");
            note(ui, "Zitter uses website scripting to upload photos. “Reply” uploads and sends in one click. For original posts, “Prepare on X” uploads before you confirm. Turn this off in Settings → Access to X.");
            let r = row(ui, 36.);
            if pill(ui, rect(r.left(), r.top(), 108., 36.), "Not now", false) {
                self.photo_access = false;
            } else if pill(ui, rect(r.right() - 193., r.top(), 193., 36.), "Allow and choose", true) {
                let mut choices = self.login.extras;
                choices.photos = true;
                match self.login.set_permissions(Scripting::Read, choices) {
                    Ok(()) => self.choose_photos(),
                    Err(e) => self.error = Some(e),
                }
            }
        });
    }

    pub(super) fn photo_grid(&mut self, ui: &mut Ui, review: bool) {
        let n = self.photos.len();
        if n != 0 {
            let mut remove = None;
            // A reply has no separate review. Show the full images before
            // its single send button, while they can still be removed.
            let full_preview = review || self.draft.reply;
            let columns = if full_preview { n.min(2) } else { n };
            let rows = n.div_ceil(columns);
            let gap = 6.;
            let h = if full_preview {
                if n == 1 { 220. } else { 137. }
            } else {
                110.
            };
            let area = row(ui, h * rows as f32 + gap * (rows - 1) as f32);
            let w = (area.width() + gap) / columns as f32 - gap;
            for (index, image) in self.photos.textures().enumerate() {
                let tile = rect(
                    area.left() + (index % columns) as f32 * (w + gap),
                    area.top() + (index / columns) as f32 * (h + gap),
                    w,
                    h,
                );
                box_fill(ui, tile, 14, SIDE);
                // Review always shows the entire normalized image, including
                // the edges that a timeline thumbnail might crop.
                let size = image.size_vec2();
                let fit = size * (w / size.x).min(h / size.y);
                image_at(
                    ui,
                    image,
                    Rect::from_center_size(tile.center(), fit),
                    9,
                    false,
                );
                border(ui, tile, 14, LINE);
                if !review && !self.photos.busy() {
                    let p = tile.right_top() + vec2(-19., 19.);
                    let close = hit(ui, Rect::from_center_size(p, Vec2::splat(32.)))
                        .on_hover_text(format!("Remove photo {}", index + 1));
                    ui.painter().circle_filled(
                        p,
                        14.,
                        Color32::from_black_alpha(if close.hovered() { 235 } else { 190 }),
                    );
                    ui.painter().text(
                        p,
                        Align2::CENTER_CENTER,
                        char::from(I::X),
                        FontId::new(15., FontFamily::Name("icon".into())),
                        Color32::WHITE,
                    );
                    if close.clicked() {
                        remove = Some(index);
                    }
                }
            }
            if let Some(index) = remove {
                self.photos.remove(index);
                self.error = None;
            }
            if !review {
                note(ui, "Photos stay in this editor. Drafts save text only.");
            }
        }
        if self.photos.busy() {
            let r = row(ui, 28.);
            Spinner::new().paint_at(
                ui,
                Rect::from_center_size(r.left_center() + vec2(11., 0.), Vec2::splat(17.)),
            );
            text(
                ui,
                r.left() + 29.,
                r.center().y,
                "Preparing photos on this Mac…",
                14.,
                false,
                GREY,
            );
        }
    }

    pub(super) fn add_photo_button(&mut self, ui: &mut Ui, r: Rect) {
        let item = rect(r.left(), r.top(), 147., r.height());
        let label = match self.photos.len() {
            0 => "Add photos".to_owned(),
            n => format!("Photos  {n} / 4"),
        };
        let enabled = self.editable_photos();
        let clicked = if enabled {
            let response =
                hit(ui, item).on_hover_text("Choose or drop up to four JPEG, PNG or WebP photos");
            if response.hovered() {
                box_fill(ui, item, 19, LIGHT);
            }
            response.clicked()
        } else {
            false
        };
        let color = if enabled { INK } else { GREY };
        glyph(ui, item.left_center() + vec2(15., 0.), I::Image, 19., color);
        text(
            ui,
            item.left() + 33.,
            item.center().y,
            label,
            15.,
            true,
            color,
        );
        if clicked {
            self.choose_photos();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.login.grant_for_test(true);
        app.account.avatar = None;
        app.account.handle = "reader".into();
        app.edit(app.new_draft());
        app
    }

    fn frame(app: &mut App, dropped_files: Vec<DroppedFile>) -> String {
        let output = app.ctx.clone().run(
            RawInput {
                screen_rect: Some(rect(0., 0., 700., 600.)),
                events: vec![Event::PointerMoved(pos2(330., 295.))],
                focused: true,
                dropped_files,
                ..Default::default()
            },
            |ctx| app.dialogs(ctx),
        );
        assert!(output.platform_output.commands.is_empty());
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn photo() -> DroppedFile {
        DroppedFile {
            path: Some(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/avatar-1.jpg"),
            ),
            ..Default::default()
        }
    }

    #[test]
    fn unapproved_drops_are_never_queued_or_imported_later() {
        let mut app = fixture();
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        let labels = frame(&mut app, vec![photo()]);
        assert!(labels.contains("Allow photo uploads"));
        assert!(labels.contains("“Reply” uploads and sends in one click."));
        assert!(app.photo_access && !app.allow_photos());
        assert!(!app.photos.busy() && app.photos.len() == 0);
        app.login.extras.photos = true;
        frame(&mut app, vec![]);
        assert!(!app.photos.busy() && app.photos.len() == 0);
        assert!(app.manual.editor.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn using_a_card_preserves_the_original_and_only_attaches_after_consent() {
        let mut app = fixture();
        app.draft.card = Some("Original artwork".into());
        app.draft.body = "Caption".into();
        let original = app.draft.id;
        app.compose_card(ICON.to_vec());
        assert_eq!(app.draft.id, original);
        assert!(!app.photos.busy());
        app.login.extras.photos = true;
        app.compose_card(ICON.to_vec());
        assert!(app.photos.busy() && app.draft.card.is_none());
        assert_ne!(app.draft.id, original);
        assert_eq!(app.draft.body, "Caption");
        assert_eq!(
            app.store.data.drafts[0].card.as_deref(),
            Some("Original artwork")
        );
        assert_eq!(app.store.data.drafts[0].id, original);
        assert!(app.manual.editor.is_none() && app.browser_requests.is_empty());
        app.close_dialog();
        assert!(!app.photos.busy() && app.photos.len() == 0);
    }

    #[test]
    fn photo_previews_are_local_and_end_at_editor_close() {
        let mut app = fixture();
        app.login.extras.photos = true;
        app.draft.body = "Caption only in drafts".into();
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        frame(&mut app, vec![photo(), photo()]);
        let until = Instant::now() + Duration::from_secs(8);
        while app.photos.busy() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
            frame(&mut app, vec![]);
        }
        assert_eq!(app.photos.len(), 2, "{:?}", app.error);
        // Exercise the sanitizer and the real API format check together.
        let photos = app.photos.bytes();
        let ready = zitter_api::manual::photo_script(
            "reader",
            "7",
            &app.draft.body,
            None,
            &[&photos[0], &photos[1]],
            zitter_api::manual::ComposeStep::Prepare,
        );
        assert!(ready.is_ok());
        let labels = frame(&mut app, vec![]);
        assert!(labels.contains("Drafts save text only.") && !labels.contains("avatar-1"));
        app.confirming = true;
        frame(&mut app, vec![photo()]);
        assert!(app.photos.len() == 2 && !app.photos.busy());
        app.cancel_review();
        assert_eq!(app.photos.textures().count(), 2);
        app.close_dialog();
        assert_eq!(app.photos.len(), 0);
        assert_eq!(app.store.data.drafts.len(), 1);
        assert_eq!(app.store.data.drafts[0].body, "Caption only in drafts");
        let record = serde_json::to_string(&app.store.data.drafts).unwrap();
        assert!(!record.contains("avatar-1") && !record.contains("photos"));
        assert!(
            app.manual.editor.is_none()
                && app.x.surface.is_none()
                && app.browser_requests.is_empty()
        );
    }
}
