//! Public readers have no write credentials. Account actions always end in the user's browser.
use crate::{provider, rss, x_api::*};
use reqwest::Url;
#[derive(Clone)]
pub enum Reader {
    Public,
    Keyed(provider::Session),
}
pub fn handles(input: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = vec![];
    for raw in input
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
    {
        let h = raw.strip_prefix('@').unwrap_or(raw);
        if !(1..=15).contains(&h.len())
            || !h.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
        {
            return Err("Enter X handles separated by commas or spaces.".into());
        }
        if !out.iter().any(|v| v.eq_ignore_ascii_case(h)) {
            out.push(h.to_owned());
        }
    }
    if out.is_empty() || out.len() > 8 {
        return Err("Choose between one and eight accounts.".into());
    }
    Ok(out)
}
pub fn public_profile(handle: &str) -> Author {
    Author {
        id: "reader".into(),
        name: format!("@{handle}"),
        handle: handle.to_owned(),
        avatar: None,
        verified: false,
    }
}
pub fn id_from_link(input: &str) -> Option<String> {
    let url = Url::parse(input.trim()).ok()?;
    if !matches!(url.scheme(), "https" | "http")
        || !matches!(
            url.host_str()?,
            "x.com"
                | "www.x.com"
                | "twitter.com"
                | "mobile.twitter.com"
                | "www.twitter.com"
                | "fxtwitter.com"
        )
    {
        return None;
    }
    let mut parts = url.path_segments()?;
    parts.find(|s| *s == "status")?;
    let id = parts.next()?;
    ((2..=20).contains(&id.len()) && id.bytes().all(|n| n.is_ascii_digit())).then(|| id.to_string())
}
pub fn real(post: &Post) -> bool {
    !post.id.is_empty() && post.id.bytes().all(|b| b.is_ascii_digit())
}
pub fn compose_url(text: &str, reply: Option<&str>) -> String {
    let mut url = Url::parse("https://x.com/intent/tweet").unwrap();
    url.query_pairs_mut().append_pair("text", text.trim());
    if let Some(id) = reply {
        url.query_pairs_mut().append_pair("in_reply_to", id);
    }
    url.into()
}

impl Reader {
    pub async fn page(
        &self,
        src: Source,
        following: &[String],
        cursor: Option<&str>,
    ) -> Result<(Page, Vec<String>), String> {
        let first = following
            .first()
            .ok_or("Choose accounts under Live feeds.")?;
        match self {
            Reader::Keyed(client) => Ok((
                client.timeline(first, cursor, src, following).await?,
                vec![],
            )),
            Reader::Public => {
                let accounts = if src == Source::Profile {
                    &following[..1]
                } else {
                    following
                };
                let (mut posts, failed) = rss::load(accounts).await?;
                if src == Source::Mentions {
                    let query = format!("@{first}").to_ascii_lowercase();
                    posts.retain(|p| {
                        p.text
                            .to_ascii_lowercase()
                            .split(|c: char| !c.is_ascii_alphanumeric() && c != '@' && c != '_')
                            .any(|s| s == query)
                    });
                }
                Ok((Page { posts, next: None }, failed))
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_handles_and_post_links() {
        assert_eq!(
            handles("@Alpha, alpha Beta_3").unwrap(),
            ["Alpha", "Beta_3"]
        );
        assert!(handles("from:me OR @all").is_err());
        assert_eq!(
            id_from_link("https://x.com/jack/status/20?s=12").as_deref(),
            Some("20")
        );
        assert!(id_from_link("https://x.com.foo.example/user/status/20").is_none());
        assert!(id_from_link("https://twitter.com/jack/status/12a").is_none());
    }
    #[test]
    fn compose_encodes_text_as_one_parameter() {
        let url = Url::parse(&compose_url("A & B #2\n?in_reply_to=4", Some("20"))).unwrap();
        let params: Vec<_> = url.query_pairs().collect();
        assert_eq!(params.len(), 2);
        assert_eq!(params[0].1, "A & B #2\n?in_reply_to=4");
        assert_eq!(params[1].1, "20");
    }
}
