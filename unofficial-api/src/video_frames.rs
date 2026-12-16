//! Native playback of a selected, page-local video. WebKit decodes the
//! original clip. Only the currently presented frame reaches the desktop.
use crate::{
    account::valid_path,
    manual::{check_owner, control},
};
use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Start,
    Frame,
    Pause,
    Play,
    Mute(bool),
    Seek(f64),
    Stop,
}

/// Build one foreground playback command against the exact selection made
/// by the video probe. Only Start and Play may start decoding for playback.
pub fn frame_script(
    handle: &str,
    owner_id: &str,
    post_id: &str,
    author: &str,
    command: Command,
) -> Result<String, String> {
    if author.eq_ignore_ascii_case("i")
        || author.contains('/')
        || post_id.contains('/')
        || !valid_path(&format!("/{author}/status/{post_id}"))
    {
        return Err("Choose a video from a verified post.".into());
    }
    let binding = json!(format!(
        "{}:{owner_id}:{post_id}:{}",
        handle.to_ascii_lowercase(),
        author.to_ascii_lowercase()
    ));
    let (command, value) = match command {
        Command::Start => ("start", None),
        // Start installs the fully guarded read in the isolated world of this
        // document. Avoid resending the entire script on every display tick.
        Command::Frame => {
            check_owner(handle, owner_id)?;
            return Ok(format!(
                r#"(() => {{
              const player = globalThis[Symbol.for('dev.zitter.videoPlayback')];
              if (!player || player.binding !== {binding} || typeof player.frame !== 'function') return 'missing';
              return player.frame();
            }})()"#
            ));
        }
        Command::Pause => ("pause", None),
        Command::Play => ("play", None),
        Command::Mute(muted) => ("mute", Some(json!(muted))),
        Command::Seek(time) if time.is_finite() && time >= 0. => ("seek", Some(json!(time))),
        Command::Seek(_) => return Err("Choose a time within the video.".into()),
        Command::Stop => ("stop", None),
    };
    let guarded = control(
        handle,
        owner_id,
        json!({"id": post_id, "author": author, "command": command, "value": value}),
        concat!(
            "if (frame) request.command = 'frame';\n",
            include_str!("playback_target.js"),
            "\nreturn step(request, row, videos[0]);",
        ),
    )?;
    // The outer scope can stop the already verified clip if the account
    // guard fails. It cannot start a video or return frames in that case.
    Ok([
        "((binding, verify) => {\n",
        include_str!("video_frames.js"),
        "\n})(",
        &binding.to_string(),
        ", (step, frame) => ",
        &guarded,
        ")",
    ]
    .concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use Command::*;

    #[test]
    fn rejects_bad_accounts_targets_and_seek_values_before_evaluation() {
        for (owner, user_id, post, author) in [
            ("@reader", "7", "123", "writer"),
            ("reader", "07", "123", "writer"),
            ("reader", "7", "0123", "writer"),
            ("reader", "7", "12/3", "writer"),
            ("reader", "7", "123", "i"),
            ("reader", "7", "123", "home"),
            ("reader", "7", "123", "writer/status/456"),
        ] {
            assert!(frame_script(owner, user_id, post, author, Start).is_err());
            assert!(frame_script(owner, user_id, post, author, Frame).is_err());
        }
        for seconds in [f64::NEG_INFINITY, -1., f64::NAN, f64::INFINITY] {
            assert!(frame_script("reader", "7", "123", "writer", Seek(seconds)).is_err());
        }
    }

    #[test]
    fn cached_frame_read_is_bound_to_the_verified_account_and_row() {
        let make = |owner, owner_id, post, author| {
            frame_script(owner, owner_id, post, author, Frame).unwrap()
        };
        let read = make("reader", "7", "123", "writer");
        assert_eq!(read, make("READER", "7", "123", "Writer"));
        assert_ne!(read, make("other", "7", "123", "writer"));
        assert_ne!(read, make("reader", "8", "123", "writer"));
        assert_ne!(read, make("reader", "7", "124", "writer"));
        assert_ne!(read, make("reader", "7", "123", "other"));
        let start = frame_script("reader", "7", "123", "writer", Start).unwrap();
        for guard in [
            "const identity = identifyOwner()",
            "if (frame) request.command = 'frame'",
            "column.contains(pinned) && visible(pinned)",
            "selected.video.deref() !== video",
            "selected.row.deref() !== row",
            "!sameSource(selected, video)",
            "result === 'account'",
            "if (player?.binding === binding) release(player)",
        ] {
            assert!(start.contains(guard), "Missing frame guard {guard}");
        }
    }

    #[test]
    fn only_explicit_local_playback_commands_are_exposed() {
        for (command, name) in [
            (Start, "start"),
            (Frame, "frame"),
            (Pause, "pause"),
            (Play, "play"),
            (Seek(0.5), "seek"),
            (Mute(false), "mute"),
            (Stop, "stop"),
        ] {
            let script = frame_script("reader", "", "123", "writer", command).unwrap();
            if command == Frame {
                assert!(script.len() < 512 && script.contains("return player.frame()"));
                assert!(script.contains("player.binding !== \"reader::123:writer\""));
                assert!(!script.contains(".play("));
            } else {
                assert!(script.contains(&format!(r#""command":"{name}""#)));
                assert!(script.contains("identifyOwner()") && script.contains("onPost(request)"));
            }
            for forbidden in [
                "fetch(",
                "XMLHttpRequest",
                ".click(",
                ".src =",
                "toBlob(",
                "createObjectURL(",
                "document.cookie",
                "localStorage",
                "sessionStorage",
                "setInterval(",
                "setTimeout(",
                "requestAnimationFrame(",
                "console.",
            ] {
                assert!(!script.contains(forbidden));
            }
        }
    }
}
