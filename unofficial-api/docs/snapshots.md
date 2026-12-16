# Timeline snapshots

[API overview](../README.md) · [Signed-in account integration](account-integration.md)

A [`Snapshot`](../src/account.rs) describes the portion of a signed-in X page that the Mac app could read at one moment. The desktop evaluates `account::SNAPSHOT` in WebKit and passes the returned JSON text to `account::parse_snapshot`. The parser works independently of WebKit, so you can test it with a short local string.

## Decode and filter Home

Imagine two posts. The first shows an empty heart. On the second, the Like button hasn’t loaded. Neither ID appears in `liked`, but only the first belongs in `like_known`. The example returns `Some(false)` for the empty heart and `None` for the missing button.

```rust
use zitter_api::{
    Post,
    account::{Snapshot, parse_snapshot},
};

fn liked(home: &Snapshot, post: &Post) -> Option<bool> {
    home.like_known
        .contains(&post.id)
        .then(|| home.liked.contains(&post.id))
}

fn main() -> Result<(), String> {
    let input = r#"{
        "path": "/home",
        "home_tab": "Following",
        "account": {"handle": "reader", "id": "42"},
        "posts": [
            {"id": "123", "author": {"handle": "writer"},
             "created_at": "2026-01-01T10:00:00Z", "text": "First",
             "liked": false, "bookmarked": true},
            {"id": "124", "author": {"handle": "second"},
             "created_at": "2026-01-01T10:01:00Z", "text": "Second"}
        ]
    }"#;
    let mut home = parse_snapshot(input)?;

    assert_eq!(liked(&home, &home.posts[0]), Some(false));
    assert_eq!(liked(&home, &home.posts[1]), None);

    home.retain_home_posts(|post| post.id == "124");
    assert_eq!(home.posts.len(), 1);
    assert!(home.like_known.is_empty());
    assert!(home.bookmarked.is_empty());
    Ok(())
}
```

Use `Snapshot::retain_home_posts` when filtering Home. It removes discarded IDs from all six state lists. On any other route it leaves the snapshot unchanged.

| Observed field | IDs with a known state | IDs with an active state |
| --- | --- | --- |
| `liked` | `like_known` | `liked` |
| `reposted` | `repost_known` | `reposted` |
| `bookmarked` | `bookmark_known` | `bookmarked` |

## Validate the input

The parser returns `Result<Snapshot, String>`. It rejects an input larger than 2 MiB, an unsupported path, an invalid account or a missing or oversized `posts` array. The `posts` array can contain at most 24 rows. On profile tabs it also checks the viewed profile or continuation context. The Likes tab belongs to the signed-in account only.

The parser can skip a malformed post and still return the rest of the snapshot. Supply IDs as decimal strings, an author handle, an RFC 3339 timestamp and a `text` string. Empty text needs a supported attachment. Duplicate post IDs are discarded. Keep `account` (the signed-in reader) separate from `profile` (the viewed account) and `post.author`.

## Display posts and threads

- [`Post::preview_text`](../src/x_api.rs) supplies a compact label for media, quote or link-only posts. Use `post.text` for the actual author text.
- `photo_description(index)` returns a description when available. Link spans, cards, truncation state and photo descriptions stay in memory and are omitted when serializing a post.
- `ancestors` holds up to eight verified parents in reading order. Keep them above the selected post and outside the reply count.
- `thread_pending` records visible loading activity. `thread_ended` records a verified end marker. An empty batch can also mean replies are still loading.

## Measure parsing

The [local benchmark](../examples/bench_timeline.rs) parses a synthetic 24-post Home snapshot 1,000 times. It measures parsing only. Network access, WebKit and rendering are outside the measurement. With dependencies cached, run it from the workspace root.

```sh
cargo run --offline --locked --release -p zitter-api --example bench_timeline
```
