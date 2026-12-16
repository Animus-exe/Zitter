//! Public account feeds from FxTwitter. No X session or account data is needed.
use crate::x_api::{Author, Post};
use chrono::DateTime;
use reqwest::{Client, Url, redirect::Policy};
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    cmp::Reverse,
    collections::HashSet,
    time::{Duration, Instant},
};
use tokio::task::JoinSet;

const LIMIT: usize = 2 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(30);
const BACKOFF: Duration = Duration::from_millis(1500);

fn valid_handle(handle: &str) -> bool {
    (1..=15).contains(&handle.len())
        && handle
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

pub async fn load(handles: &[String]) -> Result<(Vec<Post>, Vec<String>), String> {
    if !(1..=8).contains(&handles.len()) {
        return Err("Choose between one and eight public accounts.".into());
    }
    let client = Client::builder()
        .user_agent(concat!(
            "Zitter/",
            env!("CARGO_PKG_VERSION"),
            " (desktop RSS reader)"
        ))
        .https_only(true)
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(6))
        .timeout(DEADLINE)
        .build()
        .map_err(|_| "Could not start the public feed reader.")?;

    let mut seen = HashSet::new();
    let mut pending = handles
        .iter()
        .map(|s| s.trim().strip_prefix('@').unwrap_or(s.trim()))
        .filter(|s| seen.insert(s.to_ascii_lowercase()));
    let mut tasks = JoinSet::new();
    let mut failed = Vec::new();
    let mut failure = None;
    let mut posts = Vec::new();
    loop {
        while tasks.len() < 3 {
            let Some(handle) = pending.next() else { break };
            let handle = handle.to_owned();
            let client = client.clone();
            tasks.spawn(async move {
                let result = fetch(&client, &handle).await;
                (handle, result)
            });
        }
        let Some(result) = tasks.join_next().await else {
            break;
        };
        match result.map_err(|_| "The public feed reader stopped unexpectedly.")? {
            (_, Ok(items)) => posts.extend(items),
            (handle, Err(reason)) => {
                failure.get_or_insert(reason);
                failed.push(handle);
            }
        }
    }
    if posts.is_empty() {
        return Err(failure.unwrap_or("FxTwitter returned no posts.").into());
    }
    merge(&mut posts);
    failed.sort();
    Ok((posts, failed))
}

fn merge(posts: &mut Vec<Post>) {
    // Prefer a direct author feed over the same item reposted in another feed.
    posts.sort_by_key(|p| {
        (
            Reverse(p.created_at),
            p.reposted_by.is_some(),
            Reverse(p.id.parse::<u64>().unwrap_or_default()),
        )
    });
    let mut ids = HashSet::new();
    posts.retain(|p| ids.insert(p.id.clone()));
}

fn retry_budget(status: u16, retry_after: bool, elapsed: Duration) -> Option<Duration> {
    // Skip explicit cooldowns and denials. Leave enough of the original
    // timeout for another connection, including the backoff.
    if retry_after || !matches!(status, 500 | 502..=504) {
        return None;
    }
    let remaining = DEADLINE.checked_sub(elapsed)?.checked_sub(BACKOFF)?;
    (remaining >= Duration::from_secs(6)).then_some(remaining)
}

async fn fetch(client: &Client, handle: &str) -> Result<Vec<Post>, &'static str> {
    const TOO_LARGE: &str = "FxTwitter returned a feed over the 2 MB limit.";
    const BAD_FEED: &str = "FxTwitter returned no readable posts. Check the public handles.";
    if !valid_handle(handle) {
        return Err("Invalid account handle.");
    }
    const UNREACHABLE: &str =
        "Could not reach FxTwitter. Check your connection or try again later.";
    let request = || {
        client
            .get(format!("https://fxtwitter.com/{handle}/feed.xml"))
            .header(
                reqwest::header::ACCEPT,
                "application/rss+xml, application/xml",
            )
    };
    let start = Instant::now();
    let mut response = request().send().await.map_err(|_| UNREACHABLE)?;
    if let Some(timeout) = retry_budget(
        response.status().as_u16(),
        response
            .headers()
            .contains_key(reqwest::header::RETRY_AFTER),
        start.elapsed(),
    ) {
        drop(response);
        tokio::time::sleep(BACKOFF).await;
        response = request()
            .timeout(timeout)
            .send()
            .await
            .map_err(|_| UNREACHABLE)?;
    }
    match response.status().as_u16() {
        200 => {}
        401 | 403 => return Err("FxTwitter denied access to this public feed."),
        404 => {
            return Err(
                "FxTwitter couldn’t find this feed. Check the handle or try another public account.",
            );
        }
        429 => return Err("FxTwitter rate limit reached. Try again later."),
        _ => return Err("FxTwitter could not serve these feeds. Try again later."),
    }
    if response.content_length().is_some_and(|n| n > LIMIT as u64) {
        return Err(TOO_LARGE);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| BAD_FEED)? {
        if bytes.len() + chunk.len() > LIMIT {
            return Err(TOO_LARGE);
        }
        bytes.extend_from_slice(&chunk);
    }
    parse(std::str::from_utf8(&bytes).map_err(|_| BAD_FEED)?, handle).ok_or(BAD_FEED)
}

fn xml(raw: &str) -> Option<Document<'_>> {
    Document::parse_with_options(
        raw,
        ParsingOptions {
            nodes_limit: 20_000,
            allow_dtd: false,
        },
    )
    .ok()
}

fn field<'a>(node: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    node.children()
        .find(|n| n.has_tag_name(tag))?
        .text()
        .map(str::trim)
}

fn secure_url(raw: &str) -> Option<Url> {
    if raw.len() > 2048 {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

fn image(raw: &str) -> Option<String> {
    let url = secure_url(raw)?;
    (url.host_str() == Some("pbs.twimg.com")).then(|| url.to_string())
}

fn status(raw: &str) -> Option<(String, String)> {
    let url = secure_url(raw)?;
    if !matches!(url.host_str()?, "x.com" | "twitter.com") {
        return None;
    }
    let mut path = url.path_segments()?;
    let handle = path.next()?;
    if !valid_handle(handle) || path.next()? != "status" {
        return None;
    }
    let id = path.next()?;
    if id.len() > 20
        || id.starts_with('0')
        || id.is_empty()
        || !id.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some((handle.into(), id.into()))
}

// FxTwitter wraps escaped XHTML in CDATA. Parse it as inert data, never as web content.
fn description(raw: &str, photos: &mut Vec<String>) -> Option<String> {
    let fragment = format!(
        "<body>{}</body>",
        raw.replace("<br>", "<br/>").replace("&nbsp;", " ")
    );
    let doc = xml(&fragment)?;
    let mut text = String::new();
    for node in doc.root_element().descendants() {
        if node.has_tag_name("br") {
            text.push('\n');
        } else if node.has_tag_name("img") {
            if photos.len() < 4
                && let Some(url) = node.attribute("src").and_then(image)
                && !photos.contains(&url)
            {
                photos.push(url);
            }
        } else if node.has_tag_name("blockquote") {
            text.push_str("\n\n› ");
            if let Some((author, _)) = node
                .children()
                .find(|n| n.has_tag_name("a"))
                .and_then(|n| n.attribute("href"))
                .and_then(status)
            {
                text.push_str(&format!("@{author}  "));
            }
        } else if node.has_tag_name("p") && !text.is_empty() {
            text.push_str("\n\n");
        } else if node.is_text() {
            // A line break in the XML source often follows each <br />.
            let s = node.text()?.trim_matches(['\n', '\r']);
            if s == "Media" && node.parent()?.has_tag_name("a") {
                continue;
            }
            text.push_str(s);
        }
    }
    Some(text.trim().to_string())
}

fn parse(raw: &str, requested: &str) -> Option<Vec<Post>> {
    let doc = xml(raw)?;
    let channel = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("channel"))?;
    let title = field(channel, "title").unwrap_or(requested);
    let name = title
        .rsplit_once(" (@")
        .map_or(title, |(n, _)| n)
        .chars()
        .take(128)
        .collect::<String>();
    let avatar = channel
        .children()
        .find(|n| n.has_tag_name("image"))
        .and_then(|n| field(n, "url"))
        .and_then(image);
    let posts: Vec<_> = channel
        .children()
        .filter(|n| n.has_tag_name("item"))
        .take(100)
        .filter_map(|item| {
            let (handle, id) = status(field(item, "link")?)?;
            let created_at = DateTime::parse_from_rfc2822(field(item, "pubDate")?)
                .ok()?
                .to_utc();
            let original = handle.eq_ignore_ascii_case(requested);
            let author = Author {
                id: handle.to_ascii_lowercase(),
                name: if original {
                    name.clone()
                } else {
                    handle.clone()
                },
                handle,
                avatar: if original { avatar.clone() } else { None },
                verified: false,
            };
            let mut photos = Vec::new();
            let text = field(item, "description")
                .and_then(|raw| description(raw, &mut photos))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| field(item, "title").unwrap_or_default().to_owned());
            for url in item
                .children()
                .filter(|n| {
                    n.has_tag_name("enclosure")
                        || n.has_tag_name("thumbnail")
                        || n.has_tag_name("content")
                })
                .filter_map(|n| n.attribute("url").and_then(image))
            {
                if photos.len() < 4 && !photos.contains(&url) {
                    photos.push(url);
                }
            }
            let video = photos
                .iter()
                .position(|url| {
                    [
                        "/ext_tw_video_thumb/",
                        "/amplify_video_thumb/",
                        "/tweet_video_thumb/",
                    ]
                    .iter()
                    .any(|prefix| url.starts_with(&format!("https://pbs.twimg.com{prefix}")))
                })
                .map(|i| {
                    let url = photos.remove(i);
                    let gif = url.starts_with("https://pbs.twimg.com/tweet_video_thumb/");
                    crate::Video::from_preview(&url.into(), gif)
                });
            if text.is_empty() && photos.is_empty() && video.is_none() {
                return None;
            }
            Some(Post {
                id,
                author,
                links: crate::links::scan(&text),
                text,
                created_at,
                photos,
                photo_descriptions: Vec::new(),
                video,
                quote: None,
                link_card: None,
                truncated: false,
                reposted_by: (!original).then(|| name.clone()),
                reply_to: None,
                // RSS does not include engagement counts. The UI hides zero values.
                replies: 0,
                likes: 0,
                reposts: 0,
                views: None,
            })
        })
        .collect();
    (!posts.is_empty()).then_some(posts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_transient_server_errors_can_use_the_remaining_feed_budget() {
        for code in [500, 502, 503, 504] {
            let elapsed = Duration::from_secs(8);
            assert_eq!(
                retry_budget(code, false, elapsed),
                Some(DEADLINE - elapsed - BACKOFF)
            );
            assert_eq!(retry_budget(code, true, elapsed), None);
            assert_eq!(retry_budget(code, false, Duration::from_secs(24)), None);
            assert_eq!(retry_budget(code, false, Duration::MAX), None);
        }
        for code in [200, 301, 401, 403, 404, 429, 501, 505] {
            assert_eq!(retry_budget(code, false, Duration::ZERO), None);
        }
    }

    const SAMPLE: &str = r#"<rss><channel><title>Example &amp; Co (@brand)</title>
        <image><url>https://pbs.twimg.com/profile_images/b.jpg</url></image>
        <item><title>Short…</title><link>https://x.com/Brand/status/123</link>
        <pubDate>Sat, 05 Apr 2025 11:19:00 GMT</pubDate>
        <description><![CDATA[<p>A &amp; B<br />
<br />It&apos;s &lt;code&gt;.</p><p><img src="https://pbs.twimg.com/media/a.jpg" /></p>]]></description>
        <enclosure url="https://pbs.twimg.com/media/a.jpg" /></item>
        <item><title>Story</title><link>https://x.com/Other/status/321?x=3</link>
        <pubDate>Sat, 05 Apr 2025 11:55:09 GMT</pubDate>
        <enclosure url="https://pbs.twimg.com.evil.example/media/b.jpg" /></item>
        </channel></rss>"#;

    #[test]
    fn reads_full_text_and_uses_the_actual_author_of_reposts() {
        let mut posts = parse(SAMPLE, "brand").unwrap();
        let original = &posts[0];
        assert_eq!(original.text, "A & B\n\nIt's <code>.");
        assert_eq!(original.author.name, "Example & Co");
        assert!(original.author.avatar.is_some());
        assert_eq!(original.views, None);
        assert_eq!(original.photos, ["https://pbs.twimg.com/media/a.jpg"]);
        let repost = &posts[1];
        assert_eq!(repost.author.handle, "Other");
        assert_eq!(repost.reposted_by.as_deref(), Some("Example & Co"));
        assert!(repost.author.avatar.is_none() && repost.photos.is_empty());
        posts.extend(parse(SAMPLE, "brand").unwrap());
        merge(&mut posts);
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0].id, "321");
    }

    #[test]
    fn rejects_untrusted_sources_and_malformed_items() {
        for input in ["", "long_user_name_99", "../a", "a/b", "@user"] {
            assert!(!valid_handle(input));
        }
        assert!(status("https://x.com.evil.example/u/status/123").is_none());
        assert!(status("https://x.com/u/status/not-a-number").is_none());
        assert!(parse(&SAMPLE.replace("x.com/", "example.org/"), "brand").is_none());
        assert!(parse("<html/>", "brand").is_none());
    }

    #[tokio::test]
    async fn rejects_empty_oversized_and_invalid_lists_without_network() {
        assert!(load(&[]).await.is_err());
        assert!(load(&vec!["public".into(); 9]).await.is_err());
        assert!(load(&["../bad".into()]).await.is_err());
    }
}
