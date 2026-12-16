//! In-memory recommendations supplied by the existing signed-in Home read.
//! A trend can open only a search for its visible title. A recommendation
//! identifies a profile, with no follow command or link passed through.
use crate::account::{profile_image, valid_handle};
use crate::discover::{Card, Kind, Page, Target};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sidebar {
    pub trends: Vec<Trend>,
    pub suggestions: Vec<Suggestion>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trend {
    pub title: String,
    pub category: Option<String>,
    pub posts: Option<String>,
    pub query: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub handle: String,
    pub name: String,
    pub avatar: Option<String>,
    pub verified: bool,
}

fn field(value: &Value, max: usize) -> Option<&str> {
    checked_text(value.as_str()?, max)
}

fn checked_text(text: &str, max: usize) -> Option<&str> {
    (!text.is_empty() && text == text.trim() && text.chars().count() <= max
        && !text.chars().any(|c| c.is_control()
            || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}' | '\u{feff}')))
        .then_some(text)
}

fn topic(title: &str) -> bool {
    !title.starts_with(['/', '@']) && !title.contains("://")
}

impl Sidebar {
    /// Reuse only the requested directory or trends list. Private searches,
    /// post authors and result descriptions never become Home recommendations.
    pub fn from_directory(page: &Page, rows: &[Card], owner: &str) -> Self {
        let mut result = Self::default();
        for card in rows.iter().take(32) {
            let Some(title) = checked_text(&card.title, 100) else {
                continue;
            };
            match (page, &card.kind, &card.target) {
                (Page::Trending, Kind::Trend, Target::Topic(query))
                    if query == title
                        && topic(title)
                        && !result
                            .trends
                            .iter()
                            .any(|t| t.query.eq_ignore_ascii_case(title)) =>
                {
                    result.trends.push(Trend {
                        title: title.to_owned(),
                        query: query.clone(),
                        category: None,
                        posts: None,
                    });
                    if result.trends.len() == 6 {
                        break;
                    }
                }
                (Page::People, Kind::Person, Target::Local(path)) => {
                    let Some(person) = &card.author else { continue };
                    let handle = &person.handle;
                    if path.strip_prefix('/') != Some(handle)
                        || !valid_handle(handle)
                        || handle.eq_ignore_ascii_case(owner)
                        || title != person.name
                        || result
                            .suggestions
                            .iter()
                            .any(|p| p.handle.eq_ignore_ascii_case(handle))
                    {
                        continue;
                    }
                    result.suggestions.push(Suggestion {
                        handle: handle.clone(),
                        name: title.to_owned(),
                        avatar: person
                            .avatar
                            .as_deref()
                            .filter(|s| profile_image(s))
                            .map(str::to_owned),
                        verified: person.verified,
                    });
                    if result.suggestions.len() == 3 {
                        break;
                    }
                }
                _ => (),
            }
        }
        result
    }
}

pub(crate) fn parse(value: &Value, owner: &str) -> Sidebar {
    let mut result = Sidebar::default();
    let rows = |key: &str| value[key].as_array().into_iter().flatten().take(16);
    for row in rows("trends") {
        let Some(title) = field(&row["title"], 100) else {
            continue;
        };
        if !topic(title)
            || result
                .trends
                .iter()
                .any(|t| t.title.eq_ignore_ascii_case(title))
        {
            continue;
        }
        result.trends.push(Trend {
            title: title.into(),
            query: title.into(),
            category: field(&row["category"], 80).map(str::to_owned),
            posts: field(&row["posts"], 48)
                .filter(|s| s.starts_with(|c: char| c.is_ascii_digit()))
                .map(str::to_owned),
        });
        if result.trends.len() == 6 {
            break;
        }
    }
    for row in rows("suggestions") {
        let Some(handle) = row["handle"].as_str().filter(|s| valid_handle(s)) else {
            continue;
        };
        if handle.eq_ignore_ascii_case(owner)
            || result
                .suggestions
                .iter()
                .any(|s| s.handle.eq_ignore_ascii_case(handle))
        {
            continue;
        }
        let Some(name) = field(&row["name"], 100) else {
            continue;
        };
        result.suggestions.push(Suggestion {
            handle: handle.to_owned(),
            name: name.to_owned(),
            avatar: row["avatar"]
                .as_str()
                .filter(|s| profile_image(s))
                .map(str::to_owned),
            verified: row["verified"] == true,
        });
        if result.suggestions.len() == 3 {
            break;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::parse_snapshot;
    use serde_json::json;

    #[test]
    fn only_requested_directory_rows_are_eligible() {
        let raw = json!({"handle":"reader","empty":false,"path":"/explore/tabs/trending","rows":[
            {"kind":"Trend","title":"#Rust","body":"News"},
            {"kind":"Trend","title":"https://example.org","body":"External"},
            {"kind":"Person","title":"Sam","body":"Description","path":"/Sam"},
            {"kind":"Person","title":"Reader","body":"Self","path":"/reader"},
            {"kind":"Post","title":"Post","body":"Details","path":"/other/status/9"}
        ]});
        let cards = Page::Trending
            .parse(&raw.to_string(), "reader")
            .unwrap()
            .unwrap();
        let results = Sidebar::from_directory(&Page::Trending, &cards, "reader");
        assert_eq!(results.trends.len(), 1);
        assert_eq!(results.trends[0].query, "#Rust");
        assert!(results.suggestions.is_empty());
        let people = Sidebar::from_directory(&Page::People, &cards, "reader");
        assert_eq!(people.suggestions.len(), 1);
        assert_eq!(people.suggestions[0].handle, "Sam");
        assert!(people.trends.is_empty());
        let search = Page::Search("private".into(), crate::actions::SearchTab::People);
        for page in [search, Page::Explore] {
            assert_eq!(
                Sidebar::from_directory(&page, &cards, "reader"),
                Sidebar::default()
            );
        }
    }

    fn read(path: &str, sidebar: Value) -> Sidebar {
        let sample = json!({
            "path":path,
            "account":{"handle":"Reader"},
            "posts":[],
            "sidebar":sidebar
        });
        parse_snapshot(&sample.to_string()).unwrap().sidebar
    }

    #[test]
    fn recommendations_are_optional_and_home_only() {
        let sidebar = json!({
            "trends":[{"title":"#Rust","category":"Technology · Trending","posts":"2,301 posts"}],
            "suggestions":[{"name":"Someone","handle":"sam","verified":true,
                "avatar":"https://pbs.twimg.com/profile_images/55/sam_normal.jpg"}]
        });
        for path in [
            "/i/bookmarks",
            "/notifications/mentions",
            "/sam",
            "/sam/status/42",
        ] {
            assert_eq!(read(path, sidebar.clone()), Sidebar::default());
        }
        assert_eq!(read("/home", Value::Null), Sidebar::default());
        assert_eq!(
            read("/home", json!({"trends":true,"suggestions":"hidden"})),
            Sidebar::default()
        );
        let parsed = read("/home", sidebar);
        let topic = &parsed.trends[0];
        assert_eq!(topic.query, "#Rust");
        assert_eq!(topic.category.as_deref(), Some("Technology · Trending"));
        assert_eq!(topic.posts.as_deref(), Some("2,301 posts"));
        let person = &parsed.suggestions[0];
        assert!(person.verified && person.avatar.is_some());
    }

    #[test]
    fn a_topic_opens_only_the_visible_label_and_never_a_supplied_url() {
        let result = read(
            "/home",
            json!({"trends":[
                {"title":"R&D 🚀","query":"other query","path":"https://example.org"},
                {"title":"r&d 🚀"}, {"title":"https://example.org"}, {"title":"/messages"},
                {"title":"hidden\nsuffix"}, {"title":"hidden\u{202e}suffix"}, {"title":" "},
                {"title":"a".repeat(101)}, {"title":"🧑🏽‍💻","posts":"sponsored","category":"foo\nbar"}
            ]}),
        );
        assert_eq!(result.trends.len(), 2);
        assert_eq!(result.trends[0].query, "R&D 🚀");
        assert_eq!(result.trends[1].title, "🧑🏽‍💻");
        assert!(result.trends[1].posts.is_none() && result.trends[1].category.is_none());
    }

    #[test]
    fn skip_self_reserved_paths_ambiguous_names_and_external_images() {
        let result = read(
            "/home",
            json!({"suggestions":[
                {"handle":"READER","name":"Reader"}, {"handle":"home","name":"Home"},
                {"handle":"i","name":"Invalid"}, {"handle":"Sam/status/42","name":"Other"},
                {"handle":"Pat","name":"Over\u{2067}ride"}, {"handle":"jan","name":"J".repeat(101)},
                {"handle":"Sam","name":"Sam","avatar":"https://pbs.twimg.com@example.org/profile_images/88/s.jpg","verified":"true"},
                {"handle":"sam","name":"Duplicate","verified":true},
                {"handle":"Kai","name":"Kai","avatar":"https://pbs.twimg.com/profile_images/13/../s.jpg"},
                {"handle":"Jo","name":"Jo","avatar":"https://pbs.twimg.com/profile_images/44/file.jpg?t=client"}
            ]}),
        );
        assert_eq!(result.suggestions.len(), 3);
        assert_eq!(result.suggestions[0].handle, "Sam");
        assert!(
            result
                .suggestions
                .iter()
                .all(|p| p.avatar.is_none() && !p.verified)
        );
    }

    #[test]
    fn the_sidebar_stays_small_and_preserves_the_order_on_home() {
        let rows: Vec<_> = (0..25).map(|n| json!({
            "title":format!("Topic {n}"), "name":format!("Person {n}"), "handle":format!("user{n}")
        })).collect();
        let result = read("/home", json!({"trends":rows,"suggestions":rows}));
        assert_eq!(result.trends.len(), 6);
        assert_eq!(result.trends[5].query, "Topic 5");
        assert_eq!(result.suggestions.len(), 3);
        assert_eq!(result.suggestions[2].handle, "user2");
    }
}
