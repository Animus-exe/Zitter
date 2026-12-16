//! Native Back navigation. Only rendered data is retained, never a WebKit
//! surface for each post. Each lookup has a separate egui scroll identity.
use super::*;
use std::collections::VecDeque;
use zitter_api::account::Profile;

const MAX_DEPTH: usize = 8;

struct Screen {
    input: String,
    view: View,
    sort: Sort,
    query: String,
    selected: Option<usize>,
    profile: Option<Profile>,
    tabs: profile_tabs::Tabs,
    thread: conversation::Conversation,
    list_depth: Option<usize>,
    page: Page,
    #[cfg(target_os = "macos")]
    connections: Option<Box<connections::Connections>>,
}

#[derive(Default)]
pub(super) struct Details {
    stack: VecDeque<Screen>,
    // A post reached from search/notifications returns to that list before
    // continuing down the stack. A tap on a reply adds a level above it.
    list_depth: Option<usize>,
    pub(super) reported_reply: bool,
    pub(super) thread: conversation::Conversation,
}

impl Details {
    pub(super) fn posts_mut(&mut self) -> impl Iterator<Item = &mut Post> {
        self.stack
            .iter_mut()
            .flat_map(|s| {
                s.page
                    .posts
                    .iter_mut()
                    .chain(s.tabs.posts_mut())
                    .chain(s.thread.parents.iter_mut())
            })
            .chain(&mut self.thread.parents)
    }

    // A reply can be present in a conversation without a direct parent ID.
    // Only link back to the exact list containing the same post and author.
    // This relationship must never enter post.reply_to or the branch sort.
    pub(super) fn origin(&self, target: &Post, muted: &str) -> Option<&Post> {
        if target.reply_to.is_some() || !self.thread.parents.is_empty() {
            return None;
        }
        let screen = self.stack.back().filter(|s| s.view == View::Thread)?;
        let (root, replies) = screen.page.posts.split_first()?;
        if !replies.iter().any(|p| conversation::same_post(p, target))
            || root.id == target.id
            || !self.previous_is(&root.id)
        {
            return None;
        }
        if !muted.trim().is_empty() {
            let text = format!("{} @{} {}", root.author.name, root.author.handle, root.text)
                .to_lowercase();
            if model::keywords(muted)
                .iter()
                .any(|word| text.contains(word))
            {
                return None;
            }
        }
        Some(root)
    }

    pub(super) fn previous_is(&self, id: &str) -> bool {
        // A search result or notification sits between these posts. A
        // direct pop here would skip that list and its selected result.
        !self.at_list()
            && self.stack.back().is_some_and(|s| {
                s.view == View::Thread
                    && s.page.posts.first().is_some_and(|p| p.id == id)
                    && reader::id_from_link(&s.input).as_deref() == Some(id)
            })
    }

    pub(super) fn depth(&self) -> usize {
        self.stack.len()
    }

    pub(super) fn at_list(&self) -> bool {
        self.stack.len() == self.list_depth.unwrap_or_default()
    }
}

impl App {
    pub(super) fn in_connections(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.desk == Desk::Connections
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
    fn push_detail(&mut self) {
        let profile = if self.view == View::Results {
            self.x.author_profile.take()
        } else {
            None
        };
        let history = &mut self.details;
        if history.stack.len() == MAX_DEPTH {
            history.stack.pop_front();
            history.list_depth = history.list_depth.map(|n| n.saturating_sub(1));
            for screen in &mut history.stack {
                screen.list_depth = screen.list_depth.map(|n| n.saturating_sub(1));
            }
        }
        history.stack.push_back(Screen {
            input: std::mem::take(&mut self.lookup),
            view: self.view,
            sort: self.sort,
            query: std::mem::take(&mut self.query),
            selected: self.selected,
            profile,
            tabs: std::mem::take(&mut self.x.author_tabs),
            thread: std::mem::take(&mut history.thread),
            list_depth: history.list_depth,
            #[cfg(target_os = "macos")]
            connections: (self.desk == Desk::Connections)
                .then(|| Box::new(self.connections.park())),
            page: Page {
                posts: std::mem::take(&mut self.posts),
                next: self.next.take(),
            },
        });
    }

    pub(super) fn restore_detail(&mut self) -> bool {
        let Some(screen) = self.details.stack.pop_back() else {
            return false;
        };
        self.job = None;
        self.lookup = screen.input;
        self.view = screen.view;
        self.sort = screen.sort;
        self.query = screen.query;
        self.search_active = false;
        self.selected = screen.selected;
        self.x.author_profile = screen.profile;
        self.x.author_tabs = screen.tabs;
        self.details.thread = screen.thread;
        self.details.list_depth = screen.list_depth;
        #[cfg(target_os = "macos")]
        if let Some(connections) = screen.connections {
            self.connections = *connections;
            self.workspace(Desk::Connections);
        }
        self.posts = screen.page.posts;
        self.next = screen.page.next;
        #[cfg(target_os = "macos")]
        {
            self.x.pages.cancel();
            self.restore_thread();
        }
        self.to_top = false;
        self.scroll_to = false;
        self.error = None;
        self.ctx.request_repaint();
        true
    }

    pub(super) fn show_lookup(&mut self, input: String, page: Page, more: bool) {
        self.show_lookup_context(input, page, more, Vec::new());
    }

    pub(super) fn show_lookup_context(
        &mut self,
        input: String,
        mut page: Page,
        more: bool,
        ancestors: Vec<Post>,
    ) {
        let focal = reader::id_from_link(&input);
        if more {
            if self.view == View::Thread {
                self.details.thread.exclude_parents(&mut page);
            }
        } else {
            let context = focal
                .as_ref()
                .map(|id| conversation::Conversation::open(self, id, &mut page, ancestors))
                .unwrap_or_default();
            self.details.reported_reply = false;
            if self.in_connections() || self.preserve_list_origin() {
                // A list can lead right back to the same post or profile.
                // Keep the originating screen even in that case.
                self.push_detail();
            } else if !matches!(self.view, View::Thread | View::Results) {
                let query = if self.query.trim() == input {
                    String::new()
                } else {
                    self.query.clone()
                };
                self.previous = Some((self.view, self.sort, query));
                self.cache_current();
            } else if self.lookup != input
                && !(focal.is_some() && focal == reader::id_from_link(&self.lookup))
                && !self.replacing_list_result()
            {
                self.push_detail();
            }
            self.details.thread = context;
            if self.in_results_list() {
                self.details.list_depth = Some(self.details.stack.len());
            }
            // Only a post with the requested ID can be the large focal row.
            // Keep the order of other replies, even when the data provider
            // included preceding context or a duplicate of the focal post.
            if let Some(id) = &focal
                && let Some(index) = page.posts.iter().position(|p| &p.id == id)
            {
                page.posts[..=index].rotate_right(1);
            }
            self.query.clear();
            self.sort = Sort::Following;
            self.scroll_to = false;
        }
        self.view = if focal.is_some() {
            View::Thread
        } else {
            View::Results
        };
        self.lookup = input;
        self.set_page(page, more);
    }

    fn preserve_list_origin(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.in_results_list()
                && !self.replacing_list_result()
                && (matches!(self.view, View::Thread | View::Results)
                    || self.desk == Desk::Discover && self.discover.is_from_post())
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    fn replacing_list_result(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.desk == Desk::Discover && self.discover.unwind
                || self.desk == Desk::Inbox && self.activity.unwind
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
}
