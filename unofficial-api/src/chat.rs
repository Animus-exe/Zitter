//! Separate readers for the chat list and a single user-selected conversation.
//! Neither observer navigates, unlocks a device, submits input or sends text.
//! Direct text controls are separate, opt-in foreground operations.
use chrono::{DateTime, Utc};
use serde::Deserialize;
use zeroize::Zeroize;

mod send;
pub use send::{MessageStep, is_direct, message_script};

// Deliberately no Debug or Serialize for the personal information here.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conversation {
    pub route: String,
    pub name: String,
    pub preview: String,
    pub time: Option<DateTime<Utc>>,
    pub unread: bool,
}

impl Drop for Conversation {
    fn drop(&mut self) {
        self.route.zeroize();
        self.name.zeroize();
        self.preview.zeroize();
    }
}

pub struct Snapshot {
    pub rows: Vec<Conversation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub sender: String,
    pub text: String,
    pub mine: bool,
    pub time: Option<DateTime<Utc>>,
}

impl Drop for Message {
    fn drop(&mut self) {
        self.sender.zeroize();
        self.text.zeroize();
    }
}

pub struct Transcript {
    pub rows: Vec<Message>,
}

pub fn is_inbox(path: &str) -> bool {
    matches!(path, "/i/chat" | "/i/chat/" | "/messages" | "/messages/")
}

/// X can redirect the whole inbox to its passcode screen. Recognizing
/// this path is a stop condition only. Never run any observer on it.
pub fn is_passcode(path: &str) -> bool {
    matches!(
        path,
        "/i/chat/pin" | "/i/chat/pin/" | "/i/chat/pin/recovery" | "/i/chat/pin/recovery/"
    )
}

/// Accept only a direct chat path. No requests, settings, arbitrary URLs,
/// percent escapes, parameters, fragments or nested paths.
pub fn is_conversation(path: &str) -> bool {
    conversation_id(path).is_some()
}

fn conversation_id(path: &str) -> Option<&str> {
    let clean = path.strip_suffix('/').unwrap_or(path);
    let id = clean
        .strip_prefix("/i/chat/")
        .or_else(|| clean.strip_prefix("/messages/"))?;
    let ok = match id.split_once('-') {
        Some((first, second)) => valid_id(first) && valid_id(second),
        None => valid_id(id),
    };
    ok.then_some(id)
}

fn valid_id(s: &str) -> bool {
    (1..=20).contains(&s.len()) && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit())
}

fn valid_handle(handle: &str) -> bool {
    !handle.contains('/')
        && !handle.eq_ignore_ascii_case("home")
        && crate::account::valid_path(&format!("/{handle}"))
}

/// Run only in an isolated main frame. Both the observer and the parser
/// independently enforce the requested account and route.
pub fn probe(expected_handle: &str) -> String {
    inbox_probe(expected_handle, "")
}

pub fn inbox_probe(handle: &str, account_id: &str) -> String {
    script(handle, account_id, "", include_str!("chat/inbox.js"))
}

/// Only use a validated local route supplied by an inbox preview.
pub fn conversation_probe(handle: &str, account_id: &str, route: &str) -> String {
    if !is_conversation(route) {
        return "'null'".into();
    }
    script(
        handle,
        account_id,
        route,
        concat!(
            include_str!("chat/log.js"),
            include_str!("chat/messages.js")
        ),
    )
}

fn script(handle: &str, id: &str, route: &str, observer: &str) -> String {
    if !valid_handle(handle) || !id.is_empty() && !valid_id(id) {
        return "'null'".into();
    }
    let expected = serde_json::json!({"handle":handle, "id":id, "route":route});
    [
        "(expected => {\n",
        include_str!("owner.js"),
        include_str!("emoji.js"),
        include_str!("rich_text.js"),
        include_str!("chat/guard.js"),
        observer,
        "\n})(",
        &expected.to_string(),
        ")",
    ]
    .concat()
}

const INVALID: &str = "X didn’t share readable chat text. Try refreshing.";
const MISMATCH: &str = "Your X account changed. Sign in again to see your chats.";
const CHANGED: &str = "This chat changed. Go back and refresh the list.";

fn printable(c: char) -> bool {
    !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn parse<T: serde::de::DeserializeOwned>(
    input: &str,
    expected_handle: &str,
    route: Option<&str>,
) -> Result<Option<Vec<T>>, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Wire<T> {
        path: String,
        handle: String,
        empty: bool,
        rows: Vec<T>,
    }

    if !valid_handle(expected_handle) || input == "mismatch" {
        return Err(MISMATCH.into());
    }
    if input == "changed" || route.is_some_and(|path| !is_conversation(path)) {
        return Err(CHANGED.into());
    }
    let limit = if route.is_some() {
        320 * 1024
    } else {
        96 * 1024
    };
    match input {
        "null" => return Ok(None),
        "locked" => {
            return Err(
                "X requires verification to open Chat. This version can’t enter a PIN.".into(),
            );
        }
        "blocked" => {
            return Err(
                "A prompt on X is blocking Chat. Try again after the prompt is resolved.".into(),
            );
        }
        _ if input.len() > limit => return Err(INVALID.into()),
        _ => {}
    }
    let data: Wire<T> = serde_json::from_str(input).map_err(|_| INVALID)?;
    if !data.handle.eq_ignore_ascii_case(expected_handle) {
        return Err(MISMATCH.into());
    }
    let correct_path = match route {
        None => is_inbox(&data.path),
        Some(path) => data.path == path,
    };
    if !correct_path || data.rows.len() > 32 || data.rows.is_empty() != data.empty {
        return Err(INVALID.into());
    }
    Ok(Some(data.rows))
}

/// None indicates an incomplete, unverified or unsupported inbox. Only a
/// positive empty-state marker counts as a successfully loaded empty list.
pub fn parse_snapshot(input: &str, expected_handle: &str) -> Result<Option<Snapshot>, String> {
    let Some(mut rows) = parse::<Conversation>(input, expected_handle, None)? else {
        return Ok(None);
    };
    let mut seen = std::collections::HashSet::new();
    for row in &mut rows {
        row.name.retain(printable);
        row.preview.retain(printable);
        if row.name.trim().is_empty()
            || row.name.chars().count() > 96
            || row.preview.chars().count() > 420
            || !seen.insert(conversation_id(&row.route).ok_or(INVALID)?)
        {
            return Err(INVALID.into());
        }
    }
    Ok(Some(Snapshot { rows }))
}

pub fn parse_conversation(
    input: &str,
    handle: &str,
    route: &str,
) -> Result<Option<Transcript>, String> {
    let Some(mut rows) = parse::<Message>(input, handle, Some(route))? else {
        return Ok(None);
    };
    for row in &mut rows {
        row.sender.retain(printable);
        row.text.retain(|c| c == '\n' || printable(c));
        if row.sender.chars().count() > 96
            || row.text.trim().is_empty()
            || row.text.chars().count() > 2048
        {
            return Err(INVALID.into());
        }
    }
    Ok(Some(Transcript { rows }))
}

/// Synthetic page for the offline WebKit fixture, never loaded from X.
#[doc(hidden)]
pub const FIXTURE: &str = r#"
<meta charset="UTF-8">
<nav>
  <a href="/home">Home</a><a href="/notifications">Notifications</a>
  <a href="/reader" aria-label="Profile">Me</a>
</nav>
<main>
  <a href="/i/chat/100-200" style="display:block">
    <div>Rae</div><div>Test preview</div>
    <time datetime="2026-05-01T01:02:03Z">1h</time>
    <span aria-label="Unread">•</span><span hidden>Hidden text</span>
  </a>
  <a href="/messages/202" style="display:block"><div>Studio</div><div>Another preview</div></a>
  <a href="/messages/202">Duplicate</a>
  <a href="/i/chat/requests">Message requests</a>
  <a href="https://example.org/i/chat/777">External</a>
  <a hidden href="/messages/777">Invisible</a>
  <div role="log"><a href="/messages/888">Conversation content</a></div>
</main>
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn sample() -> Value {
        json!({"handle":"Reader","path":"/i/chat","empty":false,
               "rows":[{"route":"/i/chat/100-200","name":"Rae","preview":"Test preview","time":"2026-05-01T01:02:03Z","unread":true}]})
    }

    #[test]
    fn accepts_only_the_signed_in_inbox_and_keeps_errors_private() {
        let mut data = sample();
        for page in ["/i/chat", "/messages", "/messages/"] {
            data["path"] = json!(page);
            let rows = parse_snapshot(&data.to_string(), "reader")
                .unwrap()
                .unwrap()
                .rows;
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].name, "Rae");
            assert!(rows[0].unread && rows[0].time.is_some());
        }
        for page in [
            "/i/chat/1-2",
            "/i/chat/requests",
            "/messages/3",
            "/home",
            "/settings",
        ] {
            data["path"] = json!(page);
            assert!(parse_snapshot(&data.to_string(), "reader").is_err());
        }
        let raw = sample().to_string();
        let error = parse_snapshot(&raw, "other").err().unwrap();
        assert!(!error.contains("Rae") && !error.contains("preview"));
        for bad in ["", "home", "reader/status/5", "foo'+alert('"] {
            assert_eq!(probe(bad), "'null'");
            assert!(parse_snapshot(&raw, bad).is_err());
        }
    }

    #[test]
    fn distinguishes_empty_locked_loading_and_unsupported_content() {
        assert!(parse_snapshot("null", "reader").unwrap().is_none());
        let locked = parse_snapshot("locked", "reader").err().unwrap();
        let blocked = parse_snapshot("blocked", "reader").err().unwrap();
        assert!(locked.contains("PIN") && !blocked.contains("PIN"));
        assert!(parse_snapshot("mismatch", "reader").is_err());
        let mut data = sample();
        data["rows"] = json!([]);
        assert!(parse_snapshot(&data.to_string(), "reader").is_err());
        data["empty"] = json!(true);
        assert!(
            parse_snapshot(&data.to_string(), "reader")
                .unwrap()
                .unwrap()
                .rows
                .is_empty()
        );
    }

    #[test]
    fn rejects_extra_fields_bad_labels_and_large_inboxes() {
        for (key, value) in [
            ("url", "https://example.org/".to_owned()),
            ("id", "1234".to_owned()),
            ("name", "\u{202e}".to_owned()),
            ("name", "X".repeat(97)),
            ("preview", "🧪".repeat(421)),
        ] {
            let mut data = sample();
            data["rows"][0][key] = json!(value);
            assert!(parse_snapshot(&data.to_string(), "reader").is_err());
        }
        let mut data = sample();
        data["rows"] = json!(vec![data["rows"][0].clone(); 33]);
        assert!(parse_snapshot(&data.to_string(), "reader").is_err());
    }

    #[test]
    fn passcode_recovery_is_never_a_readable_inbox_or_recipient() {
        for path in [
            "/i/chat/pin",
            "/i/chat/pin/",
            "/i/chat/pin/recovery",
            "/i/chat/pin/recovery/",
        ] {
            assert!(is_passcode(path));
            assert!(!is_inbox(path) && !is_conversation(path) && !is_direct(path, "100"));
            assert_eq!(conversation_probe("reader", "100", path), "'null'");
            assert!(
                message_script("reader", "100", path, "Rae", "Hello", MessageStep::Prepare)
                    .is_err()
            );
        }
        for path in [
            "/i/chat",
            "/messages",
            "/i/chat/100-200",
            "/i/chat/pinned",
            "/i/chat/pin/recovery/12",
            "/messages/14/pin",
        ] {
            assert!(!is_passcode(path));
        }
    }

    #[test]
    fn requires_a_unique_local_conversation_link() {
        for route in ["/i/chat/13", "/messages/31-42", "/messages/1/"] {
            assert!(is_conversation(route));
            let mut data = sample();
            data["rows"][0]["route"] = json!(route);
            assert!(parse_snapshot(&data.to_string(), "reader").is_ok());
        }
        for route in [
            "https://x.com/i/chat/12",
            "/i/chat",
            "/i/chat/new",
            "/messages/requests",
            "/messages/13#123",
            "/messages/13?q",
            "/messages/1//",
            "/i/chat/1/2",
            "/i/chat/1-2-3",
            "/i/chat/0",
            "/i/chat/012",
            "/messages/1-",
            "/i/chat/214748364721474836472",
            "/i/chat/%2f",
            "/i/chat/1\n",
        ] {
            assert!(!is_conversation(route));
            assert_eq!(conversation_probe("reader", "", route), "'null'");
            let mut data = sample();
            data["rows"][0]["route"] = json!(route);
            assert!(parse_snapshot(&data.to_string(), "reader").is_err());
        }
        let mut data = sample();
        let mut other = data["rows"][0].clone();
        other["route"] = json!("/messages/100-200/");
        data["rows"].as_array_mut().unwrap().push(other);
        assert!(parse_snapshot(&data.to_string(), "reader").is_err());
        assert_eq!(conversation_probe("reader", "foo", "/i/chat/1"), "'null'");
    }

    #[test]
    fn transcript_must_match_the_requested_account_route_and_shape() {
        let route = "/i/chat/100-200";
        let row = json!({"sender":"Rae","text":"First\u{202e}\nSecond","mine":false});
        let data = json!({"handle":"Reader","path":route,"empty":false,"rows":[row]});
        let raw = data.to_string();
        let messages = parse_conversation(&raw, "reader", route).unwrap().unwrap();
        assert_eq!(messages.rows[0].text, "First\nSecond");
        assert!(parse_snapshot(&raw, "reader").is_err());
        for (owner, path) in [
            ("other", route),
            ("reader", "/i/chat/200-100"),
            ("reader", "/messages/100-200"),
        ] {
            let error = parse_conversation(&raw, owner, path).err().unwrap();
            assert!(!error.contains("Rae") && !error.contains("First") && !error.contains(route));
        }
        for bad in ["changed", "locked", "blocked", "mismatch", ""] {
            assert!(parse_conversation(bad, "reader", route).is_err());
        }
        assert!(
            parse_conversation("null", "reader", route)
                .unwrap()
                .is_none()
        );
        for rows in [
            json!([]),
            json!(vec![row.clone(); 33]),
            json!([{"sender":"","mine":false,"text":"\u{202d}"}]),
            json!([{"sender":"","mine":false,"text":"🧪".repeat(2049)}]),
            json!([{"sender":"","mine":false,"text":"Hello","draft":"x"}]),
        ] {
            let mut invalid = data.clone();
            invalid["rows"] = rows;
            assert!(parse_conversation(&invalid.to_string(), "reader", route).is_err());
        }
    }
}
