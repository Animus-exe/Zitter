//! One-shot activity observation for the open inbox or opt-in detailed alerts.
//! Visiting this page may mark alerts read. Keep badge polling separate.

use chrono::{DateTime, Utc};
use serde::Deserialize;

pub const OWNER_CHANGED: &str = "The X account changed. Sign in again to see your notifications.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Kind {
    Follow,
    Like,
    Repost,
    Reply,
    Mention,
    Post,
    Other,
}

#[derive(Debug)]
pub struct Notification {
    pub kind: Kind,
    /// Only a visible explicit read or unread indicator can set this.
    pub unread: Option<bool>,
    /// A public profile image belonging to the verified actor.
    pub avatar: Option<String>,
    /// A profile handle from a separate, visible local link. Never derived
    /// from a card's free-form text or a quoted post.
    pub actor: Option<String>,
    pub title: String,
    pub body: String,
    pub time: Option<DateTime<Utc>>,
    /// A local profile or post path. Some cards have no link at all.
    pub target: Option<String>,
}

#[derive(Debug)]
pub struct Snapshot {
    pub handle: String,
    pub rows: Vec<Notification>,
}

fn valid_handle(handle: &str) -> bool {
    !handle.contains('/')
        && !handle.eq_ignore_ascii_case("home")
        && crate::account::valid_path(&format!("/{handle}"))
}

fn valid_avatar(raw: &str) -> bool {
    let Some(rest) = raw.strip_prefix("https://pbs.twimg.com/profile_images/") else {
        return false;
    };
    if raw.len() > 2048 || !raw.is_ascii() {
        return false;
    }
    let Some((id, file)) = rest.split_once('/') else {
        return false;
    };
    let file = file.split('?').next().unwrap_or_default();
    !id.is_empty()
        && id.len() <= 20
        && !id.starts_with('0')
        && id.bytes().all(|c| c.is_ascii_digit())
        && file.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
        })
        && reqwest::Url::parse(raw).is_ok_and(|url| {
            url.as_str() == raw
                && url.fragment().is_none()
                && url.query_pairs().all(|(key, value)| {
                    matches!(key.as_ref(), "name" | "format")
                        && !value.is_empty()
                        && value.len() <= 32
                        && value
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                })
        })
}

/// Evaluate in an isolated world on the signed-in account's main frame.
/// Check identity *before* examining the column and again when parsing.
pub fn probe(expected_handle: &str) -> String {
    probe_owner(expected_handle, "")
}

pub fn probe_owner(expected_handle: &str, id: &str) -> String {
    guarded(expected_handle, id, PROBE)
}

/// One foreground page-down in an already mounted notifications column.
/// Only `moved` advances the view. Resample with [probe_owner] afterwards.
/// `pending` means a visible loader, `end` a verified boundary, `mismatch`
/// an account change, and `null` an unverified or unsupported page.
pub fn advance_owner(expected_handle: &str, id: &str) -> String {
    guarded(expected_handle, id, include_str!("inbox/advance.js"))
}

fn guarded(expected_handle: &str, id: &str, operation: &str) -> String {
    if !valid_handle(expected_handle)
        || id.starts_with('0')
        || id.len() > 20
        || !id.bytes().all(|b| b.is_ascii_digit())
    {
        return "'null'".into();
    }
    // Both identifiers are restricted to safe ASCII alphabets.
    format!(
        "((expected, expectedId) => {{\n{COLUMN}\n{operation}\n}})('{expected_handle}', '{id}')"
    )
}

const COLUMN: &str = concat!(
    r#"
  const path = location.pathname;
  if (window.top !== window || location.origin !== 'https://x.com' ||
      path !== '/notifications') return 'null';
"#,
    include_str!("owner.js"),
    include_str!("inbox/column.js"),
);

const PROBE: &str = concat!(
    include_str!("emoji.js"),
    include_str!("inbox/signals.js"),
    include_str!("inbox/probe.js"),
);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    title: String,
    summary: Option<String>,
    event: Option<Kind>,
    body: String,
    unread: Option<bool>,
    avatar: Option<String>,
    actor: Option<String>,
    target: Option<String>,
    time: Option<String>,
    post: bool,
    reply: bool,
}

// A real mention has a handle boundary on both sides. An email address,
// URL or longer account name does not address the reader.
fn mentions(body: &str, handle: &str) -> bool {
    body.match_indices('@').any(|(offset, _)| {
        if body[..offset]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '@' | '/' | '.' | '+'))
        {
            return false;
        }
        body[offset + 1..]
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case(handle))
    })
}

// Display names and quoted text have been removed from the event phrase.
// Older observer snapshots have only the combined title.
fn event_text(text: &str) -> Option<Kind> {
    let text = clean(text).to_lowercase();
    let has = |phrases: &[&str]| {
        phrases.iter().any(|&word| {
            if !word.chars().any(|c| c.is_ascii_alphabetic()) {
                return text.contains(word);
            }
            text.match_indices(word).any(|(start, _)| {
                !text[..start].ends_with(char::is_alphanumeric)
                    && !text[start + word.len()..].starts_with(char::is_alphanumeric)
            })
        })
    };
    if has(&[
        "followed you",
        "started following you",
        "te ha seguido",
        "te siguió",
        "te siguen",
        "te sigue",
        "comenzó a seguirte",
        "vous suit",
        "vous suivent",
        "a commencé à vous suivre",
        "folgt dir",
        "folgen dir",
        "ti segue",
        "começou a seguir você",
        "começaram a seguir você",
        "あなたをフォローしました",
        "关注了你",
        "關注了你",
        "팔로우했습니다",
    ]) {
        return Some(Kind::Follow);
    }
    if has(&[
        "liked your post",
        "liked your reply",
        "liked your tweet",
        "liked your quote",
        "liked your photo",
        "liked your video",
        "le gustó tu",
        "les gustó tu",
        "a aimé votre",
        "ont aimé votre",
        "gefällt dein",
        "curtiu seu",
        "curtiram seu",
        "いいねしました",
        "赞了你的",
        "喜歡了你的",
    ]) {
        return Some(Kind::Like);
    }
    if has(&[
        "reposted your",
        "retweeted your",
        "reposteó tu",
        "repostearon tu",
        "a reposté votre",
        "ont reposté votre",
        "repostou seu",
        "repostaram seu",
        "リポストしました",
        "转发了你的",
        "轉發了你的",
    ]) || has(&["hat deinen", "haben deinen"]) && has(&["repostet"])
    {
        return Some(Kind::Repost);
    }
    if has(&[
        "replied to you",
        "replied to your",
        "respondió a tu",
        "a répondu à votre",
        "respondeu ao seu",
        "返信しました",
        "回复了你",
        "回覆了你",
    ]) {
        return Some(Kind::Reply);
    }
    if has(&[
        "mentioned you",
        "te mencionó",
        "vous a mentionné",
        "hat dich erwähnt",
        "mencionou você",
        "メンションしました",
        "提到了你",
    ]) {
        return Some(Kind::Mention);
    }
    None
}

fn category(row: &Row, handle: &str) -> Kind {
    if row.post {
        if row.reply || row.event == Some(Kind::Reply) {
            return Kind::Reply;
        }
        if row.event == Some(Kind::Mention) || mentions(&row.body, handle) {
            return Kind::Mention;
        }
        return Kind::Post;
    }
    let action = event_text(row.summary.as_deref().unwrap_or(&row.title));
    match (row.event, action) {
        (Some(a), Some(b)) if a != b => Kind::Other,
        (Some(kind), _) | (_, Some(kind)) => kind,
        _ => Kind::Other,
    }
}

fn target(path: &str) -> bool {
    crate::account::valid_path(path)
        && (path.contains("/status/") || path.strip_prefix('/').is_some_and(valid_handle))
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").replace(
        ['\u{202e}', '\u{202d}', '\u{202a}', '\u{202b}', '\u{202c}'],
        "",
    )
}

/// An unconfirmed/loading page yields None. A genuinely empty inbox must
/// have an explicit empty-state marker. Never include observed text in errors.
pub fn parse_snapshot(input: &str, expected_handle: &str) -> Result<Option<Snapshot>, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Wire {
        path: String,
        handle: String,
        empty: bool,
        rows: Vec<Row>,
    }

    const INVALID: &str = "Couldn’t read these notifications. Try refreshing.";
    if !valid_handle(expected_handle) || input == "mismatch" {
        return Err(OWNER_CHANGED.into());
    }
    if input == "null" {
        return Ok(None);
    }
    if input.len() > 160 * 1024 {
        return Err(INVALID.into());
    }
    let wire: Wire = serde_json::from_str(input).map_err(|_| INVALID)?;
    if !wire.handle.eq_ignore_ascii_case(expected_handle) {
        return Err(OWNER_CHANGED.into());
    }
    if wire.path != "/notifications" || wire.rows.len() > 32 || wire.rows.is_empty() != wire.empty {
        return Err(INVALID.into());
    }
    let mut rows = Vec::with_capacity(wire.rows.len());
    for row in wire.rows {
        if row.title.chars().count() > 240
            || row.body.chars().count() > 700
            || row
                .summary
                .as_ref()
                .is_some_and(|s| s.chars().count() > 240)
        {
            return Err(INVALID.into());
        }
        let title = clean(&row.title);
        let body = clean(&row.body);
        if title.is_empty() && body.is_empty() {
            return Err(INVALID.into());
        }
        let kind = category(&row, &wire.handle);
        let actor = row.actor.filter(|name| valid_handle(name));
        let destination = row.target.filter(|path| {
            if !target(path) {
                return false;
            }
            let local = &path[1..];
            if let Some((author, _)) = local.split_once("/status/") {
                kind != Kind::Follow
                    && (!row.post
                        || author == "i"
                        || actor
                            .as_ref()
                            .is_none_or(|name| author.eq_ignore_ascii_case(name)))
            } else {
                !row.post
                    && actor
                        .as_ref()
                        .is_none_or(|name| local.eq_ignore_ascii_case(name))
            }
        });
        rows.push(Notification {
            kind,
            unread: row.unread,
            avatar: row
                .avatar
                .filter(|url| actor.is_some() && valid_avatar(url)),
            actor,
            title,
            body,
            target: destination,
            time: row.time.and_then(|s| s.parse().ok()),
        });
    }
    Ok(Some(Snapshot {
        handle: wire.handle,
        rows,
    }))
}

/// Offline WebKit fixture for production layouts without testing attributes.
/// Load with https://x.com/notifications as base URL.
#[doc(hidden)]
pub const FIXTURE: &str = r#"
<meta charset="UTF-8">
<nav>
  <a href="/home">Home</a>
  <a href="/notifications">Notifications</a>
  <a href="/reader" aria-label="Profile">Me</a>
</nav>
<main hidden><article>Previous page</article></main>
<main>
 <section role="region" aria-label="Timeline: Notifications">
  <div role="list"><div role="listitem">
    <a href="/sam">Sam</a> followed you
  </div></div>
  <article>
    <a href="/lee">Lee</a> liked your post
    <a href="/reader/status/91"><div lang="en">A new project</div></a>
    <button>Options</button><span hidden>ignore</span>
  </article>
  <div role="article">
    <a href="https://example.org/bob">Bob</a> reposted your post
  </div>
  <article>
    <div role="link" tabindex="0">
      <a href="/quoted/status/11"><time datetime="2026-05-01T00:00:00Z">Quoted</time></a>
      <div lang="en">Ignore this quote</div>
    </div>
    <div><a href="/jane">Jane</a>
      <a href="/jane/status/57"><time datetime="2026-05-01T00:00:00Z">1h</time></a>
    </div>
    <div lang="en">Great work <a href="/reader">@reader</a></div>
    <blockquote><article><div lang="en">Ignore quote</div></article></blockquote>
  </article>
  <article hidden>Hidden row</article>
  <article style="opacity:0">Invisible row</article>
  <article style="position:absolute;top:4000px">Offscreen row</article>
 </section>
 <div role="complementary"><article>Suggested post</article></div>
</main>
<aside><article>Sidebar row</article></aside>
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn page(rows: Vec<Value>) -> Value {
        json!({
            "path": "/notifications",
            "handle": "Reader",
            "empty": rows.is_empty(),
            "rows": rows,
        })
    }

    fn card(title: &str) -> Value {
        json!({"title": title, "body": "", "post": false, "reply": false})
    }

    fn post(body: &str, reply: bool) -> Value {
        json!({"title": "Writer @writer", "body": body, "post": true, "reply": reply,
               "target": "/writer/status/77", "time": "2026-02-02T12:00:00Z"})
    }

    #[test]
    fn paging_and_observation_require_the_same_verified_identity() {
        for (handle, id) in [
            ("", ""),
            ("reader/status/1", "7"),
            ("notifications", "7"),
            ("reader", "0"),
            ("reader", "01"),
            ("reader", "123456789012345678901"),
            ("reader", "1' + unsafe + '"),
        ] {
            assert_eq!(advance_owner(handle, id), "'null'");
            assert_eq!(probe_owner(handle, id), "'null'");
        }
        for id in ["", "7"] {
            let advance = advance_owner("reader", id);
            let read = probe_owner("reader", id);
            for script in [&advance, &read] {
                assert!(script.contains(COLUMN));
                assert!(script.contains("path !== '/notifications'"));
                assert!(script.contains("location.origin !== 'https://x.com'"));
                assert!(script.contains("id.innerText.trim() !== expectedId"));
                assert!(script.contains("row.closest(outside)"));
                assert!(script.ends_with(&format!("('reader', '{id}')")));
            }
        }
    }

    #[test]
    fn only_the_explicit_advance_can_scroll_and_it_moves_once() {
        let read = probe("reader");
        let advance = advance_owner("reader", "7");
        assert!(!read.contains(".scrollTo("));
        assert_eq!(advance.matches(".scrollTo(").count(), 1);
        assert!(advance.contains("scroller(row) !== host"));
        assert!(advance.contains("location.search || location.hash"));
        for status in ["moved", "end", "pending", "mismatch", "null"] {
            assert!(advance.contains(&format!("'{status}'")));
        }
        for forbidden in [
            ".click(",
            "dispatchEvent(",
            "scrollIntoView(",
            "fetch(",
            "XMLHttpRequest",
            "document.cookie",
            "localStorage",
            "sessionStorage",
            "globalThis",
            "setInterval(",
            "setTimeout(",
            "requestAnimationFrame(",
        ] {
            assert!(!advance.contains(forbidden));
        }
        // Movement is not a successful sample. The caller still has to
        // obtain a fresh observation and verify its route and owner.
        assert!(parse_snapshot("moved", "reader").is_err());
        let sample = page(vec![card("Next followed you")]).to_string();
        let list = parse_snapshot(&sample, "reader").unwrap().unwrap();
        assert_eq!(list.rows[0].kind, Kind::Follow);
    }

    #[test]
    fn filters_use_the_notification_summary_and_match_exact_handles() {
        let data = page(vec![
            card("Alice followed you"),
            card("Bob liked your reply"),
            card("Carol reposted your post"),
            post("Hi @reader!", false),
            post("A reply", true),
            post("@reader2 liked your post", false),
            card("Dani te ha seguido"),
        ]);
        let rows = parse_snapshot(&data.to_string(), "READER")
            .unwrap()
            .unwrap()
            .rows;
        assert_eq!(
            rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            [
                Kind::Follow,
                Kind::Like,
                Kind::Repost,
                Kind::Mention,
                Kind::Reply,
                Kind::Post,
                Kind::Follow
            ]
        );
        assert_eq!(rows[3].target.as_deref(), Some("/writer/status/77"));
        assert!(rows[3].time.is_some());
        assert_eq!(rows[6].title, "Dani te ha seguido");
    }

    #[test]
    fn only_a_complete_event_phrase_or_unambiguous_icon_classifies_a_card() {
        for (title, kind) in [
            ("Leo unfollowed you", Kind::Other),
            ("Jo followed your topic", Kind::Other),
            ("Dani disliked your post", Kind::Other),
            ("Katy liked your postcard", Kind::Other),
            ("Alex a aimé votre post", Kind::Like),
            ("Chris folgt dir", Kind::Follow),
            ("Ren があなたのポストをリポストしました", Kind::Repost),
            ("Lee mentioned you", Kind::Mention),
            ("Ada replied to your post", Kind::Reply),
        ] {
            assert_eq!(event_text(title).unwrap_or(Kind::Other), kind);
        }
        for text in [
            "help@reader.com",
            "https://site.invalid/@reader",
            "@reader_1",
            "@@reader",
        ] {
            assert!(!mentions(text, "reader"));
        }
        assert!(mentions("Hey, @Reader!", "reader"));
        let mut hidden = card("Display name liked your post");
        hidden["summary"] = json!("");
        let mut conflict = card("Writer liked your post");
        conflict["event"] = json!("Follow");
        let mut icon = card("Rae");
        icon["event"] = json!("Repost");
        let data = page(vec![hidden, conflict, icon]);
        let rows = parse_snapshot(&data.to_string(), "reader")
            .unwrap()
            .unwrap()
            .rows;
        assert_eq!(
            rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            [Kind::Other, Kind::Other, Kind::Repost]
        );
        assert_eq!(
            parse_snapshot("mismatch", "reader").unwrap_err(),
            OWNER_CHANGED
        );
    }

    #[test]
    fn unread_requires_explicit_evidence_and_avatars_require_a_verified_actor() {
        let good = "https://pbs.twimg.com/profile_images/42/profile_normal.jpg?name=small";
        assert!(valid_avatar(good));
        for bad in [
            "http://pbs.twimg.com/profile_images/42/a.png",
            "https://pbs.twimg.com.evil.test/profile_images/42/a.png",
            "https://pbs.twimg.com@evil.test/profile_images/42/a.png",
            "https://pbs.twimg.com:443/profile_images/42/a.png",
            "https://pbs.twimg.com/media/42/a.png",
            "https://pbs.twimg.com/profile_images/42/../x",
            "https://pbs.twimg.com/profile_images/42/%2e%2e%2fx",
            "https://pbs.twimg.com/profile_images/42/file.png?token=a",
            "https://pbs.twimg.com/profile_images/42/a.png#hash",
        ] {
            assert!(!valid_avatar(bad));
        }
        let mut first = card("Sam followed you");
        first["actor"] = json!("sam");
        first["avatar"] = json!(good);
        first["unread"] = json!(true);
        first["target"] = json!("/wrong");
        let mut grouped = card("Sam and Ada followed you");
        grouped["avatar"] = json!(good);
        grouped["unread"] = json!(false);
        let mut wrong = post("Hello", false);
        wrong["actor"] = json!("other");
        let data = page(vec![first, grouped, wrong]);
        let rows = parse_snapshot(&data.to_string(), "reader")
            .unwrap()
            .unwrap()
            .rows;
        assert_eq!(rows[0].avatar.as_deref(), Some(good));
        assert!(rows[0].target.is_none());
        assert!(rows[1].avatar.is_none());
        assert!(rows[2].target.is_none());
        assert_eq!(
            rows.iter().map(|row| row.unread).collect::<Vec<_>>(),
            [Some(true), Some(false), None]
        );
    }

    #[test]
    fn actor_is_a_plain_handle_not_a_label_or_url() {
        let mut action = card("Sam liked your post");
        for (value, expected) in [
            ("sam", Some("sam")),
            ("sam followed you", None),
            ("https://x.com/sam", None),
            ("sam/status/123", None),
            ("home", None),
        ] {
            action["actor"] = json!(value);
            let data = page(vec![action.clone()]);
            let list = parse_snapshot(&data.to_string(), "reader")
                .unwrap()
                .unwrap();
            assert_eq!(list.rows[0].actor.as_deref(), expected);
        }
        assert_eq!(probe_owner("reader", "' + 1 + '"), "'null'");
    }

    #[test]
    fn separates_loading_empty_and_unknown_markup() {
        assert!(parse_snapshot("null", "reader").unwrap().is_none());
        let mut data = page(vec![]);
        assert!(
            parse_snapshot(&data.to_string(), "reader")
                .unwrap()
                .unwrap()
                .rows
                .is_empty()
        );
        data["empty"] = json!(false);
        assert!(parse_snapshot(&data.to_string(), "reader").is_err());
        assert!(parse_snapshot("mismatch", "reader").is_err());
    }

    #[test]
    fn rejects_invalid_account_navigation_and_unbounded_content() {
        for bad in [
            "",
            "home",
            "settings",
            "reader/status/10",
            "' + 1 + '",
            "🙈",
        ] {
            assert_eq!(probe(bad), "'null'");
        }
        let mut data = page(vec![card("Private notification")]);
        let error = parse_snapshot(&data.to_string(), "different").unwrap_err();
        assert!(!error.contains("Private"));
        data["path"] = json!("/messages");
        assert!(parse_snapshot(&data.to_string(), "reader").is_err());
        for rows in [
            vec![card("   ")],
            vec![card("Any"); 33],
            vec![post(&"🎉".repeat(701), false)],
            vec![card(&"x".repeat(241))],
        ] {
            assert!(parse_snapshot(&page(rows).to_string(), "reader").is_err());
        }
    }

    #[test]
    fn strips_untrusted_targets_and_format_overrides() {
        for target in [
            "/account",
            "/chat/123",
            "/home",
            "/notifications/mentions",
            "/writer?next=bad",
            "/writer/status/0",
            "https://invalid.test",
            "//invalid",
            "/notifications",
        ] {
            let mut data = page(vec![card("Bob\u{202e}\nfollowed you")]);
            data["rows"][0]["target"] = json!(target);
            let rows = parse_snapshot(&data.to_string(), "reader")
                .unwrap()
                .unwrap()
                .rows;
            assert_eq!(rows[0].target, None);
            assert_eq!(rows[0].title, "Bob followed you");
        }
        assert!(target("/bob"));
        assert!(target("/i/status/44"));
    }
}
