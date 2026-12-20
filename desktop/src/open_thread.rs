//! Open the selected native row immediately. The existing navigation supplies
//! its expanded text and replies in place. Never navigate or scroll on a timer.
use super::*;

const SAMPLE_DELAYS: [u64; 9] = [350, 550, 800, 1100, 1600, 2000, 2300, 2600, 2700];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Opening {
    ticket: Id,
    samples: usize,
    check_reply: bool,
}

impl Opening {
    // AppKit can report the key window as covered during a transition.
    // Let the explicit open finish one read. Only a visible window may
    // resample a slow document. No background gestures or navigations.
    pub(super) fn initial_read(self, in_flight: bool) -> bool {
        self.samples == 0 || self.samples == 1 && in_flight
    }
}

fn identity(app: &App, url: &str, post: &Post) -> Id {
    Id::new((
        &app.account.id,
        &app.account.handle,
        &app.x.profile,
        url,
        &post.id,
        &post.author.handle,
        &post.author.id,
    ))
}

fn matches_path(path: &str, post: &Post) -> bool {
    zitter_api::account::valid_path(path)
        && path
            .strip_prefix('/')
            .and_then(|s| s.split_once("/status/"))
            .is_some_and(|(author, id)| {
                id == post.id && (author == "i" || author.eq_ignore_ascii_case(&post.author.handle))
            })
}

impl App {
    fn opening_row(&self, url: &str) -> Option<&Post> {
        let Pane::Thread { id, append: false } = self.x.pane.as_ref()? else {
            return None;
        };
        if !self.thread_session()
            || self.account.handle.is_empty()
            || self.desk != Desk::Feed
            || self.profile_tab() == profile_tabs::Tab::Media
            || (self.view == View::Thread && self.posts.first().is_some_and(|p| &p.id == id))
        {
            return None;
        }
        // Local saves and media grid captions are not signed-in post bodies.
        let rows = match self.view {
            View::Saved if self.remote_bookmarks() => &self.x_bookmarks.posts,
            View::Timeline | View::Mentions | View::Profile | View::Results | View::Thread => {
                &self.posts
            }
            _ => return None,
        };
        let post = rows.iter().find(|p| &p.id == id)?;
        let path = url.strip_prefix("https://x.com")?;
        (conversation::valid_link(post) && matches_path(path, post)).then_some(post)
    }

    pub(crate) fn start_open_thread(&mut self, url: &str, check_reply: bool) -> bool {
        let Some(post) = self.opening_row(url).cloned() else {
            return false;
        };
        let ticket = identity(self, url, &post);
        let id = post.id.clone();
        self.show_lookup_context(
            url.to_owned(),
            Page {
                posts: vec![post],
                next: Some("visible".into()),
            },
            false,
            Vec::new(),
        );
        self.workspace(Desk::Feed);
        self.end_pane();
        let now = Instant::now();
        self.x.pages.active = Some(Read {
            batch: None,
            waited_for_portraits: false,
            target: Pane::Thread { id, append: true },
            position: View::Thread,
            after: AfterPage::Stay,
            stage: Stage::Opening(Opening {
                ticket,
                samples: 0,
                check_reply,
            }),
            sample: now + Duration::from_millis(300),
            deadline: now + Duration::from_secs(15),
            response: None,
            continuation: None,
            exposure: Some(Exposure::new(now)),
        });
        self.checkpoint("Native post opened from timeline");
        self.ctx.request_repaint();
        true
    }

    pub(super) fn poll_open_thread(
        &mut self,
        ctx: &Context,
        mut job: Read,
        mut opening: Opening,
        now: Instant,
    ) {
        let (Some(web), [post]) = (&self.x.surface, self.posts.as_slice()) else {
            return;
        };
        if !self.thread_session() || identity(self, &self.lookup, post) != opening.ticket {
            return;
        }
        // A late repaint may find a response already waiting. Keep the
        // checks on the live window and route, never issue a late read.
        let ready = job.response.as_ref().map(|rx| rx.try_recv());
        let expired = now >= job.deadline;
        if expired
            && (now.duration_since(job.deadline) >= Duration::from_secs(5)
                || !matches!(ready, Some(Ok(Ok(_)))))
        {
            self.checkpoint("Native post available without replies");
            return;
        }
        if now < job.sample && job.response.is_none() {
            self.schedule_page(ctx, job, now);
            return;
        }
        let path = web.path();
        if web.loading() || !path.as_deref().is_some_and(|p| matches_path(p, post)) {
            job.response = None;
            job.sample = now + Duration::from_millis(300);
        } else if let Some(result) = ready {
            match result {
                Err(mpsc::TryRecvError::Empty) => (),
                value => {
                    job.response = None;
                    if let Ok(Ok(raw)) = value
                        && let Ok(snapshot) = parse_snapshot(&raw)
                        && path.as_ref() == Some(&snapshot.path)
                    {
                        let id = post.id.clone();
                        match self.fill_open_post(&id, snapshot, opening.check_reply) {
                            Ok(true) => return,
                            Ok(false) => (),
                            Err(e) => {
                                self.error = Some(e);
                                return;
                            }
                        }
                    }
                    // Bound DOM work even if the page never renders an article.
                    let Some(&delay) = SAMPLE_DELAYS.get(opening.samples - 1) else {
                        return;
                    };
                    job.sample = (now + Duration::from_millis(delay)).min(job.deadline);
                }
            }
        } else if opening.samples <= SAMPLE_DELAYS.len() {
            opening.samples += 1;
            job.stage = Stage::Opening(opening);
            job.response = Some(manual::observe(web, SNAPSHOT, ctx));
        } else {
            return;
        }
        if !expired {
            self.schedule_page(ctx, job, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const URL: &str = "https://x.com/artist/status/42";

    fn snapshot() -> zitter_api::account::Snapshot {
        parse_snapshot(&serde_json::json!({
            "path":"/artist/status/42", "account":{"handle":"reader","id":"7"},
            "posts":[
                {"id":"42", "text":"First post in full", "replies":1, "author":{"handle":"artist","name":"Artist"},
                 "created_at":"2026-02-19T11:00:00Z"},
                {"id":"88", "text":"Reply", "author":{"handle":"writer","name":"Writer"},
                 "created_at":"2026-02-19T12:00:00Z"}
            ]
        }).to_string()).unwrap()
    }

    fn home() -> App {
        let mut app = App::with_stores(
            &Context::default(),
            Store::temporary_account(),
            Store::temporary_account(),
        );
        app.session = Session::SignedIn;
        app.login.grant_for_test(false);
        app.account.handle = "reader".into();
        app.account.id = "7".into();
        app.posts = snapshot().posts;
        app.posts.truncate(1);
        app.posts[0].text = "First post…".into();
        app.lookup(URL.into(), false);
        app
    }

    #[test]
    fn selected_row_is_ready_before_the_conversation_and_stays_editable() {
        let mut app = home();
        assert!(app.start_open_thread(URL, false));
        assert!(app.x.pane.is_none() && app.loading_replies());
        assert!(app.browser_requests.is_empty());
        assert_eq!(app.posts[0].text, "First post…");
        app.to_top = false;
        app.selected = Some(0);
        app.details.thread.order = reply_order::Order::Recent;
        app.draft.body = "Keep this draft".into();
        let focus = Id::new("reply");
        app.ctx.memory_mut(|m| m.request_focus(focus));
        let job = app.x.pages.active.take().unwrap();
        assert_eq!(app.page_target(), Some(job.target));
        app.fill_open_post("42", snapshot(), false).unwrap();
        assert!(!app.to_top && !app.loading_replies());
        assert!(app.ctx.memory(|m| m.has_focus(focus)));
        assert_eq!(app.selected, Some(0));
        assert_eq!(app.draft.body, "Keep this draft");
        assert_eq!(app.details.thread.order, reply_order::Order::Recent);
        assert_eq!(app.posts[0].text, "First post in full");
        assert_eq!(app.posts[1].id, "88");
        app.back();
        assert_eq!(app.view, View::Timeline);
        assert_eq!(app.posts.len(), 1);
        assert_eq!(app.posts[0].id, "42");
        assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    }

    #[test]
    fn a_single_expanded_row_is_useful_even_without_replies() {
        let mut app = home();
        assert!(app.start_open_thread(URL, false));
        app.x.pages.active.take();
        let mut page = snapshot();
        page.posts.truncate(1);
        page.thread_ended = true;
        app.fill_open_post("42", page, false).unwrap();
        assert_eq!(app.posts.len(), 1);
        assert_eq!(app.posts[0].text, "First post in full");
        assert!(app.next.is_none() && !app.loading_replies());
        assert!(app.opening_row(URL).is_none());
    }

    #[test]
    fn never_use_a_different_author_or_local_save_as_a_live_post() {
        let mut app = home();
        for invalid in [
            "https://x.com/other/status/42",
            "https://x.com/artist/status/88",
            "https://x.com/artist/status/42/extra",
            "https://example.com/artist/status/42",
        ] {
            assert!(!app.start_open_thread(invalid, false));
        }
        assert!(app.opening_row("https://x.com/i/status/42").is_some());
        app.view = View::Saved;
        app.store.data.saved = app.posts.clone();
        assert!(!app.start_open_thread(URL, false));
        app.view = View::Timeline;
        app.alerts.suspend();
        assert!(!app.start_open_thread(URL, false));
    }

    #[test]
    fn back_discards_the_callback_and_mismatched_results_cannot_change_the_post() {
        let mut app = home();
        assert!(app.start_open_thread(URL, false));
        let mut changed = snapshot();
        changed.posts[0].author.handle = "stranger".into();
        assert!(app.fill_open_post("42", changed, false).is_err());
        let mut changed = snapshot();
        changed.path = "/artist/status/77".into();
        assert!(app.fill_open_post("42", changed, false).is_err());
        assert_eq!(app.posts.len(), 1);
        assert_eq!(app.posts[0].text, "First post…");
        let (tx, rx) = mpsc::sync_channel(1);
        app.x.pages.active.as_mut().unwrap().response = Some(rx);
        app.back();
        assert!(tx.send(Ok("stale".into())).is_err());
        assert!(app.fill_open_post("42", snapshot(), false).is_err());
        assert_eq!(app.view, View::Timeline);
        assert_eq!(app.posts.len(), 1);
    }

    #[test]
    fn owner_mismatch_suspends_access_without_importing_the_reply() {
        let mut app = home();
        assert!(app.start_open_thread(URL, false));
        let mut changed = snapshot();
        changed.posts.clear();
        assert!(!app.fill_open_post("42", changed.clone(), false).unwrap());
        changed.account.id = "9".into();
        assert!(app.fill_open_post("42", changed, false).is_err());
        assert!(app.alerts.suspended());
        assert_eq!(app.posts.len(), 1);
        assert_eq!(app.posts[0].text, "First post…");
    }
}
