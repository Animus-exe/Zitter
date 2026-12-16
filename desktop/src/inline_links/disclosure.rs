//! Inline expansion belongs to one signed-in timeline. The native view can
//! reveal text it already has. Only an explicit request for the rest of a
//! server preview should open the conversation.
use super::*;
use std::hash::Hash;

const PREVIEW_ROWS: usize = 15;
const CONTROL_HEIGHT: f32 = 27.;
const GAP: f32 = 18.;

#[derive(Clone, Copy, Default)]
pub(crate) struct Disclosure {
    id: Option<Id>,
    expanded: bool,
}

// Only an opaque ID and a marker live in egui's temporary map. Reading
// closed rows never allocates a new entry or retains post text.
#[derive(Clone, Copy)]
struct Expanded;

pub(crate) fn clear_expanded(ctx: &Context) {
    ctx.data_mut(|data| data.remove_by_type::<Expanded>());
}

impl Disclosure {
    pub(crate) fn for_post(ui: &Ui, post: &Post, enabled: bool, scope: impl Hash) -> Self {
        if !enabled {
            return Self::default();
        }
        let id = ui.make_persistent_id(("post-expansion", scope, &post.author.handle, &post.id));
        Self {
            id: Some(id),
            expanded: ui.data(|data| data.get_temp::<Expanded>(id).is_some()),
        }
    }

    pub(crate) fn expanded(self) -> bool {
        self.expanded
    }

    pub(super) fn row_limit(self) -> usize {
        if self.expanded {
            usize::MAX
        } else {
            PREVIEW_ROWS
        }
    }

    pub(super) fn controls(self, ui: &Ui, post: &Post, text: &Galley) -> Option<Controls> {
        let state = self.id?;
        let local = text.elided || text.rows.len() > PREVIEW_ROWS;
        let (primary, secondary) = match (local, self.expanded, post.truncated) {
            (true, false, _) => (Intent::Expand, None),
            (true, true, partial) => (Intent::Collapse, partial.then_some(Intent::OpenFull)),
            (false, _, true) => (Intent::Open, None),
            _ => return None,
        };
        let width = text.job.wrap.max_width;
        let id = state.with((&post.text, post.truncated));
        let first = Control::new(ui, id, primary, width);
        let second = secondary.map(|intent| Control::new(ui, id, intent, width));
        let stacked = second
            .as_ref()
            .is_some_and(|other| first.label.size().x + GAP + other.label.size().x > width);
        Some(Controls {
            state,
            first,
            second,
            stacked,
        })
    }
}

#[derive(Clone, Copy, Hash)]
enum Intent {
    Expand,
    Collapse,
    Open,
    OpenFull,
}

pub(super) struct Controls {
    state: Id,
    first: Control,
    second: Option<Control>,
    stacked: bool,
}

struct Control {
    intent: Intent,
    id: Id,
    label: Arc<Galley>,
}

impl Control {
    fn new(ui: &Ui, scope: Id, intent: Intent, width: f32) -> Self {
        let label = match intent {
            Intent::Expand | Intent::Open => "Show more",
            Intent::Collapse => "Show less",
            Intent::OpenFull => "Open full post",
        };
        let mut job = LayoutJob::simple(label.into(), font(15., true), tone(ui, INK), width);
        job.wrap.max_rows = 1;
        Self {
            intent,
            id: scope.with(intent),
            label: ui.painter().layout_job(job),
        }
    }

    fn draw(&self, ui: &Ui, origin: Pos2) -> bool {
        let size = self.label.size();
        let width = size.x.min(self.label.job.wrap.max_width);
        let rect = Rect::from_min_size(origin, vec2(width, CONTROL_HEIGHT));
        let hit = rect.intersect(ui.clip_rect());
        if !hit.is_positive() {
            return false;
        }
        let response = ui
            .interact(hit, self.id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                true,
                if matches!(self.intent, Intent::Open) {
                    "Show more in full post"
                } else {
                    self.label.text()
                },
            )
        });
        let pos = origin + vec2(0., (CONTROL_HEIGHT - size.y) / 2.);
        let painter = ui.painter().with_clip_rect(hit);
        painter.galley(pos, self.label.clone(), tone(ui, INK));
        if response.has_focus() || response.hovered() {
            painter.hline(
                rect.x_range(),
                pos.y + size.y,
                Stroke::new(1., tone(ui, INK)),
            );
        }
        response.clicked()
            && response
                .interact_pointer_pos()
                .is_none_or(|p| hit.contains(p))
    }
}

impl Body<'_> {
    fn text_height(&self) -> f32 {
        if self.galley.text().is_empty() {
            0.
        } else {
            self.galley.size().y
        }
    }

    pub(crate) fn height(&self) -> f32 {
        self.text_height()
            + self.controls.as_ref().map_or(0., |controls| {
                if controls.stacked {
                    CONTROL_HEIGHT * 2.
                } else {
                    CONTROL_HEIGHT
                }
            })
    }

    /// None leaves the row's other targets alone. Some(false) consumes a
    /// local toggle. Some(true) asks the timeline to open the selected post.
    pub(crate) fn disclose(&self, ui: &Ui, origin: Pos2) -> Option<bool> {
        let controls = self.controls.as_ref()?;
        let first = origin + vec2(0., self.text_height());
        let clicked = controls.first.draw(ui, first);
        if let Some(second) = &controls.second {
            let offset = if controls.stacked {
                vec2(0., CONTROL_HEIGHT)
            } else {
                vec2(controls.first.label.size().x + GAP, 0.)
            };
            if second.draw(ui, first + offset) {
                return Some(true);
            }
        }
        if !clicked {
            return None;
        }
        match controls.first.intent {
            Intent::Expand => ui.data_mut(|d| d.insert_temp(controls.state, Expanded)),
            Intent::Collapse => {
                ui.data_mut(|d| d.remove::<Expanded>(controls.state));
                // At the bottom of a very long post, collapsing should not
                // strand the reader a screenful into the next conversation.
                if let Some(last) = self.galley.rows.get(PREVIEW_ROWS - 1)
                    && origin.y + last.pos.y + last.size.y < ui.clip_rect().top()
                {
                    ui.scroll_to_rect_animation(
                        Rect::from_min_size(origin - vec2(0., 36.), Vec2::splat(1.)),
                        Some(Align::Min),
                        eframe::egui::style::ScrollAnimation::none(),
                    );
                }
            }
            Intent::Open | Intent::OpenFull => return Some(true),
        }
        ui.ctx().request_repaint();
        Some(false)
    }
}
