//! One explicitly requested, visible Followers or Following page. These
//! snapshots are not a complete social graph and are never fetched here.
use crate::Author;
pub use crate::inbox::OWNER_CHANGED;
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Followers,
    Following,
}

impl Kind {
    fn slug(self) -> &'static str {
        match self {
            Self::Followers => "followers",
            Self::Following => "following",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Person {
    pub author: Author,
    pub bio: Option<String>,
    pub follows_you: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Page {
    handle: String,
    kind: Kind,
}

fn valid_handle(handle: &str) -> bool {
    !handle.contains('/')
        && !handle.eq_ignore_ascii_case("home")
        && crate::account::valid_path(&format!("/{handle}"))
}

fn destination(path: &str) -> Option<(&str, Kind)> {
    let (handle, list) = path.strip_prefix('/')?.split_once('/')?;
    let kind = match list {
        "followers" => Kind::Followers,
        "following" => Kind::Following,
        _ => return None,
    };
    valid_handle(handle).then_some((handle, kind))
}

pub fn valid_path(path: &str) -> bool {
    destination(path).is_some()
}

impl Page {
    pub fn new(handle: &str, kind: Kind) -> Result<Self, String> {
        if !valid_handle(handle) {
            return Err("Choose a valid X profile.".into());
        }
        Ok(Self {
            handle: handle.into(),
            kind,
        })
    }

    pub fn handle(&self) -> &str {
        &self.handle
    }
    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn url(&self) -> Result<String, String> {
        Ok(format!(
            "https://x.com/{}/{}",
            self.handle,
            self.kind.slug()
        ))
    }

    pub fn accepts(&self, path: &str) -> bool {
        destination(path)
            .is_some_and(|(who, kind)| kind == self.kind && who.eq_ignore_ascii_case(&self.handle))
    }

    /// One observation in the isolated primary WebKit frame.
    pub fn probe_owner(&self, handle: &str, id: &str) -> Result<String, String> {
        self.guarded(handle, id, PROBE)
    }

    /// One overlapping foreground scroll, with the same guard as a read.
    /// Returns moved, end, pending, mismatch or null. Never initiates a read.
    pub fn advance_owner(&self, handle: &str, id: &str) -> Result<String, String> {
        self.guarded(handle, id, ADVANCE)
    }

    fn guarded(&self, handle: &str, id: &str, operation: &str) -> Result<String, String> {
        if !valid_handle(handle)
            || id.starts_with('0')
            || id.len() > 20
            || !id.bytes().all(|c| c.is_ascii_digit())
        {
            return Err(OWNER_CHANGED.into());
        }
        let args = serde_json::json!([handle, id, self.handle, self.kind.slug()]);
        Ok(format!(
            "((expected,expectedId,profile,kind) => {{\n{LIST}\n{operation}\n}})(...{args})"
        ))
    }

    pub fn parse(&self, raw: &str, handle: &str) -> Result<Option<Vec<Person>>, String> {
        const INVALID: &str = "Couldn’t read this list. Try refreshing.";
        if !valid_handle(handle) || raw == "mismatch" {
            return Err(OWNER_CHANGED.into());
        }
        if raw == "null" {
            return Ok(None);
        }
        if raw.len() > 192 * 1024 {
            return Err(INVALID.into());
        }
        let wire: Wire = serde_json::from_str(raw).map_err(|_| INVALID)?;
        if !wire.handle.eq_ignore_ascii_case(handle) {
            return Err(OWNER_CHANGED.into());
        }
        if !self.accepts(&wire.path) || wire.rows.len() > 32 || wire.rows.is_empty() != wire.empty {
            return Err(INVALID.into());
        }
        let mut seen = HashSet::new();
        let mut people = Vec::with_capacity(wire.rows.len());
        for row in wire.rows {
            if !valid_handle(&row.handle)
                || row.handle.eq_ignore_ascii_case(&self.handle)
                || row.name.chars().count() > 128
                || row
                    .bio
                    .as_ref()
                    .is_some_and(|bio| bio.chars().count() > 512)
            {
                continue;
            }
            let name = clean(&row.name);
            if name.is_empty() || !seen.insert(row.handle.to_ascii_lowercase()) {
                continue;
            }
            people.push(Person {
                author: Author {
                    id: String::new(),
                    handle: row.handle,
                    name,
                    verified: row.verified,
                    avatar: row.avatar.filter(|url| avatar(url)),
                },
                bio: row.bio.map(|s| clean(&s)).filter(|s| !s.is_empty()),
                follows_you: row.follows_you,
            });
        }
        if people.is_empty() && !wire.empty {
            return Err(INVALID.into());
        }
        Ok(Some(people))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    path: String,
    handle: String,
    empty: bool,
    rows: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    handle: String,
    name: String,
    bio: Option<String>,
    avatar: Option<String>,
    #[serde(default)]
    verified: bool,
    #[serde(default)]
    follows_you: bool,
}

fn clean(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(
            |c: char| {
                c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            },
            "",
        )
}

fn avatar(raw: &str) -> bool {
    let Some((id, file)) = raw
        .strip_prefix("https://pbs.twimg.com/profile_images/")
        .and_then(|s| s.split_once('/'))
    else {
        return false;
    };
    raw.len() <= 2048
        && (1..=20).contains(&id.len())
        && !id.starts_with('0')
        && id.bytes().all(|c| c.is_ascii_digit())
        && file.split('?').next().is_some_and(|file| {
            file.split('.').all(|piece| {
                !piece.is_empty()
                    && piece
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
            })
        })
        && reqwest::Url::parse(raw).is_ok_and(|url| {
            url.as_str() == raw
                && url.fragment().is_none()
                && url.query_pairs().all(|(k, v)| {
                    matches!(k.as_ref(), "name" | "format")
                        && (1..=32).contains(&v.len())
                        && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                })
        })
}

// Discovery and connections use identical viewport clipping and owner
// checks. Only the selected relationship list is a valid scroll boundary.
const LIST: &str = concat!(
    r#"
if (window.top !== window || location.origin !== 'https://x.com' || location.search || location.hash) return 'null';
const path = location.pathname;
if (!path.endsWith('/' + kind) || path.toLowerCase() !== '/' + profile.toLowerCase() + '/' + kind) return 'null';
"#,
    include_str!("owner.js"),
    include_str!("emoji.js"),
    include_str!("discover/column.js"),
    include_str!("connections/list.js"),
);

const PROBE: &str = r#"
if (failed || !rows.length && (loading || !empty)) return 'null';
return JSON.stringify({path,handle,empty,rows});
"#;

const ADVANCE: &str = concat!(
    "if (boundary && rows.length && !failed && !loading) return 'end';\nreturn (main => {\n",
    include_str!("discover/advance.js"),
    "\n})(area);"
);

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn destinations_are_exact_and_verified_only_is_not_all_followers() {
        let page = Page::new("Writer", Kind::Followers).unwrap();
        assert_eq!(page.url().unwrap(), "https://x.com/Writer/followers");
        assert!(page.accepts("/WRITER/followers"));
        assert!(!page.accepts("/writer/following"));
        assert!(!page.accepts("/other/followers"));
        assert!(valid_path("/reader/following"));
        for bad in [
            "",
            "i",
            "@reader",
            "home",
            "settings",
            "writer/followers",
            "writer?tab=bad",
            "writer's",
            "x".repeat(16).as_str(),
        ] {
            assert!(Page::new(bad, Kind::Following).is_err());
            assert!(page.probe_owner(bad, "").is_err());
        }
        for bad in [
            "/writer/verified_followers",
            "/writer/followers_you_follow",
            "/writer/Followers",
            "/writer/followers/",
            "/writer/followers?tab=all",
            "//writer/following",
            "/i/following",
            "/home/followers",
            "/writer/status/4/followers",
        ] {
            assert!(!valid_path(bad));
            assert!(!page.accepts(bad));
        }
    }

    #[test]
    fn scrolling_is_one_explicit_operation_with_the_same_owner_guard() {
        let page = Page::new("writer", Kind::Following).unwrap();
        for id in ["0", "02", "1'/", "123456789012345678901"] {
            assert!(page.probe_owner("reader", id).is_err());
            assert!(page.advance_owner("reader", id).is_err());
        }
        let read = page.probe_owner("reader", "7").unwrap();
        let more = page.advance_owner("reader", "7").unwrap();
        assert!(!read.contains(".scrollTo("));
        assert_eq!(more.matches(".scrollTo(").count(), 1);
        for script in [&read, &more] {
            assert!(script.contains(LIST));
            assert!(script.contains(r#"["reader","7","writer","following"]"#));
            for bad in [
                "fetch(",
                ".click(",
                "XMLHttpRequest",
                "document.cookie",
                "localStorage",
                "sessionStorage",
                "globalThis",
                "setTimeout(",
                "setInterval(",
                "dispatchEvent(",
            ] {
                assert!(!script.contains(bad));
            }
        }
    }

    #[test]
    fn visible_cards_keep_order_reject_duplicate_handles_and_contain_urls() {
        let page = Page::new("writer", Kind::Following).unwrap();
        let sample = json!({"handle":"Reader","path":"/Writer/following","empty":false,"rows":[
            {"handle":"Lee","name":"Lee 🏳️‍🌈","bio":"One\nbio","avatar":"https://pbs.twimg.com/profile_images/123/user.png?name=small","verified":true,"follows_you":true},
            {"handle":"lee","name":"Duplicate"},
            {"handle":"reader","name":"Reader","avatar":"https://pbs.twimg.com/profile_images/123/name.png?key=private"},
            {"handle":"writer","name":"The viewed profile"},
            {"handle":"home","name":"Reserved"},
            {"handle":"other","name":"Too long","bio":"a".repeat(513)}
        ]});
        let rows = page.parse(&sample.to_string(), "reader").unwrap().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].author.handle, "Lee");
        assert_eq!(rows[0].author.name, "Lee 🏳️‍🌈");
        assert_eq!(rows[0].bio.as_deref(), Some("One bio"));
        assert!(rows[0].author.verified && rows[0].follows_you && rows[0].author.avatar.is_some());
        assert!(rows[1].author.avatar.is_none() && rows[1].author.id.is_empty());
        for bad in [
            "https://pbs.twimg.com.evil.invalid/profile_images/123/a.jpg",
            "https://pbs.twimg.com/profile_images/123/../a.jpg",
            "https://pbs.twimg.com/media/123/a.jpg",
            "https://pbs.twimg.com/profile_images/123/a.jpg#x",
        ] {
            assert!(!avatar(bad));
        }
    }

    #[test]
    fn separates_stale_loading_and_empty_results_without_leaking_data() {
        let page = Page::new("writer", Kind::Followers).unwrap();
        let mut empty =
            json!({"handle":"reader","path":"/writer/followers","empty":true,"rows":[]});
        assert!(
            page.parse(&empty.to_string(), "reader")
                .unwrap()
                .unwrap()
                .is_empty()
        );
        assert!(page.parse("null", "reader").unwrap().is_none());
        assert_eq!(page.parse("mismatch", "reader").unwrap_err(), OWNER_CHANGED);
        assert_eq!(
            page.parse(&empty.to_string(), "other").unwrap_err(),
            OWNER_CHANGED
        );
        empty["path"] = json!("/writer/following");
        assert!(page.parse(&empty.to_string(), "reader").is_err());
        empty["path"] = json!("/writer/followers");
        empty["empty"] = json!(false);
        assert!(page.parse(&empty.to_string(), "reader").is_err());
        empty["rows"] = json!(vec![json!({"handle":"sam","name":"sensitive"}); 33]);
        assert!(
            !page
                .parse(&empty.to_string(), "reader")
                .unwrap_err()
                .contains("sensitive")
        );
    }
}
