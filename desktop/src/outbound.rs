//! Offer a browser handoff for links in X content. Even a synthetic click
//! can be reported as LinkActivated, so the native confirmation is mandatory.
use super::{allowed, https_host, readable, uploads};
use objc2_foundation::NSURL;
use objc2_web_kit::{WKNavigationAction, WKNavigationType, WKWebView};
use reqwest::Url;

pub(super) struct Link {
    pub page: String,
    pub url: Url,
}

fn content(path: &str) -> bool {
    readable(path)
        || matches!(path, "/notifications" | "/search")
        || [
            "/i/grok",
            "/i/chat",
            "/i/article",
            "/i/bookmarks",
            "/i/lists",
            "/i/communities",
            "/messages",
            "/explore",
        ]
        .iter()
        .any(|base| {
            path.strip_prefix(base)
                .is_some_and(|s| s.is_empty() || s.starts_with('/'))
        })
}

fn destination(target: &NSURL) -> Option<Url> {
    let host = https_host(target)?;
    if host.len() > 253
        || !host.contains('.')
        || host.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        || matches!(
            host.as_str(),
            "x.com"
                | "accounts.google.com"
                | "appleid.apple.com"
                | "idmsa.apple.com"
                | "account.apple.com"
        )
        || [".x.com", ".localhost", ".local", ".internal", ".lan"]
            .iter()
            .any(|suffix| host.ends_with(suffix))
    {
        return None;
    }
    // Read a link target only. Never forward the page URL, headers, referrer,
    // form data or WebKit credentials to the system browser.
    let text = target.absoluteString()?;
    if text.length() > 8192 {
        return None;
    }
    let parsed = Url::parse(&text.to_string()).ok()?;
    // Require consistent parsing and a DNS name (including for numeric IP aliases).
    (parsed.scheme() == "https"
        && parsed.domain() == Some(host.as_str())
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.port().is_none())
    .then_some(parsed)
}

impl Link {
    pub fn from_click(
        view: &WKWebView,
        action: &WKNavigationAction,
        target: &NSURL,
    ) -> Option<Self> {
        // SAFETY: These objects are supplied by WebKit to its main-thread delegate.
        unsafe {
            if view.isHiddenOrHasHiddenAncestor()
                || !view
                    .window()
                    .is_some_and(|w| w.isVisible() && !w.isMiniaturized())
                || action.navigationType() != WKNavigationType::LinkActivated
                || action.request().HTTPMethod()?.to_string() != "GET"
                || !uploads::x_main_frame(view, action.sourceFrame().as_deref()?)
            {
                return None;
            }
            let source = view.URL()?;
            let page = source.path()?.to_string();
            if !allowed(&source, true) || !content(&page) {
                return None;
            }
            Some(Self {
                page,
                url: destination(target)?,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::NSString;

    fn parse(text: &str) -> Option<Url> {
        destination(NSURL::URLWithString(&NSString::from_str(text)).as_deref()?)
    }

    #[test]
    fn allow_content_but_never_sign_in_or_account_management() {
        for path in [
            "/i/grok",
            "/i/grok/share/a",
            "/home",
            "/nasa/status/100",
            "/i/chat/4",
            "/search",
        ] {
            assert!(content(path), "{path}");
        }
        for path in [
            "/",
            "/i/grok2",
            "/i/jf/onboarding",
            "/i/jf/onboarding/web",
            "/i/flow/login",
            "/signup",
            "/auth",
            "/settings",
            "/account/access",
            "/i/oauth2/authorize",
            "/i/flow/password_reset",
        ] {
            assert!(!content(path), "{path}");
        }
    }

    #[test]
    fn preserves_public_https_citations_and_rejects_ambiguous_or_private_targets() {
        for link in [
            "https://example.org/story?section=1#part",
            "https://t.co/abc",
        ] {
            assert_eq!(parse(link).unwrap().as_str(), link);
        }
        for link in [
            "http://example.org",
            "file:///tmp/a",
            "javascript:void(0)",
            "mailto:a@example.org",
            "https://x.com",
            "https://api.x.com/a",
            "https://x.com@evil.org",
            "https://example.org:8080/path",
            "https://appleid.apple.com/auth/authorize",
            "https://accounts.google.com/o/oauth2",
            "https://127.0.0.1/",
            "https://127.1/",
            "https://[::1]",
            "https://localhost",
            "https://demo.local",
            "https://a..b",
            "https://-example.org",
            "https://a.example.org./",
        ] {
            assert!(parse(link).is_none(), "{link}");
        }
        assert!(parse(&format!("https://example.org/{}", "a".repeat(8200))).is_none());
    }
}
