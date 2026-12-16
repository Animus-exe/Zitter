//! Native links in post text. No URLs are requested, resolved or expanded.
//! External links are for inspection and copying only.
use crate::account;
use reqwest::Url;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    /// Half-open UTF-8 byte range in the original post.
    pub range: Range<usize>,
    pub target: Target,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Profile(String),
    Post(String),
    List(String),
    Search(String),
    /// A public-looking HTTPS URL. No DNS or safety checks are implied.
    Web(String),
}

const MAX_LINKS: usize = 64;
const MAX_URL: usize = 2048;

fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' |
        '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

// Keep common decomposed accents and vowel signs with the preceding letter.
// A combining mark alone cannot start a hashtag.
fn mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{591}'..='\u{5bd}' | '\u{64b}'..='\u{65f}' |
        '\u{900}'..='\u{903}' | '\u{93a}'..='\u{94f}' | '\u{981}'..='\u{983}' |
        '\u{9bc}'..='\u{9cd}' | '\u{bbe}'..='\u{bcd}' | '\u{e31}' | '\u{e34}'..='\u{e3a}' |
        '\u{e47}'..='\u{e4e}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' |
        '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || mark(c)
}

fn profile(name: &str) -> bool {
    name.len() <= 15
        && !name.contains('/')
        && !name.eq_ignore_ascii_case("home")
        && account::valid_path(&format!("/{name}"))
}

fn symbol(s: &str) -> Option<Target> {
    let body = s.get(1..)?;
    if body.is_empty() || body.len() > 560 {
        return None;
    }
    match s.as_bytes()[0] {
        b'@' if profile(body) => Some(Target::Profile(body.into())),
        b'#' if !body.starts_with(mark)
            && body.chars().take(141).count() <= 140
            && body.chars().all(word)
            && body.chars().any(|c| c.is_alphabetic() && !mark(c)) =>
        {
            Some(Target::Search(s.into()))
        }
        b'$' => {
            let letters = |s: &str, max| {
                (1..=max).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphabetic())
            };
            let ok = match body.split_once(['.', '_']) {
                Some((ticker, class)) => letters(ticker, 6) && letters(class, 2),
                None => letters(body, 6),
            };
            ok.then(|| Target::Search(s.into()))
        }
        _ => None,
    }
}

fn x_host(host: &str) -> bool {
    matches!(
        host,
        "x.com" | "www.x.com" | "twitter.com" | "www.twitter.com" | "mobile.twitter.com"
    )
}

// Validate the raw authority before URL parsing can normalize userinfo,
// an explicit port, numeric hosts, escaped domains or suspicious Unicode.
fn public_host(host: &str) -> bool {
    let Some((_, suffix)) = host.rsplit_once('.') else {
        return false;
    };
    host.len() <= 253
        && suffix.len() >= 2
        && suffix.bytes().all(|b| b.is_ascii_alphabetic())
        && !matches!(
            suffix,
            "localhost"
                | "local"
                | "internal"
                | "lan"
                | "home"
                | "localdomain"
                | "onion"
                | "arpa"
                | "invalid"
                | "test"
                | "example"
        )
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && !label.starts_with("xn--")
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && (x_host(host)
            || host == "t.co"
            || !host
                .split('.')
                .zip(host.split('.').skip(1))
                .any(|labels| matches!(labels, ("twitter" | "x", "com") | ("t", "co"))))
}

fn https(s: &str) -> Option<&str> {
    s.get(..8)?
        .eq_ignore_ascii_case("https://")
        .then(|| &s[8..])
}

fn valid_text(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_URL
        && !s.chars().any(|c| {
            c.is_whitespace() || hidden(c) || matches!(c, '\\' | '<' | '>' | '"' | '\u{60}')
        })
}

fn address(raw: &str) -> Option<Url> {
    if !valid_text(raw) {
        return None;
    }
    let rest = https(raw)?;
    let authority = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    if !public_host(&authority) {
        return None;
    }
    let path = rest[authority.len()..].split(['?', '#']).next()?;
    // Reject dot segments instead of silently opening a different path.
    if path.split('/').any(|part| {
        matches!(
            part.to_ascii_lowercase().replace("%2e", ".").as_str(),
            "." | ".."
        )
    }) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.domain()? == authority && url.as_str().len() <= MAX_URL).then_some(url)
}

fn destination(url: &Url) -> Option<Target> {
    let host = url.domain()?;
    if host == "t.co" {
        let token = url.path().strip_prefix('/')?;
        if !(1..=64).contains(&token.len())
            || !token.bytes().all(|b| b.is_ascii_alphanumeric())
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return None;
        }
    }
    if !x_host(host) {
        return Some(Target::Web(url.as_str().into()));
    }
    let path = url.path().strip_suffix('/').unwrap_or(url.path());
    if let Some(id) = path.strip_prefix("/i/lists/") {
        return ((1..=20).contains(&id.len())
            && !id.starts_with('0')
            && id.bytes().all(|v| v.is_ascii_digit()))
        .then(|| Target::List(id.to_owned()));
    }
    if path == "/search" {
        let mut queries = url.query_pairs().filter(|(k, _)| k == "q");
        let (_, term) = queries.next()?;
        if !term.starts_with(['#', '$']) || queries.next().is_some() {
            return None;
        }
        return symbol(&term);
    }
    if let Some(tag) = path.strip_prefix("/hashtag/") {
        if tag.contains(['/', '&', '+']) {
            return None;
        }
        let mut decoded = url.clone();
        decoded.set_query(Some(&format!("q={tag}")));
        let (_, term) = decoded.query_pairs().next()?;
        return symbol(&format!("#{term}"));
    }
    if path
        .split_once("/status/")
        .is_some_and(|(_, id)| id.len() >= 2)
        && account::valid_path(path)
    {
        return Some(Target::Post(path.into()));
    }
    let name = path.strip_prefix('/')?;
    profile(name).then(|| Target::Profile(name.into()))
}

// A URL can be displayed by X without its scheme or with an abbreviated
// path. Never use a visible prefix to guess a destination.
fn displayed(label: &str, url: &Url) -> bool {
    let prefix = label
        .strip_suffix('…')
        .or_else(|| label.strip_suffix("..."));
    let shown = prefix.unwrap_or(label);
    let shown = https(shown).unwrap_or(shown);
    let host = shown
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !public_host(&host) || shown.len() == host.len() && prefix.is_some() {
        return false;
    }
    let matches_host = Some(host.as_str()) == url.domain();
    // The short URL itself is the only available target. Do not attempt to
    // expand it, or treat a shortened X-like label as a verified X route.
    if url.domain() == Some("t.co") && !matches_host {
        return !shown.contains('@') && !shown.contains('…');
    }
    if !matches_host {
        return false;
    }
    let suffix = &shown[host.len()..];
    let actual = &url.as_str()[8 + host.len()..];
    if suffix.is_empty() {
        return !x_host(&host) && host != "t.co";
    }
    if prefix.is_some() {
        // Truncating the author's handle would make a different account
        // with the same prefix look like the destination.
        return (!x_host(&host) || suffix.contains("/status/")) && actual.starts_with(suffix);
    }
    suffix == actual
        || suffix.starts_with(['?', '#']) && actual.strip_prefix('/') == Some(suffix)
        || x_host(&host) && suffix == url.path()
}

/// Validate one displayed anchor from the same post. An unconfirmed
/// anchor must be left as text, not rescanned to guess its destination.
pub fn from_anchor(label: &str, href: &str) -> Option<Target> {
    if !valid_text(label) || !valid_text(href) {
        return None;
    }
    let url = if href.starts_with('/') && !href.starts_with("//") {
        address(&format!("https://x.com{href}"))?
    } else {
        address(href)?
    };
    let target = destination(&url)?;
    if label.starts_with(['@', '#', '$']) {
        let literal = symbol(label)?;
        return match (&literal, &target) {
            (Target::Profile(a), Target::Profile(b)) | (Target::Search(a), Target::Search(b))
                if a.eq_ignore_ascii_case(b) =>
            {
                Some(literal)
            }
            _ => None,
        };
    }
    displayed(label, &url).then_some(target)
}

// Recognize unsupported schemes and bare domains too, so a failed URL
// can never turn a fragment, path or userinfo into a separate action.
fn looks_like_url(s: &str) -> bool {
    if s.starts_with("//") {
        return true;
    }
    if !s.as_bytes()[0].is_ascii_alphanumeric() {
        return false;
    }
    let n = s
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || b".-+".contains(b))
        .count();
    let (head, tail) = s.split_at(n);
    tail.starts_with("://")
        || tail.starts_with(':')
            && matches!(
                head.to_ascii_lowercase().as_str(),
                "http" | "https" | "mailto" | "javascript" | "data" | "blob" | "file" | "ftp"
            )
        || head.contains('.') && tail.starts_with(['/', '?', '#', ':'])
}

fn starts_token(prefix: &str) -> bool {
    let mut chars = prefix.chars().rev();
    let Some(c) = chars.next() else { return true };
    if c.is_whitespace() {
        return true;
    }
    if matches!(c, '.' | '-') {
        return chars
            .next()
            .is_none_or(|b| b.is_whitespace() || matches!(b, '(' | '[' | '{'));
    }
    !word(c) && !hidden(c) && !"@#$/\\&=%+?".contains(c)
}

/// A rendered anchor must be a separate token, even if its own label and
/// destination agree. Reject partial UTF-8 spans and surrounding lookalikes.
pub(crate) fn boundary(text: &str, range: &Range<usize>) -> bool {
    if range.is_empty() || text.get(range.clone()).is_none() || !starts_token(&text[..range.start])
    {
        return false;
    }
    let mut suffix = text[range.end..].chars();
    let Some(c) = suffix.next() else { return true };
    if c.is_whitespace() {
        return true;
    }
    !(word(c)
        || hidden(c)
        || "@#$/\\&=%+".contains(c)
        || matches!(c, '.' | '-' | ':' | '?') && suffix.next().is_some_and(word))
}

fn url_token(raw: &str) -> &str {
    let mut balance = [0i32; 3];
    for (i, c) in raw.char_indices() {
        if c.is_whitespace() || "<>\"”“‘’«»。、，！？」』）\u{60}".contains(c) {
            return &raw[..i];
        }
        let index = match c {
            '(' | ')' => 0,
            '[' | ']' => 1,
            '{' | '}' => 2,
            _ => continue,
        };
        balance[index] += if matches!(c, '(' | '[' | '{') { 1 } else { -1 };
        if balance[index] < 0 {
            return &raw[..i];
        }
    }
    raw
}

/// Recognize one complete list link in a search field. Use only the ID,
/// discarding any share parameters before routing inside Zitter.
pub fn list_id(input: &str) -> Option<String> {
    let raw = input.trim();
    let url = if https(raw).is_some() {
        address(raw)?
    } else {
        let (host, _) = raw.split_once('/')?;
        if !x_host(&host.to_ascii_lowercase()) {
            return None;
        }
        address(&format!("https://{raw}"))?
    };
    match destination(&url)? {
        Target::List(id) => Some(id),
        _ => None,
    }
}

/// Return disjoint, ordered UTF-8 byte spans. Text scans are intentionally
/// bounded. An oversized post cannot cause an unbounded number of buttons.
pub fn scan(text: &str) -> Vec<Link> {
    if text.len() > 100_000 {
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut pos = 0;
    while pos < text.len() && result.len() < MAX_LINKS {
        let start = pos;
        let s = &text[start..];
        let c = s.chars().next().unwrap();
        pos += c.len_utf8();
        if !starts_token(&text[..start]) {
            continue;
        }
        if looks_like_url(s) {
            let token = url_token(s);
            pos = start + token.len();
            let raw = token.trim_end_matches([',', ';', ':', '?', '!', '\'']);
            if raw.len() > MAX_URL || raw.ends_with('…') || raw.ends_with("...") {
                continue;
            }
            let raw = raw.trim_end_matches('.');
            let url = if https(raw).is_some() {
                address(raw)
            } else if raw
                .split_once('/')
                .is_some_and(|(host, _)| x_host(&host.to_ascii_lowercase()))
            {
                address(&format!("https://{raw}"))
            } else {
                None
            };
            if let Some(target) = url.as_ref().and_then(destination) {
                result.push(Link {
                    range: start..start + raw.len(),
                    target,
                });
            }
        } else if matches!(c, '@' | '#' | '$') {
            let body = &s[1..];
            let mut len = body.find(|c| !word(c)).unwrap_or(body.len());
            if c == '$' && body[len..].starts_with('.') && body[len + 1..].starts_with(word) {
                let next = &body[len + 1..];
                len += 1 + next.find(|c| !word(c)).unwrap_or(next.len());
            }
            pos += len;
            if !boundary(text, &(start..pos)) {
                continue;
            }
            if let Some(target) = symbol(&text[start..pos]) {
                result.push(Link {
                    range: start..pos,
                    target,
                });
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_links_require_one_complete_trusted_destination() {
        for link in [
            "https://x.com/i/lists/789?t=share",
            "twitter.com/i/lists/789/",
            "x.com/i/lists/789",
        ] {
            assert_eq!(list_id(link).as_deref(), Some("789"));
            assert_eq!(scan(link)[0].target, Target::List("789".into()));
        }
        assert_eq!(
            from_anchor("x.com/i/lists/789", "/i/lists/789?share=true"),
            Some(Target::List("789".into()))
        );
        assert!(from_anchor("x.com/i/lists/789", "/i/lists/123").is_none());
        for invalid in [
            "https://x.com/i/lists/0001",
            "https://x.com/i/lists/123/members",
            "x.com/i/lists/123456789012345678901",
            "https://x.com@other.org/i/lists/7",
            "https://x.com/other/../i/lists/7",
            "x.com/i/lists/%37",
            "x.com/i/lists/",
            "https://x.com/i/lists/99 and more",
            "example.org/i/lists/123",
        ] {
            assert!(list_id(invalid).is_none());
        }
    }
    use Target::*;

    #[test]
    fn byte_ranges_cover_only_the_rendered_token() {
        let text = "🦀 (Hi @ada_L!), #東京。#cafe\u{301}\n#हिन्दी 🌿 $BRK.B, $TSLA. #Rust_2026";
        let links = scan(text);
        assert_eq!(links[0].range.start, text.find('@').unwrap());
        assert_eq!(links[0].target, Profile("ada_L".into()));
        let slices: Vec<_> = links.iter().map(|link| &text[link.range.clone()]).collect();
        assert_eq!(
            slices,
            [
                "@ada_L",
                "#東京",
                "#cafe\u{301}",
                "#हिन्दी",
                "$BRK.B",
                "$TSLA",
                "#Rust_2026"
            ]
        );
        for link in &links[1..] {
            assert_eq!(link.target, Search(text[link.range.clone()].into()));
        }
        assert!(links.windows(2).all(|p| p[0].range.end <= p[1].range.start));
    }

    #[test]
    fn never_scans_email_or_url_interiors() {
        for s in [
            "hey@example.com not+public@alice @sam@domain.com @sam.example",
            "@1234567890123456 @badé @bad-name @bad\u{200b}name @login @home @i @settings",
            "a#tag ##tag #123 #__ 100$BTC $99.9 $abc123 $TOOLONG $TOO.LONG",
            "http://example.org/@me?q=#tag example.org/#topic //x.com/rae/status/12",
            "https://x.com/@me#bad ftp://x.com/#tag javascript://x.com/@me",
            "x.com/writer/status/123… x.com/author… https://example.com/a…",
        ] {
            assert_eq!(scan(s), [], "{s}");
        }
    }

    #[test]
    fn x_destinations_and_balanced_url_punctuation() {
        let text = "(x.com/Ada/status/123?s=20). Twitter.com/Lei, https://x.com/i/status/999! (https://example.org/a_(b)?v=1#hey).";
        let links: Vec<_> = scan(text)
            .into_iter()
            .map(|s| (&text[s.range], s.target))
            .collect();
        assert_eq!(
            links,
            [
                ("x.com/Ada/status/123?s=20", Post("/Ada/status/123".into())),
                ("Twitter.com/Lei", Profile("Lei".into())),
                ("https://x.com/i/status/999", Post("/i/status/999".into())),
                (
                    "https://example.org/a_(b)?v=1#hey",
                    Web("https://example.org/a_(b)?v=1#hey".into())
                ),
            ]
        );
    }

    #[test]
    fn invalid_hosts_schemes_and_misleading_routes_are_inert() {
        for url in [
            "http://x.com/Ada",
            "https://x.com.evil.org/Ada/status/12",
            "https://www.x.com.evil.org/Ada/status/12",
            "https://x.com@evil.org/Ada",
            "https://x.com:443/Ada",
            "https://x.com:123/Ada",
            "https://@x.com/Ada",
            "https://x.com/%2e%2E/Ada",
            "https://x.com/Ada/../Bob",
            "https://x.com/notifications/mentions",
            "https://x.com/i/bookmarks",
            "https://x.com/i/chat/12",
            "https://x.com/home",
            "https://x.com/Ada/status/0",
            "https://x.com/Ada/status/0001",
            "https://x.com/Ada/status/99/fake",
            "https://x.com\\evil.org/Ada",
            "https://x.com/%2fAda",
            "https://t.co/abc/def",
            "https://127.0.0.1/secret",
            "https://[::1]/secret",
            "https://0x7f000001/path",
            "https://intranet.local",
            "https://localhost",
            "https://server.internal",
            "https://192.168.1.1/",
            "https://host.invalid/test",
            "https://intranet/secret",
            "https://example.org/\u{202e}txt",
            "https://ехаmple.org/path",
            "https://xn--80ak6aa92e.com/",
            "https://%78.com/status/99",
            "https://example.org@attacker.com/#tag",
        ] {
            assert!(scan(url).is_empty(), "{url}");
            assert!(from_anchor(url, url).is_none(), "{url}");
        }
    }

    #[test]
    fn native_anchors_require_identity_and_literal_search_terms() {
        assert_eq!(from_anchor("@Ruby", "/ruby"), Some(Profile("Ruby".into())));
        assert_eq!(
            from_anchor("#東京", "/hashtag/%E6%9D%B1%E4%BA%AC?src=hashtag_click"),
            Some(Search("#東京".into()))
        );
        assert_eq!(
            from_anchor("$TSLA", "/search?q=%24TSLA&src=cashtag_click"),
            Some(Search("$TSLA".into()))
        );
        assert_eq!(
            from_anchor("#rust", "https://x.com/search?q=%23rust"),
            Some(Search("#rust".into()))
        );
        assert_eq!(
            from_anchor(
                "x.com/ada/status/123…",
                "https://x.com/ada/status/12345?t=abc"
            ),
            Some(Post("/ada/status/12345".into()))
        );
        for (label, href) in [
            ("@alice", "/bob"),
            ("@alice", "//x.com/alice"),
            ("@alice", "/alice/status/123"),
            ("#abc", "/hashtag/def"),
            ("$XYZ", "/search?q=%24XYZ&q=bad"),
            ("#tag", "/search?q=%23tag+other"),
            ("@alice", "https://t.co/123"),
            ("#tag", "https://t.co/123"),
            ("$XYZ", "https://t.co/123"),
            ("x.com/ada/status/123…", "https://x.com/ada/status/345"),
            ("x.com/ada/status/123", "https://x.com/ada/status/12345"),
            ("x.com/ada…", "https://x.com/adam/status/123"),
            ("x.com", "https://x.com/ada"),
        ] {
            assert_eq!(from_anchor(label, href), None);
        }
    }

    #[test]
    fn external_anchors_are_copy_only_and_never_expand_short_links() {
        let short = "https://t.co/oAbC42";
        assert_eq!(
            from_anchor("docs.example.org", "https://docs.example.org/guide"),
            Some(Web("https://docs.example.org/guide".into()))
        );
        assert_eq!(
            from_anchor("docs.example.org/guide…", short),
            Some(Web(short.into()))
        );
        assert_eq!(
            from_anchor("x.com/ada/status/123…", short),
            Some(Web(short.into()))
        );
        assert_eq!(
            from_anchor(
                "docs.example.org/guide…",
                "https://docs.example.org/guide/article"
            ),
            Some(Web("https://docs.example.org/guide/article".into()))
        );
        assert_eq!(
            from_anchor(
                "docs.example.org/guides…",
                "https://docs.example.org/guide/article"
            ),
            None
        );
        assert_eq!(
            from_anchor("example.org/guide", "https://example.org.evil.com/guide"),
            None
        );
        assert_eq!(from_anchor("click here", short), None);
        assert_eq!(from_anchor("t.co/Q", short), None);
    }

    #[test]
    fn malformed_or_embedded_anchor_ranges_are_inert() {
        assert!(boundary("(@ada)", &(1..5)));
        assert!(!boundary("🦀", &(1..2)));
        assert!(!boundary("prefix@ada", &(6..10)));
        assert!(!boundary("...://@ada", &(6..10)));
        assert!(!boundary("x.com/ada.other", &(0..9)));
        assert!(!boundary("evil.x.com/ada", &(5..14)));
        assert!(!boundary("@ada", &(0..usize::MAX)));
    }

    #[test]
    fn work_and_output_are_bounded() {
        assert_eq!(scan(&"@ada ".repeat(4096)).len(), MAX_LINKS);
        assert!(scan(&"a-".repeat(50_000)).is_empty());
        assert!(scan(&format!("https://example.org/{}#tag", "a".repeat(4096))).is_empty());
        assert!(scan(&format!("#{}", "東京".repeat(800))).is_empty());
    }
}
