//! Composer controls for an explicitly opted-in, foreground session.
//! Preparation and submission belong to a specific user request. A fresh
//! WebKit companion owns one review. Discard it when the user cancels or edits.
use super::{control, valid_id, valid_name};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use std::{
    hash::{BuildHasher, RandomState},
    sync::OnceLock,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposeStep {
    /// Read only. Never pass draft text into the page at this step.
    Inspect,
    /// Insert the reviewed text into an empty composer. Never submit.
    Prepare,
    /// Read only. Verify the uploaded previews against the prepared photos.
    CheckMedia,
    /// Forward one press after verifying the prepared editor and exact text.
    Send,
    /// Read only. A cleared editor alone does not establish success.
    Check,
}

/// Only decode a Check made after the same review acknowledged a single
/// press. The page may confirm without exposing an attributable permalink.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Publication {
    Sent,
    Identified(u64),
}

impl Publication {
    pub fn parse(value: &str, reference: Option<&str>) -> Option<Self> {
        if value == "confirmed" {
            return Some(Self::Sent);
        }
        let id = value.strip_prefix("confirmed:")?;
        if !valid_id(id) || id.len() < 16 || Some(id) == reference {
            return None;
        }
        Some(Self::Identified(id.parse().ok()?))
    }
}

/// The reply tuple is (post ID, author handle). Never log the resulting script,
/// which includes the reviewed text. A failed or uncertain send must not be
/// retried automatically.
pub fn compose_script(
    handle: &str,
    account_id: &str,
    text: &str,
    reply: Option<(&str, &str)>,
    step: ComposeStep,
) -> Result<String, String> {
    compose(handle, account_id, text, reply, None, None, step)
}

/// Read the availability of a four-photo Home picker, with no draft or files.
pub fn inspect_photos(handle: &str, account_id: &str) -> Result<String, String> {
    compose(
        handle,
        account_id,
        "",
        None,
        None,
        Some(json!({"count":4})),
        ComposeStep::Inspect,
    )
}

/// Read-only availability check for an already open conversation. Takes no
/// draft data, returns a fixed status, and initiates no page navigation.
pub fn inspect_reply(
    handle: &str,
    account_id: &str,
    target: (&str, &str),
) -> Result<String, String> {
    probe_reply(handle, account_id, target, "inspect")
}

/// Open the exact collapsed prompt offered by an earlier inspection, once.
/// Use only within the same one-shot request as the user’s Reply click.
/// An "expanded" response still requires a fresh empty composer inspection.
pub fn expand_reply(
    handle: &str,
    account_id: &str,
    target: (&str, &str),
) -> Result<String, String> {
    let check = probe_reply(handle, account_id, target, "expand")?;
    // Consume the offer even if the account or route check fails before
    // reaching the inline controls. Only this invocation can activate it.
    Ok([
        r#"(() => {
          const slot = Symbol.for('dev.zitter.inline-reply-prompt');
          const openingOffer = globalThis[slot];
          globalThis[slot] = null;
          const activatePrompt = (prompt, below) => {
            if (below) {
              prompt.scrollIntoView({block:'center', behavior:'instant'});
              const box = prompt.getBoundingClientRect();
              if (!prompt.isConnected || !box.width || !box.height ||
                  document.elementFromPoint(box.left + box.width/2, box.top + box.height/2) !== prompt)
                return 'mismatch';
            }
            prompt.click();
            return 'expanded';
          };
          return "#,
        &check,
        "\n})()",
    ]
    .concat())
}

fn probe_reply(
    handle: &str,
    account_id: &str,
    (id, author): (&str, &str),
    step: &str,
) -> Result<String, String> {
    if !valid_id(id) || !valid_name(author) {
        return Err("This reply needs a verified post ID and author.".into());
    }
    control(
        handle,
        account_id,
        json!({
            "text":"", "reply":{"id":id,"author":author}, "step":step, "explain":true
        }),
        &composer_script(step, true, false),
    )
}

/// Attach one to four sanitized JPEGs to a new post or a direct reply.
/// Use the same slices in the same order throughout the review. Only
/// Prepare provides image data to the site, after an explicit activation.
pub fn photo_script(
    handle: &str,
    account_id: &str,
    text: &str,
    reply: Option<(&str, &str)>,
    photos: &[&[u8]],
    step: ComposeStep,
) -> Result<String, String> {
    super::check_owner(handle, account_id)?;
    const LIMIT: usize = 4 * 1024 * 1024;
    if !(1..=4).contains(&photos.len())
        || photos.iter().any(|p| p.len() > LIMIT)
        || photos.iter().map(|p| p.len()).sum::<usize>() > 3 * LIMIT
        || photos
            .iter()
            .any(|p| !jpeg(p, step == ComposeStep::Prepare))
    {
        return Err("Choose 1–4 JPEG photos, up to 4 MiB each and 12 MiB in total.".into());
    }
    let mut media = json!({"count": photos.len()});
    if step != ComposeStep::Inspect {
        // A process-local identity binds the exact caption, reply target and
        // ordered bytes without sending those bytes again on every check.
        static KEY: OnceLock<RandomState> = OnceLock::new();
        let signature = KEY
            .get_or_init(RandomState::new)
            .hash_one((handle, account_id, text, reply, photos));
        media["binding"] = json!(format!("{signature:016x}"));
        if step == ComposeStep::Prepare {
            media["payload"] = serde_json::Value::Array(
                photos
                    .iter()
                    .map(|photo| serde_json::Value::String(STANDARD.encode(photo)))
                    .collect(),
            );
        }
    }
    compose(handle, account_id, text, reply, None, Some(media), step)
}

// The desktop has already decoded and re-encoded these pixels. Accept its
// bounded baseline JPEG layout only. Do not pass through EXIF, comments,
// embedded thumbnails or additional scans from an original file.
fn jpeg(photo: &[u8], check_scan: bool) -> bool {
    let [0xff, 0xd8, rest @ .., 0xff, 0xd9] = photo else {
        return false;
    };
    let mut rest = rest;
    let (mut frame, mut quant, mut huffman) = (false, false, false);
    while let [0xff, marker, hi, lo, ..] = rest {
        let end = usize::from(u16::from_be_bytes([*hi, *lo])) + 2;
        let Some(data) = rest.get(4..end) else {
            return false;
        };
        rest = &rest[end..];
        match marker {
            0xe0 if data.len() == 14 && data.starts_with(b"JFIF\0") && data.ends_with(&[0, 0]) => {}
            0xdb if data.len() >= 65 => quant = true,
            0xc4 if data.len() >= 18 => huffman = true,
            0xc0 if !frame && data.len() >= 9 && data[0] == 8 => {
                let height = u16::from_be_bytes([data[1], data[2]]);
                let width = u16::from_be_bytes([data[3], data[4]]);
                if !(1..=2048).contains(&width)
                    || !(1..=2048).contains(&height)
                    || !matches!(data[5], 1 | 3)
                    || data.len() != 6 + 3 * usize::from(data[5])
                {
                    return false;
                }
                frame = true;
            }
            0xda if frame && quant && huffman && data.len() >= 6 && !rest.is_empty() => {
                return !check_scan
                    || rest
                        .split(|byte| *byte == 0xff)
                        .skip(1)
                        .all(|part| part.first() == Some(&0));
            }
            _ => return false,
        }
    }
    false
}

/// Construct the literal text for an explicitly selected quote. A saved
/// private reference must never be passed here. The tuple is (ID, handle).
pub fn quote_text(comment: &str, (id, author): (&str, &str)) -> Result<String, String> {
    if !valid_id(id) || !valid_name(author) {
        return Err("Select a post with a verified X author and post ID.".into());
    }
    Ok(format!("{comment}\nhttps://x.com/{author}/status/{id}"))
}

/// A quote is a regular Home post ending with a canonical X link. Verify the
/// selected post on its own page before inspecting the empty Home composer.
pub fn quote_script(
    handle: &str,
    account_id: &str,
    comment: &str,
    target: (&str, &str),
    step: ComposeStep,
) -> Result<String, String> {
    let text = quote_text(comment, target)?;
    if step != ComposeStep::Inspect && (comment.is_empty() || comment != comment.trim()) {
        return Err("Add a comment before quoting this post.".into());
    }
    compose(handle, account_id, &text, None, Some(target), None, step)
}

fn compose(
    handle: &str,
    account_id: &str,
    text: &str,
    reply: Option<(&str, &str)>,
    quote: Option<(&str, &str)>,
    media: Option<serde_json::Value>,
    step: ComposeStep,
) -> Result<String, String> {
    if reply.is_some_and(|(id, author)| !valid_id(id) || !valid_name(author)) {
        return Err("This reply needs a verified post ID and author.".into());
    }
    let text = if step == ComposeStep::Inspect {
        ""
    } else {
        if (text.trim().is_empty() && media.is_none())
            || text != text.trim()
            || text.chars().count() > 280
            || text.chars().any(|ch| ch.is_control() && ch != '\n')
        {
            return Err(
                "Review your text. Use 1–280 characters without leading or trailing whitespace."
                    .into(),
            );
        }
        text
    };
    let step = match step {
        ComposeStep::Inspect => "inspect",
        ComposeStep::Prepare => "prepare",
        ComposeStep::CheckMedia if media.is_some() => "media",
        ComposeStep::CheckMedia => return Err("There are no photos to review.".into()),
        ComposeStep::Send => "send",
        ComposeStep::Check => "check",
    };
    // A later request must match the exact review even when the visible
    // editor has been cleared or reused. Keep only an opaque, process-local
    // comparison key in the companion. Inspection carries no draft data.
    static REVIEW: OnceLock<RandomState> = OnceLock::new();
    let review = (step != "inspect").then(|| {
        let key = REVIEW
            .get_or_init(RandomState::new)
            .hash_one((handle, account_id, text, reply, quote));
        format!("{key:016x}")
    });
    let reply = reply.map(|(id, author)| json!({"id": id, "author": author}));
    let quote = quote.map(|(id, author)| json!({"id": id, "author": author}));
    let mut request = json!({"text": text,"reply":reply,"quote":quote,"step":step,"review":review});
    let script = composer_script(step, reply.is_some(), media.is_some());
    if let Some(media) = media {
        request["media"] = media;
        if reply.is_some() && step == "inspect" {
            request["explain"] = json!(true);
        }
    }
    control(handle, account_id, request, &script)
}

// Keep all edit and submit code out of Inspect and Expand. Only Expand
// includes the single activation, and it cannot carry draft data.
fn composer_script(step: &str, reply: bool, photos: bool) -> String {
    let photo_ops = match (photos, step) {
        (false, _) | (true, "inspect") => "",
        (true, "prepare") => include_str!("photo_upload.js"),
        _ => include_str!("photos.js"),
    };
    let prompt = if reply && matches!(step, "inspect" | "expand") {
        include_str!("reply_prompt.js")
    } else {
        ""
    };
    let action = match step {
        "inspect" => "",
        // The editor appeared on its own. Require the full normal
        // validation and an empty value before acknowledging it.
        "expand" => "return value(editor) === '' ? 'expanded' : 'ambiguous';",
        _ => include_str!("composer_apply.js"),
    };
    [
        include_str!("../emoji.js"),
        if photos {
            include_str!("photo_input.js")
        } else {
            ""
        },
        photo_ops,
        prompt,
        include_str!("composer.js"),
        action,
    ]
    .concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ComposeStep::*;

    #[test]
    fn only_canonical_publication_ids_distinct_from_the_reference_can_be_opened() {
        use Publication::*;
        assert_eq!(Publication::parse("confirmed", None), Some(Sent));
        let id = "2132512810214506531";
        let response = format!("confirmed:{id}");
        assert_eq!(
            Publication::parse(&response, None),
            Some(Identified(2132512810214506531))
        );
        assert_eq!(Publication::parse(&response, Some(id)), None);
        for raw in [
            "pressed",
            "pending",
            "confirmed:",
            "confirmed:1",
            "confirmed:18446744073709551616",
            "confirmed:012345678910111213",
            "confirmed:+2132512810214506531",
            "confirmed:2132512810214506531/",
            "confirmed:2132512810214506531\n",
            "confirmed:https://x.com/i/status/2132512810214506531",
        ] {
            assert_eq!(Publication::parse(raw, None), None);
        }
    }

    // A grayscale baseline JPEG with one constant block. Two distinct
    // widths exercise order and content binding without fixture files.
    fn sample(width: u16) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xdb, 0, 67, 0];
        bytes.extend([1; 64]);
        bytes.extend([0xff, 0xc0, 0, 11, 8, 0, 1]);
        bytes.extend(width.to_be_bytes());
        bytes.extend([1, 1, 0x11, 0, 0xff, 0xc4, 0, 38]);
        for class in [0, 0x10] {
            bytes.extend([class, 1]);
            bytes.extend([0; 16]);
        }
        bytes.extend([0xff, 0xda, 0, 8, 1, 1, 0, 0, 63, 0, 0x3f, 0xff, 0xd9]);
        bytes
    }

    #[test]
    fn reply_prompt_uses_a_separate_activation_without_editor_or_submit_commands() {
        let target = ("123", "writer");
        let draft = "My unpublished reply";
        let photo = sample(1);
        let open = expand_reply("reader", "7", target).unwrap();
        for probe in [
            inspect_reply("reader", "7", target).unwrap(),
            compose_script("reader", "7", draft, Some(target), Inspect).unwrap(),
            photo_script("reader", "7", draft, Some(target), &[&photo], Inspect).unwrap(),
        ] {
            assert!(probe.contains("return 'expandable'"));
            assert!(!probe.contains(".click("));
            assert!(!probe.contains("scrollIntoView("));
            for script in [&probe, &open] {
                for forbidden in [
                    draft,
                    "button.click(",
                    "execCommand(",
                    "dispatchEvent(",
                    "picker.files =",
                    ".focus(",
                    ".submit(",
                    "requestSubmit(",
                    "fetch(",
                    "setTimeout(",
                    "setInterval(",
                ] {
                    assert!(!script.contains(forbidden), "{forbidden}");
                }
                assert!(!script.contains(&STANDARD.encode(&photo)));
            }
        }
        assert_eq!(open.matches(".click(").count(), 1);
        assert_eq!(open.matches("scrollIntoView(").count(), 1);
        assert!(open.contains("prompt.click()") && open.contains("samePrompt(nodes)"));
        assert!(expand_reply("reader", "7", ("123", "home")).is_err());
        assert!(expand_reply("reader", "7", ("0", "writer")).is_err());
        assert!(expand_reply("reader", "-", target).is_err());
        assert!(
            !compose_script("reader", "7", "", None, Inspect)
                .unwrap()
                .contains("inline-reply-prompt")
        );
        for step in [Prepare, Send, Check] {
            assert!(
                !compose_script("reader", "7", draft, Some(target), step)
                    .unwrap()
                    .contains("inline-reply-prompt")
            );
        }
    }

    #[test]
    fn only_prepare_transfers_images_and_check_media_requires_photos() {
        let jpeg = sample(1);
        let encoded = STANDARD.encode(&jpeg);
        let caption = "An unpublished caption";
        let inspect = inspect_photos("reader", "7").unwrap();
        assert!(inspect.contains(r#""media":{"count":4}"#));
        assert!(!inspect.contains("dispatchEvent("));
        for step in [Inspect, Prepare, CheckMedia, Send, Check] {
            for text in ["", caption] {
                let js = photo_script("reader", "7", text, Some(("123", "writer")), &[&jpeg], step)
                    .unwrap();
                assert_eq!(js.contains(caption), step != Inspect && text == caption);
                assert_eq!(js.contains(&encoded), step == Prepare);
                assert_eq!(js.contains("picker.files ="), step == Prepare);
                assert_eq!(js.contains("dispatchEvent("), step == Prepare);
                assert_eq!(js.contains(r#""binding":"#), step != Inspect);
                for forbidden in [
                    "fetch(",
                    "XMLHttpRequest",
                    "document.cookie",
                    "localStorage",
                    "setInterval",
                    "setTimeout",
                ] {
                    assert!(!js.contains(forbidden));
                }
            }
        }
        assert!(compose_script("reader", "7", caption, None, CheckMedia).is_err());
        assert!(quote_script("reader", "7", caption, ("123", "writer"), CheckMedia).is_err());
    }

    #[test]
    fn photo_binding_requires_the_same_order_caption_owner_and_reply() {
        let first = sample(1);
        let second = sample(2);
        let photos = [&*first, &*second];
        let caption = "Photo review";
        let binding = |id, text, reply, photos: &[&[u8]], step| {
            let script = photo_script("reader", id, text, reply, photos, step).unwrap();
            script
                .split_once(r#""binding":""#)
                .unwrap()
                .1
                .split('"')
                .next()
                .unwrap()
                .to_owned()
        };
        let prepared = binding("7", caption, None, &photos, Prepare);
        for step in [CheckMedia, Send, Check] {
            assert_eq!(prepared, binding("7", caption, None, &photos, step));
            assert_ne!(prepared, binding("8", caption, None, &photos, step));
            assert_ne!(prepared, binding("7", "", None, &photos, step));
            assert_ne!(
                prepared,
                binding("7", caption, Some(("123", "writer")), &photos, step)
            );
            assert_ne!(
                prepared,
                binding("7", caption, None, &[&second, &first], step)
            );
            assert_ne!(prepared, binding("7", caption, None, &[&first], step));
        }
    }

    #[test]
    fn photo_count_normalization_and_review_limits_are_enforced() {
        let photo = sample(1);
        let prepare = |photos: &[&[u8]]| photo_script("reader", "7", "", None, photos, Prepare);
        assert!(prepare(&[]).is_err());
        assert!(prepare(&[photo.as_slice(); 4]).is_ok());
        assert!(prepare(&[photo.as_slice(); 5]).is_err());
        for bad in [
            &[][..],
            b"GIF89a",
            &[0xff, 0xd8, 0xff, 0xd9],
            &sample(0),
            &sample(2049),
        ] {
            assert!(prepare(&[bad]).is_err());
        }
        for marker in [0xe1, 0xe2, 0xfe] {
            let mut embedded = photo.clone();
            embedded.splice(2..2, [0xff, marker, 0, 4, 0, 0]);
            assert!(prepare(&[&embedded]).is_err());
        }
        let mut large = photo.clone();
        large.truncate(large.len() - 2);
        large.resize(4 * 1024 * 1024 - 2, 0);
        large.extend([0xff, 0xd9]);
        assert!(prepare(&[large.as_slice(); 4]).is_err());
        large.insert(large.len() - 2, 0);
        assert!(prepare(&[&large]).is_err());
        for bad in [" ", "bad\rtext", &"a".repeat(281)] {
            assert!(photo_script("reader", "7", bad, None, &[&photo], Prepare).is_err());
        }
        assert!(
            photo_script("reader", "7", "", Some(("123", "home")), &[&photo], Prepare).is_err()
        );
        assert!(inspect_photos("reader", "07").is_err());
    }

    #[test]
    fn quotes_only_use_a_validated_canonical_link_and_reviewed_comment() {
        let target = ("2006696907371447506", "Writer");
        let comment = "My review\nwith detail";
        let whole = quote_text(comment, target).unwrap();
        assert_eq!(
            whole,
            "My review\nwith detail\nhttps://x.com/Writer/status/2006696907371447506"
        );
        let inspect = quote_script("reader", "7", comment, target, Inspect).unwrap();
        assert!(!inspect.contains("My review"));
        for step in [Prepare, Send, Check] {
            let action = quote_script("reader", "7", comment, target, step).unwrap();
            assert!(action.contains(&serde_json::to_string(&whole).unwrap()));
            assert!(action.contains(r#""reply":null"#));
            for bad in ["", " ", "comment ", "\t", &"a".repeat(280)] {
                assert!(quote_script("reader", "7", bad, target, step).is_err());
            }
        }
        for bad in [
            ("0", "writer"),
            ("007", "writer"),
            ("42?x=1", "writer"),
            ("42", "i"),
            ("42", "home"),
            ("42", "a/b"),
            ("42", "@other"),
            ("42", "writer?"),
        ] {
            assert!(quote_text("text", bad).is_err());
            assert!(quote_script("reader", "7", "text", bad, Inspect).is_err());
        }
        let length = 280 - quote_text("", target).unwrap().len();
        assert!(quote_script("reader", "7", &"a".repeat(length), target, Prepare).is_ok());
        assert!(quote_script("reader", "7", &"a".repeat(length + 1), target, Prepare).is_err());
    }

    #[test]
    fn unverified_inputs_never_produce_an_action() {
        for text in [
            "",
            " ",
            " padded",
            "trailing ",
            "bad\rinput",
            "a\0b",
            &"a".repeat(281),
        ] {
            for step in [Prepare, Send, Check] {
                assert!(compose_script("reader", "", text, None, step).is_err());
            }
        }
        for reply in [
            ("1?query", "author"),
            ("1", "home"),
            ("0", "ok"),
            ("42", "bad/handle"),
        ] {
            assert!(compose_script("reader", "", "Review only", Some(reply), Send).is_err());
        }
        assert!(compose_script("home", "", "Draft", None, Prepare).is_err());
        assert!(compose_script("reader", "x", "Draft", None, Send).is_err());
    }

    #[test]
    fn the_review_key_binds_text_account_reply_and_quote_without_exposing_the_draft_on_inspect() {
        let key = |script: String| {
            script
                .split_once(r#""review":""#)
                .unwrap()
                .1
                .split('"')
                .next()
                .unwrap()
                .to_owned()
        };
        let text = "Your update 👩🏽‍💻";
        let target = ("123", "writer");
        let original = key(compose_script("reader", "7", text, None, Prepare).unwrap());
        let inspect = compose_script("reader", "7", text, None, Inspect).unwrap();
        assert!(!inspect.contains(text) && !inspect.contains(&original));
        for step in [Send, Check] {
            assert_eq!(
                original,
                key(compose_script("reader", "7", text, None, step).unwrap())
            );
            assert_ne!(
                original,
                key(compose_script("reader", "8", text, None, step).unwrap())
            );
            assert_ne!(
                original,
                key(compose_script("reader", "7", "Your update", None, step).unwrap())
            );
            assert_ne!(
                original,
                key(compose_script("reader", "7", text, Some(target), step).unwrap())
            );
            let quote = quote_text(text, target).unwrap();
            assert_ne!(
                key(quote_script("reader", "7", text, target, step).unwrap()),
                key(compose_script("reader", "7", &quote, None, step).unwrap())
            );
        }
    }

    #[test]
    fn inspect_omits_draft_and_other_steps_use_json_data() {
        let draft = "Private testing text\n\"')}; 💬";
        assert!(
            !compose_script("reader", "", draft, None, Inspect)
                .unwrap()
                .contains("Private testing text")
        );
        let script =
            compose_script("reader", "7", draft, Some(("123", "writer")), Prepare).unwrap();
        assert!(script.contains(&serde_json::to_string(draft).unwrap()));
        for forbidden in [
            "document.cookie",
            "fetch(",
            "XMLHttpRequest",
            "localStorage",
            "sessionStorage",
            "setTimeout",
            "setInterval",
            "dispatchEvent(",
        ] {
            assert!(!script.contains(forbidden), "{forbidden}");
        }
        assert_eq!(script.matches(".click()").count(), 1);
        assert_eq!(script.matches("execCommand(").count(), 1);
    }
}
