# Public feeds and conversations

[API overview](../README.md) · [Timeline snapshots](snapshots.md)

You can read public posts without signing in to X. The example below sends the handles or post ID you request to FxTwitter. If you have a TwitterAPI.io key, you can also [search with that provider](#search-with-a-provider-key). Both options leave your saved Zitter session alone.

## Load a public feed

Use [`reader::handles`](../src/reader.rs) to validate input before calling `Reader::page`. It accepts one to eight distinct handles separated by commas or whitespace, removes the optional leading `@` and keeps the first spelling of each handle. A handle can contain 1–15 ASCII letters, digits or underscores.

Run the example as written to check your input offline. The network requests start only when you await `home` or `conversation`.

```rust
use zitter_api::{FxTwitter, Page, Reader, Source, reader};

pub async fn home(input: &str) -> Result<(Page, Vec<String>), String> {
    let handles = reader::handles(input)?;
    Reader::Public.page(Source::Home, &handles, None).await
}

pub async fn conversation(url: &str, next: Option<&str>) -> Result<Page, String> {
    let id = reader::id_from_link(url).ok_or("Expected a post link")?;
    FxTwitter::new()?.conversation_page(&id, next).await
}

fn main() -> Result<(), String> {
    let handles = reader::handles("@Alpha, alpha beta_2")?;
    assert_eq!(handles, ["Alpha", "beta_2"]);
    assert!(reader::handles("bad/name").is_err());
    let link = "https://x.com/writer/status/123?ref=example";
    assert_eq!(reader::id_from_link(link).as_deref(), Some("123"));
    Ok(())
}
```

For a runnable network client, see [`examples/timeline.rs`](../examples/timeline.rs). It uses a Tokio runtime with network and timer support. From the workspace root, this command requests public RSS feeds from FxTwitter and prints the returned page as JSON.

```sh
cargo run --locked -p zitter-api --example timeline -- ESA rustlang
```

## Interpret the result

`Reader::page` returns `Result<(Page, Vec<String>), String>`. The tuple contains the page and a list of handles that failed. For example, if only one of two feeds loads, show its posts and identify the missing handle. If no feed yields posts, the RSS reader returns an error. A successful Mentions filter can still produce an empty page.

| Source | What the public reader returns |
| --- | --- |
| `Source::Home` | Posts from the supplied accounts, merged newest first and deduplicated by post ID. |
| `Source::Profile` | The first supplied account’s feed. |
| `Source::Mentions` | Posts in the supplied feeds that mention the first handle. Coverage is limited to those feeds. |

[RSS pages](../src/rss.rs) always return `next: None`. Passing a cursor to the public RSS reader has no effect. The reader fetches up to three feeds concurrently and caps each response at 2 MiB.

## Read a conversation

Pass a post URL to the same command in place of the handles. [`FxTwitter::conversation_page`](../src/x_api.rs) expects a 2–20 digit post ID without a leading zero. The first page starts with the requested post. When conversation data is unavailable, the reader can fall back to a single post. If you get just the original post, replies may still exist.

For another page, pass `page.next.as_deref()` with the same ID **only when the cursor is present**. Passing `None` requests the first page again. Merge pages by post ID. If the provider denies access or rate-limits the request, stop and display the error.

## Search with a provider key

[`TwitterApi::new`](../src/provider.rs) accepts a TwitterAPI.io key. Use the resulting client’s `profile` or `search` method directly, or pass it to `Reader::Keyed(client)` for the same `page` interface. With a key, Home searches for all handles in one request. If that request fails, the whole search fails. If it succeeds, the list of failed handles is empty.

Search queries accept 1–512 characters after trimming. Reuse a cursor only with its original query. Keep keys out of command-line arguments, saved fixtures and error reports.
