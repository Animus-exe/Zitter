//! One explicit scroll per click. Further samples only inspect the same
//! viewport while X hydrates it. Never open a page or poll in the background.
use super::*;
use exposure::Exposure;
use zeroize::Zeroizing;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Progress {
    #[default]
    Ready,
    Loading,
    Retry,
    Resample,
    End,
    Limit,
    Expired,
}

pub(super) trait Column {
    fn accepts(&self, path: &str) -> bool;
    /// Scroll once, then request only snapshots of the current viewport.
    fn request(&self, owner: &Author, moved: bool) -> Result<String, String>;
    /// None means no new rows yet, including a pending render.
    fn merge(&mut self, owner: &Author, raw: &str) -> Result<Option<Progress>, String>;
}

pub(super) fn observe_page(
    web: &webkit::Surface,
    script: &str,
    ctx: &Context,
) -> ResultRx<Zeroizing<String>> {
    let (tx, rx) = mpsc::sync_channel(1);
    let repaint = ctx.clone();
    web.evaluate(script, move |value| {
        let _ = tx.send(value.map(Zeroizing::new));
        repaint.request_repaint();
    });
    rx
}

/// One foreground load followed by bounded observations of that page.
/// The caller owns the route and account guards for the requested list.
pub(super) struct Visit {
    pub(super) web: webkit::Surface,
    script: String,
    clock: VisitClock,
    next: Instant,
    read: Option<ResultRx<Zeroizing<String>>>,
}

struct VisitClock {
    exposure: Exposure,
    deadline: Instant,
    pending_samples: u8,
}

impl VisitClock {
    fn new(now: Instant) -> Self {
        Self {
            exposure: Exposure::new(now),
            deadline: now + Duration::from_secs(18),
            pending_samples: 0,
        }
    }

    // AppKit can briefly mark a key window covered. Give the original
    // foreground request two chances to finish before deferring more reads.
    fn ready(&mut self, now: Instant, visible: bool) -> Result<bool, String> {
        if self.exposure.expired(now) {
            return Err("This request expired. Bring Zitter to the front and try again.".into());
        }
        if self
            .exposure
            .defer(now, visible || self.pending_samples < 2, &mut self.deadline)
        {
            return Ok(false);
        }
        if now >= self.deadline {
            return Err("X didn’t finish loading these results. Try again in a moment.".into());
        }
        Ok(true)
    }
}

impl Visit {
    pub(super) fn start(
        frame: &eframe::Frame,
        source: &webkit::Surface,
        url: String,
        script: String,
    ) -> Result<Self, String> {
        let web = source.companion(frame)?;
        web.stage();
        web.load(&url)?;
        let now = Instant::now();
        Ok(Self {
            web,
            script,
            clock: VisitClock::new(now),
            next: now + Duration::from_millis(450),
            read: None,
        })
    }

    pub(super) fn pause(&mut self) {
        // Never consume an old account snapshot on a return from another app.
        self.read = None;
        self.clock
            .exposure
            .defer(Instant::now(), false, &mut self.clock.deadline);
    }

    pub(super) fn paused(&self) -> bool {
        self.clock.exposure.paused()
    }

    pub(super) fn poll<T>(
        &mut self,
        ctx: &Context,
        accepts: impl FnOnce(&str) -> bool,
        parse: impl FnOnce(&str) -> Result<Option<T>, String>,
    ) -> Result<Option<T>, String> {
        let now = Instant::now();
        let path = self.web.path();
        let ready = !self.web.loading() && path.as_deref().is_some_and(accepts);
        if !self.web.loading() && path.as_deref().is_some_and(webkit::login_path) {
            return Err(zitter_api::inbox::OWNER_CHANGED.into());
        }
        if !self.clock.ready(now, self.web.window_visible())? {
            self.read = None;
            ctx.request_repaint_after(Duration::from_secs(1));
            return Ok(None);
        }
        if let Some(rx) = &self.read {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(self.clock.deadline - now);
                    return Ok(None);
                }
                Ok(Ok(raw)) if ready => {
                    if *raw == "mismatch" {
                        return Err(zitter_api::inbox::OWNER_CHANGED.into());
                    }
                    if let Some(rows) = parse(&raw)? {
                        return Ok(Some(rows));
                    }
                    self.clock.pending_samples = self.clock.pending_samples.saturating_add(1);
                }
                _ => {}
            }
            self.read = None;
            self.next = now + Duration::from_millis(650);
        }
        if ready && now >= self.next {
            self.read = Some(observe_page(&self.web, &self.script, ctx));
        }
        ctx.request_repaint_after(Duration::from_millis(250));
        Ok(None)
    }
}

const IDLE: Duration = Duration::from_secs(120);
const TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Debug, PartialEq, Eq)]
pub(super) struct AccountChanged;

pub(super) struct Cursor {
    web: webkit::Surface,
    expires: Instant,
    pending: Option<Step>,
}

struct Step {
    moved: bool,
    read: Option<ResultRx<Zeroizing<String>>>,
    next: Instant,
    deadline: Instant,
    samples: u8,
}

impl Cursor {
    pub(super) fn new(web: webkit::Surface) -> Self {
        web.park_reader();
        Self {
            web,
            pending: None,
            expires: Instant::now() + IDLE,
        }
    }

    pub(super) fn start(&mut self, ctx: &Context, prior: Progress) -> bool {
        let now = Instant::now();
        if self.pending.is_some() || now >= self.expires {
            return false;
        }
        self.web.stage();
        let mut step = Step::new(now, prior);
        // Let WebKit paint the restored viewport before measuring its rows.
        step.next = now + Duration::from_millis(100);
        self.pending = Some(step);
        self.expires = now + IDLE;
        ctx.request_repaint();
        true
    }

    pub(super) fn idle(&self, ctx: &Context) -> bool {
        let now = Instant::now();
        if now >= self.expires {
            return true;
        }
        ctx.request_repaint_after(self.expires - now);
        false
    }

    pub(super) fn poll(
        &mut self,
        ctx: &Context,
        owner: &Author,
        list: &mut impl Column,
    ) -> Result<Progress, AccountChanged> {
        let Some(step) = &mut self.pending else {
            return Ok(Progress::Expired);
        };
        let path = self.web.path();
        if !self.web.loading() && path.as_deref().is_some_and(webkit::login_path) {
            return Err(AccountChanged);
        }
        if self.web.loading() || !path.is_some_and(|path| list.accepts(&path)) {
            return Ok(Progress::Expired);
        }
        let result = step.poll(ctx, owner, list, Instant::now(), |script| {
            observe_page(&self.web, script, ctx)
        });
        if result != Ok(Progress::Loading) {
            self.pending = None;
            self.web.park_reader();
        }
        result
    }
}

impl Step {
    fn new(now: Instant, prior: Progress) -> Self {
        Self {
            // A slow page may have filled after the last sample. First
            // read the current viewport again so a retry cannot skip it.
            moved: prior == Progress::Resample,
            read: None,
            next: now,
            deadline: now + TIMEOUT,
            samples: 0,
        }
    }

    fn poll(
        &mut self,
        ctx: &Context,
        owner: &Author,
        list: &mut impl Column,
        now: Instant,
        observe: impl FnOnce(&str) -> ResultRx<Zeroizing<String>>,
    ) -> Result<Progress, AccountChanged> {
        if now >= self.deadline {
            return Ok(Progress::Expired);
        }
        if let Some(rx) = &self.read {
            let raw = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(self.deadline - now);
                    return Ok(Progress::Loading);
                }
                Ok(Ok(value)) => value,
                _ => return Ok(Progress::Expired),
            };
            self.read = None;
            if *raw == "mismatch" {
                return Err(AccountChanged);
            }
            if self.moved {
                match list.merge(owner, &raw) {
                    Ok(Some(status)) => return Ok(status),
                    Ok(None) => (),
                    Err(error) if error == zitter_api::inbox::OWNER_CHANGED => {
                        return Err(AccountChanged);
                    }
                    Err(_) => return Ok(Progress::Expired),
                }
                if self.samples >= 5 {
                    return Ok(Progress::Resample);
                }
                self.next = now + Duration::from_millis(650);
            } else {
                match raw.as_str() {
                    "moved" => {
                        self.moved = true;
                        self.next = now + Duration::from_millis(280);
                    }
                    "end" => return Ok(Progress::End),
                    "pending" => {
                        return Ok(Progress::Retry);
                    }
                    _ => return Ok(Progress::Expired),
                }
            }
        }
        if now < self.next {
            ctx.request_repaint_after(self.next - now);
            return Ok(Progress::Loading);
        }
        let Ok(script) = list.request(owner, self.moved) else {
            return Ok(Progress::Expired);
        };
        if self.moved {
            self.samples += 1;
        }
        self.read = Some(observe(&script));
        ctx.request_repaint_after(self.deadline - now);
        Ok(Progress::Loading)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zitter_api::inbox::parse_snapshot;

    #[test]
    fn covered_results_resume_on_the_same_page_with_a_bounded_deadline() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut clock = VisitClock::new(start);
        for n in 0..2 {
            assert!(clock.ready(at(n), false).unwrap());
            clock.pending_samples += 1;
        }
        assert!(!clock.ready(at(2), false).unwrap());
        assert!(clock.exposure.paused());
        assert!(!clock.ready(at(42), false).unwrap());
        assert!(clock.ready(at(46), true).unwrap());
        assert!(!clock.exposure.paused());
        assert!(clock.ready(at(61), true).unwrap());
        assert!(clock.ready(at(62), true).is_err());
        let mut covered = VisitClock::new(start);
        covered.pending_samples = 2;
        assert!(!covered.ready(at(1), false).unwrap());
        assert!(covered.ready(at(120), true).is_err());
    }

    const FIRST: &str = r#"{"path":"/notifications","handle":"reader","empty":false,"rows":[
        {"post":false,"reply":false,"title":"Ada followed you","body":"","target":"/ada"}
    ]}"#;
    const NEXT: &str = r#"{"path":"/notifications","handle":"reader","empty":false,"rows":[
        {"post":false,"reply":false,"title":"Lee followed you","body":"","target":"/lee"}
    ]}"#;

    #[test]
    fn one_scroll_waits_for_the_column_then_stops_without_another_scroll() {
        for (read, outcome) in [
            (NEXT, Progress::Ready),
            (FIRST, Progress::Resample),
            ("null", Progress::Resample),
        ] {
            let ctx = Context::default();
            let mut owner = demo_user();
            owner.handle = "reader".into();
            owner.id = "7".into();
            let mut list = inbox::Inbox::default();
            list.loaded(parse_snapshot(FIRST, "reader").unwrap().unwrap());
            let start = Instant::now();
            let mut step = Step::new(start, Progress::Ready);
            let mut scrolls = 0;
            let mut samples = 0;
            let mut result = Progress::Loading;
            for tick in 0..100 {
                let now = start + Duration::from_millis(100 * tick);
                result = step
                    .poll(&ctx, &owner, &mut list, now, |script| {
                        let (send, recv) = mpsc::sync_channel(1);
                        let response = if script.contains(".scrollTo(") {
                            scrolls += 1;
                            "moved"
                        } else {
                            assert!(script.contains("JSON.stringify("));
                            samples += 1;
                            if samples == 1 { "null" } else { read }
                        };
                        send.send(Ok(Zeroizing::new(response.to_owned()))).unwrap();
                        recv
                    })
                    .unwrap();
                if result != Progress::Loading {
                    break;
                }
            }
            assert_eq!(result, outcome);
            assert_eq!(scrolls, 1);
            assert_eq!(samples, if outcome == Progress::Ready { 2 } else { 5 });
        }
    }

    #[test]
    fn late_rows_are_checked_before_advancing_again() {
        let ctx = Context::default();
        let mut owner = demo_user();
        owner.handle = "reader".into();
        owner.id = "7".into();
        let start = Instant::now();
        let mut step = Step::new(start, Progress::Resample);
        let mut list = inbox::Inbox::default();
        list.loaded(parse_snapshot(FIRST, "reader").unwrap().unwrap());
        let result = step.poll(&ctx, &owner, &mut list, start, |script| {
            assert!(!script.contains(".scrollTo("));
            let (send, recv) = mpsc::sync_channel(1);
            send.send(Ok(Zeroizing::new(NEXT.to_owned()))).unwrap();
            recv
        });
        assert_eq!(result, Ok(Progress::Loading));
        assert_eq!(
            step.poll(&ctx, &owner, &mut list, start, |_| panic!()),
            Ok(Progress::Ready)
        );
    }

    #[test]
    fn a_snapshot_from_another_account_invalidates_the_loaded_column() {
        let ctx = Context::default();
        let mut owner = demo_user();
        owner.handle = "other".into();
        let mut list = inbox::Inbox::default();
        let start = Instant::now();
        let mut step = Step::new(start, Progress::Resample);
        let (tx, rx) = mpsc::sync_channel(1);
        tx.send(Ok(Zeroizing::new(FIRST.to_owned()))).unwrap();
        step.read = Some(rx);
        assert_eq!(
            step.poll(&ctx, &owner, &mut list, start, |_| panic!()),
            Err(AccountChanged)
        );
    }

    #[test]
    fn expired_clicks_and_changed_accounts_never_schedule_another_action() {
        let ctx = Context::default();
        let owner = demo_user();
        let mut list = inbox::Inbox::default();
        let start = Instant::now();
        for (input, result) in [
            ("mismatch", Err(AccountChanged)),
            ("end", Ok(Progress::End)),
            ("pending", Ok(Progress::Retry)),
            ("null", Ok(Progress::Expired)),
        ] {
            let mut step = Step::new(start, Progress::Ready);
            let (send, recv) = mpsc::sync_channel(1);
            send.send(Ok(Zeroizing::new(input.to_owned()))).unwrap();
            step.read = Some(recv);
            assert_eq!(
                step.poll(&ctx, &owner, &mut list, start, |_| panic!()),
                result
            );
        }
        let mut step = Step::new(start, Progress::Ready);
        assert_eq!(
            step.poll(&ctx, &owner, &mut list, start + TIMEOUT, |_| panic!()),
            Ok(Progress::Expired)
        );
    }
}
