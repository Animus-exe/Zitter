//! Ephemeral website previews from the signed-in timeline. The rendered
//! site label is never used to expand a short URL or request a destination.
use crate::links::{Target, from_anchor};
use reqwest::Url;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkCard {
    pub title: String,
    /// The actual link host, including t.co for shortened destinations.
    pub domain: String,
    /// An unverified site label shown alongside a short link on X.
    pub displayed_domain: Option<String>,
    pub image: Option<String>,
    pub url: String,
}

/// Shared by the reader and the image loader. Check the original bytes
/// before URL parsing can erase a port, normalize a path or decode escapes.
/// Callers must disable redirects and never attach account credentials.
pub fn image_url(source: &str) -> Option<Url> {
    if source.len() > 2048 {
        return None;
    }
    let rest = source.strip_prefix("https://pbs.twimg.com/")?;
    let (dir, rest) = rest.split_once('/')?;
    if !matches!(dir, "card_img" | "card" | "semantic_core_img") {
        return None;
    }
    let format = |value: &str| matches!(value, "jpg" | "jpeg" | "png" | "webp");
    let path = if let Some((path, query)) = rest.split_once('?') {
        let (mut has_name, mut has_format) = (false, false);
        for pair in query.split('&') {
            match pair.split_once('=')? {
                ("format", f) if !has_format && format(f) => has_format = true,
                ("name", n) if !has_name && size(n) => has_name = true,
                _ => return None,
            }
        }
        path
    } else {
        rest
    };
    let stem = match path.rsplit_once('.') {
        Some((stem, extension)) if format(extension) => stem,
        Some(_) => return None,
        None => path,
    };
    if !stem.split('/').all(|part| {
        (1..=255).contains(&part.len())
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    }) {
        return None;
    }
    Url::parse(source).ok().filter(|url| url.as_str() == source)
}

fn size(value: &str) -> bool {
    let dimension = |s: &str| {
        (1..=4).contains(&s.len())
            && s.bytes().all(|b| b.is_ascii_digit())
            && s.parse::<u16>().is_ok_and(|n| (1..=4096).contains(&n))
    };
    matches!(value, "small" | "medium" | "large" | "thumb" | "orig")
        || value
            .split_once('x')
            .is_some_and(|(w, h)| dimension(w) && dimension(h))
}

pub(crate) fn parse(raw: &Value) -> Option<LinkCard> {
    let href = raw.get("url")?.as_str()?;
    if href.len() > 2048 || !href.starts_with("https://") {
        return None;
    }
    let target = Url::parse(href).ok()?;
    let host = target.domain()?;
    if !raw.get("domain")?.as_str()?.eq_ignore_ascii_case(host)
        || target.fragment().is_some_and(|s| s.contains(['=', '&']))
        || target.query_pairs().any(|(key, _)| {
            let key = key.to_ascii_lowercase();
            matches!(
                key.as_str(),
                "key" | "api_key" | "api-key" | "apikey" | "sig" | "code"
            ) || [
                "token",
                "password",
                "secret",
                "signature",
                "session",
                "auth",
                "credential",
            ]
            .iter()
            .any(|suffix| key.ends_with(suffix))
        })
    {
        return None;
    }
    // Apply the post link policy to the exact anchor, never a URL inferred
    // from the headline, nearby post text or a title attribute.
    let short = host == "t.co";
    let Target::Web(url) = from_anchor(if short { href } else { host }, href)? else {
        return None;
    };
    let mut displayed_domain = None;
    if let Some(value) = raw.get("displayed_domain").filter(|v| !v.is_null()) {
        let label = value.as_str()?;
        if label.len() > 253
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
        {
            return None;
        }
        let label = label.to_ascii_lowercase();
        if short && label != host {
            from_anchor(&label, href)?;
            displayed_domain = Some(label);
        } else if label.strip_prefix("www.").unwrap_or(&label)
            != host.strip_prefix("www.").unwrap_or(host)
        {
            return None;
        }
    }
    let title = raw.get("title")?.as_str()?;
    if title.len() > 1024
        || title.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
    {
        return None;
    }
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty()
        || title.chars().count() > 256
        || title.contains("://")
        || title.eq_ignore_ascii_case(host)
        || displayed_domain
            .as_ref()
            .is_some_and(|label| title.eq_ignore_ascii_case(label))
    {
        return None;
    }
    let image = raw
        .get("image")
        .and_then(Value::as_str)
        .and_then(image_url)
        .map(String::from);
    Some(LinkCard {
        title,
        domain: host.to_owned(),
        displayed_domain,
        image,
        url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn short_link_does_not_inherit_the_publisher_as_its_target() {
        let card = parse(&json!({"title":"A   new 👩‍💻 article","domain":"t.co",
            "displayed_domain":"Example.org","url":"https://t.co/abc123",
            "image":"https://example.org/tracker.png"}))
        .unwrap();
        assert_eq!(card.title, "A new 👩‍💻 article");
        assert_eq!(card.domain, "t.co");
        assert_eq!(card.url, "https://t.co/abc123");
        assert_eq!(card.displayed_domain.as_deref(), Some("example.org"));
        assert!(card.image.is_none());
    }

    #[test]
    fn direct_links_require_matching_domains_and_a_separate_headline() {
        let mut raw = json!({"domain":"www.example.org","url":"https://www.example.org/story",
            "title":"From the newsroom","displayed_domain":"example.org",
            "image":"https://pbs.twimg.com/card/abc.jpg"});
        let card = parse(&raw).unwrap();
        assert_eq!(card.domain, "www.example.org");
        assert_eq!(card.displayed_domain, None);
        assert!(card.image.is_some());
        for field in [
            "",
            "  ",
            "\u{202e}hidden",
            "https://example.org",
            &"x".repeat(257),
        ] {
            raw["title"] = json!(field);
            assert!(parse(&raw).is_none());
        }
        raw["title"] = json!("Story");
        raw["displayed_domain"] = json!("other.org");
        assert!(parse(&raw).is_none());
    }

    #[test]
    fn invalid_anchors_are_never_filled_in_from_a_label() {
        for (domain, url) in [
            ("t.co", "https://t.co/abc?key=value"),
            ("t.co", "https://t.co/abc/extra"),
            ("example.org", "https://t.co/abc"),
            ("example.org", "https://name@example.org"),
            ("example.org", "https://example.org/story?access_%74oken=1"),
            ("example.org", "https://example.org/story#auth=1"),
            ("example.org", "http://example.org"),
            ("example.org", "https://example.org/../story"),
            ("x.com", "https://x.com/author/status/123"),
            ("service.local", "https://service.local/"),
        ] {
            assert!(
                parse(&json!({"domain":domain,"url":url,"title":"News"})).is_none(),
                "{url}"
            );
        }
    }

    #[test]
    fn only_bounded_cdn_card_artwork_and_sizes() {
        for valid in [
            "https://pbs.twimg.com/card_img/1234567890/Abc-d_ef?format=jpg&name=small",
            "https://pbs.twimg.com/semantic_core_img/1234567890/a-B_.png",
            "https://pbs.twimg.com/card/abc?name=800x418&format=webp",
        ] {
            assert_eq!(image_url(valid).unwrap().as_str(), valid);
        }
        for bad in [
            "http://pbs.twimg.com/card/a",
            "https://pbs.twimg.com:443/card/a",
            "https://user@pbs.twimg.com/card/a",
            "https://pbs.twimg.com.example.org/card/a",
            "https://pbs.twimg.com/media/a",
            "https://pbs.twimg.com/card/../card/a",
            "https://pbs.twimg.com/card/%2e%2e/a",
            "https://pbs.twimg.com/card//a",
            "https://pbs.twimg.com/card/a\\b",
            "https://pbs.twimg.com/card/a#fragment",
            "https://pbs.twimg.com/card/a?format=jpg&token=1",
            "https://pbs.twimg.com/card/a?name=small&name=large",
            "https://pbs.twimg.com/card/a?name=9999x1",
            "https://pbs.twimg.com/card/a?name=%73mall",
            "https://pbs.twimg.com/card/a.svg",
            "https://pbs.twimg.com/card/a.gif",
            &format!("https://pbs.twimg.com/card/{}", "a".repeat(2049)),
        ] {
            assert!(image_url(bad).is_none(), "{bad}");
        }
    }
}
