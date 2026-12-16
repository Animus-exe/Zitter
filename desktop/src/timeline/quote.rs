//! Native quote strip. Its height is reserved in the reading column so
//! the feed and the inline video player never cover the submit button.
use super::*;
use zitter_api::manual::quote_text;

fn length(draft: &Draft) -> Option<usize> {
    let post = draft.reference.as_ref()?;
    let comment = draft.body.trim().replace("\r\n", "\n");
    quote_text(&comment, (&post.id, &post.author.handle))
        .ok()
        .map(|value| value.chars().count())
}

fn excerpt(post: &Post) -> String {
    let text = post
        .text
        .split_whitespace()
        .take(70)
        .collect::<Vec<_>>()
        .join(" ");
    if !text.is_empty() {
        text
    } else if post.video.is_some() {
        "Video".into()
    } else if !post.photos.is_empty() {
        "Photo".into()
    } else {
        format!("x.com/{}/status/{}", post.author.handle, post.id)
    }
}

impl App {
    pub(super) fn quote_panel(&mut self, ui: &mut Ui, area: Rect) -> Rect {
        if self.manual.quote.is_none() {
            if let Some(until) = self.manual.quote_sent {
                if until > Instant::now() {
                    ui.ctx()
                        .request_repaint_after(until.saturating_duration_since(Instant::now()));
                    let edge = area.bottom() - 43.;
                    line(ui, area.left(), edge, area.width());
                    glyph(ui, pos2(area.left() + 29., edge + 21.), I::Check, 18., INK);
                    text(
                        ui,
                        area.left() + 49.,
                        edge + 21.,
                        "Quote posted",
                        14.,
                        true,
                        INK,
                    );
                    return area.with_max_y(edge);
                }
                self.manual.quote_sent = None;
            }
            return area;
        }
        let busy = self.inline_quote_busy();
        let other_action = self.sharing_in_flight()
            || self.follow_in_flight()
            || self.heart_in_flight()
            || self.x.updates.refreshing();
        let allowed = self.allow_quotes();
        let Some(draft) = self.manual.quote.as_mut() else {
            return area;
        };
        let Some(post) = draft.reference.as_ref() else {
            return area;
        };
        let pending = draft.publication_pending && !busy;
        let locked = busy || pending || other_action;
        let left = area.left() + 67.;
        let right = area.right() - 18.;
        let width = right - left;
        let tip = if busy {
            None
        } else if let Some(reason) = self.manual.quote_error.as_deref() {
            Some(reason)
        } else if !allowed {
            Some("Enable “Quote” in Settings → Access to X to publish.")
        } else {
            None
        };
        let info = tip.map(|s| wrapped(ui, s, 13., 18., width, 4, BODY));
        let info_height = info.as_ref().map_or(0., |g| g.size().y + 9.);
        let top = area.bottom() - 193. - info_height;
        let column = area.with_max_y(top);
        line(ui, area.left(), top, area.width());
        avatar(
            ui,
            &mut self.media,
            &self.account,
            pos2(area.left() + 36., top + 34.),
            38.,
        );
        let field = rect(left, top + 15., width - 33., 53.);
        let id = Id::new(("inline-quote", draft.id, &self.account.handle));
        if !locked && std::mem::take(&mut self.manual.quote_focus) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let mut editor = ui.new_child(UiBuilder::new().max_rect(field).id_salt(id));
        editor.set_clip_rect(field.intersect(ui.clip_rect()));
        let input = ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut editor, |ui| {
                ui.add(
                    TextEdit::multiline(&mut draft.body)
                        .id(id)
                        .interactive(!locked)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .layouter(&mut edit_layout(18.))
                        .font(font(18., false))
                        .frame(false)
                        .margin(0)
                        .hint_text(RichText::new("Add a comment").color(tone(ui, GREY))),
                )
            })
            .inner;
        let close = !busy
            && icon_button(
                ui,
                pos2(right - 12., top + 25.),
                I::X,
                "Close quote and keep draft (Esc)",
            );
        let card = rect(left, top + 74., width, 60.);
        border(ui, card, 13, STROKE);
        glyph(ui, pos2(left + 20., card.top() + 18.), I::Quote, 15., GREY);
        let byline = format!("Quoting @{}", post.author.handle);
        text(
            ui,
            left + 35.,
            card.top() + 18.,
            elide(ui, &byline, 14., true, width - 50.),
            14.,
            true,
            INK,
        );
        text(
            ui,
            left + 13.,
            card.top() + 40.,
            elide(ui, &excerpt(post), 14., false, width - 26.),
            14.,
            false,
            BODY,
        );
        if let Some(info) = info {
            ui.painter()
                .galley(pos2(left, card.bottom() + 7.), info, tone(ui, BODY));
        }
        let cy = area.bottom() - 29.;
        let mut changed = input.changed();
        if !locked {
            changed |= emoji_picker::button(ui, pos2(left + 11., cy), id, &mut draft.body);
        }
        let count = length(draft);
        let ready = !locked
            && allowed
            && !changed
            && !draft.is_empty()
            && self
                .manual
                .quote_ready_at
                .is_none_or(|at| Instant::now() >= at)
            && count.is_some_and(|v| v <= 280);
        let button = rect(
            right - if pending { 216. } else { 88. },
            cy - 18.,
            if pending { 216. } else { 88. },
            36.,
        );
        let acknowledge = pending && pill(ui, button, "I checked, it wasn’t posted", false);
        let mut submit = false;
        if !pending {
            if let Some(n) = count {
                ui.painter().text(
                    pos2(button.left() - 14., cy),
                    Align2::RIGHT_CENTER,
                    format!("{n} / 280"),
                    font(13., n > 280),
                    tone(ui, if n > 280 { INK } else { GREY }),
                );
            }
            let response = ui.interact(
                button,
                id.with("publish"),
                if ready {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ready, "Post quote"));
            box_fill(
                ui,
                button,
                18,
                if !ready {
                    DIM
                } else if response.hovered() {
                    PRESSED
                } else {
                    INK
                },
            );
            if busy {
                Spinner::new().color(tone(ui, WHITE)).paint_at(
                    ui,
                    Rect::from_center_size(button.center(), Vec2::splat(17.)),
                );
            } else {
                centered(ui, button.center(), "Post", 15., true, WHITE);
                if ready {
                    submit = response.on_hover_cursor(CursorIcon::PointingHand).clicked();
                }
            }
        }
        if changed {
            self.manual.quote_error = None;
            self.store.data.put(draft);
            self.save_soon();
        }
        if !Popup::is_any_open(ui.ctx()) && self.dialog == Dialog::None {
            if close {
                input.surrender_focus();
                self.close_inline_quote();
            } else if acknowledge {
                self.clear_quote_uncertainty();
            } else if submit {
                input.surrender_focus();
                self.submit_inline_quote();
            }
        }
        column
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window() -> (App, Post) {
        let ctx = Context::default();
        configure(&ctx);
        let mut app =
            App::with_stores(&ctx, Store::temporary_account(), Store::temporary_account());
        app.session = Session::SignedIn;
        app.login.grant_for_test(true);
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.welcome = None;
        let p = super::super::post_tests::post();
        app.posts = vec![p.clone()];
        (app, p)
    }

    fn draw(app: &mut App, width: f32, events: Vec<Event>) -> Rect {
        let ctx = app.ctx.clone();
        let mut feed = Rect::NOTHING;
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(rect(0., 0., width, 600.)),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| {
                app.shortcuts(ctx);
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    feed = app.quote_panel(ui, ui.max_rect());
                });
            },
        );
        feed
    }

    #[test]
    fn quote_reserves_space_saves_comment_and_never_posts_on_escape_or_reopen() {
        for width in [420., 620.] {
            let (mut app, post) = window();
            app.store.data.quick = "Independent draft".into();
            app.begin_inline_quote(&post);
            let feed = draw(&mut app, width, vec![]);
            assert!(feed.height() < 480. && feed.height() > 300.);
            assert!(app.dialog == Dialog::None && app.manual.editor.is_none());
            draw(&mut app, width, vec![Event::Text("Comment 🪴".into())]);
            let draft = app.manual.quote.as_ref().unwrap().clone();
            assert_eq!(draft.body, "Comment 🪴");
            assert_eq!(
                length(&draft),
                Some(
                    "Comment 🪴\nhttps://x.com/terrain/status/197"
                        .chars()
                        .count()
                )
            );
            let full = draw(
                &mut app,
                width,
                vec![Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
            );
            assert_eq!(full.height(), 600.);
            assert!(app.manual.quote.is_none() && app.manual.editor.is_none());
            assert!(
                app.store
                    .data
                    .drafts
                    .iter()
                    .any(|d| d.quote && d.body == draft.body)
            );
            app.edit(draft);
            assert!(app.dialog == Dialog::None && app.manual.editor.is_none());
            assert_eq!(app.manual.quote.as_ref().unwrap().body, "Comment 🪴");
            assert_eq!(app.store.data.quick, "Independent draft");
            assert!(app.toast.is_none() && app.browser_requests.is_empty());
        }
    }

    #[test]
    fn opening_a_different_view_or_touching_an_empty_post_button_never_publishes() {
        let (mut app, post) = window();
        app.begin_inline_quote(&post);
        draw(&mut app, 520., vec![]);
        let pos = pos2(458., 571.);
        for pressed in [true, false] {
            draw(
                &mut app,
                520.,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(app.manual.editor.is_none() && app.manual.quote_error.is_none());
        app.view = View::Profile;
        assert!(app.quote_left_context());
        app.close_inline_quote();
        assert!(app.store.data.drafts.is_empty() && app.browser_requests.is_empty());
    }
}
