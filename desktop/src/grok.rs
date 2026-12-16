//! In-memory Grok workspace. Editing and copying stay local. Connecting,
//! preparing and submitting require distinct actions in the native view.
use crate::style::*;

/// Release gate shared by navigation, context tools and the session bridge.
pub(crate) const AVAILABLE: bool = false;
pub(crate) const LOCKED: &str = "Grok is locked while integration is in progress.";
use eframe::egui::*;
use zitter_api::Post;
#[cfg(target_os = "macos")]
mod live;
#[cfg(target_os = "macos")]
mod turn;
#[cfg(target_os = "macos")]
use live::Phase;

pub enum Command {
    #[cfg(target_os = "macos")]
    Prepare,
    #[cfg(target_os = "macos")]
    Send,
    Open,
    CopyAndOpen(String),
    Back,
}

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Question,
    Post,
    Thread,
    Draft,
    Report,
}

struct Style(I, &'static str, &'static str);

impl Source {
    fn heading(self) -> &'static str {
        match self {
            Self::Question => "What would you like to know?",
            Self::Post => "Prompt about this post",
            Self::Thread => "Explore this conversation",
            Self::Draft => "Work on your draft",
            Self::Report => "Review your engagement",
        }
    }

    fn styles(self) -> [Style; 3] {
        let reply = Style(
            I::Reply,
            "Reply",
            "Suggest three short replies that add a new perspective. Keep each under 280 characters and avoid inventing personal experiences.",
        );
        match self {
            Self::Question => [
                Style(I::MessageCircle, "Ask", ""),
                Style(
                    I::Telescope,
                    "Research",
                    "What do reliable sources say about this topic? Link to primary sources and explain any disagreement.\n\n",
                ),
                Style(
                    I::Lightbulb,
                    "Post ideas",
                    "Suggest five original X posts about this topic. Give each a distinct angle and an idea for a visual that needs no face on camera.\n\n",
                ),
            ],
            Self::Post => [
                Style(
                    I::BookOpen,
                    "Explain",
                    "Explain the main point in plain language. What background would help me understand it?",
                ),
                Style(
                    I::SearchCheck,
                    "Check facts",
                    "Which claims can be verified? Link to primary sources for each one and flag anything still uncertain.",
                ),
                reply,
            ],
            Self::Thread => [
                Style(
                    I::ListChecks,
                    "Recap",
                    "Summarize the conversation in three points. Attribute the main ideas and identify any unresolved questions.",
                ),
                Style(
                    I::MessagesSquare,
                    "Compare",
                    "Where do the authors agree and disagree? Distinguish evidence from opinion and point out missing context.",
                ),
                reply,
            ],
            Self::Draft => [
                Style(
                    I::PenLine,
                    "Polish",
                    "Edit this draft for clarity while preserving my tone and meaning. Show the revision and briefly explain the changes.",
                ),
                Style(
                    I::AlignLeft,
                    "Shorten",
                    "Condense this draft into one post under 280 characters. Keep the strongest detail and avoid adding new claims.",
                ),
                Style(
                    I::Feather,
                    "Openings",
                    "Write three possible opening lines for this draft. Try a question, a concrete observation and a surprising contrast.",
                ),
            ],
            Self::Report => [
                Style(
                    I::ChartNoAxesColumn,
                    "Review",
                    "Review this small sample of engagement counts. Describe the patterns, show your calculations and explain what the sample is too small to establish.",
                ),
                Style(
                    I::ScanSearch,
                    "Caveats",
                    "Which conclusions would be premature from these counts? Explain potential bias, missing denominators and the effect of outliers.",
                ),
                Style(
                    I::Lightbulb,
                    "Next test",
                    "Propose one small publishing experiment based on these counts. Define a comparison, a metric and a stopping point. Avoid assuming causation.",
                ),
            ],
        }
    }
}

const MAX_CONTEXT: usize = 8_000;
const MAX_POSTS: usize = 20;
const EDIT_ID: &str = "grok-prompt";

pub struct Grok {
    #[cfg(target_os = "macos")]
    live: live::Live,
    source: Source,
    pub(super) draft_id: Option<i64>,
    label: String,
    context: String,
    prompts: [String; 3],
    selected: usize,
    focus: bool,
    reset: bool,
}

impl Default for Grok {
    fn default() -> Self {
        Self::new(Source::Question, "", "")
    }
}

impl Grok {
    fn new(source: Source, label: &str, context: &str) -> Self {
        let mut context_text = context.trim().chars().take(MAX_CONTEXT).collect::<String>();
        let mut label = label.to_owned();
        if context_text.len() < context.trim().len() {
            label.push_str(" · excerpt");
            context_text.push('…');
        }
        Self {
            #[cfg(target_os = "macos")]
            live: live::Live::default(),
            source,
            draft_id: None,
            label,
            context: context_text,
            prompts: source.styles().map(|style| style.2.to_owned()),
            selected: 0,
            focus: true,
            reset: true,
        }
    }

    pub fn for_post(&mut self, post: &Post) {
        *self = Self::new(Source::Post, "Post", &excerpt(post));
    }

    pub fn for_thread(&mut self, posts: &[Post]) {
        if posts.is_empty() {
            *self = Self::default();
            return;
        }
        let mut context = String::new();
        let mut count = 0;
        for post in posts.iter().take(MAX_POSTS) {
            if !context.is_empty() {
                context.push_str("\n\n");
            }
            context.push_str(&excerpt(post));
            count += 1;
            if context.chars().count() >= MAX_CONTEXT {
                break;
            }
        }
        let label = if count == posts.len() {
            format!(
                "Thread · {count} {}",
                if count == 1 { "post" } else { "posts" }
            )
        } else {
            format!("Thread · first {count} of {} posts", posts.len())
        };
        *self = Self::new(Source::Thread, &label, &context);
    }

    pub fn for_draft(&mut self, text: &str) {
        *self = Self::new(Source::Draft, "Draft", text);
    }

    pub fn for_report(&mut self, summary: &str) {
        *self = Self::new(Source::Report, "Engagement counts", summary);
    }

    fn prompt(&self) -> Option<String> {
        let question = self.prompts[self.selected].trim();
        if question.is_empty() {
            return None;
        }
        let mut output = question.to_owned();
        if !self.context.is_empty() {
            output.push_str("\n\n");
            output.push_str(&self.label);
            output.push('\n');
            output.push_str(&self.context);
        }
        Some(output)
    }

    fn copy_command(&self) -> Option<Command> {
        self.prompt().map(Command::CopyAndOpen)
    }

    pub fn show(&mut self, ui: &mut Ui, area: Rect, _signed_in: bool) -> Option<Command> {
        let top = area.top() + if cfg!(target_os = "macos") { 56. } else { 40. };
        if icon_button(
            ui,
            pos2(area.left() + 31., top),
            I::ArrowLeft,
            if self.draft_id.is_some() {
                "Back to your draft (Esc)"
            } else {
                "Back"
            },
        ) {
            return Some(Command::Back);
        }
        text(ui, area.left() + 58., top, "Grok", 22., true, INK);
        let fresh_prompt = self.source != Source::Question || !self.prompts[0].is_empty();
        #[cfg(target_os = "macos")]
        let fresh_prompt = fresh_prompt || self.live.phase == Phase::Done;
        if fresh_prompt {
            let fresh = rect(area.right() - 173., top - 18., 148., 36.);
            if button(ui, fresh, I::Plus, "New question", ButtonKind::Quiet)
                .on_hover_text("Clear this prompt and its context")
                .clicked()
            {
                *self = Self {
                    draft_id: self.draft_id,
                    ..Self::default()
                };
            }
        }
        line(ui, area.left(), top + 30., area.width());
        #[cfg(target_os = "macos")]
        if matches!(
            self.live.phase,
            Phase::Preparing | Phase::Prepared | Phase::Sending | Phase::Reading | Phase::Done
        ) {
            return self.turn(ui, area.with_min_y(top + 31.));
        }

        let width = (area.width() - 56.).min(624.);
        let center = area.center().x;
        let left = center - width / 2.;
        let has_context = !self.context.is_empty();
        let spare = (area.height() - 600.).clamp(0., 350.);
        let y = top + 50. + spare * 0.18;
        let style_top = if has_context {
            spark(ui, pos2(left + 14., y + 16.), 28.);
            text(
                ui,
                left + 39.,
                y + 16.,
                self.source.heading(),
                23.,
                true,
                INK,
            );
            let preview = rect(left, y + 49., width, 107. + spare * 0.27);
            if self.preview(ui, preview) {
                self.context.clear();
                self.label.clear();
                self.focus = true;
                ui.ctx().request_repaint();
            }
            preview.bottom() + 20.
        } else {
            let emblem = pos2(center, y + 53. + spare * 0.16);
            spark(ui, emblem, 62.);
            centered(
                ui,
                emblem + vec2(0., 64.),
                self.source.heading(),
                if width < 480. { 24. } else { 29. },
                true,
                INK,
            );
            emblem.y + 110. + spare * 0.04
        };
        let styles = self.source.styles();
        let chip_widths = styles.each_ref().map(|style| {
            ui.painter()
                .layout_no_wrap(style.1.into(), font(14.5, true), tone(ui, INK))
                .size()
                .x
                + 56.
        });
        let mut x = if has_context {
            left
        } else {
            center - (chip_widths.iter().sum::<f32>() + 16.) / 2.
        };
        for (i, style) in styles.iter().enumerate() {
            let r = rect(x, style_top, chip_widths[i], 37.);
            x = r.right() + 8.;
            let kind = if i == self.selected {
                ButtonKind::Solid
            } else {
                ButtonKind::Outline
            };
            let response =
                button(ui, r, style.0, style.1, kind).on_hover_text(if style.2.is_empty() {
                    "Write your own question"
                } else {
                    style.2
                });
            if response.clicked() {
                self.selected = i;
                self.focus = true;
                self.reset = true;
            }
        }
        let editor = rect(left, style_top + 53., width, 180. + spare * 0.31);
        let command = self.editor(ui, editor, &styles[self.selected]);
        #[cfg(target_os = "macos")]
        let (privacy, destination) = match self.live.phase {
            Phase::Idle | Phase::Requested | Phase::Checking => (
                "Connecting opens a fresh Grok session on X.",
                "Your question stays local until you choose Prepare.",
            ),
            Phase::Ready => (
                "Prepare shares your question and any context with X.",
                "You’ll review the text before asking Grok.",
            ),
            Phase::Disconnected => (
                "Grok is disconnected. Your question stays local.",
                "Reconnect your X account to ask Grok.",
            ),
            Phase::Failed(e) => (
                e,
                "Your question is still here. Nothing will retry automatically.",
            ),
            _ if _signed_in => (
                "Only Copy is available. Your question stays local.",
                "Enable “Allow asking Grok” in Settings → Access to X.",
            ),
            _ => (
                "Your question stays local.",
                "Sign in to X and allow Grok in Settings to ask a question.",
            ),
        };
        #[cfg(not(target_os = "macos"))]
        let (privacy, destination) = (
            "Your question stays local.",
            "Grok conversations require the Mac app.",
        );
        let py = editor.bottom() + 25.;
        glyph(ui, pos2(left + 13., py), I::LockKeyhole, 15., GREY);
        text(ui, left + 31., py, privacy, 13.5, false, GREY);
        text(ui, left + 31., py + 20., destination, 13.5, false, GREY);
        command
    }

    fn preview(&mut self, ui: &mut Ui, area: Rect) -> bool {
        box_fill(ui, area, 17, SIDE);
        border(ui, area, 17, LINE);
        let x = area.left() + 18.;
        let y = area.top() + 24.;
        text(ui, x, y, &self.label, 14., true, INK);
        let count = self.context.chars().count();
        ui.painter().text(
            pos2(area.right() - 47., y),
            Align2::RIGHT_CENTER,
            format!("{count} character{}", if count == 1 { "" } else { "s" }),
            font(13., false),
            tone(ui, GREY),
        );
        let remove = icon_button(
            ui,
            pos2(area.right() - 23., y),
            I::X,
            "Remove context from this prompt",
        );
        let r = area.shrink2(vec2(18., 13.)).with_min_y(y + 17.);
        let mut child = ui.new_child(UiBuilder::new().max_rect(r).id_salt("grok-context"));
        child.set_clip_rect(r.intersect(ui.clip_rect()));
        let mut scroll = ScrollArea::vertical().auto_shrink([false, false]);
        if self.reset {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        let id = ui.make_persistent_id("grok-context-editor");
        if self.reset {
            ui.ctx()
                .data_mut(|d| d.remove::<text_edit::TextEditState>(id));
        }
        scroll.show(&mut child, |ui| {
            ui.add(
                TextEdit::multiline(&mut self.context)
                    .layouter(&mut crate::style::edit_layout(15.))
                    .id(id)
                    .font(font(15., false))
                    .text_color(tone(ui, BODY))
                    .margin(0)
                    .frame(false)
                    .desired_width(f32::INFINITY)
                    .desired_rows(2),
            )
            .on_hover_text("Edit the context for this question only");
        });
        remove
    }

    fn editor(&mut self, ui: &mut Ui, r: Rect, style: &Style) -> Option<Command> {
        let id = ui.make_persistent_id(EDIT_ID);
        if self.reset {
            ui.ctx()
                .data_mut(|d| d.remove::<text_edit::TextEditState>(id));
        }
        let focused = ui.memory(|m| m.has_focus(id) && m.is_above_modal_layer(ui.layer_id()));
        let shortcut = focused && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        let value = &mut self.prompts[self.selected];
        border(ui, r, 23, if focused { INK } else { STROKE });
        let input = r.shrink(20.).with_max_y(r.bottom() - 66.);
        let mut child = ui.new_child(UiBuilder::new().max_rect(input).id_salt("grok-input"));
        child.set_clip_rect(input.intersect(ui.clip_rect()));
        let mut scroll = ScrollArea::vertical().auto_shrink([false, false]);
        if self.reset {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        let edit = scroll
            .show(&mut child, |ui| {
                ui.add(
                    TextEdit::multiline(value)
                        .layouter(&mut crate::style::edit_layout(17.))
                        .id(id)
                        .font(font(17., false))
                        .margin(0)
                        .frame(false)
                        .desired_width(f32::INFINITY)
                        .desired_rows((input.height() / 21.).floor() as usize)
                        .hint_text(RichText::new("Write your prompt…").color(tone(ui, GREY))),
                )
            })
            .inner;
        if self.focus {
            edit.request_focus();
        }
        self.focus = false;
        self.reset = false;

        let y = r.bottom() - 34.;
        let x = r.left() + 27.;
        let clear = !value.is_empty();
        let reset = !style.2.is_empty() && value != style.2;
        if reset || clear {
            let (icon, label) = if reset {
                (I::RotateCcw, "Reset")
            } else {
                (I::X, "Clear")
            };
            let response = hit(ui, rect(x - 12., y - 16., 80., 32.));
            let color = if response.hovered() || response.has_focus() {
                INK
            } else {
                GREY
            };
            glyph(ui, pos2(x, y), icon, 16., color);
            text(ui, x + 15., y, label, 14., true, color);
            if response.clicked() {
                *value = if reset { style.2.into() } else { String::new() };
                self.focus = true;
                return None;
            }
        }
        let (label, width) = ("Copy", 100.);
        let right = r.right() - 13.;
        let ready = !value.trim().is_empty();
        #[cfg(target_os = "macos")]
        let right = if !matches!(self.live.phase, Phase::Disabled | Phase::Disconnected) {
            let action = rect(right - 138., y - 21., 138., 42.);
            match self.live.phase {
                Phase::Idle | Phase::Failed(_) => {
                    if button(ui, action, I::Sparkles, "Connect", ButtonKind::Solid)
                        .on_hover_text("Start a new Grok session without sharing your question")
                        .clicked()
                    {
                        self.live.phase = Phase::Requested;
                        ui.ctx().request_repaint();
                    }
                }
                Phase::Ready if ready => {
                    if button(ui, action, I::ArrowUp, "Prepare", ButtonKind::Solid)
                        .on_hover_text("Share the displayed question and context with X for review")
                        .clicked()
                    {
                        return Some(Command::Prepare);
                    }
                }
                Phase::Ready => {
                    box_fill(ui, action, 22, LIGHT);
                    centered(ui, action.center(), "Prepare", 15., true, DIM);
                }
                _ => {
                    ui.put(
                        Rect::from_center_size(action.center(), Vec2::splat(20.)),
                        Spinner::new(),
                    );
                }
            }
            action.left() - 8.
        } else {
            right
        };
        let copy = rect(right - width, y - 21., width, 42.);
        let key = if cfg!(target_os = "macos") {
            "⌘ Enter"
        } else {
            "Ctrl Enter"
        };
        let mut clicked = false;
        if ready {
            clicked = button(ui, copy, I::Copy, label, ButtonKind::Outline)
                .on_hover_text(format!("{label}  ·  {key}"))
                .clicked();
        } else {
            box_fill(ui, copy, 22, LIGHT);
            centered(ui, copy.center(), label, 15., true, DIM);
        }
        if ready && (clicked || shortcut) {
            self.copy_command()
        } else {
            None
        }
    }
}

fn excerpt(post: &Post) -> String {
    let body = post.text.trim();
    let body = if body.is_empty() { "[No text]" } else { body };
    if let Ok(link) = zitter_api::actions::thread(&post.id) {
        format!("@{}  ·  {link}\n{body}", post.author.handle)
    } else {
        format!("@{}\n{body}", post.author.handle)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ButtonKind {
    Quiet,
    Outline,
    Solid,
}

fn button(ui: &mut Ui, area: Rect, icon: I, label: &str, kind: ButtonKind) -> Response {
    let response = hit(ui, area);
    let radius = (area.height() / 2.).ceil() as u8;
    let ink = if kind == ButtonKind::Solid {
        box_fill(
            ui,
            area,
            radius,
            if response.hovered() { PRESSED } else { INK },
        );
        WHITE
    } else {
        if response.hovered() {
            box_fill(ui, area, radius, LIGHT);
        }
        if kind == ButtonKind::Outline {
            border(ui, area, radius, STROKE);
        }
        INK
    };
    if response.has_focus() {
        border(ui, area.expand(2.), radius + 2, INK);
    }
    let w = ui
        .painter()
        .layout_no_wrap(label.into(), font(14.5, true), tone(ui, ink))
        .size()
        .x;
    let start = area.center() - vec2((w + 25.) / 2., 0.);
    glyph(ui, start + vec2(8., 0.), icon, 17., ink);
    text(ui, start.x + 25., start.y, label, 14.5, true, ink);
    response
}

// Cut four arcs and a diagonal gap out of one monochrome square.
fn spark(ui: &Ui, center: Pos2, size: f32) {
    let bounds = Rect::from_center_size(center, Vec2::splat(size));
    let painter = ui.painter().with_clip_rect(bounds);
    let paper = tone(ui, WHITE);
    painter.rect_filled(bounds, 0, tone(ui, INK));
    for corner in [
        bounds.left_top(),
        bounds.right_top(),
        bounds.left_bottom(),
        bounds.right_bottom(),
    ] {
        painter.circle_filled(corner, size * 0.477, paper);
    }
    let axis = vec2(0.41, -0.56) * size;
    painter.line_segment(
        [center - axis, center + axis],
        Stroke::new(size * 0.058, paper),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::examples;

    fn output(workspace: &Grok) -> String {
        let Some(Command::CopyAndOpen(text)) = workspace.copy_command() else {
            panic!("expected prompt")
        };
        text
    }

    #[test]
    fn copy_only_includes_selected_prompt_and_visible_context() {
        let mut app = Grok::default();
        assert!(app.copy_command().is_none());
        let mut post = examples()[1].clone();
        post.author.name = "Hidden display name".into();
        post.photos = vec!["private-image".into()];
        app.for_post(&post);
        app.prompts[0] = "What does this mean?".into();
        assert_eq!(
            output(&app),
            format!(
                "What does this mean?\n\nPost\n@{}\n{}",
                post.author.handle, post.text
            )
        );
        app.for_draft("Unpublished thought");
        app.prompts[1] = "private edit".into();
        assert!(!output(&app).contains("private edit"));
        app.for_report("3 posts · 8 likes");
        assert!(output(&app).contains("small sample"));
        assert!(!output(&app).contains("Unpublished thought"));
        app.context.clear();
        assert_eq!(output(&app), app.prompts[0]);
    }

    #[test]
    fn thread_excerpts_are_bounded_and_keep_visible_order() {
        let mut app = Grok::default();
        let posts = examples();
        app.for_thread(&posts[..2]);
        assert!(
            output(&app).contains(&format!("{}\n\n@{}", posts[0].text, posts[1].author.handle))
        );
        app.for_thread(&vec![posts[0].clone(); 50]);
        assert!(app.label.contains("first 20 of 50"));
        app.for_draft(&"é".repeat(MAX_CONTEXT + 1));
        assert!(app.label.contains("excerpt"));
        assert_eq!(app.context.chars().count(), MAX_CONTEXT + 1);
        app.for_thread(&[]);
        assert!(app.copy_command().is_none());
    }

    #[test]
    fn frame_does_not_copy_or_navigate_until_the_user_acts() {
        let ctx = Context::default();
        configure(&ctx);
        let mut app = Grok::default();
        app.for_draft("Cloud study");
        for (w, h, dark) in [(500., 600., false), (815., 800., true)] {
            theme(&ctx, dark);
            let area = rect(0., 0., w, h);
            let mut frame = |events: Vec<Event>| {
                let mut action = None;
                let out = ctx.run(
                    RawInput {
                        screen_rect: Some(area),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                            action = app.show(ui, area, dark);
                        });
                    },
                );
                assert!(out.platform_output.commands.is_empty());
                action
            };
            assert!(frame(vec![]).is_none());
            let key = Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            };
            assert!(
                matches!(frame(vec![key]), Some(Command::CopyAndOpen(s)) if s.ends_with("Cloud study"))
            );
        }
    }
}
