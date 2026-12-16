//! Publication status belongs to a single signed-in session. The transient
//! receipt contains no draft content, uploaded media or page-supplied URLs.
use super::*;
use zitter_api::manual::Publication;

const LIFETIME: Duration = Duration::from_secs(12);

pub(super) struct Receipt {
    owner: Id,
    post: Option<u64>,
    reply: bool,
    label: &'static str,
    expires: Instant,
    copied: Option<Instant>,
}

impl Receipt {
    fn path(&self, handle: &str) -> Option<String> {
        let path = format!("/{handle}/status/{}", self.post?);
        (zitter_api::account::valid_path(&path)
            && !handle.eq_ignore_ascii_case("i")
            && !handle.contains('/'))
        .then_some(path)
    }
}

enum Click {
    View,
    Copy,
    Dismiss,
}

impl App {
    pub(crate) fn mark_publication_pending(&mut self, pending: bool) {
        self.draft.publication_pending = pending;
        // No images are written to disk. A photo-only submission has no
        // saved text that could be reopened and sent again after relaunch.
        if !self.draft.is_empty() {
            self.store.data.put(&self.draft);
            self.store.save();
        }
    }

    pub(super) fn show_publication(&mut self, result: Publication, draft: &Draft, photos: bool) {
        let post = match result {
            Publication::Sent => None,
            Publication::Identified(id) => Some(id),
        };
        let label = if draft.reply {
            "Reply sent"
        } else if draft.quote {
            "Quote posted"
        } else if photos {
            "Photo post sent"
        } else {
            "Post sent"
        };
        self.toast = None;
        self.manual.receipt = Some(Receipt {
            owner: self.like_owner(),
            post,
            reply: draft.reply,
            label,
            expires: Instant::now() + LIFETIME,
            copied: None,
        });
        self.ctx.request_repaint();
        self.ctx.request_repaint_after(LIFETIME);
    }

    pub(crate) fn publication_notice(&mut self, ctx: &Context) -> bool {
        let Some(mut receipt) = self.manual.receipt.take() else {
            return false;
        };
        let now = Instant::now();
        if now >= receipt.expires || receipt.owner != self.like_owner() || !self.thread_session() {
            return false;
        }
        if self.dialog != Dialog::None
            || self.store.error.is_some()
            || self.error.is_some()
            || self.toast.is_some()
            || self.x.pane.is_some()
            || Popup::is_any_open(ctx)
            || self.chat.protects_draft()
        {
            self.manual.receipt = Some(receipt);
            return false;
        }
        let path = receipt.path(&self.account.handle);
        let mut click = None;
        let copied = receipt.copied.is_some_and(|until| until > now);
        let action = match (path.is_some(), receipt.reply) {
            (true, true) => "View reply",
            (true, false) => "View post",
            (false, true) => "My replies",
            (false, false) => "My posts",
        };
        Area::new(Id::new("publication-receipt"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0., -24.))
            .movable(false)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(tone(ui, INK))
                    .corner_radius(24)
                    .inner_margin(Margin::symmetric(10, 8))
                    .shadow(ui.visuals().popup_shadow)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.;
                            let (mark, _) = ui.allocate_exact_size(vec2(26., 30.), Sense::hover());
                            glyph(ui, mark.center(), I::Check, 18., WHITE);
                            ui.label(
                                RichText::new(if copied { "Link copied" } else { receipt.label })
                                    .font(font(15., true))
                                    .color(tone(ui, WHITE)),
                            );
                            ui.add_space(8.);
                            let view = ui.add(
                                Button::new(
                                    RichText::new(action)
                                        .font(font(14., true))
                                        .color(tone(ui, INK)),
                                )
                                .fill(tone(ui, WHITE))
                                .stroke(Stroke::NONE)
                                .corner_radius(16)
                                .min_size(vec2(100., 32.)),
                            );
                            if view.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                click = Some(Click::View);
                            }
                            if path.is_some()
                                && receipt_button(
                                    ui,
                                    if copied { I::Check } else { I::Link },
                                    "Copy post link",
                                )
                            {
                                click = Some(Click::Copy);
                            }
                            if receipt_button(ui, I::X, "Dismiss confirmation") {
                                click = Some(Click::Dismiss);
                            }
                        });
                    });
            });
        if !ctx.input(|i| i.focused && i.viewport().minimized != Some(true)) {
            click = None;
        }
        match click {
            Some(Click::Dismiss) => return true,
            Some(Click::View) => {
                if let Some(path) = path {
                    self.discover_target(&path);
                } else {
                    self.check_my_publications(receipt.reply);
                }
                return true;
            }
            Some(Click::Copy) => {
                if let Some(path) = path {
                    ctx.copy_text(format!("https://x.com{path}"));
                    let feedback = Duration::from_secs(2);
                    receipt.copied = Some(now + feedback);
                    ctx.request_repaint_after(feedback);
                }
            }
            None => {}
        }
        self.manual.receipt = Some(receipt);
        true
    }
}

fn receipt_button(ui: &mut Ui, icon: I, tip: &str) -> bool {
    let (area, response) = ui.allocate_exact_size(Vec2::splat(32.), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), tip));
    if response.hovered() || response.has_focus() {
        border(ui, area, 16, WHITE);
    }
    glyph(ui, area.center(), icon, 17., WHITE);
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_receipt_contains_only_a_verified_route_and_expires_with_the_session() {
        let (mut app, _) = super::super::tests::fixture();
        let draft = app.new_draft();
        app.show_publication(Publication::Sent, &draft, false);
        assert!(
            app.manual
                .receipt
                .as_ref()
                .unwrap()
                .path(&app.account.handle)
                .is_none()
        );
        app.show_publication(Publication::Identified(2132512810214506531), &draft, false);
        let receipt = app.manual.receipt.as_ref().unwrap();
        assert_eq!(
            receipt.path(&app.account.handle).unwrap(),
            "/reader/status/2132512810214506531"
        );
        for bad in ["i", "saved/path", "a?", "home", ""] {
            assert!(receipt.path(bad).is_none());
        }
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
        app.account.id = "changed".into();
        assert!(!app.publication_notice(&app.ctx.clone()));
        assert!(app.manual.receipt.is_none());
        app.show_publication(Publication::Sent, &draft, false);
        app.manual.receipt.as_mut().unwrap().expires = Instant::now();
        assert!(!app.publication_notice(&app.ctx.clone()));
        assert!(app.manual.receipt.is_none() && app.x.pane.is_none());
    }
}
