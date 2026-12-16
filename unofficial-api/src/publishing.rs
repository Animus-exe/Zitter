//! Optional, caller-authorized text posts, replies and likes via the official X API.
//!
//! A caller must supply a short-lived **user** OAuth 2.0 access token with
//! [scopes](https://docs.x.com/fundamentals/authentication/guides/v2-authentication-mapping)
//! tweet.read and users.read plus tweet.write for posts or like.write for likes.
//! This module has no sign-in flow, storage, browser integration or GUI.
//! [Account verification](https://docs.x.com/x-api/users/get-my-user) precedes
//! every [post](https://docs.x.com/x-api/posts/manage-tweets/quickstart),
//! [like](https://docs.x.com/x-api/users/like-post) and
//! [unlike](https://docs.x.com/x-api/users/unlike-post).
use reqwest::{
    Client, Request, RequestBuilder, StatusCode,
    header::{AUTHORIZATION, HeaderValue},
    redirect, retry,
};
use serde::{
    Deserialize, Serialize,
    de::{DeserializeOwned, IgnoredAny},
};
use std::time::Duration;
use zeroize::Zeroizing;

const ME: &str = "https://api.x.com/2/users/me";
const POSTS: &str = "https://api.x.com/2/tweets";
const MAX_RESPONSE: usize = 128 * 1024;
const INVALID_TOKEN: &str = "A valid X user access token is required.";
const UNVERIFIED: &str = "Couldn’t verify the X account. No changes were sent.";
const UNCONFIRMED: &str = "X didn’t confirm publication. Check your posts before trying again.";
const REACTION_UNKNOWN: &str = "X didn’t confirm the change. Check your likes before trying again.";

/// One write attempt. The publisher takes ownership of the supplied
/// token and zeroizes its copy on drop. It cannot be cloned or serialized.
pub struct Publisher {
    expected_user_id: String,
    token: Zeroizing<String>,
    client: Client,
}

impl Publisher {
    /// Supply the intended account's exact numeric ID, never a screen name.
    /// Construction makes no network requests.
    pub fn new(expected_user_id: &str, user_access_token: String) -> Result<Self, String> {
        let token = Zeroizing::new(user_access_token);
        if !valid_id(expected_user_id) {
            return Err("A numeric X user ID is required.".into());
        }
        let core = token.trim_end_matches('=');
        if token.len() > 8192
            || core.is_empty()
            || !core
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~+/".contains(&b))
        {
            return Err(INVALID_TOKEN.into());
        }
        let client = Client::builder()
            .https_only(true)
            .redirect(redirect::Policy::none())
            .retry(retry::never())
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(25))
            .build()
            .map_err(|_| "Couldn’t initialize the X publishing client.")?;
        Ok(Self {
            expected_user_id: expected_user_id.into(),
            token,
            client,
        })
    }

    /// Publish exactly the supplied text, optionally as a reply. Invoke only
    /// after the user approves the account, text and target. On success this
    /// returns the new post ID. Never automatically retry an ambiguous result.
    pub async fn post(self, text: &str, reply_id: Option<&str>) -> Result<String, String> {
        let payload = Payload::new(text, reply_id)?;
        let post = self.verified_request(Change::Post(payload)).await?;
        let body = self.execute(post, Step::Publish).await?;
        let id = Step::Publish.response_id(&body)?;
        if Some(id.as_str()) == reply_id {
            return Err(UNCONFIRMED.into());
        }
        Ok(id)
    }

    /// Like a specific post. Success requires X to confirm the liked state.
    pub async fn like(self, post_id: &str) -> Result<(), String> {
        self.set_like(post_id, true).await
    }

    /// Remove a like. Success requires X to confirm the unliked state.
    pub async fn unlike(self, post_id: &str) -> Result<(), String> {
        self.set_like(post_id, false).await
    }

    async fn set_like(self, post_id: &str, liked: bool) -> Result<(), String> {
        let change = Change::reaction(post_id, liked)?;
        let request = self.verified_request(change).await?;
        let body = self.execute(request, Step::Reaction).await?;
        check_like(&body, liked)
    }

    async fn verified_request(&self, change: Change<'_>) -> Result<Request, String> {
        let me = self.authorized(self.client.get(ME))?;
        let body = self.execute(me, Step::Verify).await?;
        let owner = Step::Verify.response_id(&body)?;
        self.write_request(&owner, change)
    }

    fn authorized(&self, request: RequestBuilder) -> Result<Request, String> {
        let bearer = Zeroizing::new(format!("Bearer {}", self.token.as_str()));
        let mut header = HeaderValue::from_str(&bearer).map_err(|_| INVALID_TOKEN)?;
        header.set_sensitive(true);
        request
            .header(AUTHORIZATION, header)
            .build()
            .map_err(|_| "Couldn’t prepare the X request.".into())
    }

    fn write_request(&self, owner: &str, change: Change<'_>) -> Result<Request, String> {
        if owner != self.expected_user_id {
            return Err("The authorized X account doesn’t match. No changes were sent.".into());
        }
        let request = match change {
            Change::Post(payload) => self.client.post(POSTS).json(&payload),
            Change::Reaction { post_id, liked } => {
                let url = format!("https://api.x.com/2/users/{owner}/likes");
                if liked {
                    self.client
                        .post(url)
                        .json(&serde_json::json!({"tweet_id":post_id}))
                } else {
                    self.client.delete(format!("{url}/{post_id}"))
                }
            }
        };
        self.authorized(request)
    }

    async fn execute(&self, request: Request, step: Step) -> Result<Zeroizing<Vec<u8>>, String> {
        let mut response = self
            .client
            .execute(request)
            .await
            .map_err(|_| step.failure())?;
        step.check_status(response.status())?;
        if response
            .content_length()
            .is_some_and(|len| len > MAX_RESPONSE as u64)
        {
            return Err(step.failure().into());
        }
        // Also enforce the bound after decompression and on chunked bodies.
        let mut bytes = Zeroizing::new(Vec::new());
        while let Some(chunk) = response.chunk().await.map_err(|_| step.failure())? {
            if chunk.len() > MAX_RESPONSE - bytes.len() {
                return Err(step.failure().into());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

enum Change<'a> {
    Post(Payload<'a>),
    Reaction { post_id: &'a str, liked: bool },
}

impl<'a> Change<'a> {
    fn reaction(post_id: &'a str, liked: bool) -> Result<Self, String> {
        if !valid_id(post_id) {
            return Err("A valid X post ID is required.".into());
        }
        Ok(Self::Reaction { post_id, liked })
    }
}

fn valid_id(id: &str) -> bool {
    (1..=19).contains(&id.len()) && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit())
}

#[derive(Serialize)]
struct Payload<'a> {
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply: Option<Reply<'a>>,
}

#[derive(Serialize)]
struct Reply<'a> {
    in_reply_to_tweet_id: &'a str,
}

impl<'a> Payload<'a> {
    fn new(text: &'a str, reply_id: Option<&'a str>) -> Result<Self, String> {
        // This is a local resource bound. X applies its account-specific
        // weighted length rules. Do not truncate, normalize or alter text.
        if text.len() > 128 * 1024
            || text.trim().is_empty()
            || text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
        {
            return Err("Post text is blank, too large or contains invalid characters.".into());
        }
        if reply_id.is_some_and(|id| !valid_id(id)) {
            return Err("A reply needs a valid X post ID.".into());
        }
        Ok(Self {
            text,
            reply: reply_id.map(|id| Reply {
                in_reply_to_tweet_id: id,
            }),
        })
    }
}

#[derive(Clone, Copy)]
enum Step {
    Verify,
    Publish,
    Reaction,
}

impl Step {
    fn failure(self) -> &'static str {
        match self {
            Self::Verify => UNVERIFIED,
            Self::Publish => UNCONFIRMED,
            Self::Reaction => REACTION_UNKNOWN,
        }
    }

    fn check_status(self, status: StatusCode) -> Result<(), String> {
        match (self, status) {
            (Self::Verify | Self::Reaction, StatusCode::OK)
            | (Self::Publish, StatusCode::CREATED) => Ok(()),
            (_, StatusCode::UNAUTHORIZED) => Err("X authorization expired or was rejected.".into()),
            (_, StatusCode::FORBIDDEN) => {
                Err("X denied access. Check the app’s permissions.".into())
            }
            (_, StatusCode::TOO_MANY_REQUESTS) => Err("X rate limit reached.".into()),
            (Self::Publish, StatusCode::BAD_REQUEST) => {
                Err("X rejected the text or reply target.".into())
            }
            _ => Err(self.failure().into()),
        }
    }

    fn data<T: DeserializeOwned>(self, bytes: &[u8]) -> Result<T, String> {
        #[derive(Deserialize)]
        struct Response<T> {
            data: T,
            #[serde(default)]
            errors: Vec<IgnoredAny>,
        }
        if bytes.len() > MAX_RESPONSE {
            return Err(self.failure().into());
        }
        let response: Response<T> = serde_json::from_slice(bytes).map_err(|_| self.failure())?;
        if !response.errors.is_empty() {
            return Err(self.failure().into());
        }
        Ok(response.data)
    }

    fn response_id(self, bytes: &[u8]) -> Result<String, String> {
        #[derive(Deserialize)]
        struct Data {
            id: String,
        }
        let Data { id } = self.data(bytes)?;
        if !valid_id(&id) {
            return Err(self.failure().into());
        }
        Ok(id)
    }
}

fn check_like(bytes: &[u8], expected: bool) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Reaction {
        liked: bool,
    }
    let Reaction { liked } = Step::Reaction.data(bytes)?;
    if liked != expected {
        return Err(REACTION_UNKNOWN.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::Method;
    use serde_json::{Value, json};

    // These tests stop at request construction. No client sends a request.
    fn publisher() -> Publisher {
        Publisher::new("42", "synthetic-test-token".into()).unwrap()
    }

    fn check_auth(request: &Request) {
        let header = &request.headers()[AUTHORIZATION];
        assert!(header.is_sensitive());
        assert!(header == "Bearer synthetic-test-token");
        assert!(!format!("{request:?}").contains("synthetic-test-token"));
        assert!(request.url().query().is_none());
        assert_eq!(
            request.url().origin().ascii_serialization(),
            "https://api.x.com"
        );
    }

    fn body(request: &Request) -> Value {
        serde_json::from_slice(request.body().unwrap().as_bytes().unwrap()).unwrap()
    }

    #[test]
    fn verifies_the_exact_owner_before_building_any_write() {
        let publisher = publisher();
        let me = publisher.authorized(publisher.client.get(ME)).unwrap();
        check_auth(&me);
        assert_eq!(me.method(), Method::GET);
        assert_eq!(me.url().path(), "/2/users/me");
        assert!(me.body().is_none());
        for wrong in ["", "41", "042", "42/likes", "42 "] {
            for change in [
                Change::Post(Payload::new("post", None).unwrap()),
                Change::reaction("13", true).unwrap(),
                Change::reaction("13", false).unwrap(),
            ] {
                assert!(publisher.write_request(wrong, change).is_err());
            }
        }
    }

    #[test]
    fn exact_post_text_and_optional_reply_only() {
        let text = "  Hello 👋\n\"quoted\" & punctuation  ";
        for reply in [None, Some("123")] {
            let change = Change::Post(Payload::new(text, reply).unwrap());
            let request = publisher().write_request("42", change).unwrap();
            check_auth(&request);
            assert_eq!(request.method(), Method::POST);
            assert_eq!(request.url().path(), "/2/tweets");
            let expected = if reply.is_some() {
                json!({"text":text,"reply":{"in_reply_to_tweet_id":"123"}})
            } else {
                json!({"text":text})
            };
            assert_eq!(body(&request), expected);
        }
    }

    #[test]
    fn likes_use_separate_methods_and_require_the_exact_boolean() {
        let publisher = publisher();
        let like = publisher
            .write_request("42", Change::reaction("123", true).unwrap())
            .unwrap();
        check_auth(&like);
        assert_eq!(like.method(), Method::POST);
        assert_eq!(like.url().path(), "/2/users/42/likes");
        assert_eq!(body(&like), json!({"tweet_id":"123"}));
        let unlike = publisher
            .write_request("42", Change::reaction("123", false).unwrap())
            .unwrap();
        check_auth(&unlike);
        assert_eq!(unlike.method(), Method::DELETE);
        assert_eq!(unlike.url().path(), "/2/users/42/likes/123");
        assert!(unlike.body().is_none());
        for expected in [true, false] {
            let raw = json!({"data":{"liked":expected}}).to_string();
            assert!(check_like(raw.as_bytes(), expected).is_ok());
            assert!(check_like(raw.as_bytes(), !expected).is_err());
            for raw in [
                r#"{"data":{}}"#,
                r#"{"data":{"liked":"true"}}"#,
                r#"{"data":{"liked":false},"errors":[{}]}"#,
                r#"{"data":{"liked":true,"liked":false}}"#,
            ] {
                assert!(check_like(raw.as_bytes(), expected).is_err());
            }
        }
    }

    #[test]
    fn rejects_ambiguous_ids_headers_and_unusable_text_locally() {
        for id in [
            "",
            "0",
            "01",
            "12345678901234567890",
            "1/",
            "2?x",
            " 3",
            "abc",
        ] {
            assert!(Publisher::new(id, "synthetic".into()).is_err());
            assert!(Payload::new("hi", Some(id)).is_err());
            assert!(Change::reaction(id, false).is_err());
        }
        for token in ["", "a b", "abc\r\nX: 0", "a=b", "==", &"a".repeat(8193)] {
            assert!(Publisher::new("42", token.into()).is_err());
        }
        for text in ["", "\n \t", "\0private", &"x".repeat(128 * 1024 + 1)] {
            assert!(Payload::new(text, None).is_err());
        }
    }

    #[test]
    fn rejects_partial_errors_redirects_ambiguous_success_and_oversize_responses() {
        assert!(Step::Publish.check_status(StatusCode::CREATED).is_ok());
        assert!(Step::Publish.check_status(StatusCode::OK).is_err());
        assert!(Step::Reaction.check_status(StatusCode::OK).is_ok());
        assert!(Step::Reaction.check_status(StatusCode::CREATED).is_err());
        for step in [Step::Publish, Step::Verify, Step::Reaction] {
            for status in [
                StatusCode::FOUND,
                StatusCode::UNAUTHORIZED,
                StatusCode::BAD_GATEWAY,
            ] {
                assert!(step.check_status(status).is_err());
            }
            assert!(step.data::<IgnoredAny>(&vec![0; MAX_RESPONSE + 1]).is_err());
        }
        for step in [Step::Publish, Step::Verify] {
            assert_eq!(
                step.response_id(br#"{"data":{"id":"42","ignored":true}}"#)
                    .unwrap(),
                "42"
            );
            for raw in [
                r#"{"data":{"id":"42"},"errors":[{"message":"https://private.example/"}]}"#,
                r#"{"data":{"id":"0"}}"#,
                r#"{"data":{"id":"42","id":"44"}}"#,
                r#"{"data":{"id":42}}"#,
                r#"{"data":null}"#,
                "not json",
            ] {
                let error = step.response_id(raw.as_bytes()).unwrap_err();
                assert_eq!(error, step.failure());
            }
        }
    }
}
