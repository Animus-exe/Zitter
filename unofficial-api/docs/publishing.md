# Official X API publishing

[API overview](../README.md) · [Signed-in account integration](account-integration.md)

[`publishing::Publisher`](../src/publishing.rs) is an optional Rust client for callers with approved X API access. It supports text posts, replies, likes and unlikes. Zitter’s desktop controls use a separate WebKit session. A desktop login cannot supply this client’s OAuth token.

## What the caller supplies

Your app handles OAuth, stores the token and asks the user to confirm the account and action. Pass the user access token and expected numeric X user ID to the publisher. When the publisher drops, it clears its copy of the token. Keep tokens out of source code, logs and issue reports.

The [module’s documented scopes](../src/publishing.rs) are `tweet.read` and `users.read` plus `tweet.write` for text posts and replies or `like.write` for likes and unlikes. See the project’s [account access and privacy notes](../../README.md#account-access-and-privacy) before distributing your app.

## Check inputs offline

`Publisher::new` checks input syntax and constructs an HTTP client locally. This example uses a placeholder and makes no network requests. Construction alone cannot verify authorization.

```rust
use zitter_api::publishing::Publisher;

fn main() -> Result<(), String> {
    assert!(Publisher::new("@writer", "placeholder".into()).is_err());
    assert!(Publisher::new("042", "placeholder".into()).is_err());
    assert!(Publisher::new("42", String::new()).is_err());

    let publisher = Publisher::new("42", "placeholder".into())?;
    drop(publisher);
    Ok(())
}
```

The publisher accepts IDs as strings of 1–19 decimal digits with no leading zero. Text must contain a non-whitespace character and fit within 128 KiB. It may include line breaks and tabs. The byte limit protects local resources. X applies its own post-length rules.

## Understand a write attempt

Each async call consumes the publisher. It validates the input, then calls `GET /2/users/me` to find out which account the token belongs to. If that ID differs from the one you supplied, the client stops before sending a post or changing a like.

| Method | Requested change | Confirmation |
| --- | --- | --- |
| `post(text, None)` | Create a text post | Returns the new post ID as a string. |
| `post(text, Some(parent_id))` | Reply to one post | Returns a new ID distinct from the parent. |
| `like(post_id)` | Like a post | Returns `Ok(())` when the response confirms `liked: true`. |
| `unlike(post_id)` | Remove a like | Returns `Ok(())` when the response confirms `liked: false`. |

The client disables redirects and automatic retries. It checks the expected status, limits response bodies to 128 KiB and rejects responses containing errors even if they also contain data.

## Recover from errors

The public methods return `Result<_, String>`. You can show the message to the user. Its wording may change, so avoid branching on the exact text.

- **Local validation or identity failure** means the client stopped before sending a write. Correct the input or choose the intended account.
- **Rejected authorization, denied access or rate limits** require the caller to resolve the access issue or wait before offering a fresh attempt.
- **Unconfirmed publication or reaction** means X may already have applied the change. Check the account state before offering another explicit attempt. Never resubmit automatically.

The unit tests cover request construction, exact text, identity checks and ambiguous responses without using an account.

```sh
cargo test --locked --offline -p zitter-api --lib publishing::
```
