//! Shared post model and a read-only public thread reader.
//! FxTwitter receives a numeric post ID. No account credentials or cookies are used.
use chrono::{DateTime, Utc};
use reqwest::{Client, Url, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashSet, time::Duration};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Author {
    pub id: String,
    pub name: String,
    #[serde(alias = "username")]
    pub handle: String,
    #[serde(alias = "profile_image_url")]
    pub avatar: Option<String>,
    #[serde(default)]
    pub verified: bool,
}

/// Timeline storage contains preview metadata only. A player resolves
/// the selected video on demand, without saving the media URL here.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Video {
    pub poster: Option<String>,
    #[serde(default)]
    pub gif: bool,
}

impl Video {
    pub(crate) fn from_preview(raw: &Value, gif: bool) -> Self {
        let poster = [
            "/ext_tw_video_thumb/",
            "/amplify_video_thumb/",
            "/tweet_video_thumb/",
            "/media/",
        ]
        .iter()
        .find_map(|prefix| image_url(raw, prefix))
        .filter(|uri| {
            Url::parse(uri).is_ok_and(|url| {
                url.fragment().is_none()
                    && url
                        .query_pairs()
                        .all(|(k, _)| matches!(k.as_ref(), "format" | "name"))
            })
        });
        Self { poster, gif }
    }
}

/// One level of visible context. The quoted post has no controls in the
/// parent row. Opening it resolves its own conversation and counters.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct QuotedPost {
    pub id: String,
    pub author: Author,
    pub text: String,
    pub photo: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Post {
    pub id: String,
    pub author: Author,
    pub text: String,
    /// Validated spans over this exact UTF-8 text. An expanded anchor
    /// destination must not leak into the on-disk library or exports.
    #[serde(skip)]
    pub links: Vec<crate::links::Link>,
    /// Only the live session can attest to the preview and its destination.
    #[serde(skip)]
    pub link_card: Option<Box<crate::link_card::LinkCard>>,
    /// X displayed a disclosure control for this body.
    #[serde(skip)]
    pub truncated: bool,
    pub created_at: DateTime<Utc>,
    pub replies: u64,
    pub reposts: u64,
    pub likes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub views: Option<u64>,
    pub photos: Vec<String>,
    /// In-memory descriptions of the signed-in post's photos, in their
    /// display order. Other readers and stored posts can omit them.
    #[serde(skip)]
    pub photo_descriptions: Vec<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<Video>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<Box<QuotedPost>>,
    pub reposted_by: Option<String>,
    pub reply_to: Option<String>,
}

impl Post {
    pub fn photo_description(&self, index: usize) -> Option<&str> {
        self.photos.get(index)?;
        self.photo_descriptions.get(index)?.as_deref()
    }

    /// A headline can identify a card-only post in compact native rows
    /// without being mistaken for the author's text in a draft or export.
    pub fn preview_text(&self) -> &str {
        if !self.text.is_empty() {
            &self.text
        } else if let Some(card) = &self.link_card {
            &card.title
        } else if !self.photos.is_empty() || self.video.is_some() {
            "Media post"
        } else if self.quote.is_some() {
            "Quoted post"
        } else {
            "Post attachment"
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Page {
    pub posts: Vec<Post>,
    pub next: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Home,
    Mentions,
    Profile,
}

#[derive(Clone)]
pub struct FxTwitter {
    client: Client,
}

impl FxTwitter {
    pub fn new() -> Result<Self, String> {
        let client = Client::builder()
            .user_agent(concat!(
                "Zitter/",
                env!("CARGO_PKG_VERSION"),
                " (desktop thread reader)"
            ))
            .https_only(true)
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|_| "Could not start the public thread reader.")?;
        Ok(Self { client })
    }

    /// Prefer thread context, but keep individual posts readable when the
    /// conversation service is unavailable. Never retry a rate limit or denial.
    pub async fn conversation_page(&self, id: &str, cursor: Option<&str>) -> Result<Page, String> {
        if id.len() < 2 || !valid_id(id) {
            return Err("Enter a valid numeric X post ID.".into());
        }
        for endpoint in ["conversation", "status"] {
            if endpoint == "status" && cursor.is_some() {
                break;
            }
            let url = format!("https://api.fxtwitter.com/2/{endpoint}/{id}");
            let mut request = self
                .client
                .get(url)
                .header(reqwest::header::ACCEPT, "application/json");
            if let Some(token) = cursor {
                request = request.query(&[("cursor", token)]);
            }
            let response = match request.send().await {
                Ok(response) => response,
                Err(_) if endpoint == "conversation" && cursor.is_none() => continue,
                Err(_) => {
                    return Err("Could not connect to FxTwitter. Check your connection.".into());
                }
            };
            let http_status = u64::from(response.status().as_u16());
            let data = if http_status == 200 {
                read_payload(response).await
            } else {
                None
            };
            let code = data
                .as_ref()
                .and_then(|v| v["code"].as_u64())
                .unwrap_or(http_status);
            match code {
                401 | 403 => return Err("This post is private or unavailable.".into()),
                429 => return Err("FxTwitter rate limit reached. Try again later.".into()),
                404 if endpoint == "status" => {
                    return Err("FxTwitter could not find that post.".into());
                }
                200 => {
                    if let Some(page) = data.as_ref().and_then(|v| parse_thread(v, id, cursor)) {
                        return Ok(page);
                    }
                }
                _ => {}
            }
        }
        Err("FxTwitter could not load the post. Try again later or open it on X.".into())
    }
}

// Cap decompressed bytes, including when the server omits Content-Length.
async fn read_payload(mut response: reqwest::Response) -> Option<Value> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).ok()
}

fn valid_id(id: &str) -> bool {
    (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()) && !id.starts_with('0')
}

fn image_url(raw: &Value, prefix: &str) -> Option<String> {
    let source = raw.as_str()?;
    if source.len() > 2048 {
        return None;
    }
    let url = Url::parse(source).ok()?;
    (url.scheme() == "https"
        && url.host_str() == Some("pbs.twimg.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path().starts_with(prefix))
    .then(|| url.to_string())
}

fn parse_author(user: &Value) -> Option<Author> {
    let id = user["id"].as_str()?;
    let handle = user["screen_name"].as_str()?;
    if !valid_id(id)
        || !(1..=15).contains(&handle.len())
        || !handle
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || user["protected"] == true
    {
        return None;
    }
    Some(Author {
        id: id.to_owned(),
        name: user["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(handle)
            .to_owned(),
        handle: handle.to_owned(),
        avatar: image_url(&user["avatar_url"], "/profile_images/"),
        verified: user["verification"]["verified"] == true,
    })
}

fn parse_post(status: &Value) -> Option<Post> {
    let id = status["id"].as_str()?;
    if !valid_id(id) || !matches!(status["type"].as_str(), Some("status" | "substatus")) {
        return None;
    }
    let created_at = status["created_timestamp"]
        .as_i64()
        .and_then(|ts| DateTime::from_timestamp(ts, 0))
        .or_else(|| {
            DateTime::parse_from_str(status["created_at"].as_str()?, "%a %b %d %H:%M:%S %z %Y")
                .ok()
                .map(|d| d.with_timezone(&Utc))
        })?;
    let mut photos = Vec::new();
    let mut video = None;
    if status["possibly_sensitive"] != true {
        video = items(&status["media"]["videos"]).iter().find_map(|clip| {
            let kind = clip["type"].as_str()?;
            matches!(kind, "video" | "gif" | "animated_gif")
                .then(|| Video::from_preview(&clip["thumbnail_url"], kind != "video"))
        });
        photos.extend(
            items(&status["media"]["photos"])
                .iter()
                .filter(|photo| photo["type"] == "photo")
                .filter_map(|photo| image_url(&photo["url"], "/media/"))
                .take(4),
        );
    }
    Some(Post {
        id: id.to_owned(),
        author: parse_author(&status["author"])?,
        links: crate::links::scan(status["text"].as_str()?),
        text: status["text"].as_str()?.to_owned(),
        created_at,
        replies: status["replies"].as_u64().unwrap_or_default(),
        reposts: status["reposts"].as_u64().unwrap_or_default(),
        likes: status["likes"].as_u64().unwrap_or_default(),
        views: status["views"].as_u64(),
        photos,
        photo_descriptions: Vec::new(),
        video,
        quote: None,
        link_card: None,
        truncated: false,
        reposted_by: status["reposted_by"]["name"].as_str().map(str::to_owned),
        reply_to: status["replying_to"]["status"]
            .as_str()
            .or_else(|| status["parent_id"].as_str())
            .filter(|s| valid_id(s))
            .map(str::to_owned),
    })
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn parse_thread(payload: &Value, requested: &str, cursor: Option<&str>) -> Option<Page> {
    let mut seen = HashSet::from([requested]);
    let mut posts = Vec::new();
    let mut context: &[Value] = &[];
    if cursor.is_none() {
        let root = parse_post(&payload["status"])?;
        if root.id != requested {
            return None;
        }
        posts.push(root);
        context = items(&payload["thread"]);
    } else if !payload["replies"].is_array()
        || payload["status"]["id"]
            .as_str()
            .is_some_and(|id| id != requested)
    {
        return None;
    }
    for item in context.iter().chain(items(&payload["replies"])) {
        if let Some(id) = item["id"].as_str()
            && !seen.contains(id)
            && let Some(post) = parse_post(item)
        {
            seen.insert(id);
            posts.push(post);
        }
    }
    Some(Page {
        posts,
        next: payload["cursor"]["bottom"]
            .as_str()
            .filter(|s| !s.is_empty() && Some(*s) != cursor)
            .map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn status(id: &str) -> Value {
        json!({
            "type":"status","id":id,"text":"A public post","created_timestamp":1142974214,
            "author":{"id":"42","name":"Field Notes","screen_name":"field_notes",
                "avatar_url":"https://pbs.twimg.com/profile_images/test.png",
                "verification":{"verified":true}},
            "likes":42,"replies":1,"reposts":2,
            "media":{"photos":[{"type":"photo","url":"https://pbs.twimg.com/media/a.jpg"}]}
        })
    }

    #[test]
    fn views_preserve_explicit_zero_and_older_saved_posts() {
        let mut data = status("30");
        let legacy = serde_json::to_value(parse_post(&data).unwrap()).unwrap();
        assert!(legacy.get("views").is_none());
        assert_eq!(serde_json::from_value::<Post>(legacy).unwrap().views, None);
        for invalid in [Value::Null, json!(-1), json!(1.5), json!("unknown")] {
            data["views"] = invalid;
            assert_eq!(parse_post(&data).unwrap().views, None);
        }
        for n in [0, 47_100] {
            data["views"] = json!(n);
            assert_eq!(parse_post(&data).unwrap().views, Some(n));
        }
    }

    #[test]
    fn requested_post_then_context_and_replies_skip_duplicates_and_tombstones() {
        let root = status("30");
        let mut reply = status("31");
        reply["replying_to"] = json!({"status":"30"});
        let data = json!({
            "status":root,"thread":[status("29"),root],
            "replies":[reply,{"type":"tombstone","id":"32"},reply],
            "cursor":{"bottom":"more"}
        });
        let page = parse_thread(&data, "30", None).unwrap();
        assert_eq!(
            page.posts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["30", "29", "31"]
        );
        assert_eq!(page.posts[2].reply_to.as_deref(), Some("30"));
        assert_eq!(page.next.as_deref(), Some("more"));
        let first = &page.posts[0];
        assert_eq!(first.author.handle, "field_notes");
        assert!(first.author.verified && first.author.avatar.is_some());
        assert_eq!((first.likes, first.replies, first.reposts), (42, 1, 2));
        assert_eq!(first.photos, ["https://pbs.twimg.com/media/a.jpg"]);
        assert!(parse_thread(&data, "99", None).is_none());
    }

    #[test]
    fn pagination_excludes_context_and_stops_on_repeated_cursors() {
        let mut data = json!({
            "status":status("30"),"thread":[status("29")],
            "replies":[status("31"),status("30")],"cursor":{"bottom":"a+b="}
        });
        let page = parse_thread(&data, "30", Some("start")).unwrap();
        assert_eq!(page.posts.len(), 1);
        assert_eq!(page.posts[0].id, "31");
        assert_eq!(page.next.as_deref(), Some("a+b="));
        assert!(parse_thread(&data, "99", Some("start")).is_none());
        data["status"] = Value::Null;
        assert!(
            parse_thread(&data, "30", Some("a+b="))
                .unwrap()
                .next
                .is_none()
        );
    }

    #[test]
    fn single_post_payload_works_without_thread_or_replies() {
        let mut post = status("30");
        post["created_timestamp"] = Value::Null;
        post["created_at"] = json!("Tue Mar 21 20:50:14 +0000 2006");
        let page = parse_thread(&json!({"status":post,"thread":null}), "30", None).unwrap();
        assert_eq!(page.posts.len(), 1);
        assert_eq!(page.posts[0].created_at.timestamp(), 1142974214);
        assert!(page.next.is_none());
    }

    #[test]
    fn rejects_invalid_ids_private_accounts_and_untrusted_images() {
        for id in [
            "",
            "0",
            "demo-1",
            "20?lang=en",
            "../status/20",
            "１２",
            "1".repeat(21).as_str(),
        ] {
            assert!(!valid_id(id));
        }
        let mut post = status("30");
        post["possibly_sensitive"] = json!(true);
        assert!(parse_post(&post).unwrap().photos.is_empty());
        post["possibly_sensitive"] = json!(false);
        post["media"]["photos"][0]["url"] = json!("https://pbs.twimg.com.example.org/media/unsafe");
        post["author"]["avatar_url"] =
            json!("https://pbs.twimg.com@other.org/profile_images/unsafe");
        let parsed = parse_post(&post).unwrap();
        assert!(parsed.photos.is_empty() && parsed.author.avatar.is_none());
        post["author"]["protected"] = json!(true);
        assert!(parse_post(&post).is_none());
        post["author"]["protected"] = json!(false);
        post["author"]["screen_name"] = json!("a/../../b");
        assert!(parse_post(&post).is_none());
    }
}
