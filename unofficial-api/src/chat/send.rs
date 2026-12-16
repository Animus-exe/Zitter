//! One manually reviewed message in an existing direct conversation.
//! Never log a generated command. Dispose of the page on an uncertain send.
use super::{conversation_id, printable, script, valid_handle, valid_id};
use serde_json::json;
use std::{
    hash::{BuildHasher, RandomState},
    sync::OnceLock,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageStep {
    /// Read-only availability check. No draft is sent to the page.
    Inspect,
    /// Insert this message into the verified empty editor.
    Prepare,
    /// Remove only this review's exact unsent message.
    Clear,
    /// Forward one press and consume this review.
    Send,
    /// Confirm a fresh matching outgoing entry without sending again.
    Check,
}

/// A numeric group or opaque thread ID alone cannot prove direct membership.
pub fn is_direct(route: &str, account_id: &str) -> bool {
    conversation_id(route)
        .and_then(|id| id.split_once('-'))
        .is_some_and(|(left, right)| {
            left != right && (account_id.is_empty() || left == account_id || right == account_id)
        })
}

fn safe_character(c: char) -> bool {
    printable(c)
        && !matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{200b}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{2060}'..='\u{2065}' | '\u{feff}'
        )
}

fn has_content(value: &str) -> bool {
    value.chars().any(|c| {
        !c.is_whitespace() && !matches!(c, '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}')
    })
}

/// Inspect and Check are read-only. Prepare, Clear and Send each require a
/// separate explicit user action with the same verified view in the foreground.
pub fn message_script(
    handle: &str,
    account_id: &str,
    route: &str,
    recipient: &str,
    text: &str,
    step: MessageStep,
) -> Result<String, String> {
    if !valid_handle(handle) || !account_id.is_empty() && !valid_id(account_id) {
        return Err("Sign in again to verify your X account.".into());
    }
    if !is_direct(route, account_id)
        || !has_content(recipient)
        || recipient != recipient.trim()
        || recipient
            .strip_prefix('@')
            .is_some_and(|v| v.eq_ignore_ascii_case(handle))
        || recipient.chars().count() > 96
        || !recipient.chars().all(safe_character)
    {
        return Err("Choose a verified existing direct conversation.".into());
    }
    let mut request = json!({"recipient":recipient});
    if step != MessageStep::Inspect {
        if !has_content(text)
            || text.chars().count() > 2048
            || !text.chars().all(|c| c == '\n' || safe_character(c))
        {
            return Err("Use 1–2,048 printable characters in your message.".into());
        }
        // Bind the exact text and destination without retaining either in
        // page state. The reviewed message itself remains in the native draft.
        static KEY: OnceLock<RandomState> = OnceLock::new();
        let binding = KEY
            .get_or_init(RandomState::new)
            .hash_one((handle, account_id, route, recipient, text));
        request["binding"] = json!(format!("{binding:016x}"));
        request["text"] = json!(text);
    }
    request["step"] = json!(match step {
        MessageStep::Inspect => "inspect",
        MessageStep::Prepare => "prepare",
        MessageStep::Clear => "clear",
        MessageStep::Send => "send",
        MessageStep::Check => "check",
    });
    let scan = script(
        handle,
        account_id,
        route,
        concat!(include_str!("log.js"), include_str!("direct.js")),
    );
    let operation = match step {
        MessageStep::Inspect => "",
        MessageStep::Prepare | MessageStep::Clear => include_str!("edit.js"),
        MessageStep::Send => include_str!("press.js"),
        MessageStep::Check => include_str!("confirm.js"),
    };
    Ok([
        "((request) => { const scan = () => { const view = ",
        &scan,
        "; return view === 'null' ? 'missing' : view === 'mismatch' ? 'account' : view; };\n",
        include_str!("send.js"),
        "\n",
        operation,
        "\n})(",
        &request.to_string(),
        ")",
    ]
    .concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use MessageStep::*;

    const ROUTE: &str = "/i/chat/100-200";
    const DRAFT: &str = "Private draft\n'quoted' \"💬\"";

    fn build(text: &str, step: MessageStep) -> Result<String, String> {
        message_script("reader", "100", ROUTE, "Rae", text, step)
    }

    #[test]
    fn paired_direct_routes_require_distinct_participants_and_known_membership() {
        for route in [ROUTE, "/messages/200-100", "/i/chat/100-200/"] {
            for owner in ["", "100", "200"] {
                assert!(is_direct(route, owner));
            }
            assert!(!is_direct(route, "300"));
        }
        for route in [
            "/messages",
            "/messages/7",
            "/i/chat/new",
            "/messages/requests",
            "/i/chat/100-100",
            "/messages/100-200-300",
            "/i/chat/100-0",
            "/messages/0100-200",
            "/i/chat/100-200?q=x",
            "/i/chat/100-200#messages",
            "https://x.com/i/chat/100-200",
            "/messages/100-200//",
        ] {
            assert!(!is_direct(route, ""));
            assert!(message_script("reader", "100", route, "Rae", DRAFT, Send).is_err());
        }
        for (handle, id) in [
            ("home", ""),
            ("@reader", "100"),
            ("reader", "x"),
            ("reader", "7"),
        ] {
            assert!(message_script(handle, id, ROUTE, "Rae", DRAFT, Inspect).is_err());
        }
    }

    #[test]
    fn validates_the_recipient_and_printable_message_without_exposing_them_in_errors() {
        for recipient in [
            "",
            " Rae",
            "Rae ",
            "R\nae",
            "@READER",
            "R\u{202e}ae",
            &"🧪".repeat(97),
        ] {
            let error =
                message_script("reader", "100", ROUTE, recipient, DRAFT, Prepare).unwrap_err();
            assert!(
                !error.contains(ROUTE)
                    && !error.contains("Rae")
                    && !error.contains("Private draft")
            );
        }
        for message in [
            "",
            "  \n",
            "\u{200d}",
            "a\0b",
            "a\tb",
            "a\rb",
            "a\u{202e}b",
            "a\u{2068}b",
            "a\u{200b}b",
            &"🧪".repeat(2049),
        ] {
            for step in [Prepare, Clear, Send, Check] {
                assert!(build(message, step).is_err());
            }
        }
        for message in ["a", "line\nline", "👩‍💻", &"🧪".repeat(2048)] {
            assert!(build(message, Prepare).is_ok());
        }
    }

    #[test]
    fn a_message_requires_explicit_separate_operations_and_a_fresh_confirmation() {
        for step in [Inspect, Prepare, Clear, Send, Check] {
            let script = build(DRAFT, step).unwrap();
            assert_eq!(script.contains("Private draft"), step != Inspect);
            assert_eq!(
                script.contains(&serde_json::to_string(DRAFT).unwrap()),
                step != Inspect
            );
            assert_eq!(
                script.contains("document.execCommand("),
                matches!(step, Prepare | Clear)
            );
            assert_eq!(
                script.matches(".click()").count(),
                usize::from(step == Send)
            );
            assert_eq!(script.contains("return 'confirmed'"), step == Check);
            assert!(
                script.contains("identifyOwner()") && script.contains("path !== expected.route")
            );
            for forbidden in [
                "fetch(",
                "XMLHttpRequest",
                "document.cookie",
                "localStorage",
                "sessionStorage",
                "setTimeout",
                "setInterval",
                "dispatchEvent(",
                "console.",
            ] {
                assert!(!script.contains(forbidden));
            }
        }
        let send = build(DRAFT, Send).unwrap();
        assert!(send.find("previous.pressed = true").unwrap() < send.find(".click()").unwrap());
        let check = build(DRAFT, Check).unwrap();
        for proof in [
            "previous.ids.has(",
            "previous.entries.has(",
            "sent < previous.started",
            "row.mine",
            "plain[0].innerText !== text",
            "previous.binding !== binding",
        ] {
            assert!(check.contains(proof));
        }
    }

    #[test]
    fn a_relabelled_recipient_or_edited_draft_cannot_reuse_the_private_review() {
        let binding = |name, text, step| {
            let script = message_script("reader", "100", ROUTE, name, text, step).unwrap();
            script
                .split_once(r#""binding":""#)
                .unwrap()
                .1
                .split('"')
                .next()
                .unwrap()
                .to_owned()
        };
        let prepared = binding("Rae", DRAFT, Prepare);
        for step in [Send, Clear, Check] {
            assert_eq!(prepared, binding("Rae", DRAFT, step));
            assert_ne!(prepared, binding("Other", DRAFT, step));
            assert_ne!(prepared, binding("Rae", "Edited", step));
        }
    }
}
