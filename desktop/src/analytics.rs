//! A session-local summary of posts actually observed by the client.
use super::*;
use chrono::NaiveDate;
use std::{fs::OpenOptions, io::Write, path::Path};
use zitter_api::insights::{self, Report, interactions};

const LIMIT: usize = 500;

#[derive(Default, Clone, Copy, PartialEq)]
enum Measure {
    Posts,
    Views,
    #[default]
    Interactions,
}
pub struct Dashboard {
    pub mine: bool,
    collected: Vec<Post>,
    days: u32,
    measure: Measure,
    newest: bool,
    day: Option<NaiveDate>,
}

impl Default for Dashboard {
    fn default() -> Self {
        Self {
            mine: true,
            collected: Vec::new(),
            days: 7,
            measure: Measure::Interactions,
            newest: false,
            day: None,
        }
    }
}

impl Dashboard {
    pub(super) fn observe(
        &mut self,
        posts: &[Post],
        owner: &str,
        likes: &[String],
        reposts: &[String],
    ) -> usize {
        let mut seen = HashSet::new();
        for p in posts {
            if p.reposted_by.is_some()
                || !p.author.handle.eq_ignore_ascii_case(owner)
                || p.id.is_empty()
                || !seen.insert(&p.id)
            {
                continue;
            }
            if let Some(old) = self.collected.iter_mut().find(|old| old.id == p.id) {
                account::merge_post(old, p, likes.contains(&p.id), reposts.contains(&p.id));
            } else {
                self.collected.push(p.clone());
            }
        }
        if self.collected.len() > LIMIT {
            self.collected
                .sort_unstable_by_key(|p| std::cmp::Reverse(p.created_at));
            self.collected.truncate(LIMIT);
        }
        seen.len()
    }
    fn sort(newest: bool, measure: Measure, report: &mut Report<'_>) {
        if newest {
            report.sort_by_date();
        } else if measure == Measure::Views {
            report.posts.sort_by_key(|p| std::cmp::Reverse(p.views));
        }
    }
    pub fn use_profile(&mut self) {
        self.mine = true;
        self.day = None;
    }
}

fn write_csv(path: &Path, csv: &str) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(csv.as_bytes())?;
    file.flush()
}

fn export_csv(csv: &str) -> Result<String, String> {
    let dirs = directories::UserDirs::new().ok_or("Couldn’t locate your home folder.")?;
    let dir = dirs
        .download_dir()
        .ok_or("Couldn’t find your Downloads folder.")?;
    let name = format!(
        "Zitter-{}.csv",
        chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
    );
    write_csv(&dir.join(&name), csv)
        .map_err(|e| format!("Couldn’t save report in Downloads. {e}"))?;
    Ok(format!("Saved {name} in Downloads"))
}

// Prompt context contains only totals and dates. The user can remove it before copying.
fn summary(report: &Report<'_>, scope: &str, metrics: bool) -> String {
    use std::fmt::Write;
    let mut s = format!(
        "{scope}. Limited sample of {} posts and replies. Reposts excluded. UTC publication dates.\n",
        report.posts.len()
    );
    if metrics {
        let _ = writeln!(
            s,
            "{} likes, {} replies, {} reposts. These are observed counts on those posts. Daily changes and unique reach are unknown.",
            report.likes, report.replies, report.reposts
        );
    }
    if metrics && report.views_known > 0 {
        let _ = writeln!(
            s,
            "{} observed views from {} of {} posts. Missing view counts are unknown.",
            report.views,
            report.views_known,
            report.posts.len()
        );
    }
    for d in &report.daily {
        let _ = write!(s, "{} · {} posts", d.date, d.posts);
        if metrics {
            let _ = write!(s, " · {} interactions", d.interactions);
            if d.views_known > 0 {
                let _ = write!(s, " · {} views on {} posts", d.views, d.views_known);
            }
        }
        s.push('\n');
    }
    s
}

fn number(n: u64) -> String {
    if n < 1_000 {
        return n.to_string();
    }
    // Keep every column at a consistent type size. Tooltips retain exact counts.
    let mut scaled = n as f64;
    for suffix in ['K', 'M', 'B', 'T'] {
        scaled /= 1_000.;
        if scaled < 999.5 {
            let precision = usize::from(scaled < 99.95);
            return format!("{scaled:.precision$}{suffix}");
        }
    }
    format!("{n:.1e}")
}

fn button(ui: &mut Ui, r: Rect, icon: I, label: &str, primary: bool) -> bool {
    let response = hit(ui, r);
    let color = if primary { WHITE } else { INK };
    if primary {
        box_fill(ui, r, 20, if response.hovered() { PRESSED } else { INK });
    } else {
        if response.hovered() {
            box_fill(ui, r, 20, LIGHT);
        }
        border(ui, r, 20, if response.has_focus() { INK } else { STROKE });
    }
    let label = ui
        .painter()
        .layout_no_wrap(label.into(), font(14., true), tone(ui, color));
    let x = r.center().x - (label.size().x + 22.) * 0.5;
    glyph(ui, pos2(x + 7., r.center().y), icon, 15., color);
    let origin = pos2(x + 22., r.center().y - label.size().y * 0.5);
    ui.painter().galley(origin, label, tone(ui, color));
    response.clicked()
}

fn segment<T: PartialEq + Copy, const N: usize>(
    ui: &mut Ui,
    area: Rect,
    names: [(&str, T); N],
    current: T,
) -> Option<T> {
    box_fill(ui, area, 20, LIGHT);
    for (idx, (name, value)) in names.into_iter().enumerate() {
        let width = (area.width() - 6.) / N as f32;
        let r = rect(
            area.left() + 3. + idx as f32 * width,
            area.top() + 3.,
            width,
            area.height() - 6.,
        );
        let selected = current == value;
        let response = hit(ui, r);
        if selected {
            box_fill(ui, r, 16, WHITE);
            border(ui, r, 16, LINE);
        } else if response.hovered() {
            box_fill(ui, r, 16, SIDE);
        }
        centered(
            ui,
            r.center(),
            name,
            13.5,
            true,
            if selected || response.hovered() {
                INK
            } else {
                GREY
            },
        );
        if response.clicked() {
            return Some(value);
        }
    }
    None
}

fn chart(
    ui: &mut Ui,
    area: Rect,
    report: &Report<'_>,
    measure: Measure,
    day: &mut Option<NaiveDate>,
    metrics: bool,
) {
    let count = |d: &insights::Day| match measure {
        Measure::Posts => d.posts as u64,
        Measure::Views => d.views,
        Measure::Interactions => d.interactions,
    };
    let days = report.daily.len();
    let week = days <= 7;
    let step = area.width() / days as f32;
    let mut peak = 0;
    let mut peak_day = None;
    let mut hovered = None;
    for (i, d) in report.daily.iter().enumerate() {
        if count(d) > peak {
            peak = count(d);
            peak_day = Some(d.date);
        }
        let r = rect(
            area.left() + i as f32 * step,
            area.top() - 20.,
            step,
            area.height() + 46.,
        );
        let response = hit(ui, r);
        if response.clicked() {
            *day = (*day != Some(d.date)).then_some(d.date);
        }
        if response.hovered() {
            hovered = Some(d.date);
            let mut tip = format!("{} UTC\n{} published", d.date.format("%a, %b %-d"), d.posts);
            if metrics {
                tip += &format!(" · {} interactions", d.interactions);
                if d.views_known > 0 {
                    tip += &format!(
                        "\n{} views across {} of {} posts",
                        d.views, d.views_known, d.posts
                    );
                } else if measure == Measure::Views && d.posts > 0 {
                    tip += "\nNo view counts available";
                }
            }
            response.on_hover_text(tip);
        }
    }
    let highlight = hovered.or(*day).or(peak_day);
    for i in 0..=3 {
        let y = area.bottom() - area.height() * i as f32 / 3.;
        line(ui, area.left(), y.round(), area.width());
    }
    for (i, d) in report.daily.iter().enumerate() {
        let x = area.left() + (i as f32 + 0.5) * step;
        let value = count(d);
        let selected = *day == Some(d.date);
        let active = hovered == Some(d.date) || selected;
        let missing = measure == Measure::Views && d.views_known == 0 && d.posts > 0;
        let width = (step * if week { 0.53 } else { 0.65 }).min(50.).round();
        let h = if value == 0 {
            0.
        } else {
            (value as f32 / peak as f32 * area.height()).round().max(2.)
        };
        let color = if active {
            INK
        } else if day.is_some() || hovered.is_some() {
            DIM
        } else if value == peak {
            INK
        } else {
            GREY
        };
        let bottom = area.bottom().round();
        if h > 0. {
            let radius = if week { 5 } else { 3 };
            let bar = rect((x - width / 2.).round(), bottom - h, width, h);
            ui.painter().rect_filled(
                bar,
                CornerRadius {
                    nw: radius,
                    ne: radius,
                    sw: 0,
                    se: 0,
                },
                tone(ui, color),
            );
        } else if missing {
            // A short baseline tick marks a day with posts but no view counts.
            ui.painter().hline(
                x - 4. ..=x + 4.,
                bottom - 1.,
                Stroke::new(2., tone(ui, color)),
            );
        }
        if week || highlight == Some(d.date) {
            centered(
                ui,
                pos2(
                    x.clamp(area.left() + 22., area.right() - 22.),
                    if week {
                        bottom - h - 12.
                    } else {
                        area.top() - 12.
                    },
                ),
                if missing { "—".into() } else { number(value) },
                13.,
                true,
                if value > 0 || active { INK } else { DIM },
            );
        }
        // Include both ends of the period and keep the date labels evenly spaced.
        if week || (0..=6).any(|tick| (tick * (days - 1) + 3) / 6 == i) {
            let fmt = if week { "%a" } else { "%-d %b" };
            centered(
                ui,
                pos2(x.clamp(area.left() + 22., area.right() - 22.), bottom + 17.),
                d.date.format(fmt),
                12.5,
                active,
                if active { INK } else { GREY },
            );
        }
        if selected {
            ui.painter()
                .circle_filled(pos2(x, bottom + 29.), 2., tone(ui, INK));
        }
    }
}

enum Action<'a> {
    Open(&'a Post),
    Ask(String),
    Export(String),
    Profile,
}

impl App {
    pub fn load_profile_stats(&mut self) {
        if self.signed_in() {
            self.analytics.use_profile();
            self.navigate(View::Profile);
        } else {
            self.dialog = Dialog::Account;
        }
    }
    pub fn analytics_page(&mut self, ui: &mut Ui, area: Rect) {
        let x = area.left() + 24.;
        let w = area.width() - 48.;
        let end = x + w;
        let top = if cfg!(target_os = "macos") { 56. } else { 40. };
        if icon_button(ui, pos2(x + 6., top), I::ArrowLeft, "Back to feed (Esc)") {
            self.leave_workspace();
            return;
        }
        text(ui, x + 33., top, "Analytics", 25., true, INK);
        let signed = self.signed_in();
        let demo = self.demo();
        let browser = self.browser();
        let metrics = !matches!(
            self.session,
            Session::Reader(Reader::Public) | Session::Browser
        );
        let remote_bookmarks = self.remote_bookmarks();
        let dash = &mut self.analytics;
        let has_owner = signed || demo;
        if has_owner {
            if let Some(mine) = segment(
                ui,
                rect(x, top + 38., 238., 37.),
                [("My posts", true), ("Loaded posts", false)],
                dash.mine,
            ) {
                dash.mine = mine;
                dash.day = None;
            }
        } else {
            text(
                ui,
                x,
                top + 56.,
                if browser {
                    "Reading list"
                } else {
                    "Loaded posts"
                },
                16.,
                true,
                INK,
            );
        }
        if let Some(days) = segment(
            ui,
            rect(end - 154., top + 38., 154., 37.),
            [("7 days", 7), ("28 days", 28)],
            dash.days,
        ) {
            dash.days = days;
            dash.day = None;
        }
        let mine = dash.mine && has_owner;
        let scope = if mine && demo {
            "Demo · My posts"
        } else if demo {
            "Demo · Loaded posts"
        } else if mine {
            "My posts · This session"
        } else if self.view == View::Saved {
            "Loaded bookmarks"
        } else if browser {
            "Missing dates use the time you pasted the post"
        } else {
            "Loaded posts"
        };
        let sample = if mine && signed {
            &dash.collected
        } else if !mine && remote_bookmarks {
            &self.x_bookmarks.posts
        } else if !mine && self.view == View::Saved {
            &self.store.data.saved
        } else {
            &self.posts
        };
        let mut report = insights::summarize(
            sample,
            mine.then_some(self.account.handle.as_str()),
            dash.days,
            Utc::now(),
        );
        let visible_count = dash
            .day
            .and_then(|day| report.daily.iter().find(|d| d.date == day))
            .map(|d| d.posts);
        if visible_count.is_none() {
            dash.day = None;
        }
        let have_views = report.views_known > 0 && metrics;
        if !have_views && dash.measure == Measure::Views {
            dash.measure = Measure::Interactions;
        }
        let mut action = None;
        if !report.posts.is_empty()
            && visible_count != Some(0)
            && metrics
            && button(
                ui,
                rect(end - 127., top - 18., 127., 36.),
                I::Download,
                "Export CSV",
                true,
            )
        {
            let mut export = dash
                .day
                .map_or_else(|| report.clone(), |date| report.for_day(date));
            Dashboard::sort(dash.newest, dash.measure, &mut export);
            action = Some(Action::Export(export.csv()));
        }
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    pos2(area.left() + 1., top + 88.),
                    area.max - vec2(1., 0.),
                ))
                .id_salt(("report", mine, dash.days)),
        );
        ScrollArea::vertical().show(&mut child, |ui| {
            let (r, _) = ui.allocate_exact_size(
                vec2(
                    ui.available_width(),
                    if report.posts.is_empty() {
                        324.
                    } else {
                        430. + visible_count.unwrap_or(report.posts.len()).max(1) as f32 * 70.
                    },
                ),
                Sense::hover(),
            );
            let y = r.top();
            text(ui, x, y + 21., scope, 14., false, GREY);
            if signed
                && mine
                && button(
                    ui,
                    rect(end - 169., y + 4., 169., 34.),
                    I::UserRound,
                    "View my profile",
                    false,
                )
            {
                action = Some(Action::Profile);
            }
            if report.posts.is_empty() {
                let c = r.center();
                glyph(ui, c - vec2(0., 54.), I::ChartNoAxesColumn, 35., INK);
                centered(ui, c, "No posts in this period", 21., true, INK);
                let msg = if signed && mine {
                    "Visit your profile to load your posts."
                } else {
                    "Try 28 days or load more posts in your feed."
                };
                centered(ui, c + vec2(0., 33.), msg, 15., false, GREY);
                return;
            }
            let card = rect(x, y + 45., w, 90.);
            border(ui, card, 16, LINE);
            let counts = [
                ("Posts", report.posts.len() as u64),
                ("Likes", report.likes),
                ("Replies", report.replies),
                ("Reposts", report.reposts),
                ("Views", report.views),
            ];
            let columns = if have_views { 5 } else { 4 };
            let cw = w / columns as f32;
            for (idx, (name, count)) in counts.into_iter().take(columns).enumerate() {
                let column = x + idx as f32 * cw;
                let left = column + (cw * 0.15).min(22.);
                if idx > 0 {
                    ui.painter().vline(
                        column.round(),
                        card.top() + 19. ..=card.bottom() - 19.,
                        Stroke::new(1., tone(ui, LINE)),
                    );
                }
                if idx == 0 || metrics {
                    let tooltip = if idx == 4 {
                        format!(
                            "{count} views on {} of {} posts",
                            report.views_known,
                            report.posts.len()
                        )
                    } else {
                        format!("{count} {}", name.to_lowercase())
                    };
                    ui.allocate_rect(rect(column, card.top(), cw, card.height()), Sense::hover())
                        .on_hover_text(tooltip);
                }
                text(ui, left, card.top() + 27., name, 14., false, GREY);
                let value = if idx == 0 || metrics {
                    number(count)
                } else {
                    "—".into()
                };
                let size = (cw * 0.225).min(28.);
                text(ui, left, card.top() + 58., value, size, true, INK);
            }
            let start = report.daily.first().unwrap().date.format("%b %-d");
            let last = report.daily.last().unwrap().date.format("%b %-d");
            if metrics {
                let interactions = ("Interactions", Measure::Interactions);
                let posts = ("Posts", Measure::Posts);
                let selection = if have_views {
                    segment(
                        ui,
                        rect(end - 299., y + 152., 299., 35.),
                        [interactions, ("Views", Measure::Views), posts],
                        dash.measure,
                    )
                } else {
                    segment(
                        ui,
                        rect(end - 204., y + 152., 204., 35.),
                        [interactions, posts],
                        dash.measure,
                    )
                };
                if let Some(measure) = selection {
                    dash.measure = measure;
                }
            }
            let measure = if metrics {
                dash.measure
            } else {
                Measure::Posts
            };
            let (total, unit, detail) = match measure {
                Measure::Interactions => (
                    report
                        .likes
                        .saturating_add(report.replies)
                        .saturating_add(report.reposts),
                    "interaction",
                    "Likes, replies and reposts by post date".into(),
                ),
                Measure::Views => (
                    report.views,
                    "view",
                    format!(
                        "Views by post date · counts for {} of {} posts",
                        report.views_known,
                        report.posts.len()
                    ),
                ),
                Measure::Posts => (
                    report.posts.len() as u64,
                    "post",
                    if metrics {
                        "Published posts and replies, excluding reposts".into()
                    } else {
                        "Interaction counts unavailable for this source".into()
                    },
                ),
            };
            let plural = if total == 1 { "" } else { "s" };
            text(
                ui,
                x,
                y + 170.,
                format!("{} {unit}{plural}", number(total)),
                20.,
                true,
                INK,
            );
            let caption = format!("{start} – {last} UTC  ·  {detail}");
            text(ui, x, y + 202., caption, 13.5, false, GREY);
            chart(
                ui,
                rect(x, y + 243., w, 88.),
                &report,
                measure,
                &mut dash.day,
                metrics,
            );
            line(ui, x, y + 366., w);
            if let Some(day) = dash.day {
                text(ui, x, y + 397., day.format("%b %-d"), 18., true, INK);
                if icon_button(ui, pos2(x + 90., y + 397.), I::X, "Show all days") {
                    dash.day = None;
                }
            } else {
                text(
                    ui,
                    x,
                    y + 397.,
                    if dash.newest || !metrics {
                        "Recent posts"
                    } else if dash.measure == Measure::Views {
                        "Top by views"
                    } else {
                        "Top posts"
                    },
                    18.,
                    true,
                    INK,
                );
            }
            if metrics
                && button(
                    ui,
                    rect(end - 233., y + 380., 114., 34.),
                    if dash.newest {
                        I::ArrowDownWideNarrow
                    } else {
                        I::Clock3
                    },
                    if dash.newest { "Show top" } else { "Newest" },
                    false,
                )
            {
                dash.newest = !dash.newest;
            }
            if crate::grok::AVAILABLE
                && visible_count != Some(0)
                && button(
                    ui,
                    rect(end - 109., y + 380., 109., 34.),
                    I::Sparkles,
                    "Prompt",
                    true,
                )
            {
                let selection = dash.day.map(|day| report.for_day(day));
                action = Some(Action::Ask(summary(
                    selection.as_ref().unwrap_or(&report),
                    scope,
                    metrics,
                )));
            }
            if metrics {
                Dashboard::sort(dash.newest, dash.measure, &mut report);
            } else {
                report.sort_by_date();
            }
            let mut cy = y + 456.;
            for p in &report.posts {
                if dash.day.is_some_and(|d| d != p.created_at.date_naive()) {
                    continue;
                }
                let row = rect(x, cy - 33., w, 66.);
                if ui.is_rect_visible(row) {
                    let response = hit(ui, row).on_hover_text("Post details and actions");
                    if cy > y + 456. {
                        line(ui, x + 56., cy - 35., w - 56.);
                    }
                    if response.hovered() {
                        box_fill(ui, row, 12, SIDE);
                    }
                    if response.clicked() {
                        action = Some(Action::Open(p));
                    }
                    avatar(ui, &mut self.media, &p.author, pos2(x + 25., cy), 38.);
                    let body = p.preview_text().replace(['\n', '\r'], " ");
                    text(
                        ui,
                        x + 56.,
                        cy - 11.,
                        elide(
                            ui,
                            &body,
                            15.,
                            true,
                            if metrics { w - 167. } else { w - 68. },
                        ),
                        15.,
                        true,
                        INK,
                    );
                    text(
                        ui,
                        x + 56.,
                        cy + 12.,
                        format!("@{}  ·  {}", p.author.handle, p.created_at.format("%b %-d")),
                        13.,
                        false,
                        GREY,
                    );
                    if metrics {
                        let (value, unit) = if dash.measure == Measure::Views {
                            (p.views.map_or_else(|| "—".into(), number), "views")
                        } else {
                            (number(interactions(p)), "interactions")
                        };
                        ui.painter().text(
                            pos2(end - 9., cy - 10.),
                            Align2::RIGHT_CENTER,
                            value,
                            font(17., true),
                            tone(ui, INK),
                        );
                        ui.painter().text(
                            pos2(end - 9., cy + 12.),
                            Align2::RIGHT_CENTER,
                            unit,
                            font(12.5, false),
                            tone(ui, GREY),
                        );
                    }
                }
                cy += 70.;
            }
            if cy == y + 456. {
                text(ui, x, cy, "No posts loaded for this day.", 15., false, GREY);
            }
        });
        match action {
            Some(Action::Open(post)) => {
                self.target = Some(post.clone());
                self.dialog = Dialog::PostMenu;
            }
            Some(Action::Ask(s)) => {
                self.grok.for_report(&s);
                self.workspace(Desk::Prompt);
            }
            Some(Action::Profile) => self.load_profile_stats(),
            Some(Action::Export(csv)) => match export_csv(&csv) {
                Ok(msg) => self.notify(msg),
                Err(e) => self.error = Some(e),
            },
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_counts_stay_short_across_unit_boundaries() {
        assert_eq!(number(0), "0");
        assert_eq!(number(1_550), "1.6K");
        assert_eq!(number(123_456), "123K");
        assert_eq!(number(999_500), "1.0M");
        assert_eq!(number(2_500_000_000), "2.5B");
        assert!(number(u64::MAX).len() <= 6);
    }

    #[test]
    fn session_report_tracks_own_distinct_originals_and_keeps_known_counts() {
        let mut dashboard = Dashboard::default();
        let mut post = examples().remove(0);
        post.author = demo_user();
        post.likes = 31;
        post.views = Some(148);
        let mut repost = post.clone();
        repost.id = "other".into();
        repost.reposted_by = Some("me".into());
        assert_eq!(
            dashboard.observe(
                &[post.clone(), examples().remove(0), repost],
                "AlexM",
                &[],
                &[]
            ),
            1
        );
        post.likes = 0;
        post.views = None;
        post.reposts = 3;
        dashboard.observe(
            &[post.clone()],
            "alexm",
            &[],
            std::slice::from_ref(&post.id),
        );
        assert_eq!(dashboard.collected.len(), 1);
        assert_eq!(dashboard.collected[0].likes, 31);
        assert_eq!(dashboard.collected[0].views, Some(148));
        assert_eq!(dashboard.collected[0].reposts, 3);
        let report = insights::summarize(&dashboard.collected, None, 7, Utc::now());
        let answer = summary(&report, "My posts", true);
        assert!(
            answer.contains("31 likes")
                && !answer.contains(&post.text)
                && !answer.contains("alexm")
        );
    }
    #[test]
    fn views_and_interactions_have_independent_rankings() {
        let mut posts = examples();
        posts[0].views = None;
        posts[1].views = Some(0);
        posts[2].views = Some(492);
        let mut report = insights::summarize(&posts[..3], None, 7, Utc::now());
        assert_eq!(report.posts[0].id, posts[0].id);
        Dashboard::sort(false, Measure::Views, &mut report);
        assert_eq!(
            report.posts.iter().map(|p| p.views).collect::<Vec<_>>(),
            [Some(492), Some(0), None]
        );
        let text = summary(&report, "My posts", true);
        assert!(text.contains("492 observed views from 2 of 3 posts"));
    }
    #[test]
    fn exports_are_private_and_never_overwrite() {
        let path = std::env::temp_dir().join(format!(
            "zitter-test-{}-{}.csv",
            std::process::id(),
            Utc::now().timestamp_micros()
        ));
        write_csv(&path, "first").unwrap();
        assert!(write_csv(&path, "second").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        std::fs::remove_file(path).unwrap();
    }
}
