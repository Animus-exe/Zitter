//! Opt-in, single-question Grok controls. Run only in an isolated WebKit world
//! on a new companion. Never log a generated script or a returned answer.
use serde_json::json;

pub const MAX_PROMPT: usize = 12_000;

pub fn valid_path(path: &str) -> bool {
    matches!(path, "/i/grok" | "/i/grok/")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// No prompt or write operations are included in this script.
    Inspect,
    /// One explicit edit after the user reviews the question and context.
    Prepare,
    /// One explicit press. Never repeat or enqueue this operation.
    Ask,
    /// Observe only the answer following this question.
    Read,
}

pub fn script(handle: &str, id: &str, prompt: &str, step: Step) -> Result<String, String> {
    if handle.contains('/')
        || handle.eq_ignore_ascii_case("home")
        || !crate::account::valid_path(&format!("/{handle}"))
        || (!id.is_empty()
            && (id.len() > 20 || id.starts_with('0') || !id.bytes().all(|b| b.is_ascii_digit())))
    {
        return Err("Reconnect to verify your X account.".into());
    }
    let prompt = if step == Step::Inspect {
        ""
    } else {
        if prompt.trim().is_empty()
            || prompt.chars().count() > MAX_PROMPT
            || prompt.chars().any(|ch| ch.is_control() && ch != '\n')
        {
            return Err(
                "Enter a plain text question of up to 12,000 characters, including context.".into(),
            );
        }
        prompt
    };
    let action = match step {
        Step::Inspect => "return value() === '' ? 'ready' : 'occupied';",
        Step::Prepare => PREPARE,
        Step::Ask => ASK,
        Step::Read => concat!(include_str!("emoji.js"), include_str!("grok/answer.js")),
    };
    let params = json!({"handle":handle,"id":id,"prompt":prompt,"read":step == Step::Read});
    Ok([
        "(({handle,id,prompt,read}) => {\n",
        include_str!("owner.js"),
        include_str!("grok.js"),
        action,
        "\n})(",
        &params.to_string(),
        ")",
    ]
    .concat())
}

const PREPARE: &str = r#"
if (value() !== '' || state) return 'occupied';
editor.focus({preventScroll:true});
if (document.activeElement !== editor || !sameAccount() || !emptyPage() ||
    !editor.isConnected || !visible(editor) || value() !== '' || unsafe() ||
    !scope.contains(editor)) return 'changed';
if (!document.execCommand('insertText', false, prompt) || value() !== prompt ||
    !editor.isConnected || !scope.contains(editor) || unsafe()) return 'changed';
globalThis[key] = {nodes: new WeakSet([editor,scope]), pressed:false};
return 'prepared';
"#;

const ASK: &str = r#"
if (!state || state.pressed || !state.nodes.has(editor) || !state.nodes.has(scope) ||
    value() !== prompt || !emptyPage()) return 'changed';
if (!submit || submit.matches(':disabled,[aria-disabled="true"]') ||
    submit.closest('[aria-disabled="true"]') || getComputedStyle(submit).pointerEvents === 'none')
    return 'unavailable';
state.before = new WeakSet(document.querySelectorAll('*'));
state.pressed = true;
submit.click();
return 'pressed';
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_unrelated_pages_and_bad_inputs() {
        for path in [
            "/home",
            "/i/grok/other",
            "/i/grok/settings",
            "/grok",
            "/i/grok?query=test",
            "/i/grok#hash",
        ] {
            assert!(!valid_path(path));
        }
        assert!(valid_path("/i/grok") && valid_path("/i/grok/"));
        for (name, id, text) in [
            ("home", "", "Test"),
            ("reader", "0", "Test"),
            ("person/x", "", "Test"),
            ("reader", "", "  "),
            ("reader", "", "Hi\u{0000}"),
            ("reader", "", "a".repeat(MAX_PROMPT + 1).as_str()),
        ] {
            assert!(script(name, id, text, Step::Ask).is_err());
        }
    }

    #[test]
    fn no_prompt_on_inspect_and_readers_never_contain_actions() {
        let prompt = "Example question ');\n💡";
        for step in [Step::Inspect, Step::Prepare, Step::Ask, Step::Read] {
            let js = script("reader", "42", prompt, step).unwrap();
            assert_eq!(
                js.contains(&serde_json::to_string(prompt).unwrap()),
                step != Step::Inspect
            );
            assert_eq!(
                js.matches(".click()").count(),
                usize::from(step == Step::Ask)
            );
            assert_eq!(
                js.matches("execCommand(").count(),
                usize::from(step == Step::Prepare)
            );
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
                assert!(!js.contains(forbidden), "{forbidden}");
            }
        }
    }
}
