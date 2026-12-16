//! One foreground scroll of the conversation identified by a fresh
//! [account snapshot](crate::account::SNAPSHOT). Never navigates, loads
//! another URL or presses a website control.
use crate::account::valid_path;

const ADVANCE: &str = concat!(include_str!("owner.js"), include_str!("thread_advance.js"));

/// Evaluated in the same isolated WebKit world as the immediately preceding
/// snapshot. Success is `moved`. A stationary `edge` may still be loading.
/// All other responses must stop the request. A `mismatch` also invalidates
/// the signed-in session until the user verifies the account.
pub fn advance(handle: &str, owner: &str, path: &str) -> Option<String> {
    if handle.contains('/')
        || handle.eq_ignore_ascii_case("home")
        || !valid_path(&format!("/{handle}"))
        || owner.starts_with('0')
        || owner.len() > 20
        || !owner.bytes().all(|c| c.is_ascii_digit())
        || !path.contains("/status/")
        || !valid_path(path)
    {
        return None;
    }
    Some(format!(
        "((expected, expectedId, path) => {{\n{ADVANCE}\n}})('{handle}','{owner}','{path}')"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_is_bound_to_one_visible_status_and_an_identified_account() {
        let path = "/writer/status/123";
        for bad in ["", "home", "i", "settings", "a/b", "x')", "@name"] {
            assert!(advance(bad, "7", path).is_none());
        }
        for bad in ["0", "07", "1a", "1'\n", "123456789012345678901"] {
            assert!(advance("reader", bad, path).is_none());
        }
        for bad in [
            "/home",
            "/reader",
            "/status/1",
            "/i/status/0",
            "/writer/status/123/likes",
            "/writer/status/123?query",
            "/writer/status/12'",
        ] {
            assert!(advance("reader", "7", bad).is_none());
        }
        for p in [path, "/i/status/123"] {
            for owner in ["", "7"] {
                let script = advance("reader", owner, p).unwrap();
                assert!(script.contains(p));
                assert_eq!(script.matches(".scrollTo(").count(), 1);
                for term in [
                    ".click(",
                    "setTimeout",
                    "fetch(",
                    "XMLHttpRequest",
                    "window.open(",
                ] {
                    assert!(!script.contains(term));
                }
            }
        }
    }
}
