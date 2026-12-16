//! In-memory snapshots and explicit, one-page scrolling for Explore, Search and Lists.
//! The caller supplies the requested destination and account, never a result URL.
use crate::{
    Author,
    actions::{self, SearchTab, Service},
};
use chrono::{DateTime, Utc};
use reqwest::Url;
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub enum Page {
    #[default]
    Explore,
    Trending,
    People,
    Lists,
    List(String),
    Search(String, SearchTab),
}

fn list_id(id: &str) -> bool {
    (1..=20).contains(&id.len()) && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit())
}

fn list_feed(path: &str) -> Option<&str> {
    path.strip_prefix("/i/lists/").filter(|id| list_id(id))
}

// Some layouts canonicalize /i/lists to the signed-in profile. A syntactic
// path match only permits observation. Both observers and parse check owner.
fn list_owner(path: &str) -> Option<&str> {
    path.strip_prefix('/')?
        .strip_suffix("/lists")
        .filter(|s| valid_handle(s))
}

pub fn valid_path(path: &str) -> bool {
    matches!(
        path,
        "/explore"
            | "/explore/tabs/for-you"
            | "/explore/tabs/trending"
            | "/i/connect_people"
            | "/i/lists"
            | "/search"
    ) || list_feed(path).is_some()
        || list_owner(path).is_some()
}

fn valid_handle(s: &str) -> bool {
    !s.contains('/')
        && !s.eq_ignore_ascii_case("home")
        && crate::account::valid_path(&format!("/{s}"))
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub enum Kind {
    Trend,
    Person,
    Post,
    List,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Local(String),
    Topic(String),
    List(String),
}

#[derive(Debug)]
pub struct Card {
    pub kind: Kind,
    pub title: String,
    pub body: String,
    pub author: Option<Author>,
    pub preview: Option<String>,
    pub time: Option<DateTime<Utc>>,
    pub target: Target,
}

/// Regular results first. The second group only holds suggestions from a
/// separately labelled section of an explicitly empty personal directory.
pub type ResultsWithSuggestions = (Vec<Card>, Vec<Card>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    kind: Kind,
    title: String,
    body: String,
    path: Option<String>,
    time: Option<String>,
    avatar: Option<String>,
    preview: Option<String>,
}

fn image(raw: Option<String>, avatar: bool) -> Option<String> {
    let raw = raw.filter(|s| s.len() <= 2048)?;
    let url = Url::parse(&raw).ok()?;
    let allowed = if avatar {
        url.path().starts_with("/profile_images/")
    } else {
        [
            "/media/",
            "/ext_tw_video_thumb/",
            "/tweet_video_thumb/",
            "/amplify_video_thumb/",
        ]
        .iter()
        .any(|prefix| url.path().starts_with(prefix))
    };
    (allowed
        && url.scheme() == "https"
        && url.host_str() == Some("pbs.twimg.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && url
            .query_pairs()
            .all(|(k, _)| matches!(k.as_ref(), "name" | "format")))
    .then(|| url.to_string())
}

/// Lists only accept a visible banner from X's image host. No alternate
/// authorities, dot segments, fragments or arbitrary query parameters.
pub fn list_banner(raw: &str) -> Option<Url> {
    if raw.len() > 2048 || !raw.starts_with("https://pbs.twimg.com/list_banner_img/") {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    let (id, file) = url
        .path()
        .strip_prefix("/list_banner_img/")?
        .split_once('/')?;
    (url.as_str() == raw
        && list_id(id)
        && !file.is_empty()
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && url.fragment().is_none()
        && url.query_pairs().all(|(k, v)| {
            matches!(k.as_ref(), "name" | "format")
                && !v.is_empty()
                && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        }))
    .then_some(url)
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").replace(
        ['\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}'],
        "",
    )
}

impl Row {
    fn card(self) -> Option<Card> {
        let title = clean(&self.title);
        let body = clean(&self.body);
        if title.is_empty() || title.chars().count() > 160 || body.chars().count() > 700 {
            return None;
        }
        let mut author = None;
        let target = match self.kind {
            Kind::Trend => Target::Topic(title.clone()),
            Kind::List => Target::List(list_feed(self.path.as_deref()?)?.to_owned()),
            Kind::Person | Kind::Post => {
                let path = self.path?;
                if !crate::account::valid_path(&path) {
                    return None;
                }
                let who = path.strip_prefix('/')?;
                let handle = if self.kind == Kind::Post {
                    who.split_once("/status/")?.0
                } else {
                    who
                };
                if !valid_handle(handle) {
                    return None;
                }
                author = Some(Author {
                    id: String::new(),
                    name: title.clone(),
                    handle: handle.into(),
                    verified: false,
                    avatar: image(self.avatar, true),
                });
                Target::Local(path)
            }
        };
        let preview = if self.kind == Kind::List {
            self.preview.filter(|src| list_banner(src).is_some())
        } else {
            image(self.preview, false)
        };
        Some(Card {
            kind: self.kind,
            title,
            body,
            author,
            target,
            preview,
            time: self.time.and_then(|s| s.parse().ok()),
        })
    }
}

impl Page {
    pub fn url(&self) -> Result<String, String> {
        match self {
            Self::Explore => Service::Explore.url(None),
            Self::Trending => Service::Trending.url(None),
            Self::People => Service::People.url(None),
            Self::Lists => Service::Lists.url(None),
            Self::List(id) if list_id(id) => Ok(format!("https://x.com/i/lists/{id}")),
            Self::List(_) => Err("Choose a valid X list.".into()),
            Self::Search(q, tab) => actions::search(q, *tab),
        }
    }

    /// The generic Lists address can return an empty shell. Start on the
    /// verified owner's directory instead of navigating through that shell.
    pub fn url_for(&self, handle: &str) -> Result<String, String> {
        if !valid_handle(handle) {
            return Err("Verify your account on Home to continue.".into());
        }
        if *self == Self::Lists {
            return Ok(format!("https://x.com/{handle}/lists"));
        }
        self.url()
    }

    pub fn accepts(&self, path: &str) -> bool {
        match self {
            Self::Explore => matches!(path, "/explore" | "/explore/tabs/for-you"),
            Self::Trending => path == "/explore/tabs/trending",
            Self::People => path == "/i/connect_people",
            Self::Lists => path == "/i/lists" || list_owner(path).is_some(),
            Self::List(id) => list_feed(path) == Some(id.as_str()),
            Self::Search(..) => path == "/search",
        }
    }

    /// The expected URL is built by actions::search. Compare both query and
    /// filter in the isolated world before inspecting the results column.
    pub fn probe(&self, handle: &str) -> Result<String, String> {
        self.probe_owner(handle, "")
    }

    /// One read of the visible results, bound to the active account.
    pub fn probe_owner(&self, handle: &str, id: &str) -> Result<String, String> {
        self.guarded(handle, id, PROBE)
    }

    /// Move the mounted results column once at the user's request. A
    /// `moved` result requires a separate [Self::probe_owner] to read rows.
    /// Other outcomes are `end`, `pending`, `mismatch` and `null`.
    pub fn advance_owner(&self, handle: &str, id: &str) -> Result<String, String> {
        self.guarded(handle, id, include_str!("discover/advance.js"))
    }

    fn guarded(&self, handle: &str, id: &str, operation: &str) -> Result<String, String> {
        if !valid_handle(handle)
            || id.starts_with('0')
            || id.len() > 20
            || !id.bytes().all(|b| b.is_ascii_digit())
        {
            return Err("Sign in again to search.".into());
        }
        let args = serde_json::json!([handle, id, self.url()?]);
        Ok(format!(
            "((expected,expectedId,destination) => {{\n{RESULTS}\n{operation}\n}})(...{args})"
        ))
    }

    pub fn parse(&self, raw: &str, owner: &str) -> Result<Option<Vec<Card>>, String> {
        Ok(self
            .parse_with_suggestions(raw, owner)?
            .map(|(rows, _)| rows))
    }

    /// Read suggestions from the very same signed-in directory observation.
    /// They can never populate a subscribed list or participate in paging.
    pub fn parse_with_suggestions(
        &self,
        raw: &str,
        owner: &str,
    ) -> Result<Option<ResultsWithSuggestions>, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            handle: String,
            path: String,
            empty: bool,
            rows: Vec<Row>,
            #[serde(default)]
            directory_suggestions: Vec<Row>,
        }
        const CHANGED: &str = "The X account changed. Sign in again to continue.";
        const FAILED: &str = "Couldn’t read these results. Please try again.";
        if !valid_handle(owner) || raw == "mismatch" {
            return Err(CHANGED.into());
        }
        if raw == "null" {
            return Ok(None);
        }
        if raw.len() > 256 * 1024 {
            return Err(FAILED.into());
        }
        let wire: Wire = serde_json::from_str(raw).map_err(|_| FAILED)?;
        if !owner.eq_ignore_ascii_case(&wire.handle) {
            return Err(CHANGED.into());
        }
        if !self.accepts(&wire.path)
            || list_owner(&wire.path).is_some_and(|handle| !handle.eq_ignore_ascii_case(owner))
            || wire.rows.len() > 32
            || wire.rows.is_empty() != wire.empty
        {
            return Err(FAILED.into());
        }
        let mut seen = HashSet::new();
        let cards: Vec<_> = wire
            .rows
            .into_iter()
            .filter(|row| match self {
                Self::People | Self::Search(_, SearchTab::People) => row.kind == Kind::Person,
                Self::Lists | Self::Search(_, SearchTab::Lists) => row.kind == Kind::List,
                Self::List(_) | Self::Search(_, SearchTab::Media | SearchTab::Latest) => {
                    row.kind == Kind::Post
                }
                Self::Search(_, SearchTab::Top) => matches!(row.kind, Kind::Person | Kind::Post),
                Self::Explore | Self::Trending => row.kind != Kind::List,
            })
            .filter_map(Row::card)
            .filter(|row| {
                !matches!(self, Self::Search(_, SearchTab::Media)) || row.preview.is_some()
            })
            .filter(|row| {
                seen.insert(match &row.target {
                    Target::Local(path) => Target::Local(path.to_ascii_lowercase()),
                    target => target.clone(),
                })
            })
            .collect();
        if cards.is_empty() && !wire.empty {
            return Err(FAILED.into());
        }
        let mut suggestions = Vec::new();
        if *self == Page::Lists && wire.empty && wire.directory_suggestions.len() <= 5 {
            for row in wire.directory_suggestions {
                if row.kind == Kind::List
                    && let Some(card) = row.card()
                    && seen.insert(card.target.clone())
                {
                    suggestions.push(card);
                }
            }
        }
        Ok(Some((cards, suggestions)))
    }
}

const RESULTS: &str = concat!(
    r#"
if (window.top !== window || location.origin !== 'https://x.com' || location.hash) return 'null';
const path = location.pathname;
const wanted = new URL(destination);
const directory = wanted.pathname === '/i/lists';
const listFeed = wanted.pathname.startsWith('/i/lists/');
if ((directory || listFeed) && location.search) return 'null';
if (path !== wanted.pathname &&
    !(directory && path.endsWith('/lists') && path.toLowerCase() === '/' + expected.toLowerCase() + '/lists') &&
    !(wanted.pathname === '/explore' && path === '/explore/tabs/for-you')) return 'null';
const actual = new URLSearchParams(location.search);
for (const k of ['q', 'f']) {
  if (actual.getAll(k).length > 1 || actual.get(k) !== wanted.searchParams.get(k)) return 'null';
}
"#,
    include_str!("owner.js"),
    include_str!("emoji.js"),
    include_str!("post.js"),
    include_str!("discover/column.js"),
    include_str!("discover/lists.js"),
    include_str!("discover/rows.js"),
);

const PROBE: &str = r#"
if (failed || !rows.length && (loading || !empty)) return 'null';
const result = {path, handle, empty, rows};
if (directory && empty) {
  const suggestions = [];
  for (const a of main.querySelectorAll(candidates)) {
    if (visible(a)) listCard(a, suggestions);
    if (suggestions.length === 5) break;
  }
  if (suggestions.length) result.directory_suggestions = suggestions;
}
return JSON.stringify(result);
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn list_selection_is_bound_to_owner_and_exact_list_route() {
        let dir = Page::Lists;
        let page = Page::List("18446744073709551615".into());
        assert_eq!(dir.url().unwrap(), "https://x.com/i/lists");
        assert_eq!(dir.url_for("Reader").unwrap(), "https://x.com/Reader/lists");
        assert!(dir.url_for("reader/other").is_err());
        assert!(dir.url_for("settings").is_err());
        assert_eq!(page.url_for("Reader"), page.url());
        assert_eq!(
            page.url().unwrap(),
            "https://x.com/i/lists/18446744073709551615"
        );
        let empty =
            |path: &str| json!({"handle":"reader","path":path,"empty":true,"rows":[]}).to_string();
        for path in ["/i/lists", "/ReAdEr/lists"] {
            assert!(valid_path(path) && dir.accepts(path));
            assert!(
                dir.parse(&empty(path), "reader")
                    .unwrap()
                    .unwrap()
                    .is_empty()
            );
            assert!(page.parse(&empty(path), "reader").is_err());
        }
        let path = "/i/lists/18446744073709551615";
        assert!(valid_path(path) && page.accepts(path));
        assert!(
            page.parse(&empty(path), "reader")
                .unwrap()
                .unwrap()
                .is_empty()
        );
        assert!(page.parse(&empty(path), "another").is_err());
        assert!(dir.parse(&empty(path), "reader").is_err());
        assert!(dir.parse(&empty("/other/lists"), "reader").is_err());
        assert!(page.parse(&empty("/i/lists/1"), "reader").is_err());
        for path in [
            "/notifications/lists",
            "/home/lists",
            "/i/lists/",
            "/x/y/lists",
            "/reader/lists/",
        ] {
            assert!(!valid_path(path) && !dir.accepts(path));
        }
        for id in [
            "",
            "0",
            "01",
            "١",
            "p",
            "1/members",
            "-1",
            "1#",
            "1?x=y",
            "123456789012345678901",
        ] {
            let bad = Page::List(id.into());
            let path = format!("/i/lists/{id}");
            assert!(bad.url().is_err() && bad.probe("reader").is_err());
            assert!(!valid_path(&path) && !bad.accepts(&path));
        }
        for page in [dir, page] {
            let probe = page.probe_owner("reader", "7").unwrap();
            let advance = page.advance_owner("reader", "7").unwrap();
            for js in [&probe, &advance] {
                assert!(js.contains(RESULTS) && js.contains(&page.url().unwrap()));
                assert!(js.contains("!== expectedId"));
                for forbidden in [
                    ".click(",
                    "fetch(",
                    "dispatchEvent(",
                    "setTimeout(",
                    "document.cookie",
                ] {
                    assert!(!js.contains(forbidden));
                }
            }
            assert!(!probe.contains(".scrollTo("));
            assert_eq!(advance.matches(".scrollTo(").count(), 1);
        }
    }

    #[test]
    fn explicitly_empty_owned_directory_keeps_suggestions_separate() {
        let mut data = json!({
            "handle":"reader", "path":"/Reader/lists", "empty":true, "rows":[],
            "directory_suggestions":[
                {"kind":"List","title":"Visible","body":"7 members","path":"/i/lists/11"},
                {"kind":"List","title":"Duplicate","body":"","path":"/i/lists/11"},
                {"kind":"List","title":"External","body":"","path":"https://example.org/i/lists/12"},
                {"kind":"List","title":"Not a list","body":"","path":"/i/lists/0"},
                {"kind":"Post","title":"Wrong kind","body":"","path":"/writer/status/13"}
            ]
        });
        let read = |page: Page, data: &serde_json::Value| {
            page.parse_with_suggestions(&data.to_string(), "reader")
                .unwrap()
                .unwrap()
        };
        let (rows, suggestions) = read(Page::Lists, &data);
        assert!(rows.is_empty());
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].target, Target::List("11".into()));
        assert_eq!(suggestions[0].title, "Visible");
        assert!(
            Page::Lists
                .parse(&data.to_string(), "reader")
                .unwrap()
                .unwrap()
                .is_empty()
        );
        assert!(
            Page::Lists
                .parse_with_suggestions(&data.to_string(), "other")
                .is_err()
        );
        data["path"] = json!("/other/lists");
        assert!(
            Page::Lists
                .parse_with_suggestions(&data.to_string(), "reader")
                .is_err()
        );
        data["path"] = json!("/i/lists/14");
        assert!(read(Page::List("14".into()), &data).1.is_empty());
        data["path"] = json!("/search");
        assert!(
            read(Page::Search("a".into(), SearchTab::Lists), &data)
                .1
                .is_empty()
        );
        data["path"] = json!("/i/lists");
        data["empty"] = json!(false);
        data["rows"] = json!([{"kind":"List","title":"Owned","body":"","path":"/i/lists/15"}]);
        let (rows, suggestions) = read(Page::Lists, &data);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].target, Target::List("15".into()));
        assert!(suggestions.is_empty());
        assert!(
            !Page::Lists
                .advance_owner("reader", "7")
                .unwrap()
                .contains("directory_suggestions")
        );
    }

    #[test]
    fn list_directory_and_feed_do_not_inherit_other_targets() {
        let banner = "https://pbs.twimg.com/list_banner_img/123/picture?format=jpg&name=small";
        for bad in [
            "https://pbs.twimg.com/list_banner_img/123/picture?secret=1",
            "https://pbs.twimg.com/list_banner_img/123/../123/picture",
            "https://pbs.twimg.com/list_banner_img/001/foo",
            "https://pbs.twimg.com/list_banner_img/123/foo#preview",
            "https://pbs.twimg.com/list_banner_img/123/%2Fmedia",
            "https://pbs.twimg.com.evil.test/list_banner_img/123/foo",
            "https://pbs.twimg.com@evil.test/list_banner_img/123/foo",
            "https://pbs.twimg.com/media/image",
        ] {
            assert!(list_banner(bad).is_none());
        }
        let sample = |path: &str| {
            json!({"handle":"reader","path":path,"empty":false,"rows":[
            {"kind":"List","title":"Art","body":"12 members","path":"/i/lists/42","preview":banner},
            {"kind":"List","title":"Duplicate","body":"","path":"/i/lists/42"},
            {"kind":"List","title":"News","body":"","path":"/i/lists/43","preview":"https://pbs.twimg.com/media/123"},
            {"kind":"List","title":"Malformed","body":"","path":"/i/lists/99/private"},
            {"kind":"Post","title":"Person","body":"A post","path":"/person/status/47","preview":banner},
            {"kind":"Post","title":"Invalid","body":"","path":"/i/lists/55"},
            {"kind":"Person","title":"Person","body":"Description","path":"/person"},
            {"kind":"Trend","title":"Trend","body":"News"}
        ]}).to_string()
        };
        let directory = Page::Lists
            .parse(&sample("/i/lists"), "reader")
            .unwrap()
            .unwrap();
        assert_eq!(directory.len(), 2);
        assert_eq!(directory[0].target, Target::List("42".into()));
        assert_eq!(directory[0].body, "12 members");
        assert_eq!(directory[0].preview.as_deref(), Some(banner));
        assert!(directory[1].preview.is_none());
        let rows = Page::List("42".into())
            .parse(&sample("/i/lists/42"), "reader")
            .unwrap()
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].target, Target::Local("/person/status/47".into()));
        assert!(rows[0].preview.is_none());
    }

    #[test]
    fn destination_and_account_must_match() {
        let request = Page::Search("a &f=user #rust".into(), SearchTab::Latest);
        assert_eq!(
            request.url().unwrap(),
            "https://x.com/search?q=a+%26f%3Duser+%23rust&f=live"
        );
        assert!(request.probe("user'//").is_err());
        assert!(
            request
                .probe("reader")
                .unwrap()
                .contains("a+%26f%3Duser+%23rust")
        );
        let empty = r#"{"path":"/search","handle":"Reader","empty":true,"rows":[]}"#;
        assert!(request.parse(empty, "reader").unwrap().unwrap().is_empty());
        assert!(request.parse("null", "reader").unwrap().is_none());
        assert!(request.parse(empty, "other").is_err());
        assert!(request.parse("mismatch", "reader").is_err());
        assert!(Page::Explore.parse(empty, "reader").is_err());
        assert!(
            request
                .parse(&empty.replace("true", "false"), "reader")
                .is_err()
        );
        assert!(request.parse(&" ".repeat(262145), "reader").is_err());
        for path in [
            "/home",
            "/search-advanced",
            "/i/flow/login",
            "/explore/tabs/private",
            "/settings",
            "/messages",
        ] {
            assert!(!valid_path(path));
        }
    }

    #[test]
    fn read_and_page_share_account_and_query_guards() {
        let page = Page::Search("private #topic".into(), SearchTab::Latest);
        assert_eq!(page.probe("reader"), page.probe_owner("reader", ""));
        for (handle, id) in [
            ("", "1"),
            ("notifications", "1"),
            ("reader", "0"),
            ("reader", "01"),
            ("reader", "123456789012345678901"),
            ("reader", "7'"),
        ] {
            assert!(page.probe_owner(handle, id).is_err());
            assert!(page.advance_owner(handle, id).is_err());
        }
        let read = page.probe_owner("reader", "7").unwrap();
        let more = page.advance_owner("reader", "7").unwrap();
        for script in [&read, &more] {
            assert!(script.contains(RESULTS));
            assert!(
                script
                    .contains(r#"["reader","7","https://x.com/search?q=private+%23topic&f=live"]"#)
            );
            assert!(script.contains("actual.getAll(k).length > 1"));
            assert!(script.contains("!== expectedId"));
            for forbidden in [
                "fetch(",
                "dispatchEvent(",
                ".click(",
                "setInterval(",
                "setTimeout(",
                "localStorage",
                "document.cookie",
            ] {
                assert!(!script.contains(forbidden));
            }
        }
        assert!(!read.contains(".scrollTo("));
        assert_eq!(more.matches(".scrollTo(").count(), 1);
        assert!(!more.contains("JSON.stringify"));
        assert!(
            !page
                .parse("mismatch", "reader")
                .unwrap_err()
                .contains("private")
        );
    }

    #[test]
    fn mixed_results_respect_each_tab_and_keep_first_visible_target() {
        let data = json!({"path":"/search", "handle":"reader", "empty":false,"rows":[
            {"kind":"Trend","title":"#Rust","body":"Trending"},
            {"kind":"Person","title":"Writer","body":"Author","path":"/Writer"},
            {"kind":"Person","title":"Duplicate","body":"Other","path":"/writer"},
            {"kind":"Post","title":"Writer","body":"New","path":"/writer/status/1"},
            {"kind":"Post","title":"Writer","body":"Photo","path":"/writer/status/2",
             "preview":"https://pbs.twimg.com/media/photo?name=thumb"},
            {"kind":"Post","title":"Duplicate","body":"Copy","path":"/Writer/status/2"},
            {"kind":"List","title":"Readers","body":"Members","path":"/i/lists/22"}
        ]})
        .to_string();
        let titles = |tab| {
            Page::Search("topic".into(), tab)
                .parse(&data, "reader")
                .unwrap()
                .unwrap()
                .into_iter()
                .map(|row| row.body)
                .collect::<Vec<_>>()
        };
        assert_eq!(titles(SearchTab::Top), ["Author", "New", "Photo"]);
        assert_eq!(titles(SearchTab::Latest), ["New", "Photo"]);
        assert_eq!(titles(SearchTab::Media), ["Photo"]);
        assert_eq!(titles(SearchTab::People), ["Author"]);
        assert_eq!(titles(SearchTab::Lists), ["Members"]);
        let page = Page::Search("topic".into(), SearchTab::Top);
        assert!(
            page.parse(&data.replace("false", "true"), "reader")
                .is_err()
        );
    }

    #[test]
    fn returns_only_local_actions_and_public_preview_images() {
        let data = json!({"path":"/explore", "handle":"reader", "empty":false,"rows":[
            {"kind":"Trend","title":"#Rust","body":"Trending"},
            {"kind":"Person","title":"Writer","body":"Native apps","path":"/writer",
             "avatar":"https://pbs.twimg.com/profile_images/1/photo.jpg"},
            {"kind":"Post","title":"Author","body":"A post","path":"/author/status/42",
             "preview":"https://pbs.twimg.com/media/photo?name=thumb","avatar":"https://pbs.twimg.com.evil.test/profile_images/a"},
            {"kind":"Post","title":"Duplicate","body":"Ignored","path":"/author/status/42"},
            {"kind":"Person","title":"Bad","body":"","path":"/account/access"},
            {"kind":"Person","title":"Bad","body":"","path":"/notifications"},
            {"kind":"Post","title":"Bad","body":"","path":"https://example.org"},
            {"kind":"List","title":"Bad","body":"","path":"/i/lists/12?as=someone"}
        ]});
        let result = Page::Explore
            .parse(&data.to_string(), "reader")
            .unwrap()
            .unwrap();
        assert_eq!(result.len(), 3);
        assert_eq!(result[0].target, Target::Topic("#Rust".into()));
        assert_eq!(result[1].target, Target::Local("/writer".into()));
        assert!(result[1].author.as_ref().unwrap().avatar.is_some());
        assert_eq!(result[2].target, Target::Local("/author/status/42".into()));
        assert!(result[2].author.as_ref().unwrap().avatar.is_none());
        assert!(result[2].preview.is_some());
        assert!(
            image(
                Some("https://pbs.twimg.com/media/photo?secret=1".into()),
                false
            )
            .is_none()
        );
    }
}
