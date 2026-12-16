//! Search navigation holds native rows only. A new search immediately drops
//! the old WebKit view, including any outstanding sample or delayed scroll.
use super::*;

const MAX_CARDS: usize = 160;
const HISTORY_LIMIT: usize = 6;
const FRESH: Duration = Duration::from_secs(120);

pub(super) struct Editor(pub(super) Context, pub(super) Id);
impl Drop for Editor {
    fn drop(&mut self) {
        let Self(ctx, id) = self;
        ctx.memory_mut(|m| m.surrender_focus(*id));
        if let Some(mut state) = text_edit::TextEditState::load(ctx, *id) {
            state.clear_undoer();
        }
        ctx.data_mut(|d| d.remove::<text_edit::TextEditState>(*id));
    }
}

pub(super) struct Snapshot {
    pub(super) page: Destination,
    rows: Vec<Card>,
    list: lists::ListView,
    scroll: f32,
    more: Progress,
    loaded: Instant,
}

impl Discover {
    pub(super) fn disconnected() -> Self {
        Self {
            result: Some(Err(
                "Verify your X account on Home to continue searching.".into()
            )),
            ..Default::default()
        }
    }

    pub(super) fn clear_page(&mut self, page: Destination) {
        self.advanced = None;
        self.editor = None;
        self.list = Default::default();
        self.input.zeroize();
        if let Destination::Search(q, _) = &page {
            self.input.clone_from(q);
        }
        self.focus = page == Destination::Explore;
        self.page = page;
        self.scroll = 0.;
        self.loaded = None;
        self.result = None;
        self.cursor = None;
        self.visit = None;
        self.more = Progress::Ready;
        self.revision = self.revision.wrapping_add(1);
    }

    pub(super) fn visit_page(&mut self, page: Destination) {
        if self.page == page {
            let list = std::mem::take(&mut self.list);
            self.clear_page(page);
            self.list = list;
            self.list.suggestions.clear();
            self.list.selection = None;
            return;
        }
        let list = self.list_destination(&page);
        let previous = self
            .history
            .iter()
            .position(|s| s.page == page)
            .and_then(|i| self.history.remove(i))
            .filter(|s| s.loaded.elapsed() < FRESH);
        // Keep only completed reads. A failed or superseded visit is never
        // replayed by Back and cannot displace a working result set.
        if let Some(Ok(rows)) = self.result.take() {
            self.history.push_back(Snapshot {
                page: std::mem::take(&mut self.page),
                rows,
                list: std::mem::take(&mut self.list),
                scroll: self.scroll,
                more: match self.more {
                    Progress::End | Progress::Limit => self.more,
                    _ => Progress::Expired,
                },
                loaded: self.loaded.unwrap_or_else(Instant::now),
            });
            if self.history.len() > HISTORY_LIMIT {
                self.history.pop_front();
            }
        }
        if let Some(snapshot) = previous {
            self.restore(snapshot);
        } else {
            self.clear_page(page);
            self.list = list;
        }
    }

    pub(super) fn restore(&mut self, saved: Snapshot) {
        self.clear_page(saved.page);
        self.list = saved.list;
        self.focus = false;
        self.result = Some(Ok(saved.rows));
        self.scroll = saved.scroll;
        self.more = saved.more;
        self.loaded = Some(saved.loaded);
    }

    pub(super) fn load_more(&mut self, ctx: &Context) {
        if !matches!(
            self.more,
            Progress::Ready | Progress::Retry | Progress::Resample
        ) {
            return;
        }
        if let Some(cursor) = &mut self.cursor
            && cursor.start(ctx, self.more)
        {
            self.more = Progress::Loading;
        } else {
            self.more = Progress::Expired;
        }
    }

    pub(super) fn poll_more(
        &mut self,
        ctx: &Context,
        owner: &Author,
    ) -> Result<(), column::AccountChanged> {
        if self.more != Progress::Loading {
            return Ok(());
        }
        let Some(mut cursor) = self.cursor.take() else {
            self.more = Progress::Expired;
            return Ok(());
        };
        self.more = cursor.poll(ctx, owner, self)?;
        if !matches!(
            self.more,
            Progress::Limit | Progress::Expired | Progress::End
        ) {
            self.cursor = Some(cursor);
        }
        Ok(())
    }
}

impl Column for Discover {
    fn accepts(&self, path: &str) -> bool {
        self.page.accepts(path)
    }

    fn request(&self, owner: &Author, moved: bool) -> Result<String, String> {
        if moved {
            self.page.probe_owner(&owner.handle, &owner.id)
        } else {
            self.page.advance_owner(&owner.handle, &owner.id)
        }
    }

    fn merge(&mut self, owner: &Author, raw: &str) -> Result<Option<Progress>, String> {
        let Some(more) = self.page.parse(raw, &owner.handle)? else {
            return Ok(None);
        };
        let Some(Ok(rows)) = &mut self.result else {
            return Ok(Some(Progress::Expired));
        };
        let before = rows.len();
        for item in more {
            if let Some(existing) = rows.iter_mut().find(|r| match (&r.target, &item.target) {
                (Target::Local(a), Target::Local(b)) => a.eq_ignore_ascii_case(b),
                (a, b) => a == b,
            }) {
                // Media and full text can arrive after the initial result.
                if existing.preview.is_none() {
                    existing.preview = item.preview;
                }
                if existing.body.len() < item.body.len() {
                    existing.body = item.body;
                }
                continue;
            }
            rows.push(item);
            if rows.len() >= MAX_CARDS {
                return Ok(Some(Progress::Limit));
            }
        }
        Ok((rows.len() > before).then_some(Progress::Ready))
    }
}

pub(super) fn footer(ui: &mut Ui, status: Progress, page: &Destination) -> Option<Action> {
    ui.add_space(16.);
    let width = ui.available_width();
    let area = ui.allocate_exact_size(vec2(width, 40.), Sense::hover()).0;
    ui.add_space(28.);
    let label = match status {
        Progress::Ready if *page == Destination::Lists => "Load more lists",
        Progress::Ready if matches!(page, Destination::List(_)) => "Load older posts",
        Progress::Ready => "Load more results",
        Progress::Retry => "Try loading more",
        Progress::Resample => "Check this page again",
        Progress::Expired if *page == Destination::Lists => "Refresh lists",
        Progress::Expired if matches!(page, Destination::List(_)) => "Refresh list",
        Progress::Expired => "Refresh results",
        Progress::Loading => {
            Spinner::new().paint_at(ui, Rect::from_center_size(area.center(), Vec2::splat(22.)));
            return None;
        }
        Progress::End | Progress::Limit => {
            let title = if status == Progress::Limit {
                "Showing 160 results"
            } else {
                "End of available results"
            };
            centered(ui, area.center(), title, 14., false, GREY);
            return None;
        }
    };
    let button = Rect::from_center_size(area.center(), vec2(214., 38.));
    pill(ui, button, label, false).then(|| {
        if status == Progress::Expired {
            Action::Load(page.clone())
        } else {
            Action::More
        }
    })
}
