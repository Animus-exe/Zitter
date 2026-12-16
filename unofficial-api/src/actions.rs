//! User-requested destinations for Zitter's in-app X session.
//!
//! The caller presents these to the account owner. Navigating is never evidence
//! that X accepted a write. X owns both sign-in and the final confirmation.
use crate::{Source, reader};

pub const HOME: &str = "https://x.com/home";
pub const SIGN_IN: &str = "https://x.com/i/flow/login?redirect_after_login=%2Fhome";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Like,
    Repost,
}

/// The result tabs in X's web search.
/// See <https://help.x.com/en/using-x/top-search-results-faqs>.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchTab {
    #[default]
    Top,
    Latest,
    People,
    Media,
    Lists,
}

/// Build a query only for an explicit search on X. The URL contains the
/// search terms and should never be logged or shared with a public reader.
pub fn search(query: &str, tab: SearchTab) -> Result<String, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("Enter a search term.".into());
    }
    if query.len() > 4096 || query.chars().any(char::is_control) {
        return Err("Use a shorter, single-line search.".into());
    }
    let mut url = reqwest::Url::parse("https://x.com/search").expect("valid X search URL");
    url.query_pairs_mut().append_pair("q", query);
    let filter = match tab {
        SearchTab::Top => return Ok(url.into()),
        SearchTab::Latest => "live",
        SearchTab::People => "user",
        SearchTab::Media => "media",
        SearchTab::Lists => "list",
    };
    url.query_pairs_mut().append_pair("f", filter);
    Ok(url.into())
}

fn post_id(id: &str) -> Result<&str, String> {
    if id.is_empty()
        || id.starts_with('0')
        || id.len() > 20
        || !id.bytes().all(|c| c.is_ascii_digit())
    {
        return Err("That post does not have a valid X ID.".into());
    }
    Ok(id)
}

pub fn feed(source: Source, handle: &str) -> Result<String, String> {
    match source {
        Source::Home => Ok(HOME.into()),
        Source::Mentions => Ok("https://x.com/notifications/mentions".into()),
        Source::Profile => {
            let names = reader::handles(handle)?;
            if names.len() != 1 || names[0] != handle {
                return Err("Choose one X profile.".into());
            }
            Ok(format!("https://x.com/{handle}"))
        }
    }
}

pub fn thread(id: &str) -> Result<String, String> {
    Ok(format!("https://x.com/i/status/{}", post_id(id)?))
}

pub fn compose(text: &str, parent: Option<&str>, has_card: bool) -> Result<String, String> {
    if text.trim().is_empty() && !has_card {
        return Err("Write a post or add an image first.".into());
    }
    Ok(reader::compose_url(text, parent.map(post_id).transpose()?))
}

pub fn interact(intent: Intent, id: &str, undo: bool) -> Result<String, String> {
    // X exposes no undo intent. Present the actual post and its active control.
    if undo {
        return thread(id);
    }
    let action = match intent {
        Intent::Like => "like",
        Intent::Repost => "retweet",
    };
    Ok(format!(
        "https://x.com/intent/{action}?tweet_id={}",
        post_id(id)?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::Url;

    #[test]
    fn composer_keeps_text_and_reply_target_separate() {
        let data = "A & B? #hello\n😀 + in_reply_to=456";
        for parent in [None, Some("233")] {
            let url = Url::parse(&compose(data, parent, false).unwrap()).unwrap();
            assert_eq!(url.origin().ascii_serialization(), "https://x.com");
            assert_eq!(url.path(), "/intent/tweet");
            let pairs: Vec<_> = url.query_pairs().collect();
            assert_eq!(pairs[0].1, data);
            assert_eq!(pairs.get(1).map(|p| p.1.as_ref()), parent);
        }
        assert!(compose("", None, false).is_err());
        assert!(compose("", None, true).is_ok());
    }

    #[test]
    fn all_account_routes_stay_on_x_and_reject_untrusted_targets() {
        assert_eq!(feed(Source::Home, "example").unwrap(), HOME);
        assert_eq!(
            feed(Source::Profile, "user_3").unwrap(),
            "https://x.com/user_3"
        );
        assert_eq!(
            feed(Source::Mentions, "test").unwrap(),
            "https://x.com/notifications/mentions"
        );
        assert!(feed(Source::Profile, "foo/../../other").is_err());
        for (kind, action) in [(Intent::Like, "like"), (Intent::Repost, "retweet")] {
            assert_eq!(
                interact(kind, "42", false).unwrap(),
                format!("https://x.com/intent/{action}?tweet_id=42")
            );
            assert_eq!(interact(kind, "42", true).unwrap(), thread("42").unwrap());
            for id in ["", "0", "001", "test", "1?next=bad", "1&user=2", "sample-1"] {
                assert!(interact(kind, id, false).is_err());
                assert!(thread(id).is_err());
                assert!(compose("hi", Some(id), false).is_err());
            }
        }
    }
}

/// Destinations the account owner can open without transferring page data into
/// the reader. Prompts and private conversations never go in these URLs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Home,
    Profile,
    Post,
    Compose,
    Chat,
    Communities,
    Premium,
    Settings,
    Scheduled,
    Drafts,
    Articles,
    CreatorStudio,
    Search,
    People,
    Trending,
    Videos,
    Grok,
    Analytics,
    PostAnalytics,
    Notifications,
    Bookmarks,
    Explore,
    Lists,
}
impl Service {
    pub fn url(self, target: Option<&str>) -> Result<String, String> {
        Ok(match self {
            Self::Home => HOME.into(),
            Self::Profile => feed(Source::Profile, target.ok_or("Select an account.")?)?,
            Self::Post => thread(target.ok_or("Select a post.")?)?,
            Self::Compose => "https://x.com/compose/post".into(),
            Self::Chat => "https://x.com/i/chat".into(),
            Self::Communities => "https://x.com/i/communities".into(),
            Self::Premium => "https://x.com/i/premium".into(),
            Self::Settings => "https://x.com/settings".into(),
            Self::Scheduled => "https://x.com/compose/post/unsent/scheduled".into(),
            Self::Drafts => "https://x.com/compose/post/unsent/drafts".into(),
            Self::Articles => "https://x.com/compose/articles".into(),
            Self::CreatorStudio => "https://x.com/i/jf/creators/studio".into(),
            Self::Search => "https://x.com/search-advanced".into(),
            Self::People => "https://x.com/i/connect_people".into(),
            Self::Trending => "https://x.com/explore/tabs/trending".into(),
            // Desktop search works without a separate mobile video tab.
            Self::Videos => return search("filter:videos", SearchTab::Top),
            Self::Grok => "https://x.com/i/grok".into(),
            Self::Analytics => "https://x.com/i/account_analytics".into(),
            Self::PostAnalytics => format!(
                "{}/analytics",
                thread(target.ok_or("Choose your post first.")?)?
            ),
            Self::Notifications => "https://x.com/notifications".into(),
            Self::Bookmarks => "https://x.com/i/bookmarks".into(),
            Self::Explore => "https://x.com/explore".into(),
            Self::Lists => "https://x.com/i/lists".into(),
        })
    }
}

#[cfg(test)]
mod service_tests {
    use super::*;
    use reqwest::Url;

    #[test]
    fn searches_encode_untrusted_terms_separately_from_the_tab() {
        let query = "from:例 #Rust &f=list + ?q=two https://example.org/🔎";
        for (tab, filter) in [
            (SearchTab::Top, None),
            (SearchTab::Latest, Some("live")),
            (SearchTab::People, Some("user")),
            (SearchTab::Media, Some("media")),
            (SearchTab::Lists, Some("list")),
        ] {
            let url = Url::parse(&search(query, tab).unwrap()).unwrap();
            assert_eq!(url.origin().ascii_serialization(), "https://x.com");
            assert_eq!(url.path(), "/search");
            assert!(url.fragment().is_none());
            let mut pairs = url.query_pairs();
            assert_eq!(pairs.next(), Some(("q".into(), query.into())));
            assert_eq!(pairs.next(), filter.map(|f| ("f".into(), f.into())));
            assert_eq!(pairs.next(), None);
        }
        for input in ["  ", "multi\nline", "nul\0byte", &"a".repeat(4097)] {
            assert!(search(input, SearchTab::Top).is_err());
        }
    }

    #[test]
    fn profiles_and_full_posts_accept_only_valid_identifiers() {
        assert_eq!(
            Service::Profile.url(Some("reader")).unwrap(),
            "https://x.com/reader"
        );
        assert_eq!(
            Service::Post.url(Some("428")).unwrap(),
            "https://x.com/i/status/428"
        );
        for bad in [
            None,
            Some("@reader"),
            Some("reader?query=1"),
            Some("../other"),
            Some("a,b"),
            Some("https://example.org"),
        ] {
            assert!(Service::Profile.url(bad).is_err());
            assert!(Service::Post.url(bad).is_err());
        }
    }

    #[test]
    fn routes_include_no_prompt_text_or_untrusted_input() {
        use Service::*;
        for item in [
            Home,
            Compose,
            Chat,
            Communities,
            Premium,
            Settings,
            Scheduled,
            Drafts,
            Articles,
            CreatorStudio,
            Search,
            People,
            Trending,
            Grok,
            Analytics,
            PostAnalytics,
            Explore,
            Notifications,
            Bookmarks,
            Lists,
        ] {
            let url = Url::parse(&item.url(Some("123")).unwrap()).unwrap();
            assert_eq!(url.origin().ascii_serialization(), "https://x.com");
            assert!(url.query().is_none() && url.fragment().is_none());
            if item != PostAnalytics {
                assert_eq!(item.url(None), item.url(Some("ignore/../../?q=private")));
            }
        }
        assert_eq!(Home.url(None).unwrap(), HOME);
        assert_eq!(Compose.url(None).unwrap(), "https://x.com/compose/post");
        assert_eq!(Chat.url(None).unwrap(), "https://x.com/i/chat");
        assert_eq!(
            Videos.url(Some("private")),
            search("filter:videos", SearchTab::Top)
        );
        assert_eq!(Grok.url(None).unwrap(), "https://x.com/i/grok");
        assert_eq!(
            Analytics.url(None).unwrap(),
            "https://x.com/i/account_analytics"
        );
        assert_eq!(
            PostAnalytics.url(Some("876")).unwrap(),
            "https://x.com/i/status/876/analytics"
        );
        assert!(PostAnalytics.url(None).is_err());
        assert!(PostAnalytics.url(Some("234/../../")).is_err());
    }
}
