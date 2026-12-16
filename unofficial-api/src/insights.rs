//! Local analytics over the posts supplied by the caller. A report describes
//! the loaded sample only. Counters are observations, not a history of actions.
//! Some sources (including RSS) represent unavailable interaction counts as
//! zero. Views remain optional and include a count of posts with a value.
use crate::Post;
use chrono::{DateTime, Days, NaiveDate, SecondsFormat, Utc};
use std::{cmp::Reverse, collections::HashSet, fmt::Write};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Day {
    pub date: NaiveDate,
    pub posts: usize,
    /// Observed interactions on posts *published* this UTC day.
    pub interactions: u64,
    pub views: u64,
    /// Number of posts with an observed view count, including reported zeros.
    pub views_known: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Report<'a> {
    /// Most interactions first, then newest first.
    pub posts: Vec<&'a Post>,
    pub likes: u64,
    pub replies: u64,
    pub reposts: u64,
    /// Sum of reported views only.
    pub views: u64,
    /// Number of posts with an observed view count, including reported zeros.
    pub views_known: usize,
    /// Oldest first, including days with no loaded posts.
    pub daily: Vec<Day>,
}

/// Likes, replies and reposts. Views do not count as interactions.
pub fn interactions(p: &Post) -> u64 {
    p.likes.saturating_add(p.replies).saturating_add(p.reposts)
}

/// Include authored posts and replies, excluding repost rows. Pass `None`
/// for all authors or a handle (with or without @) for one author. When
/// combining sources, pass the freshest first: the first eligible copy of
/// each post ID supplies the entire observation.
///
/// A positive window includes today and the preceding `days - 1` UTC dates.
/// Zero includes all loaded history, with a trailing 28-day chart. To bound
/// allocation, windows above 366 days chart only the latest 366 days.
pub fn summarize<'a>(
    posts: impl IntoIterator<Item = &'a Post>,
    owner: Option<&str>,
    days: u32,
    now: DateTime<Utc>,
) -> Report<'a> {
    let owner = owner
        .map(str::trim)
        .map(|h| h.strip_prefix('@').unwrap_or(h));
    let today = now.date_naive();
    let chart_days = if days == 0 { 28 } else { days.min(366) };
    let daily = (0..chart_days)
        .rev()
        .filter_map(|age| today.checked_sub_days(Days::new(age.into())))
        .map(|date| Day {
            date,
            ..Default::default()
        })
        .collect();
    let mut report = Report {
        daily,
        ..Default::default()
    };
    let mut seen = HashSet::new();
    for post in posts {
        if post.created_at > now
            || post.reposted_by.is_some()
            || owner.is_some_and(|h| !post.author.handle.eq_ignore_ascii_case(h))
        {
            continue;
        }
        let age = (today - post.created_at.date_naive()).num_days() as u32;
        if (days > 0 && age >= days) || post.id.is_empty() || !seen.insert(post.id.as_str()) {
            continue;
        }
        report.record(post, age as usize);
    }
    report
        .posts
        .sort_unstable_by_key(|p| Reverse((interactions(p), p.created_at, p.id.as_str())));
    report
}

impl<'a> Report<'a> {
    fn record(&mut self, post: &'a Post, age: usize) {
        self.posts.push(post);
        self.likes = self.likes.saturating_add(post.likes);
        self.replies = self.replies.saturating_add(post.replies);
        self.reposts = self.reposts.saturating_add(post.reposts);
        if let Some(views) = post.views {
            self.views = self.views.saturating_add(views);
            self.views_known += 1;
        }
        if let Some(day) = self.daily.iter_mut().rev().nth(age) {
            day.posts += 1;
            day.interactions = day.interactions.saturating_add(interactions(post));
            if let Some(views) = post.views {
                day.views = day.views.saturating_add(views);
                day.views_known += 1;
            }
        }
    }

    /// Retain posts published on this UTC date in the current display order.
    /// The chart always contains one day, even when no posts match.
    pub fn for_day(&self, date: NaiveDate) -> Report<'a> {
        let mut selected = Report {
            daily: vec![Day {
                date,
                ..Default::default()
            }],
            ..Default::default()
        };
        for &post in &self.posts {
            if post.created_at.date_naive() == date {
                selected.record(post, 0);
            }
        }
        selected
    }

    /// Change the display and export order without recalculating any counts.
    pub fn sort_by_date(&mut self) {
        self.posts
            .sort_unstable_by_key(|p| Reverse((p.created_at, p.id.as_str())));
    }

    /// One row per post, in the current display order. Use ISO 8601 timestamps
    /// in UTC so dates match chart buckets even on machines in other zones.
    pub fn csv(&self) -> String {
        let mut out = String::from(
            "post_id,created_at_utc,author_handle,likes,replies,reposts,interactions,views,text\r\n",
        );
        for p in &self.posts {
            csv_cell(&mut out, &p.id);
            out.push(',');
            out.push_str(&p.created_at.to_rfc3339_opts(SecondsFormat::AutoSi, true));
            out.push(',');
            csv_cell(&mut out, &p.author.handle);
            write!(
                out,
                ",{},{},{},{},",
                p.likes,
                p.replies,
                p.reposts,
                interactions(p)
            )
            .expect("writing to a String cannot fail");
            if let Some(views) = p.views {
                write!(out, "{views}").expect("writing to a String cannot fail");
            }
            out.push(',');
            csv_cell(&mut out, &p.text);
            out.push_str("\r\n");
        }
        out
    }
}

// CSV quoting alone cannot keep spreadsheet programs from evaluating an
// untrusted cell as a formula. Check past leading whitespace and a UTF-8 BOM.
fn csv_cell(out: &mut String, value: &str) {
    out.push('"');
    let trimmed =
        value.trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}');
    if trimmed.starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
        || value.starts_with(['\t', '\r', '\n'])
    {
        out.push('\'');
    }
    out.push_str(&value.replace('"', "\"\""));
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Author;
    use chrono::TimeDelta;

    fn now() -> DateTime<Utc> {
        "2024-03-02T09:00:00Z".parse().unwrap()
    }

    fn post(id: &str, age: i64) -> Post {
        Post {
            id: id.into(),
            author: Author {
                id: "80".into(),
                name: "Pat".into(),
                handle: "Pat".into(),
                avatar: None,
                verified: false,
            },
            links: Vec::new(),
            text: "Hello".into(),
            created_at: now() - TimeDelta::days(age),
            replies: 2,
            reposts: 3,
            likes: 4,
            views: None,
            video: None,
            photos: vec![],
            photo_descriptions: Vec::new(),
            quote: None,
            link_card: None,
            truncated: false,
            reposted_by: None,
            reply_to: None,
        }
    }

    #[test]
    fn scope_and_dedup_preserve_the_first_eligible_observation() {
        let mut shared = post("10", 1);
        shared.reposted_by = Some("Lee".into());
        let mut reply = post("10", 1);
        reply.reply_to = Some("9".into());
        let mut stale = reply.clone();
        stale.likes = 99;
        let mut other = post("11", 0);
        other.author.handle = "Lee".into();
        let sample = [shared, reply, stale, other];
        let mine = summarize(&sample, Some(" @pat "), 7, now());
        assert_eq!(mine.posts.len(), 1);
        assert_eq!(mine.posts[0].reply_to.as_deref(), Some("9"));
        assert_eq!((mine.likes, mine.replies, mine.reposts), (4, 2, 3));
        let feed = summarize(&sample, None, 7, now());
        assert_eq!(feed.posts.len(), 2);
        assert_eq!((feed.likes, feed.replies, feed.reposts), (8, 4, 6));
        assert!(summarize(&sample, Some(""), 7, now()).posts.is_empty());
    }

    #[test]
    fn utc_window_includes_first_midnight_and_today_but_excludes_future_times() {
        let mut first = post("1", 6);
        first.created_at = "2024-02-24T19:00:00-05:00".parse().unwrap();
        let mut early = post("2", 7);
        early.created_at = first.created_at - TimeDelta::seconds(1);
        let mut future = post("3", 0);
        future.created_at += TimeDelta::seconds(1);
        let sample = [first, early, future, post("4", 0), post("5", 0)];
        let week = summarize(&sample, None, 7, now());
        assert_eq!(week.posts.len(), 3);
        assert_eq!(week.daily.len(), 7);
        assert_eq!(week.daily[0].date.to_string(), "2024-02-25");
        assert_eq!(week.daily[0].interactions, 9);
        assert_eq!(week.daily[4].date.to_string(), "2024-02-29");
        assert!(
            week.daily[1..6]
                .iter()
                .all(|day| day.posts == 0 && day.interactions == 0)
        );
        assert_eq!(week.daily[6].date, now().date_naive());
        assert_eq!(week.daily[6].posts, 2);
        assert_eq!(week.daily[6].interactions, 18);
    }

    #[test]
    fn all_time_includes_older_posts_but_keeps_the_chart_bounded() {
        let sample = [post("1", 27), post("2", 28), post("3", 900)];
        let month = summarize(&sample, None, 28, now());
        assert_eq!(month.posts.len(), 1);
        assert_eq!(month.daily.len(), 28);
        let all = summarize(&sample, None, 0, now());
        assert_eq!(all.posts.len(), 3);
        assert_eq!(all.daily, month.daily);
        let older = all.for_day(sample[2].created_at.date_naive());
        assert_eq!(older.posts[0].id, "3");
        assert_eq!(older.daily[0].posts, 1);
        let large = summarize(&sample, None, u32::MAX, now());
        assert_eq!(large.posts.len(), 3);
        assert_eq!(large.daily.len(), 366);
    }

    #[test]
    fn activity_rank_breaks_ties_by_date_and_can_be_reordered() {
        let mut top = post("1", 5);
        top.replies += 1;
        let sample = [post("2", 2), top, post("3", 0)];
        let mut report = summarize(&sample, None, 7, now());
        let ids = |r: &Report<'_>| r.posts.iter().map(|p| p.id.as_str()).collect::<String>();
        assert_eq!(ids(&report), "132");
        report.sort_by_date();
        assert_eq!(ids(&report), "321");
        assert!(report.csv().lines().nth(1).unwrap().starts_with("\"3\","));
    }

    #[test]
    fn view_coverage_counts_reported_zeros_but_not_missing_or_duplicate_values() {
        let mut sample = [
            post("1", 0),
            post("2", 0),
            post("3", 0),
            post("1", 0),
            post("4", 1),
        ];
        sample[0].views = Some(48);
        sample[1].views = Some(0);
        sample[3].views = Some(80);
        sample[4].views = Some(7);
        let report = summarize(&sample, None, 2, now());
        assert_eq!((report.views, report.views_known), (55, 3));
        let today = &report.daily[1];
        assert_eq!((today.views, today.views_known, today.posts), (48, 2, 3));
        assert_eq!(today.interactions, 27);
        let csv = report.csv();
        assert!(csv.contains(",9,48,\"Hello\""));
        assert!(csv.contains(",9,0,\"Hello\""));
        assert!(csv.contains(",9,,\"Hello\""));
    }

    #[test]
    fn selected_utc_day_preserves_order_and_recalculates_every_total() {
        let mut first = post("1", 1);
        first.created_at = "2024-03-01T19:00:00-05:00".parse().unwrap();
        first.likes = 12;
        first.views = Some(62);
        let mut previous = post("2", 1);
        previous.created_at = first.created_at - TimeDelta::seconds(1);
        previous.views = Some(500);
        let sample = [first, previous, post("3", 0)];
        let mut report = summarize(&sample, None, 7, now());
        let date = now().date_naive();
        assert_eq!(report.for_day(date).posts[0].id, "1");
        report.sort_by_date();
        let selected = report.for_day(date);
        assert_eq!(selected.posts.len(), 2);
        assert_eq!(selected.posts[0].id, "3");
        assert_eq!(selected.posts[1].id, "1");
        assert_eq!(
            (selected.likes, selected.replies, selected.reposts),
            (16, 4, 6)
        );
        assert_eq!((selected.views, selected.views_known), (62, 1));
        assert_eq!(selected.daily, report.daily[6..]);
        assert_eq!(selected.csv().lines().count(), 3);
        let empty = report.for_day(date - Days::new(2));
        assert!(empty.posts.is_empty());
        assert_eq!((empty.views, empty.views_known), (0, 0));
        assert_eq!(empty.daily, report.daily[4..5]);
        assert_eq!(empty.csv().lines().count(), 1);
    }

    #[test]
    fn csv_preserves_dates_quotes_unicode_and_newlines_and_escapes_formulas() {
        let mut entry = post("1234567890123456789", 2);
        entry.text = "  =SUM(1,2)\n\"hi\" 🌊".into();
        let csv = summarize([&entry], None, 7, now()).csv();
        assert_eq!(
            csv,
            concat!(
                "post_id,created_at_utc,author_handle,likes,replies,reposts,interactions,views,text\r\n",
                "\"1234567890123456789\",2024-02-29T09:00:00Z,\"Pat\",4,2,3,9,,\"'  =SUM(1,2)\n\"\"hi\"\" 🌊\"\r\n"
            )
        );
        for raw in [
            "@cmd",
            "+1",
            "-1",
            "\tcell",
            "\rtext",
            "\u{feff}＝1",
            " \n @name",
        ] {
            let mut escaped = String::new();
            csv_cell(&mut escaped, raw);
            assert_eq!(escaped, format!("\"'{raw}\""));
        }
        assert_eq!(summarize([], None, 7, now()).csv().lines().count(), 1);
    }

    #[test]
    fn counter_overflow_saturates_at_every_level() {
        let mut large = post("1", 0);
        large.likes = u64::MAX;
        large.views = Some(u64::MAX);
        let mut other = post("2", 0);
        other.views = Some(1);
        let sample = [large, other];
        let report = summarize(&sample, None, 1, now());
        assert_eq!(report.likes, u64::MAX);
        assert_eq!(report.views, u64::MAX);
        assert_eq!(report.daily[0].views, u64::MAX);
        assert_eq!(interactions(report.posts[0]), u64::MAX);
        assert_eq!(report.daily[0].interactions, u64::MAX);
    }
}
