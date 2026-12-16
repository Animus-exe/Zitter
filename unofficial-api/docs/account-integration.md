# Signed-in account integration

[API overview](../README.md) · [Timeline snapshots](snapshots.md) · [Official X API publishing](publishing.md)

The Mac app signs you in, checks your permissions and runs scripts in WebKit. The library builds those scripts and parses the results. Calling a script builder gives you a string. Only the host app can run it in a signed-in session.

**Account risk** — Website scripting can lead to permanent account suspension. The risk also applies to reading. Review [Zitter’s account guide](../../docs/connecting-x.md) and [X’s automation rules](https://help.x.com/en/rules-and-policies/x-automation) before using a real login.

## Trace a read

1. [Consent](../../desktop/src/consent.rs) starts with all access off. The user reviews the risk and explicitly allows website scripting before connecting.
2. [WebKit](../../desktop/src/webkit.rs) handles provider sign-in. The [session record](../../desktop/src/session.rs) binds a saved login to a handle and, when available, a numeric ID. Keep credentials and verification codes on the provider’s forms.
3. [The account observer](../src/account.rs) inspects a supported page. [The desktop reader](../../desktop/src/account.rs) receives the result. Check the current session, account and expected route before displaying data or acting on it.
4. [Parse the snapshot](snapshots.md) into native rows. A snapshot can be partial, and controls can disappear as the page changes.

## Match the permission to the action

Zitter checks the user’s [access settings](../../desktop/src/consent.rs) before each action. If you use the library in another app, you need to make those checks yourself.

| Desktop control | Library code | Required checks |
| --- | --- | --- |
| Follow and Unfollow | [`follow::Control`](../src/follow.rs) | Check Follow and Unfollow separately. A protected profile or pending request stays read-only. |
| Like & unlike, Repost & undo | [`manual`](../src/manual.rs) | Check the corresponding switch and verify the exact post ID, author and requested state. |
| Post and Quote | [Composer](../src/manual/composer.rs) | Each has its own switch. A quote includes a comment and a canonical X link. Only use a post the user selected for quoting. |
| Reply | [Composer](../src/manual/composer.rs) | Require Reply and verify the signed-in account, the selected post ID and its author. Only the user’s **Reply** click in the editor authorizes submission. |
| Photos | [`manual::photo_script`](../src/manual/composer.rs) | Require Photos plus the selected Post or Reply permission. **Prepare on X** authorizes upload for an original post. **Reply** authorizes upload and submission for a reply. |
| Chat | [`chat`](../src/chat.rs) | Opening a conversation requires full chat access. Sending also requires its own opt-in. Stop on a PIN screen. |
| Bookmarks and Grok | [`manual::bookmark_script`](../src/manual.rs) and [`grok`](../src/grok.rs) | X bookmarks require opt-in. The desktop app locks Grok even if a previous session had permission. See the [roadmap](../../README.md#roadmap). |

Older saved sessions require a one-time permission review. Keep account changes tied to one explicit user gesture. Recheck the account and its permissions immediately before sending the request. Discard pending work on revocation, cancellation or an account change. Opening an inbox can mark items as read.

## Send a reply

The inline editor supports text replies. The full editor also supports photos. One foreground click on **Reply** authorizes the following steps for that draft and target.

1. Save the draft text locally. Inspect the selected post in the signed-in session. If the reply field is collapsed, open the verified prompt and inspect again.
2. Require an empty field for that post before transferring the text and uploading any selected photos. Verify the prepared text and any photo previews.
3. While the app is still in the foreground, recheck permissions, account and target. Submit once and check for confirmation without pressing again.

Stop if verification fails. Keep the draft text available and mark an uncertain submission for the user to check. Never retry submission automatically.

## Handle uncertain results

You can run this example offline. It decodes sample responses without running any scripts. Use `Publication::parse` only on a confirmation check after the same composer session acknowledged a single press. Pass the original post ID as the reference for a reply or quote so the original cannot be mistaken for the new post.

```rust
use zitter_api::{chat, manual::Publication};

fn main() -> Result<(), String> {
    let original = Some("2000000000000000001");
    let response = "confirmed:2000000000000000002";
    assert_eq!(
        Publication::parse(response, original),
        Some(Publication::Identified(2_000_000_000_000_000_002))
    );
    assert_eq!(
        Publication::parse("confirmed", original),
        Some(Publication::Sent)
    );
    assert_eq!(
        Publication::parse("confirmed:2000000000000000001", original),
        None
    );
    assert_eq!(Publication::parse("pressed", original), None);

    assert!(chat::is_passcode("/i/chat/pin"));
    assert!(chat::parse_snapshot("locked", "reader").is_err());
    assert!(chat::parse_snapshot("null", "reader")?.is_none());
    Ok(())
}
```

- `Identified(id)` confirms a new post with an attributable ID. `Sent` confirms publication without a verified permalink.
- `None` leaves publication unconfirmed. Even if the editor clears, X might still be processing the post. Let the user check the result before trying again.
- For Chat, `Ok(None)` means the observer has no verified result yet. A verified empty inbox has `Some(snapshot)` with empty rows. A locked inbox returns an error and must stay locked.

## Check changes locally

On macOS, use these tests with dependencies cached. They exercise the native permissions and local fixtures. They cannot establish that the current X website will accept an action.

```sh
cargo test --locked --offline -p zitter --bin zitter -- consent:: session::
cargo run --locked --offline -p zitter --example check_follow
cargo run --locked --offline -p zitter --example check_sharing
```

See [Contributing](../../CONTRIBUTING.md) for the full list. Use fictional fixtures. Generated scripts may contain draft text, images or other private content, so keep them out of logs.
