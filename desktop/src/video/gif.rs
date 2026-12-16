//! Select one visible, authenticated GIF. Autoplay never opens an X page,
//! evaluates a script, presses a web control or guesses a non-GIF source.
use super::*;
use std::collections::VecDeque;

const SETTLE: Duration = Duration::from_millis(260);
const COOLDOWN: Duration = Duration::from_secs(120);

#[derive(Clone)]
struct Candidate {
    key: Id,
    post: String,
    author: String,
    url: String,
    tile: Rect,
    visible: Rect,
    distance: f32,
    held: bool,
}

impl Candidate {
    fn fraction(&self) -> f32 {
        if visible_tile(self.tile, self.visible).is_some() {
            self.visible.area() / self.tile.area()
        } else {
            0.
        }
    }
}

struct Pending {
    key: Id,
    tile: Rect,
    at: Instant,
}

#[derive(Default)]
pub(crate) struct Gif {
    clips: Vec<Candidate>,
    pending: Option<Pending>,
    view: Option<View>,
    // Bounded, account-local negative cache. Never keep a URL for a failed
    // candidate that has scrolled away.
    failed: VecDeque<(Id, Instant)>,
}

impl Gif {
    pub(super) fn begin(&mut self, view: View) {
        if self.view != Some(view) {
            self.clips.clear();
            self.pending = None;
            self.view = Some(view);
        }
        for clip in &mut self.clips {
            clip.visible = Rect::NOTHING;
        }
    }

    pub(crate) fn observe(&mut self, post: &Post, tile: Rect, clip: Rect) {
        let Some(video) = post.video.as_ref().filter(|v| v.gif) else {
            return;
        };
        let visible = tile.intersect(clip);
        if !tile.is_finite() || !visible.is_finite() || !visible.is_positive() {
            return;
        }
        let Some(poster) = video.poster.as_deref() else {
            return;
        };
        let key = Id::new((&post.id, &post.author.handle, poster));
        let distance = (tile.center().y - clip.center().y).abs();
        if let Some(current) = self.clips.iter_mut().find(|c| c.key == key) {
            current.tile = tile;
            current.visible = visible;
            current.distance = distance;
            return;
        }
        let Some(url) = playback::gif_source(poster) else {
            return;
        };
        if !reader::real(post)
            || post.author.handle.eq_ignore_ascii_case("i")
            || !zitter_api::account::valid_path(&format!(
                "/{}/status/{}",
                post.author.handle, post.id
            ))
        {
            return;
        }
        self.clips.push(Candidate {
            key,
            post: post.id.clone(),
            author: post.author.handle.clone(),
            url,
            tile,
            visible,
            distance,
            held: false,
        });
    }

    pub(super) fn finish(&mut self, view: View) {
        if self.view != Some(view) {
            self.begin(view);
        }
        self.clips.retain(|c| c.visible.is_positive());
    }

    pub(super) fn hold(&mut self, id: &str) {
        for clip in &mut self.clips {
            if clip.post == id {
                clip.held = true;
            }
        }
        self.pending = None;
    }

    pub(super) fn failed(&mut self, key: Id, now: Instant) {
        if self.failed.len() >= 32 {
            self.failed.pop_front();
        }
        self.failed.push_back((key, now + COOLDOWN));
        if let Some(clip) = self.clips.iter_mut().find(|c| c.key == key) {
            clip.held = true;
        }
    }

    pub(super) fn keep(&self, key: Id) -> bool {
        // Lower exit threshold avoids player churn around the activation edge.
        self.clips
            .iter()
            .any(|c| c.key == key && c.fraction() >= 0.35)
    }

    pub(super) fn cancel_pending(&mut self) {
        self.pending = None;
    }

    fn choose(&mut self, now: Instant) -> Option<&Candidate> {
        self.failed.retain(|(_, until)| *until > now);
        let choice = self
            .clips
            .iter()
            .filter(|clip| {
                !clip.held
                    && clip.fraction() >= 0.60
                    && !self.failed.iter().any(|(key, _)| *key == clip.key)
            })
            .min_by(|a, b| a.distance.total_cmp(&b.distance));
        let Some(choice) = choice else {
            self.pending = None;
            return None;
        };
        let stable = self.pending.as_ref().is_some_and(|pending| {
            pending.key == choice.key
                && pending.tile.min.distance_sq(choice.tile.min) <= 4.
                && pending.tile.max.distance_sq(choice.tile.max) <= 4.
        });
        if !stable {
            self.pending = Some(Pending {
                key: choice.key,
                tile: choice.tile,
                at: now + SETTLE,
            });
        }
        if self.pending.as_ref().is_some_and(|p| p.at <= now) {
            self.pending = None;
            return Some(choice);
        }
        None
    }
}

impl App {
    pub(super) fn autoplay_gif(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let now = Instant::now();
        if ctx.input(|i| {
            i.smooth_scroll_delta != Vec2::ZERO
                || i.raw_scroll_delta != Vec2::ZERO
                || i.pointer.any_down()
        }) {
            self.gif.cancel_pending();
        }
        let Some(clip) = self.gif.choose(now).cloned() else {
            if let Some(pending) = &self.gif.pending {
                ctx.request_repaint_after(pending.at.saturating_duration_since(now));
            }
            return;
        };
        let Ok(player) = Player::new(frame, &clip.url, true) else {
            self.gif.failed(clip.key, now);
            ctx.request_repaint();
            return;
        };
        let mut selected = self.video_selection(clip.post, clip.author, true);
        selected.automatic = Some(clip.key);
        selected.state = State::Native(player);
        selected.first_frame = false;
        selected.tile = Some((clip.tile, clip.visible));
        self.inline_video = Some(selected);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gif_post(id: &str) -> Post {
        serde_json::from_value(serde_json::json!({
            "id": id, "author": {"id":"123", "name":"Test", "handle":"reader"},
            "created_at":"2026-01-01T00:00:00Z", "text":"", "replies":0,
            "reposts":0, "likes":0, "photos":[],
            "video":{"gif":true,"poster":"https://pbs.twimg.com/tweet_video_thumb/A_b-34.jpg"}
        }))
        .unwrap()
    }

    fn frame(gif: &mut Gif, posts: &[(&Post, f32)]) {
        gif.begin(View::Timeline);
        for &(post, top) in posts {
            gif.observe(post, rect(0., top, 320., 200.), rect(0., 0., 400., 600.));
        }
        gif.finish(View::Timeline);
    }

    #[test]
    fn only_verified_silent_gif_previews_become_candidates() {
        let mut gif = Gif::default();
        let mut video = gif_post("123");
        video.video.as_mut().unwrap().gif = false;
        let mut invalid = gif_post("456");
        invalid.video.as_mut().unwrap().poster =
            Some("https://pbs.twimg.com/ext_tw_video_thumb/456.jpg".into());
        frame(
            &mut gif,
            &[(&video, 0.), (&invalid, 200.), (&gif_post("demo"), 400.)],
        );
        assert!(gif.clips.is_empty());
        frame(&mut gif, &[(&gif_post("789"), 0.)]);
        assert_eq!(gif.clips.len(), 1);
        assert_eq!(
            gif.clips[0].url,
            "https://video.twimg.com/tweet_video/A_b-34.mp4"
        );
    }

    #[test]
    fn one_centered_gif_after_scroll_settles_with_lower_exit_threshold() {
        let now = Instant::now();
        let mut gif = Gif::default();
        let first = gif_post("1");
        let second = gif_post("2");
        frame(&mut gif, &[(&first, 0.), (&second, 300.)]);
        assert!(gif.choose(now).is_none());
        frame(&mut gif, &[(&first, -40.), (&second, 240.)]);
        assert!(gif.choose(now + SETTLE).is_none());
        let selected = gif.choose(now + 2 * SETTLE).unwrap();
        assert_eq!(selected.post, "2");
        let key = selected.key;
        frame(&mut gif, &[(&second, -100.)]);
        assert!(gif.keep(key));
        assert!(gif.choose(now).is_none());
        frame(&mut gif, &[(&second, -140.)]);
        assert!(!gif.keep(key));
        frame(&mut gif, &[(&second, -201.)]);
        assert!(gif.clips.is_empty());
    }

    #[test]
    fn pause_or_escape_holds_until_the_gif_leaves_view() {
        let mut gif = Gif::default();
        let now = Instant::now();
        let post = gif_post("123");
        frame(&mut gif, &[(&post, 100.)]);
        assert!(gif.choose(now).is_none());
        gif.hold(&post.id);
        frame(&mut gif, &[(&post, -195.)]);
        frame(&mut gif, &[(&post, 200.)]);
        assert!(gif.choose(now + SETTLE).is_none());
        assert!(gif.choose(now + 2 * SETTLE).is_none());
        frame(&mut gif, &[]);
        frame(&mut gif, &[(&post, 100.)]);
        assert!(gif.choose(now + 3 * SETTLE).is_none());
        assert!(gif.choose(now + 4 * SETTLE).is_some());
    }

    #[test]
    fn no_retry_after_failure_or_stale_start_after_navigation() {
        let mut gif = Gif::default();
        let now = Instant::now();
        let post = gif_post("123");
        frame(&mut gif, &[(&post, 100.)]);
        let key = gif.clips[0].key;
        gif.failed(key, now);
        frame(&mut gif, &[]);
        frame(&mut gif, &[(&post, 100.)]);
        assert!(gif.choose(now).is_none());
        assert!(gif.choose(now + SETTLE).is_none());
        assert!(gif.pending.is_none());
        assert!(gif.choose(now + COOLDOWN).is_none());
        assert!(gif.pending.is_some());
        gif.finish(View::Thread);
        assert!(gif.choose(now + COOLDOWN + SETTLE).is_none());
        for n in 0..64 {
            gif.failed(Id::new(n), now);
        }
        assert_eq!(gif.failed.len(), 32);
    }
}
