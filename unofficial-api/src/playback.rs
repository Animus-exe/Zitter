//! Resolve media only from the visible player on one verified post. There
//! are no requests, media cache lookups or account credentials in this API.
use crate::{account::valid_path, manual::control};
use serde_json::json;

const HOST: &str = "https://video.twimg.com/";

/// X animated GIFs use a single silent MP4. Only their dedicated thumbnail
/// directory carries the video identifier. Never forward a poster query.
pub fn gif_source(preview: &str) -> Option<String> {
    if preview.len() > 2048 {
        return None;
    }
    let poster = preview.strip_prefix("https://pbs.twimg.com/tweet_video_thumb/")?;
    let (path, query) = poster
        .split_once('?')
        .map_or((poster, None), |(path, q)| (path, Some(q)));
    let image = |s: &str| matches!(s, "jpg" | "jpeg" | "png" | "webp");
    let mut size = false;
    let mut format = false;
    if let Some(query) = query {
        for pair in query.split('&') {
            match pair.split_once('=')? {
                ("format", value) if !format && image(value) => format = true,
                ("name", value)
                    if !size
                        && !value.is_empty()
                        && value.len() <= 32
                        && value
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
                {
                    size = true
                }
                _ => return None,
            }
        }
    }
    let id = match path.split_once('.') {
        Some((id, ext)) if image(ext) => id,
        None if format => path,
        _ => return None,
    };
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return None;
    }
    Some(format!("{HOST}tweet_video/{id}.mp4"))
}

/// Only direct MP4 files and HLS playlists on the canonical X video host.
/// Validate the original string as well as the parsed URL so normalization
/// cannot turn a deceptive authority, traversal, or fragment into a match.
pub fn trusted_url(raw: &str) -> bool {
    if raw.len() > 4096 || !raw.starts_with(HOST) || !raw.is_ascii() {
        return false;
    }
    let Ok(url) = reqwest::Url::parse(raw) else {
        return false;
    };
    if url.as_str() != raw || url.fragment().is_some() {
        return false;
    }
    let path = &url.path()[1..];
    let simple = |c: u8| c.is_ascii_alphanumeric() || b"_-~".contains(&c);
    if path.split('/').any(|part| {
        part.split('.')
            .any(|word| word.is_empty() || !word.bytes().all(simple))
    }) || !path
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("m3u8"))
    {
        return false;
    }
    url.query().is_none_or(|query| {
        query.split('&').all(|pair| {
            let Some((key, value)) = pair.split_once('=') else {
                return false;
            };
            !key.is_empty()
                && key.bytes().all(simple)
                && !value.is_empty()
                && value.bytes().all(|b| simple(b) || b".+,=".contains(&b))
        })
    })
}

/// Read-only. Evaluate only in the app's isolated main frame. Revalidate
/// direct URLs with trusted_url before passing them to a native player.
pub fn source_script(
    handle: &str,
    owner_id: &str,
    post_id: &str,
    author: &str,
) -> Result<String, String> {
    script(handle, owner_id, post_id, author, false)
}

/// One explicit user play gesture. A mounted player is inspected just as
/// in source_script. Only a unique, named Play video button on an otherwise
/// unmounted player can yield "pressed". Never retry this operation.
pub fn start_script(
    handle: &str,
    owner_id: &str,
    post_id: &str,
    author: &str,
) -> Result<String, String> {
    script(handle, owner_id, post_id, author, true)
}

fn script(
    handle: &str,
    owner_id: &str,
    post_id: &str,
    author: &str,
    start: bool,
) -> Result<String, String> {
    if author.contains('/')
        || author.eq_ignore_ascii_case("home")
        || !valid_path(&format!("/{author}"))
        || !valid_path(&format!("/{author}/status/{post_id}"))
    {
        return Err("This post has no verified video target.".into());
    }
    let operation = concat!(
        include_str!("playback_target.js"),
        include_str!("playback.js")
    )
    .replace(
        "__ACTIVATE__",
        if start {
            "if (buttons.length === 1) { buttons[0].click(); return 'pressed'; }"
        } else {
            ""
        },
    );
    let body = control(
        handle,
        owner_id,
        json!({"id":post_id,"author":author}),
        &operation,
    )?;
    Ok(format!(
        "(() => {{ delete globalThis[Symbol.for('dev.zitter.selectedVideo')]; return ({body}); }})()"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_sources_require_canonical_poster_and_never_forward_queries() {
        const BASE: &str = "https://pbs.twimg.com/tweet_video_thumb/";
        const MP4: &str = "https://video.twimg.com/tweet_video/A_b-34.mp4";
        for suffix in [
            ".jpg",
            ".png?name=small",
            "?format=jpg&name=large",
            ".jpg?name=4096x4096&format=webp",
        ] {
            let source = gif_source(&format!("{BASE}A_b-34{suffix}")).unwrap();
            assert_eq!(source, MP4);
            assert!(trusted_url(&source));
        }
        for bad in [
            "http://pbs.twimg.com/tweet_video_thumb/a.jpg",
            "https://pbs.twimg.com.evil.invalid/tweet_video_thumb/a.jpg",
            "https://pbs.twimg.com@evil.invalid/tweet_video_thumb/a.jpg",
            "https://pbs.twimg.com:443/tweet_video_thumb/a.jpg",
            "https://pbs.twimg.com/ext_tw_video_thumb/a.jpg",
            "https://pbs.twimg.com/amplify_video_thumb/a.jpg",
            "https://pbs.twimg.com/media/a.jpg",
            MP4,
        ] {
            assert!(gif_source(bad).is_none());
        }
        for bad in [
            "",
            ".jpg",
            "a",
            "a.mp4",
            "a.jpg\n",
            "a/../b.jpg",
            "a/2.jpg",
            "a%2fb.jpg",
            "a.jpg#ref",
            "a.jpg?token=b",
            "a.jpg?name=small&name=large",
            "a?format=mp4",
            "a.jpg?format=jpg&",
            "a.jpg?name=trail#frag",
            "a.jpg?name=%2f",
            "a:thumb.jpg",
        ] {
            assert!(gif_source(&format!("{BASE}{bad}")).is_none());
        }
        assert!(gif_source(&format!("{BASE}{}.jpg", "A".repeat(129))).is_none());
    }

    #[test]
    fn permits_only_canonical_direct_mp4_and_hls_sources() {
        for path in [
            "tweet_video/Abcd-901_23.mp4",
            "ext_tw_video/123/pu/vid/avc1/640x360/file.mp4?tag=12",
            "amplify_video/456/pl/stream.m3u8?tag=16&container=fmp4",
            "stream.M3U8",
        ] {
            assert!(trusted_url(&format!("{HOST}{path}")));
        }
        for raw in [
            "",
            "https://video.twimg.com",
            "https://video.twimg.com/",
            "https://video.twimg.com:443/test.mp4",
            "https://video.twimg.com:1234/test.mp4",
            "https://video.twimg.com.evil.invalid/test.mp4",
            "https://video.twimg.com@other.invalid/test.mp4",
            "https://other.invalid@video.twimg.com/test.mp4",
            "https://EXAMPLE.com/file.mp4",
            "http://video.twimg.com/file.mp4",
            "blob:https://x.com/test",
            "data:video/mp4;base64,AA",
            "https://pbs.twimg.com/video.mp4",
        ] {
            assert!(!trusted_url(raw));
        }
        for path in [
            "a/../b.mp4",
            "a//b.mp4",
            "../clip.mp4",
            "./clip.mp4",
            "a/%2e%2e/x.mp4",
            "test%2f.mp4",
            "test\\clip.mp4",
            "test.mp4#fragment",
            "test.mp4#",
            "test.mp4?f=https://other.invalid/file.mp4",
            "?s=test.mp4",
            "test.?tag=6",
            "file.mp4.exe",
            "path/clip.m3u8/index",
            ".mp4",
            "file.mp4 ",
            "file.mp4\n",
            "file.mp4?tag=12&&container=fmp4",
            "file.mov",
            "file.mp4?",
            "file.m3u8/",
        ] {
            assert!(!trusted_url(&format!("{HOST}{path}")));
        }
        assert!(!trusted_url(&format!("{HOST}{}.mp4", "a".repeat(4096))));
    }

    #[test]
    fn invalid_targets_never_generate_scripts() {
        for args in [
            ("reader", "0", "23", "author"),
            ("reader", "1", "00", "author"),
            ("reader", "1", "", "author"),
            ("reader", "", "123?x", "author"),
            ("reader", "", "123", "i"),
            ("reader", "", "123", "home"),
            ("reader", "", "123", "writer/status/1"),
            ("reader", "", "123", "x';alert('"),
            ("settings", "", "23", "author"),
            ("reader", "", "123456789012345678901", "author"),
        ] {
            let (account, id, post, author) = args;
            assert!(source_script(account, id, post, author).is_err());
            assert!(start_script(account, id, post, author).is_err());
        }
    }

    #[test]
    fn ordinary_checks_cannot_activate_a_player_or_read_the_resource_log() {
        let inspect = source_script("reader", "", "123", "writer").unwrap();
        let start = start_script("reader", "42", "123", "writer").unwrap();
        assert!(!inspect.contains(".click("));
        assert_eq!(start.matches(".click(").count(), 1);
        for script in [&inspect, &start] {
            assert!(script.contains("onPost(request)"));
            assert!(script.contains("new WeakRef(video)"));
            assert!(script.contains("video.currentSrc || video.src"));
            for method in [
                ".play(",
                ".pause(",
                "performance.",
                "fetch(",
                "document.cookie",
                "localStorage",
                "XMLHttpRequest",
                "__ACTIVATE__",
            ] {
                assert!(!script.contains(method));
            }
        }
    }
}
