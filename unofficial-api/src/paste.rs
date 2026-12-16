//! Parse only the HTML and plain text a user chose to paste. The supplied
//! markup is untrusted. No URLs are fetched and no scripts are executed.
use crate::{Author, Post, account::valid_path};
use chrono::{DateTime, Utc};
use dom_query::{Document, Node};

const MAX_BYTES: usize = 1024 * 1024;
const MAX_POSTS: usize = 50;
const MAX_DEPTH: usize = 72;
const TOO_LARGE: &str = "Copy a smaller selection, up to 50 posts and 1 MB.";

/// Prefer semantic HTML. Plain text is only a fallback for bare post links,
/// never a source of author names or post bodies. The import time stands in
/// for absent timestamps. Engagement fields are unavailable on pasted posts.
pub fn posts(html: Option<&str>, text: Option<&str>) -> Result<Vec<Post>, String> {
    let (html, text) = (html.unwrap_or_default(), text.unwrap_or_default());
    if html.len().saturating_add(text.len()) > MAX_BYTES
        || html.matches('<').take(16_385).count() > 16_384
    {
        return Err(TOO_LARGE.into());
    }
    let mut import = Import {
        now: Utc::now(),
        posts: Vec::new(),
        row: Row::default(),
    };
    if !html.trim().is_empty() {
        let document = Document::from(html);
        import.read(document.root(), 0, false, false)?;
        import.finish()?;
    }
    if import.posts.is_empty() {
        import.row.bare_links(text)?;
        import.finish()?;
    }
    if import.posts.is_empty() {
        return Err(
            "Copy posts including their timestamps, or paste a post link from https://x.com."
                .into(),
        );
    }
    Ok(import.posts)
}

// Match the literal authority and path. Never resolve a relative permalink
// against a pasted <base>, follow a redirect or keep tracking parameters.
fn x_path(raw: &str) -> Option<&str> {
    if raw.len() > 2048 || raw.contains(|c: char| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let prefix = "https://x.com";
    if !raw.get(..prefix.len())?.eq_ignore_ascii_case(prefix) {
        return None;
    }
    let path = raw[prefix.len()..].split(['?', '#']).next()?;
    let path = path.strip_suffix('/').unwrap_or(path);
    valid_path(path).then_some(path)
}

struct Link {
    handle: String,
    id: String,
    date: Option<DateTime<Utc>>,
}

impl Link {
    fn parse(url: &str) -> Option<Self> {
        let (handle, id) = x_path(url)?.strip_prefix('/')?.split_once("/status/")?;
        id.parse::<u64>().ok()?;
        Some(Self {
            handle: handle.into(),
            id: id.into(),
            date: None,
        })
    }

    fn url(&self) -> String {
        format!("https://x.com/{}/status/{}", self.handle, self.id)
    }
}

fn skip(node: Node<'_>) -> bool {
    matches!(
        node.node_name().as_deref(),
        Some(
            "head"
                | "script"
                | "style"
                | "template"
                | "noscript"
                | "form"
                | "input"
                | "textarea"
                | "select"
                | "button"
                | "svg"
                | "iframe"
                | "object"
                | "blockquote"
        )
    ) || matches!(
        node.attr("data-testid").as_deref(),
        Some("quoteTweet" | "quotedTweet" | "card.wrapper" | "replyingTo" | "socialContext")
    ) || (node.attr("role").as_deref() == Some("link") && node.node_name().as_deref() != Some("a"))
        || node.has_attr("hidden")
        || node
            .attr("aria-hidden")
            .is_some_and(|s| s.eq_ignore_ascii_case("true"))
        || node.attr("style").is_some_and(|s| {
            s.split(';')
                .filter_map(|decl| decl.split_once(':'))
                .any(|(key, value)| {
                    let value = value.split('!').next().unwrap_or_default().trim();
                    match key.trim().to_ascii_lowercase().as_str() {
                        "display" => value.eq_ignore_ascii_case("none"),
                        "visibility" => value.eq_ignore_ascii_case("hidden"),
                        "opacity" => value.parse::<f32>().is_ok_and(|alpha| alpha <= 0.0),
                        _ => false,
                    }
                })
        })
}

fn snippet(node: Node<'_>, max: usize) -> String {
    fn collect(root: Node<'_>, depth: usize, out: &mut String) {
        if depth == MAX_DEPTH {
            return;
        }
        for n in root.children_it(false) {
            if n.is_text() {
                let text = n.text();
                // Ignore pretty-print indentation around a copied <br>.
                // Keep intentional newlines within the author's text.
                if text.contains('\n') && text.trim().is_empty() {
                    if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                        out.push(' ');
                    }
                } else {
                    out.push_str(&text);
                }
            } else if n.is_element() && !skip(n) {
                match n.node_name().as_deref() {
                    Some("br") => out.push('\n'),
                    Some("img") => {
                        if let Some(alt) = n.attr("alt").filter(|s| s.len() <= 32) {
                            out.push_str(&alt);
                        }
                    }
                    Some("span" | "a" | "b" | "strong" | "i" | "em" | "div" | "p" | "bdi") => {
                        collect(n, depth + 1, out)
                    }
                    _ => {}
                }
            }
        }
    }
    let mut s = String::new();
    collect(node, 0, &mut s);
    s.retain(|c| {
        (c == '\n' || c == '\t' || !c.is_control())
            && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    });
    s.trim().chars().take(max).collect()
}

#[derive(Default)]
struct Row {
    links: Vec<Link>,
    profile: Option<(String, String)>,
    body: Option<String>,
    ambiguous: bool,
}

impl Row {
    fn add(&mut self, link: Link) -> Result<(), String> {
        if let Some(old) = self.links.iter_mut().find(|old| old.id == link.id) {
            if !old.handle.eq_ignore_ascii_case(&link.handle) {
                self.ambiguous = true;
                old.handle = "i".into();
            }
            old.date = old.date.or(link.date);
        } else if self.links.len() < MAX_POSTS {
            self.links.push(link);
        } else {
            return Err(TOO_LARGE.into());
        }
        Ok(())
    }

    fn bare_links(&mut self, text: &str) -> Result<(), String> {
        for link in text.split_whitespace().filter_map(Link::parse) {
            // A URL in prose isn't an author attribution for nearby markup.
            self.ambiguous = true;
            self.add(link)?;
        }
        Ok(())
    }

    fn identify(&mut self, handle: &str, name: String) {
        if let Some((known, _)) = &self.profile
            && !known.eq_ignore_ascii_case(handle)
        {
            self.ambiguous = true;
        }
        if self.profile.is_none() || (!name.is_empty() && !name.starts_with('@')) {
            self.profile = Some((handle.into(), name));
        }
    }

    fn anchor(&mut self, node: Node<'_>, href: &str, header: bool) -> Result<(), String> {
        if let Some(mut link) = Link::parse(href) {
            link.date = node.descendants_it().take(64).find_map(|n| {
                if n.node_name().as_deref() != Some("time") || skip(n) {
                    return None;
                }
                n.attr("datetime")?.parse().ok()
            });
            self.add(link)?;
        } else if header
            && let Some(path) = x_path(href).or_else(|| valid_path(href).then_some(href))
            && let Some(handle) = path.strip_prefix('/')
            && !handle.contains('/')
        {
            self.identify(handle, snippet(node, 128));
        }
        Ok(())
    }
}

struct Import {
    now: DateTime<Utc>,
    posts: Vec<Post>,
    row: Row,
}

impl Import {
    // Browser selections can lose the surrounding article. In that case
    // each new User-Name starts a fresh row. Never walk into nested quotes.
    fn read(
        &mut self,
        root: Node<'_>,
        depth: usize,
        article: bool,
        header: bool,
    ) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err(TOO_LARGE.into());
        }
        for node in root.children_it(false) {
            if node.is_text() {
                if header {
                    let text = node.text();
                    if let Some(handle) = text.trim().strip_prefix('@')
                        && (1..=15).contains(&handle.len())
                        && handle
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                    {
                        self.row.identify(handle, String::new());
                    }
                } else {
                    self.row.bare_links(&node.text())?;
                }
                continue;
            }
            if !node.is_element() || skip(node) {
                continue;
            }
            let tag = node.node_name();
            let key = node.attr("data-testid");
            match (tag.as_deref(), key.as_deref()) {
                (Some("article"), _) | (_, Some("tweet")) => {
                    if !article {
                        self.finish()?;
                        self.read(node, depth + 1, true, false)?;
                        self.finish()?;
                    }
                }
                (_, Some("User-Name")) => {
                    if !article {
                        self.finish()?;
                    }
                    self.read(node, depth + 1, article, true)?;
                }
                (_, Some("tweetText")) => {
                    if self.row.body.replace(snippet(node, 25_000)).is_some() {
                        self.row.ambiguous = true;
                    }
                }
                (Some("a"), _) => {
                    if let Some(href) = node.attr("href") {
                        let byline = header
                            || (article && self.row.links.is_empty() && self.row.body.is_none());
                        self.row.anchor(node, &href, byline)?;
                    }
                }
                _ => self.read(node, depth + 1, article, header)?,
            }
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<(), String> {
        let row = std::mem::take(&mut self.row);
        let unambiguous = row.links.len() == 1 && !row.ambiguous;
        for link in row.links {
            let known = link.handle != "i";
            let matches = unambiguous
                && row
                    .profile
                    .as_ref()
                    .is_none_or(|(profile, _)| profile.eq_ignore_ascii_case(&link.handle));
            let name = row
                .profile
                .as_ref()
                .map(|(_, name)| name.as_str())
                .filter(|name| matches && known && !name.is_empty() && !name.starts_with('@'))
                .unwrap_or(if known { &link.handle } else { "X post" });
            let permalink = link.url();
            let text = row
                .body
                .as_ref()
                .filter(|s| matches && !s.is_empty())
                .cloned()
                .unwrap_or_else(|| permalink.clone());
            let incoming = Post {
                id: link.id,
                links: crate::links::scan(&text),
                text,
                author: Author {
                    id: String::new(),
                    name: name.replace(['\n', '\t'], " "),
                    handle: if known { link.handle } else { String::new() },
                    avatar: None,
                    verified: false,
                },
                created_at: link.date.unwrap_or(self.now),
                replies: 0,
                reposts: 0,
                likes: 0,
                views: None,
                // A paste must never trigger image requests to a third party.
                photos: Vec::new(),
                photo_descriptions: Vec::new(),
                video: None,
                quote: None,
                link_card: None,
                truncated: false,
                reposted_by: None,
                reply_to: None,
            };
            // A selection can contain a bare link and the same post in full.
            // Keep the original position and never combine different authors.
            if let Some(old) = self.posts.iter_mut().find(|post| post.id == incoming.id) {
                if old
                    .author
                    .handle
                    .eq_ignore_ascii_case(&incoming.author.handle)
                    && old.text.eq_ignore_ascii_case(&permalink)
                    && incoming.text != permalink
                {
                    *old = incoming;
                }
            } else if self.posts.len() == MAX_POSTS {
                return Err(TOO_LARGE.into());
            } else {
                self.posts.push(incoming);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rich_selection_keeps_order_text_and_own_timestamp_only() {
        let html = r#"
        <article data-testid="tweet">
          <div data-testid="User-Name">
            <a href="https://x.com/ada"><span>Ada &amp; Co</span></a>
            <a href="/ada">@Ada</a>
            <a href="https://x.com/Ada/status/51?s=12&amp;t=tracking">
              <time datetime="2026-05-04T02:03:01+02:00">May 4</time>
            </a>
          </div>
          <div data-testid="tweetText"><span>Morning </span><img alt="🌊"><br>
            <a href="https://x.com/other/status/99">Read more</a><span hidden>secret</span><script>ignored()</script></div>
          <div role="link"><a href="https://x.com/quote/status/33">Quoted</a>
            <div data-testid="tweetText">A different post.</div></div>
          <article><a href="https://x.com/quote/status/35">Nested</a></article>
          <div data-testid="tweetPhoto"><img src="https://tracker.example/pixel"></div>
          <div data-testid="like">1.2K</div>
        </article>
        <article>
          <a href="https://x.com/Bob_1/status/21">View</a>
          <div data-testid="tweetText">Hello &lt;World&gt;!</div>
        </article>"#;
        let rows = posts(Some(html), Some("https://x.com/other/status/99")).unwrap();
        assert_eq!(rows.len(), 2);
        let p = &rows[0];
        assert_eq!(p.id, "51");
        assert_eq!(p.author.name, "Ada & Co");
        assert_eq!(p.author.handle, "Ada");
        assert_eq!(p.created_at.to_rfc3339(), "2026-05-04T00:03:01+00:00");
        assert_eq!(p.text, "Morning 🌊\nRead more");
        assert!(p.photos.is_empty() && p.author.avatar.is_none() && p.video.is_none());
        assert_eq!((p.likes, p.reposts, p.replies, p.views), (0, 0, 0, None));
        assert_eq!(rows[1].id, "21");
        assert_eq!(rows[1].author.handle, "Bob_1");
        assert_eq!(rows[1].text, "Hello <World>!");
    }

    #[test]
    fn fragments_and_conflicting_profiles_never_share_text() {
        let html = r#"
            <div data-testid="tweetText">Partial first row</div>
            <div data-testid="User-Name"><a href="https://x.com/Ann/status/10">1h</a></div>
            <div data-testid="tweetText">One</div>
            <div data-testid="User-Name">
                <a href="https://x.com/notBob">Someone else</a>
                <a href="https://x.com/Bob/status/11">2h</a>
            </div>
            <div data-testid="tweetText">Wrong author</div>
            <div data-testid="User-Name"><a href="https://x.com/Kim/status/12">3h</a></div>
            <div data-testid="tweetText">Three</div>"#;
        let rows = posts(Some(html), None).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].text, "One");
        assert_eq!(rows[1].text, "https://x.com/Bob/status/11");
        assert_eq!(rows[1].author.name, "Bob");
        assert_eq!(rows[2].text, "Three");
    }

    #[test]
    fn keeps_the_richer_duplicate_in_place_and_checks_unlinked_handles() {
        let html = r#"
            <p>https://x.com/mae/status/1</p>
            <article>https://x.com/i/status/2</article>
            <article>
                <a href="https://x.com/Mae">Mae Tan</a>
                <a href="https://x.com/Mae/status/1">1h</a>
                <div data-testid="tweetText">Full copy</div>
            </article>
            <article><div data-testid="User-Name">
                <span>@Else</span><a href="https://x.com/Poe/status/3">2h</a>
            </div><div data-testid="tweetText">Unrelated</div></article>"#;
        let rows = posts(Some(html), None).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].author.name, "Mae Tan");
        assert_eq!(rows[0].text, "Full copy");
        assert_eq!(rows[1].text, "https://x.com/i/status/2");
        assert_eq!(rows[2].text, "https://x.com/Poe/status/3");
    }

    #[test]
    fn bare_links_drop_tracking_deduplicate_and_do_not_invent_authors() {
        let start = Utc::now();
        let text = "https://x.com/Robin/status/32?t=abc&s=09\nhttps://x.com/Robin/status/32\nhttps://x.com/i/status/33#private";
        for result in [posts(None, Some(text)), posts(Some(text), None)] {
            let rows = result.unwrap();
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0].text, "https://x.com/Robin/status/32");
            assert_eq!(rows[0].author.handle, "Robin");
            assert_eq!(rows[1].text, "https://x.com/i/status/33");
            assert!(rows[1].author.id.is_empty() && rows[1].author.handle.is_empty());
            assert_eq!(rows[1].author.name, "X post");
            assert!((start..=Utc::now()).contains(&rows[0].created_at));
            assert_eq!(rows[0].created_at, rows[1].created_at);
        }
    }

    #[test]
    fn fails_closed_on_lookalikes_forged_routes_hidden_and_form_content() {
        for bad in [
            "https://x.com.example/ada/status/11",
            "https://x.com@elsewhere.example/ada/status/11",
            "https://user:pass@x.com/ada/status/11",
            "https://x.com:8080/ada/status/11",
            "http://x.com/ada/status/11",
            "https://x.com/ada/status/11/analytics",
            "https://x.com/ada/status/00",
            "https://x.com/ada/status/18446744073709551616",
            "https://x.com/ada/status/2a",
            "https://x.com/settings/status/55",
            "https://x.com/xy/../ada/status/11",
            "https://x.com/ada%2Fstatus%2F11",
            "https://x.com/not-a-handle/status/11",
            "/ada/status/11",
        ] {
            assert!(posts(None, Some(bad)).is_err(), "{bad}");
            let html = format!(
                r#"<base href="https://x.com/"><a href="{bad}">https://x.com/ada/status/11</a>"#
            );
            assert!(posts(Some(&html), None).is_err(), "{bad}");
        }
        let excluded = r#"
            <textarea>https://x.com/ada/status/11</textarea>
            <script> https://x.com/ada/status/12 </script>
            <form><a href="https://x.com/ada/status/13">Private</a></form>
            <div style="DISPLAY: none !important"><a href="https://x.com/ada/status/14">Hidden</a></div>
            <div aria-hidden="true">https://x.com/ada/status/15</div>"#;
        assert!(posts(Some(excluded), None).is_err());
        assert!(posts(None, None).is_err());
    }

    #[test]
    fn input_depth_body_and_item_count_are_bounded() {
        let url = "https://x.com/A/status/1";
        assert!(posts(Some(&" ".repeat(MAX_BYTES)), Some(url)).is_err());
        assert!(posts(Some(&"<div>".repeat(90)), Some(url)).is_err());
        let many = (1..=MAX_POSTS + 1)
            .map(|id| format!("https://x.com/A/status/{id}\n"))
            .collect::<String>();
        assert!(posts(None, Some(&many)).is_err());
        let html = format!(
            r#"<article><a href="{url}">Post</a><div data-testid="tweetText">&#x202e;&#x1;{}</div></article>"#,
            "🍃".repeat(28_000)
        );
        let rows = posts(Some(&html), None).unwrap();
        assert_eq!(rows[0].text, "🍃".repeat(25_000));
    }
}
