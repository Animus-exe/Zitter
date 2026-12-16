//! Read-only TwitterAPI.io access. Home is a search over a local list of public handles.
use crate::x_api::{Author, Page, Post, Source};
use chrono::{DateTime, Utc};
use reqwest::{Client, RequestBuilder, StatusCode, Url, header::HeaderValue, redirect::Policy};
use serde_json::Value;
use std::{collections::HashSet, sync::Arc, time::Duration};
use zeroize::Zeroizing;

const PROFILE: &str = "https://api.twitterapi.io/twitter/user/info";
const SEARCH: &str = "https://api.twitterapi.io/twitter/tweet/advanced_search";
const MAX_RESPONSE: usize = 4 * 1024 * 1024;
const INVALID_KEY: &str = "Enter a valid TwitterAPI.io key.";

// Keep credentials out of URLs, persisted state, and debug output.
#[derive(Clone)]
pub struct Session {
    client: Client,
    key: Arc<Zeroizing<String>>,
}

impl Session {
    pub fn new(api_key: &str) -> Result<Self, String> {
        let key = api_key.trim();
        if key.is_empty() || key.len() > 1024 || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(INVALID_KEY.into());
        }
        let client = Client::builder()
            .https_only(true)
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(25))
            .build()
            .map_err(|_| "Could not start the TwitterAPI.io client.")?;
        Ok(Self {
            client,
            key: Arc::new(Zeroizing::new(key.to_owned())),
        })
    }

    pub async fn profile(&self, handle: &str) -> Result<Author, String> {
        validate_handle(handle)?;
        let request = self.get(PROFILE)?.query(&[("userName", handle)]);
        let response = self.fetch(request).await?;
        parse_profile(&response, handle)
    }

    pub async fn timeline(
        &self,
        handle: &str,
        page: Option<&str>,
        source: Source,
        following: &[String],
    ) -> Result<Page, String> {
        let query = timeline_query(handle, source, following)?;
        self.search(&query, page).await
    }

    pub async fn search(&self, query: &str, page: Option<&str>) -> Result<Page, String> {
        let request = self.search_request(query, page)?;
        let response = self.fetch(request).await?;
        parse_page(&response, page)
    }

    fn search_request(&self, query: &str, page: Option<&str>) -> Result<RequestBuilder, String> {
        let query = query.trim();
        if !(1..=512).contains(&query.chars().count()) {
            return Err("TwitterAPI.io searches must contain 1 to 512 characters.".into());
        }
        let mut request = self
            .get(SEARCH)?
            .query(&[("query", query), ("queryType", "Latest")]);
        if let Some(cursor) = page {
            request = request.query(&[("cursor", cursor)]);
        }
        Ok(request)
    }

    fn get(&self, endpoint: &'static str) -> Result<RequestBuilder, String> {
        let mut key = HeaderValue::from_str(self.key.as_str()).map_err(|_| INVALID_KEY)?;
        key.set_sensitive(true);
        Ok(self.client.get(endpoint).header("X-API-Key", key))
    }

    async fn fetch(&self, request: RequestBuilder) -> Result<Value, String> {
        let retry = request.try_clone();
        let mut response = request.send().await.map_err(network_error)?;
        // New accounts may be limited to one request per five seconds.
        // A profile lookup immediately followed by Home can hit this limit.
        if response.status() == StatusCode::TOO_MANY_REQUESTS
            && let Some(retry) = retry
        {
            drop(response);
            tokio::time::sleep(Duration::from_secs(5)).await;
            response = retry.send().await.map_err(network_error)?;
        }
        match response.status().as_u16() {
            200 => {}
            400 => {
                return Err("TwitterAPI.io rejected this request. Check your search terms.".into());
            }
            401 | 403 => return Err("TwitterAPI.io denied access. Check your API key.".into()),
            402 => return Err("Your TwitterAPI.io account is out of credits.".into()),
            429 => return Err("TwitterAPI.io rate limit reached. Wait before retrying.".into()),
            status => {
                return Err(format!(
                    "TwitterAPI.io returned HTTP {status}. Try again later."
                ));
            }
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(network_error)? {
            if chunk.len() > MAX_RESPONSE - body.len() {
                return Err("The TwitterAPI.io response exceeded the size limit.".into());
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|_| "Unreadable TwitterAPI.io response.".into())
    }
}

fn network_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "TwitterAPI.io timed out. Try again later.".into()
    } else {
        "Could not reach TwitterAPI.io. Check your connection.".into()
    }
}

fn validate_handle(handle: &str) -> Result<(), String> {
    if !(1..=15).contains(&handle.len())
        || !handle
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err("Use 1 to 15 letters, numbers or underscores per X handle.".into());
    }
    Ok(())
}

fn timeline_query(handle: &str, source: Source, following: &[String]) -> Result<String, String> {
    validate_handle(handle)?;
    match source {
        Source::Mentions => Ok(format!("@{handle}")),
        Source::Home if !following.is_empty() => {
            let mut terms = Vec::new();
            let mut seen = HashSet::new();
            for name in following {
                validate_handle(name)?;
                if seen.insert(name.to_ascii_lowercase()) {
                    terms.push(format!("from:{name}"));
                }
            }
            let query = terms.join(" OR ");
            if query.len() > 512 {
                return Err("Too many handles for one Home search. Shorten the list.".into());
            }
            Ok(query)
        }
        Source::Home | Source::Profile => Ok(format!("from:{handle}")),
    }
}

fn parse_profile(response: &Value, handle: &str) -> Result<Author, String> {
    let data = &response["data"];
    if response["status"] == "error" || data["unavailable"] == true {
        return Err("This X account could not be found or is unavailable.".into());
    }
    if data["protected"] == true {
        return Err("This account is protected. Choose a public X account.".into());
    }
    author(data)
        .filter(|user| user.handle.eq_ignore_ascii_case(handle))
        .ok_or_else(|| "TwitterAPI.io did not return a matching profile.".into())
}

fn numeric_id(value: &Value) -> Option<String> {
    let id = value.as_str()?;
    ((1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.to_owned())
}

fn image_url(value: &Value, prefix: &str) -> Option<String> {
    let raw = value.as_str()?;
    if raw.len() > 2048 {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.scheme() == "https"
        && url.host_str() == Some("pbs.twimg.com")
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.path().starts_with(prefix))
    .then(|| url.to_string())
}

fn author(value: &Value) -> Option<Author> {
    if value["protected"] == true || value["unavailable"] == true {
        return None;
    }
    let handle = value["userName"].as_str()?;
    validate_handle(handle).ok()?;
    let avatar = if value["possiblySensitive"] == true {
        None
    } else {
        image_url(&value["profilePicture"], "/profile_images/")
    };
    Some(Author {
        id: numeric_id(&value["id"])?,
        name: value["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(handle)
            .to_owned(),
        handle: handle.to_owned(),
        avatar,
        verified: value["isBlueVerified"] == true || value["isVerified"] == true,
    })
}

fn parse_page(response: &Value, cursor: Option<&str>) -> Result<Page, String> {
    if response["status"] == "error" || !response["error"].is_null() {
        return Err("TwitterAPI.io could not complete this search.".into());
    }
    let tweets = response["tweets"]
        .as_array()
        .ok_or("Missing tweet list from TwitterAPI.io.")?;
    let mut seen = HashSet::new();
    let posts = tweets
        .iter()
        .filter_map(parse_post)
        .filter(|post| seen.insert(post.id.clone()))
        .collect();
    let next = response["next_cursor"]
        .as_str()
        .filter(|s| response["has_next_page"] == true && !s.is_empty() && Some(*s) != cursor)
        .map(str::to_owned);
    Ok(Page { posts, next })
}

fn parse_post(entry: &Value) -> Option<Post> {
    let by = author(&entry["author"])?;
    let (post, author, reposted_by) =
        if entry["isRetweet"] == true || entry["retweeted_tweet"]["id"].is_string() {
            let original = &entry["retweeted_tweet"];
            (original, author(&original["author"])?, Some(by.name))
        } else {
            (entry, by, None)
        };
    let date = post["createdAt"].as_str()?;
    let created_at = DateTime::parse_from_str(date, "%a %b %e %T %z %Y")
        .or_else(|_| DateTime::parse_from_rfc3339(date))
        .ok()?
        .with_timezone(&Utc);
    let mut text = post["text"].as_str()?;
    let mut photos = Vec::new();
    let mut video = None;
    if entry["possiblySensitive"] != true
        && post["possiblySensitive"] != true
        && post["author"]["possiblySensitive"] != true
        && let Some(media) = post["extendedEntities"]["media"].as_array()
    {
        video = media.iter().find_map(|item| {
            let kind = item["type"].as_str()?;
            matches!(kind, "video" | "animated_gif").then(|| {
                crate::Video::from_preview(&item["media_url_https"], kind == "animated_gif")
            })
        });
        for photo in media.iter().filter(|item| item["type"] == "photo").take(4) {
            if let Some(url) = image_url(&photo["media_url_https"], "/media/") {
                photos.push(url);
                if let Some(link) = photo["url"]
                    .as_str()
                    .filter(|s| s.starts_with("https://t.co/"))
                    && let Some(caption) = text.strip_suffix(link)
                {
                    text = caption.trim_end();
                }
            }
        }
    }
    Some(Post {
        id: numeric_id(&post["id"])?,
        author,
        links: crate::links::scan(text),
        text: text.to_owned(),
        created_at,
        replies: post["replyCount"].as_u64().unwrap_or_default(),
        reposts: post["retweetCount"].as_u64().unwrap_or_default(),
        likes: post["likeCount"].as_u64().unwrap_or_default(),
        views: post["viewCount"].as_u64(),
        photos,
        photo_descriptions: Vec::new(),
        video,
        quote: None,
        link_card: None,
        truncated: false,
        reposted_by,
        reply_to: numeric_id(&post["inReplyToId"]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn user() -> Value {
        json!({"id":"42","userName":"Alice","name":"Alice A","protected":false,
            "profilePicture":"https://pbs.twimg.com/profile_images/42/p.jpg","isBlueVerified":true})
    }

    fn tweet() -> Value {
        json!({"id":"123","author":user(),"text":"A picture https://t.co/pic",
        "createdAt":"Wed Oct 10 20:19:24 +0000 2012","replyCount":7,"retweetCount":2,"likeCount":40,
        "inReplyToId":"100","extendedEntities":{"media":[
            {"type":"video","media_url_https":"https://pbs.twimg.com/media/video.jpg"},
            {"type":"photo","url":"https://t.co/pic","media_url_https":"https://pbs.twimg.com/media/1.jpg"},
            {"type":"photo","media_url_https":"https://pbs.twimg.com.example.com/media/2.jpg"}
        ]}})
    }

    #[test]
    fn search_uses_latest_and_encodes_opaque_cursors() {
        let session = Session::new("fake-key").unwrap();
        let cursor = "a+/=&abc";
        let request = session
            .search_request("rust & tools", Some(cursor))
            .unwrap()
            .build()
            .unwrap();
        let (endpoint, _) = request.url().as_str().split_once('?').unwrap();
        assert_eq!(endpoint, SEARCH);
        assert_eq!(request.method(), reqwest::Method::GET);
        assert!(request.headers()["X-API-Key"].is_sensitive());
        assert!(!format!("{request:?}").contains("fake-key"));
        let pairs: std::collections::HashMap<_, _> = request.url().query_pairs().collect();
        assert_eq!(pairs["query"], "rust & tools");
        assert_eq!(pairs["queryType"], "Latest");
        assert_eq!(pairs["cursor"], cursor);
        assert!(!request.url().as_str().contains("fake-key"));
        assert!(session.search_request(" ", None).is_err());
        assert!(session.search_request(&"a".repeat(513), None).is_err());
        assert!(Session::new("bad\nkey").is_err());
    }

    #[test]
    fn timeline_queries_validate_all_handles_and_deduplicate() {
        let list = ["Alice".to_owned(), "bob_2".to_owned(), "alice".to_owned()];
        assert_eq!(
            timeline_query("me", Source::Home, &list).unwrap(),
            "from:Alice OR from:bob_2"
        );
        assert_eq!(
            timeline_query("me", Source::Mentions, &list).unwrap(),
            "@me"
        );
        assert_eq!(
            timeline_query("me", Source::Profile, &list).unwrap(),
            "from:me"
        );
        assert_eq!(timeline_query("me", Source::Home, &[]).unwrap(), "from:me");
        for invalid in ["", "@name", "x OR y", "a-b", "1234567890123456", "α"] {
            assert!(timeline_query(invalid, Source::Profile, &[]).is_err());
            assert!(timeline_query("me", Source::Home, &[invalid.into()]).is_err());
        }
    }

    #[test]
    fn profiles_must_be_public_available_and_matching() {
        let mut response = json!({"status":"success","data":user()});
        let author = parse_profile(&response, "alice").unwrap();
        assert!(author.verified && author.avatar.is_some());
        assert!(parse_profile(&response, "bob").is_err());
        response["data"]["protected"] = json!(true);
        assert!(parse_profile(&response, "alice").is_err());
        assert!(
            parse_profile(
                &json!({"status":"success","data":{"unavailable":true}}),
                "me"
            )
            .is_err()
        );
        assert!(
            parse_profile(&json!({"status":"error","msg":"secret"}), "me")
                .is_err_and(|msg| !msg.contains("secret"))
        );
    }

    #[test]
    fn repost_uses_public_original_and_filters_bad_media() {
        let mut entry = json!({"id":"124","viewCount":512,"author":{"id":"7","userName":"Bob","name":"Bob"},
            "isRetweet":true,"retweeted_tweet":tweet()});
        assert_eq!(parse_post(&entry).unwrap().views, None);
        entry["retweeted_tweet"]["viewCount"] = json!(16_029);
        let post = parse_post(&entry).unwrap();
        assert_eq!(post.views, Some(16_029));
        assert_eq!(post.id, "123");
        assert_eq!(post.reposted_by.as_deref(), Some("Bob"));
        assert_eq!(post.author.handle, "Alice");
        assert_eq!(post.text, "A picture");
        assert_eq!(post.created_at.to_rfc3339(), "2012-10-10T20:19:24+00:00");
        assert_eq!(post.reply_to.as_deref(), Some("100"));
        assert_eq!((post.replies, post.reposts, post.likes), (7, 2, 40));
        assert_eq!(post.photos, ["https://pbs.twimg.com/media/1.jpg"]);
        entry["retweeted_tweet"]["possiblySensitive"] = json!(true);
        assert!(parse_post(&entry).unwrap().photos.is_empty());
        entry["retweeted_tweet"]["author"]["protected"] = json!(true);
        assert!(parse_post(&entry).is_none());
    }

    #[test]
    fn pages_skip_bad_entries_and_stop_on_empty_or_repeated_cursors() {
        let mut response =
            json!({"tweets":[tweet(), {}, tweet()], "has_next_page":true,"next_cursor":"page2"});
        let page = parse_page(&response, None).unwrap();
        assert_eq!(page.posts.len(), 1);
        assert_eq!(page.next.as_deref(), Some("page2"));
        assert!(parse_page(&response, Some("page2")).unwrap().next.is_none());
        response["has_next_page"] = json!(false);
        assert!(parse_page(&response, None).unwrap().next.is_none());
        assert!(
            parse_page(
                &json!({"tweets":[],"has_next_page":true,"next_cursor":""}),
                None
            )
            .unwrap()
            .next
            .is_none()
        );
        assert!(parse_page(&json!({"error":401}), None).is_err());
    }
}
