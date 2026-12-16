//! One-to-one controls for a signed-in person at the desktop.
//!
//! These operations depend on the rendered X interface. They are experimental
//! and carry account risk under X's website scripting rules. The caller must
//! disclose that risk and forward only explicit, individual user activations.
//! No timers, queues, credential access or network requests live here.
use crate::account::valid_path;
use serde_json::json;

fn valid_name(name: &str) -> bool {
    !name.eq_ignore_ascii_case("home") && !name.contains('/') && valid_path(&format!("/{name}"))
}

fn valid_id(id: &str) -> bool {
    (1..=20).contains(&id.len()) && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn check_owner(handle: &str, account_id: &str) -> Result<(), String> {
    if !valid_name(handle) || !account_id.is_empty() && !valid_id(account_id) {
        return Err("Sign in again to verify your X account.".into());
    }
    Ok(())
}

pub(crate) fn control(
    handle: &str,
    account_id: &str,
    request: serde_json::Value,
    operation: &str,
) -> Result<String, String> {
    check_owner(handle, account_id)?;
    let owner = json!({"handle":handle,"id":account_id});
    Ok([r#"((owner, request) => {
      if (window.top !== window || location.origin !== 'https://x.com') return 'account';
"#, include_str!("owner.js"), include_str!("post.js"),include_str!("heart.js"), r#"
      const identity = identifyOwner();
      if (!identity || identity.handle.toLowerCase() !== owner.handle.toLowerCase()) return 'account';
      const userId = identity.user?.querySelector('[data-testid="UserId"]');
      if (owner.id && (!identity.shell(userId) || userId.innerText.trim() !== owner.id)) return 'account';
      const visible = el => {
        if (!el || el.closest('[hidden],[inert],[aria-hidden="true"]')) return false;
        if (!el.getClientRects().length) return false;
        for (let node = el; node; node = node.parentElement) {
          const css = getComputedStyle(node);
          if (css.display === 'none' || css.visibility !== 'visible' || css.opacity === '0') return false;
        }
        return true;
      };
      const dialogs = Array.from(document.querySelectorAll('dialog[open],[role="dialog"],[aria-modal="true"]')).filter(visible);
      const findAll = (root, selector) => Array.from(root.querySelectorAll(selector)).filter(visible);
      const columns = findAll(document, '[data-testid="primaryColumn"]');
      const main = columns.length ? columns : findAll(document, 'main,[role="main"]');
      const enabled = el => !el.matches(':disabled,[aria-disabled="true"]') && !el.closest('a[href],[inert],[aria-disabled="true"]');
      const onPost = (target, pinned = undefined, detail = null) => {
        const matches = [];
        for (const column of main) {
          const candidates = pinned === undefined ? findAll(column, articleSelector)
            : pinned?.isConnected && pinned.matches(articleSelector) &&
              column.contains(pinned) && visible(pinned) ? [pinned] : [];
          for (const row of candidates) {
            if (!topLevelPost(row)) continue;
            const meta = postByline(row, location.pathname.match(/^\/(\w{1,15})\/status\/([1-9]\d{0,19})$/), undefined, detail);
            if (!meta || meta.handle.toLowerCase() !== target.author.toLowerCase()) continue;
            if (meta.status?.[2] !== target.id) {
              if (!standalonePost(row, meta) ||
                  location.pathname.toLowerCase() !== '/' + target.author.toLowerCase() + '/status/' + target.id) continue;
            }
            matches.push({row,meta});
          }
        }
        return matches;
      };
"#, operation, "\n})(", &owner.to_string(), ",", &request.to_string(), ")"].concat())
}

/// Build a state check, or forward one user press. A press never toggles
/// an already matching state. The caller must verify the result separately.
pub fn like_script(
    handle: &str,
    account_id: &str,
    post_id: &str,
    author: &str,
    liked: bool,
    press: bool,
) -> Result<String, String> {
    if !valid_id(post_id) || !valid_name(author) {
        return Err("This post has no verifiable author or ID.".into());
    }
    control(
        handle,
        account_id,
        json!({"id":post_id,"author":author,"liked":liked,"press":press}),
        r#"
      if (dialogs.length || main.length !== 1 || !/^\/(?:home|notifications\/mentions|\w{1,15}(?:\/status\/[1-9]\d{0,19})?)$/.test(location.pathname)) return 'missing';
      const rows = onPost(request);
      if (!rows.length) return 'missing';
      if (rows.length !== 1) return 'ambiguous';
      const {row,meta} = rows[0];
      const options = [];
      for (const button of findAll(row, 'button,[role="button"]')) {
        if (!meta.own(button) || row.contains(button.closest('div[lang],[data-testid="tweetText"]'))) continue;
        const known = heartState(button);
        if (known === null) continue;
        if (!button.hasAttribute('data-testid') && !button.closest('[role="group"]')) continue;
        if (known === 'conflict') return 'ambiguous';
        options.push({button,known});
      }
      if (!options.length) return 'missing';
      if (options.length !== 1 || !enabled(options[0].button)) return 'ambiguous';
      const {button,known} = options[0];
      if (known === request.liked) return 'matched';
      if (!request.press) return 'ready';
      button.click();
      return 'pressed';
"#,
    )
}

mod composer;
pub use composer::{
    ComposeStep, Publication, compose_script, expand_reply, inspect_photos, inspect_reply,
    photo_script, quote_script, quote_text,
};

/// One native press fixes the requested direction. Inspect and Check never
/// press a control. Activate opens the post's action and Confirm can choose
/// only the exact menu item identified by Check for that same press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepostStep {
    Inspect,
    Activate,
    Confirm,
    Check,
}

pub fn repost_script(
    handle: &str,
    account_id: &str,
    post_id: &str,
    author: &str,
    want: bool,
    step: RepostStep,
) -> Result<String, String> {
    if !valid_id(post_id) || !valid_name(author) {
        return Err("Select a verified post to repost.".into());
    }
    let step = match step {
        RepostStep::Inspect => "inspect",
        RepostStep::Activate => "activate",
        RepostStep::Confirm => "confirm",
        RepostStep::Check => "check",
    };
    control(
        handle,
        account_id,
        json!({"id":post_id,"author":author,"want":want,"step":step}),
        concat!(include_str!("repost.js"), include_str!("manual/repost.js")),
    )
}

/// Return the verified bookmark state, or forward one individual press
/// only if the control is unambiguous and the desired state differs.
pub fn bookmark_script(
    handle: &str,
    account_id: &str,
    post_id: &str,
    author: &str,
    want: bool,
    press: bool,
) -> Result<String, String> {
    if !valid_id(post_id) || !valid_name(author) {
        return Err("Select a post with an X author and ID.".into());
    }
    control(
        handle,
        account_id,
        json!({"id":post_id,"author":author,"want":want,"press":press}),
        concat!(
            include_str!("bookmark.js"),
            r#"
        if (dialogs.length || main.length !== 1 || location.pathname.toLowerCase() !==
            '/' + request.author.toLowerCase() + '/status/' + request.id || location.search || location.hash) return 'missing';
        const matches = onPost(request);
        if (matches.length !== 1) return matches.length ? 'ambiguous' : 'missing';
        const {row,meta} = matches[0];
        const controls = [];
        for (const node of findAll(row,'button,[role="button"]')) {
            if (!meta.own(node) || row.contains(node.closest('div[lang],[data-testid="tweetText"]'))) continue;
            if (!node.hasAttribute('data-testid') && !node.closest('[role="group"]')) continue;
            const state = bookmarkState(node);
            if (state === 'conflict') return 'ambiguous';
            if (state !== null) controls.push({node,state});
        }
        if (controls.length !== 1) return controls.length ? 'ambiguous' : 'missing';
        const {node,state} = controls[0];
        if (state === request.want) return 'matched';
        if (!request.press) return 'ready';
        if (!enabled(node) || getComputedStyle(node).pointerEvents === 'none') return 'ambiguous';
        node.click();
        return 'pressed';
    "#
        ),
    )
}
