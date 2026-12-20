//! Read the visible account and posts from a user-operated X window.
//! The page itself handles sign-in and actions. The observer never navigates.
use crate::{Author, Post};
use reqwest::Url;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub path: String,
    /// A visible loading indicator in the active conversation. The
    /// initial reader can wait for replies without navigating again.
    pub thread_pending: bool,
    /// A verified end or recommendations marker was reached in this
    /// conversation. Empty pages and reply counts alone cannot signal it.
    pub thread_ended: bool,
    pub home_tab: Option<String>,
    /// Optional, in-memory recommendations on the authenticated Home page.
    pub sidebar: crate::home_sidebar::Sidebar,
    pub account: Author,
    /// The viewed profile, never the identity of the signed-in reader.
    pub profile: Option<Profile>,
    /// At most eight visible ancestors, oldest first. Kept separate so
    /// context never counts as a reply, a timeline entry or a paging result.
    pub ancestors: Vec<Post>,
    pub posts: Vec<Post>,
    /// Thumbnail-only entries in the Media grid. Their caption is an image
    /// description, never a full post. No engagement counts were observed.
    pub media_tiles: HashSet<String>,
    pub like_known: Vec<String>,
    pub repost_known: Vec<String>,
    pub bookmark_known: Vec<String>,
    pub bookmarked: Vec<String>,
    pub liked: Vec<String>,
    pub reposted: Vec<String>,
}

/// Only fields present in the profile header. Keep abbreviated counts in
/// their displayed form so that, for example, 2.3K never implies exactly 2300.
#[derive(Debug, Clone)]
pub struct Profile {
    pub author: Author,
    pub bio: Option<String>,
    pub location: Option<String>,
    /// Visible website label and the independently validated native action.
    pub website: Option<ProfileWebsite>,
    /// The profile's own displayed post total, distinct from loaded rows.
    pub post_count: Option<String>,
    pub follows_you: bool,
    pub joined: Option<String>,
    pub following: Option<String>,
    pub followers: Option<String>,
    pub banner: Option<String>,
    pub follow: Option<crate::follow::Control>,
}

#[derive(Debug, Clone)]
pub struct ProfileWebsite {
    pub label: String,
    pub target: crate::links::Target,
}

/// Evaluates to JSON text, or "null" outside a supported, signed-in view.
/// Use only on the main frame. Every observer checks the same account controls.
pub const SNAPSHOT: &str = concat!(
    r#"
(() => {
"#,
    include_str!("owner.js"),
    include_str!("account_avatar.js"),
    include_str!("emoji.js"),
    include_str!("rich_text.js"),
    include_str!("post.js"),
    include_str!("post_links.js"),
    include_str!("link_card.js"),
    include_str!("thread.js"),
    include_str!("heart.js"),
    include_str!("bookmark.js"),
    include_str!("repost.js"),
    include_str!("follow_control.js"),
    include_str!("profile.js"),
    include_str!("profile_tabs.js"),
    include_str!("home_tabs.js"),
    include_str!("home_sidebar.js"),
    include_str!("quote.js"),
    r#"
  const path = location.pathname;
  const profile = /^\/([a-z0-9_]{1,15})(?:\/status\/([1-9]\d{0,19}))?$/i;
  const route = path.match(profile);
  const tab = path.match(/^\/([a-zA-Z0-9_]{1,15})\/(with_replies|media|likes)$/);
  if (tab && (reservedRoute.test(tab[1]) || location.search || location.hash)) return 'null';
  if (!tab && path !== '/home' && path !== '/notifications/mentions' && path !== '/i/bookmarks' &&
      (!route || (reservedRoute.test(route[1]) && !(route[1] === 'i' && route[2])))) return 'null';
  const identity = identifyOwner();
  if (!identity) return 'null';
  const {handle, user} = identity;
  if (tab?.[2] === 'likes' && handle.toLowerCase() !== tab[1].toLowerCase()) return 'null';

  const inView = (el, decoration = false, portraitRow = null) => {
    if (!el || el.closest(decoration === true ? '[hidden],[inert]' : '[hidden],[inert],[aria-hidden="true"]')) return false;
    const r = el.getBoundingClientRect();
    if (!r.width || !r.height || r.right <= 0 || r.left >= innerWidth) return false;
    if (r.bottom > 0 && r.top < innerHeight) return true;
    // Page Down can cut through a tall post. Only its author-bound
    // artwork may cross the vertical edge, within the same visible card.
    if (!portraitRow || !decoration || !visible(portraitRow)) return false;
    const card = portraitRow.getBoundingClientRect();
    return r.top >= card.top - 1 && r.bottom <= card.bottom + 1 &&
      r.left >= card.left - 1 && r.right <= card.right + 1;
  };
  const visible = el => {
    if (!inView(el)) return false;
    const s = getComputedStyle(el);
    return s.visibility === 'visible' && s.opacity !== '0';
  };
  const one = (root, selector) => root && root.querySelector(selector);
  const localPath = a => a && a.origin === location.origin ? a.pathname : '';

  const image = (img, dir, decoration = false, portraitRow = null) => {
    const src = img?.currentSrc || img?.src || '';
    if (src.length > 2048 || !src.startsWith('https://pbs.twimg.com/' + dir + '/')) return null;
    const shownImage = el => decoration === true ? inView(el, true, portraitRow)
      && getComputedStyle(el).visibility === 'visible' && getComputedStyle(el).opacity !== '0' : visible(el);
    if (shownImage(img) && !decoration) return src;
    // X can paint a photo, avatar or card behind a transparent accessibility
    // image. Use only that image's src, corroborated by the same visible
    // artwork in the same bounds. Never extract a URL from arbitrary CSS.
    if (!['media','profile_images','profile_banners','card_img','card','semantic_core_img'].includes(dir) || !inView(img, decoration, portraitRow) ||
        getComputedStyle(img).visibility !== 'visible') return null;
    for (let el = img.parentElement; el; el = el.parentElement) {
      const s = getComputedStyle(el);
      if (s.opacity === '0' || s.visibility !== 'visible') return null;
    }
    if (shownImage(img)) return src;
    const bounds = img.getBoundingClientRect();
    for (const paint of [img.previousElementSibling, img.nextElementSibling, img.parentElement]) {
      if (!shownImage(paint)) continue;
      const background = getComputedStyle(paint).backgroundImage;
      if (background !== 'url("' + src + '")' && background !== 'url(' + src + ')') continue;
      const rect = paint.getBoundingClientRect();
      if (['left','top','right','bottom'].every(edge => Math.abs(rect[edge] - bounds[edge]) <= 1))
        return src;
    }
    return null;
  };
  // Keep each URL and its own alt together. Never use the caption of the
  // enclosing link, an ALT button, or the text of a neighboring image.
  const addPhoto = (photos, img, url) => {
    if (!url || photos.length >= 4 || photos.some(photo => photo.url === url)) return;
    for (let el = img.parentElement; el; el = el.parentElement) {
      if (getComputedStyle(el).opacity === '0') return;
    }
    const alt = img.getAttribute('alt');
    photos.push({url, alt:alt && alt.length <= 2000 ? alt : undefined});
  };
  const label = richText;
  const name = (node, fallback) => {
    const text = label(node).split('\n')[0].trim();
    return text && !text.startsWith('@') ? text : fallback;
  };
  const userId = one(user, '[data-testid="UserId"]');
  if ((route?.[2] || tab) && user && Array.from(user.querySelectorAll('[data-testid="UserId"]')).filter(identity.shell).length > 1)
    return 'null';
  // X can keep a hidden outgoing column mounted during navigation.
  const shown = selector => Array.from(document.querySelectorAll(selector)).filter(visible);
  // When X mounts a thread over a previous timeline, use only the active
  // dialog. The visible signed-in navigation must still identify the owner.
  const overlays = route?.[2] ? Array.from(document.querySelectorAll('dialog[open],[role="dialog"],[aria-modal="true"]'))
    .filter(el => visible(el) && !el.parentElement.closest('dialog[open],[role="dialog"],[aria-modal="true"]')) : [];
  if (overlays.length > 1) return 'null';
  const primary = overlays.length ? overlays : shown('[data-testid="primaryColumn"]');
  const columns = primary.length ? primary : shown('main,[role="main"]');
  if ((path === '/home' || route?.[2] || tab) && columns.length !== 1) return 'null';
  const column = columns[0];
  if (!column) return 'null';
  const account = {
    handle, id: visible(userId) ? label(userId, 21) : '',
    name: name(user, handle), avatar: accountAvatar(), verified: verified(user, handle)
  };
  // Scrolling down can move the entire Home switcher above the viewport.
  // For read-only page provenance accept a still-rendered pair there. Keep
  // article extraction and every interactive control on their own checks.
  const renderedHomeTab = node => {
    if (node.closest('[hidden],[inert],[aria-hidden="true"]')) return false;
    const box = node.getBoundingClientRect();
    if (!box.width || !box.height || box.right <= 0 || box.left >= innerWidth ||
        box.top >= innerHeight) return false;
    for (let el = node; el; el = el.parentElement) {
      const style = getComputedStyle(el);
      if (style.display === 'none' || style.visibility !== 'visible' || style.opacity === '0') return false;
      if (el === column) break;
    }
    return true;
  };
  const transition = path === '/home' && globalThis[homeChange];
  const active = path === '/home' && (transition
    ? homePair(column, renderedHomeTab)?.find(t => t.active) : readHomeTab(column,renderedHomeTab));
  const home_tab = active ? (active.name === 'for you' ? 'For you' : 'Following') : null;
  if (transition && (!active || active.name !== transition.name)) return 'null';
  const body = node => label(node, 25000);
  const viewed = tab || route;
  const details = viewed && !route?.[2] && !reservedRoute.test(viewed[1])
    ? readProfile(column, viewed[1]) : null;
  if (details === 'conflict') return 'null';
  const feed = tab && readProfileTab();
  if (tab && !feed) return 'null';
  const thread = route?.[2] && readThread();
  if (route?.[2] && !thread) return 'null';
  const posts = [], ancestors = [];
  for (const row of thread ? thread.rows.keys() : (feed?.root || column).querySelectorAll(articleSelector)) {
    if (posts.length >= 24) break;
    // X recycles Home rows while scrolling. Isolate a broken card from
    // the rest of the feed. Owner, tab and navigation checks stay outside.
    try {
      if (!thread && (!visible(row) || !topLevelPost(row))) continue;
      // aria-selected often changes one render before React removes the
      // outgoing list. Never import those articles into the other timeline.
      if (transition && transition.previous.has(row)) continue;
      const meta = thread ? thread.rows.get(row) : postByline(row, route, label);
      if (!meta) continue;
      if (feed && !feed.article(row, meta)) continue;
      const {own, find, test, header, content, time, link, status, created, by, handle: author} = meta;
      if (!link) {
        if (!route?.[2] || route[1].toLowerCase() !== author.toLowerCase() ||
            !(meta.expanded || standalonePost(row, meta))) continue;
      }
      const button = re => Array.from(row.querySelectorAll('button[aria-label],[role="button"][aria-label]'))
        .find(el => own(el) && re.test(el.getAttribute('aria-label').trim()));
      const controls = Array.from(row.querySelectorAll('button,[role="button"]'))
        .filter(el => own(el) && !row.contains(el.closest('div[lang],[data-testid="tweetText"]')));
      const hearts = controls.filter(el => heartState(el) !== null);
      const marks = controls.filter(visible).map(bookmarkState).filter(state => state !== null);
      const bookmarked = marks.length === 1 && typeof marks[0] === 'boolean' ? marks[0] : null;
      const heart = hearts.length === 1 ? hearts[0] : null;
      const like = heart && heartState(heart) === false ? heart : null;
      const unlike = heart && heartState(heart) === true ? heart : null;
      if (tab?.[2] === 'likes' && hearts.length && !unlike) continue;
      const repostControls = controls.filter(el => repostState(el) !== null);
      const repost = repostControls.length === 1 ? repostControls[0] : null;
      const retweet = repost && repostState(repost) === false ? repost : null;
      const undo = repost && repostState(repost) === true ? repost : null;
      const count = node => {
        if (!node) return '';
        const text = node.getAttribute('aria-label') || '';
        return (/^\s*\d/.test(text) ? text.slice(0, 80) : label(node, 40));
      };
      // Only trust the control for this post. An analytics URL in the author's
      // text or in a quoted card isn't a counter for the surrounding article.
      const analytics = Array.from(row.querySelectorAll('a[href*="/analytics"]')).find(a => {
        if (!own(a) || !visible(a) || a.closest('[data-testid="tweetText"],div[lang]') ||
            !a.href.startsWith('https://x.com/')) return false;
        const target = localPath(a).match(/^\/([a-z0-9_]{1,15})\/status\/([1-9]\d{0,19})\/analytics$/i);
        if (!target || target[2] !== (status || route)[2] ||
            (target[1] !== 'i' && target[1].toLowerCase() !== author.toLowerCase())) return false;
        for (let el = a.parentElement; el && el !== row; el = el.parentElement) {
          if (getComputedStyle(el).opacity === '0') return false;
        }
        return true;
      });
      // A recycled row can have a hidden placeholder before the actual
      // player. X also mounts video thumbnails before creating a video node.
      const players = Array.from(row.querySelectorAll(
        '[data-testid="videoPlayer"],[data-testid="videoComponent"],[data-testid="videoPlayerContainer"],video,' +
        '[aria-label="Video player" i],[aria-label="Video" i],[aria-roledescription="video" i],' +
        'button[aria-label="Play video" i],[role="button"][aria-label="Play video" i],' +
        'img[src^="https://pbs.twimg.com/ext_tw_video_thumb/"],img[src^="https://pbs.twimg.com/amplify_video_thumb/"],' +
        'img[src^="https://pbs.twimg.com/tweet_video_thumb/"]'
      )).filter(el => own(el) && !content?.contains(el) && !el.closest('form,[contenteditable="true"]') && visible(el));
      let video = null;
      if (players.length) {
        const node = players.find(el => el.matches('video'));
        const thumbnail = players.find(el => el.matches('img')) || one(players[0], 'img');
        const preview = node?.poster || thumbnail?.currentSrc || thumbnail?.src || '';
        // Never return a stream URL, a blob, or an arbitrary external resource.
        video = {
          poster: preview.length <= 2048 && preview.startsWith('https://pbs.twimg.com/') ? preview : null,
          gif: !!test('gifBadge') || preview.startsWith('https://pbs.twimg.com/tweet_video_thumb/')
        };
      }
      const photos = [];
      for (const img of row.querySelectorAll('[data-testid="tweetPhoto"] img,img[src^="https://pbs.twimg.com/media/"]')) {
        if (!own(img) || content?.contains(img) || header?.contains(img) || players.some(el => el.contains(img)) ||
            img.closest('video,form,[contenteditable],[data-testid="videoPlayer"],[data-testid="videoComponent"],' +
              '[data-testid="videoPlayerContainer"],[data-testid^="card.layout"],[data-testid="replyingTo"]')) continue;
        const anchor = img.closest('a[href]');
        if (anchor) {
          const target = localPath(anchor).match(/^\/(\w{1,15})\/status\/([1-9]\d{0,19})(?:\/photo\/[1-4])?\/?$/i);
          if (!target || anchor.username || anchor.password || target[2] !== (status || route)?.[2] ||
              (target[1] !== 'i' && target[1].toLowerCase() !== author.toLowerCase())) continue;
        }
        addPhoto(photos, img, image(img, 'media'));
        if (photos.length >= 4) break;
      }
      const context = label(test('socialContext')).match(/^(.+) reposted$/i);
      if (tab?.[2] === 'media' && !photos.length && !video) continue;
      // A conversation has already checked the parent link, marker, ownership
      // and scope. Never fall back to an arbitrary link from a rejected marker.
      const parent = !thread && localPath(one(test('replyingTo'), 'a[href*="/status/"]')).match(profile);
      const output = meta.ancestor ? ancestors : posts;
      const quote = quotedPost(row, meta);
      const link_card = !quote && !photos.length && !video ? readLinkCard(row, meta) : undefined;
      const more = postDisclosure(row, meta);
      output.push({
        id: status ? status[2] : null, detail: !link, created_at: created, ...readPostBody(meta, more),
        truncated: !!more || undefined,
        author: { id: '', handle: author, name: name(by, author), verified: verified(header || by, author),
          avatar: bylinePortrait(row, author, own, path === '/home') },
        bookmarked, liked: unlike ? true : like ? false : null, reposted: undo ? true : retweet ? false : null,
        replies: replyTotal(meta, controls, count), reposts: count(undo || retweet), likes: count(unlike || like),
        views: analytics ? count(analytics) : null,
        quote, link_card, photos, video, reposted_by: context ? context[1] : null,
        reply_to: meta.replyTo || parent?.[2] || null,
        parent_offscreen: meta.parentOffscreen || undefined
      });
    } catch (error) {
      if (path !== '/home') throw error;
    }
  }
  if (overlays.length && !thread?.paged && !posts.some(p => (p.id === route[2] || p.detail) &&
      (route[1] === 'i' || p.author.handle.toLowerCase() === route[1].toLowerCase()))) return 'null';
  const tiles = tab?.[2] === 'media' ? feed.tiles() : undefined;
  if (feed && !posts.length && !tiles?.length && feed.pending) return 'null';
  // Keep excluding the outgoing rows, but let the next user-initiated
  // switch recover if the confirmed feed later loses its tab bar.
  if (transition && posts.length) transition.settled = true;
  return JSON.stringify({ path, home_tab, account, profile: details, posts, tiles, ancestors,
    sidebar: path === '/home' && columns.length === 1 ? homeSidebar() : undefined,
    continued_profile: feed && !details ? tab[1] : undefined,
    thread_pending: !!thread?.pending, thread_ended: !!thread?.ended });
})()
"#
);

fn valid_id(id: &str) -> bool {
    (1..=20).contains(&id.len()) && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn valid_handle(handle: &str) -> bool {
    (1..=15).contains(&handle.len())
        && handle
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !matches!(
            handle.to_ascii_lowercase().as_str(),
            "i" | "home"
                | "login"
                | "logout"
                | "signup"
                | "signin"
                | "signout"
                | "auth"
                | "oauth"
                | "oauth2"
                | "password"
                | "account"
                | "settings"
                | "messages"
                | "notifications"
                | "compose"
                | "intent"
                | "search"
                | "explore"
                | "bookmarks"
                | "lists"
                | "help"
                | "privacy"
                | "tos"
        )
}

pub fn valid_path(path: &str) -> bool {
    if matches!(path, "/home" | "/notifications/mentions" | "/i/bookmarks") {
        return true;
    }
    let Some(page) = path.strip_prefix('/') else {
        return false;
    };
    if let Some((handle, id)) = page.split_once("/status/") {
        (handle == "i" || valid_handle(handle)) && valid_id(id)
    } else {
        valid_handle(page)
    }
}

/// Exact profile timeline routes. The Likes timeline additionally requires
/// a matching signed-in owner in both the observer and snapshot decoder.
pub fn profile_tab(path: &str) -> Option<(&str, &str)> {
    let (handle, tab) = path.strip_prefix('/')?.split_once('/')?;
    (valid_handle(handle) && matches!(tab, "with_replies" | "media" | "likes"))
        .then_some((handle, tab))
}

/// Only for reading and paging account feeds. Links and manual controls
/// must continue using their narrower route checks.
pub fn valid_feed_path(path: &str) -> bool {
    valid_path(path) || profile_tab(path).is_some()
}

fn image_url(value: &Value, dir: &str) -> Option<String> {
    let source = value.as_str()?;
    if source.len() > 2048 {
        return None;
    }
    let url = Url::parse(source).ok()?;
    (url.scheme() == "https"
        && url.host_str() == Some("pbs.twimg.com")
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.path().starts_with(dir)
        && url.path().len() > dir.len()
        && url
            .query_pairs()
            .all(|(key, _)| matches!(key.as_ref(), "name" | "format"))
        && url.fragment().is_none())
    .then(|| url.to_string())
}

fn author(value: &Value) -> Option<Author> {
    let handle = value["handle"].as_str().filter(|s| valid_handle(s))?;
    let name = value["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(handle);
    Some(Author {
        id: value["id"]
            .as_str()
            .filter(|s| valid_id(s))
            .unwrap_or_default()
            .to_owned(),
        handle: handle.to_owned(),
        name: name.chars().take(128).collect(),
        avatar: image_url(&value["avatar"], "/profile_images/"),
        verified: value["verified"] == true,
    })
}

// X often gives exact totals in accessible button labels but abbreviates
// the visible value. Keep abbreviated totals as estimates of the displayed count.
fn count(value: &Value) -> Option<u64> {
    if let Some(number) = value.as_u64() {
        return Some(number);
    }
    let token = value.as_str()?.split_ascii_whitespace().next()?;
    if token.len() > 40 || !token.as_bytes().first()?.is_ascii_digit() {
        return None;
    }
    let places = match token.as_bytes().last()?.to_ascii_uppercase() {
        b'K' => 3,
        b'M' => 6,
        b'B' => 9,
        _ => 0,
    };
    if places > 0 {
        let digits = &token[..token.len() - 1];
        let (whole, fraction) = match digits.split_once([',', '.']) {
            Some((_, "")) => return None,
            Some(parts) => parts,
            None => (digits, ""),
        };
        if fraction.len() > places {
            return None;
        }
        return format!("{whole}{fraction:0<places$}").parse().ok();
    }
    let Some(separator) = token.chars().find(|c| !c.is_ascii_digit()) else {
        return token.parse().ok();
    };
    if !matches!(separator, ',' | '.' | '\u{202f}' | '\u{a0}') {
        return None;
    }
    let mut groups = token.split(separator);
    if groups.next()?.len() > 3 || groups.any(|group| group.len() != 3) {
        return None;
    }
    token.replace(separator, "").parse().ok()
}

/// Banners must be literal public X image URLs. Reject credential, query,
/// fragment, traversal and redirect-like forms before URL normalization.
pub fn banner_owner(source: &str) -> Option<&str> {
    let mut parts = source
        .strip_prefix("https://pbs.twimg.com/profile_banners/")?
        .split('/');
    let owner = parts.next().filter(|s| valid_id(s))?;
    parts.next().filter(|s| valid_id(s))?;
    if let Some(size) = parts.next()
        && !matches!(
            size,
            "300x100"
                | "600x200"
                | "1500x500"
                | "web"
                | "web_retina"
                | "mobile"
                | "mobile_retina"
                | "ipad"
                | "ipad_retina"
        )
    {
        return None;
    }
    parts.next().is_none().then_some(owner)
}

pub(crate) fn profile_image(source: &str) -> bool {
    source
        .strip_prefix("https://pbs.twimg.com/profile_images/")
        .and_then(|p| p.split_once('/'))
        .is_some_and(|(image, name)| {
            valid_id(image)
                && !matches!(name, "" | "." | "..")
                && name.len() <= 256
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        })
}

fn profile(value: &Value, path: &str, owner: &Author) -> Option<Profile> {
    let target = profile_tab(path)
        .map(|(handle, _)| handle)
        .or_else(|| path.strip_prefix('/').filter(|s| valid_handle(s)))?;
    let mut author = author(value)?;
    if !author.handle.eq_ignore_ascii_case(target) {
        return None;
    }
    // An avatar's numeric path identifies an image, not a user. Never
    // promote a viewed profile to the role of the verified account.
    author.id.clear();
    let mine = owner.handle.eq_ignore_ascii_case(target);
    let banner = value["banner"]
        .as_str()
        .filter(|s| {
            banner_owner(s).is_some_and(|id| !mine || owner.id.is_empty() || id == owner.id)
        })
        .map(str::to_owned);
    author.avatar = author
        .avatar
        .filter(|url| value["avatar"].as_str() == Some(url) && profile_image(url));
    let field = |key: &str, max: usize| {
        let text = value[key].as_str()?.trim();
        (!text.is_empty()
            && text.chars().count() <= max
            && !text.chars().any(|c| c.is_control() && c != '\n'))
        .then(|| text.to_owned())
    };
    let number = |key: &str| {
        let raw = &value[key];
        count(raw)?;
        raw.as_str()?
            .split_ascii_whitespace()
            .next()
            .map(str::to_owned)
    };
    let website = value["website"].as_object().and_then(|site| {
        let label = site.get("label")?.as_str()?;
        if label.starts_with(['@', '#', '$']) || label.chars().count() > 256 {
            return None;
        }
        Some(ProfileWebsite {
            target: anchor_target(&value["website"], label)?,
            label: label.into(),
        })
    });
    let post_count = number("post_count").filter(|token| {
        value["post_count"]
            .as_str()
            .and_then(|raw| raw.strip_prefix(token))
            .is_some_and(|suffix| {
                suffix.eq_ignore_ascii_case(" post") || suffix.eq_ignore_ascii_case(" posts")
            })
    });
    Some(Profile {
        follow: if mine {
            None
        } else {
            crate::follow::Control::parse(&value["follow"])
        },
        author,
        banner,
        bio: field("bio", 512),
        location: field("location", 128),
        website,
        post_count,
        follows_you: !mine && value["follows_you"] == true,
        joined: field("joined", 96),
        following: number("following"),
        followers: number("followers"),
    })
}

// Only the single expanded detail row can use an unlinked timestamp. A
// named route and its author must match, and an explicit permalink wins.
fn unlinked_detail<'a>(path: &'a str, rows: &[Value]) -> Option<&'a str> {
    let (handle, id) = path.strip_prefix('/')?.split_once("/status/")?;
    if handle == "i" || rows.iter().any(|row| row["id"] == id) {
        return None;
    }
    let mut details = rows.iter().filter(|row| row["detail"] == true);
    let row = details.next()?;
    (details.next().is_none()
        && row["id"].is_null()
        && row["author"]["handle"]
            .as_str()?
            .eq_ignore_ascii_case(handle))
    .then_some(id)
}

fn quotation(raw: &Value, parent: &str) -> Option<Box<crate::QuotedPost>> {
    let id = raw["id"].as_str().filter(|s| valid_id(s) && *s != parent)?;
    let text = raw["text"].as_str()?.trim();
    let photo = image_url(&raw["photo"], "/media/");
    if text.is_empty() && photo.is_none() {
        return None;
    }
    Some(Box::new(crate::QuotedPost {
        id: id.into(),
        author: author(&raw["author"])?,
        text: text.chars().take(1800).collect(),
        photo,
    }))
}

fn anchor_target(record: &Value, label: &str) -> Option<crate::links::Target> {
    use crate::links::{Target, from_anchor};

    if record["label"].as_str()? != label {
        return None;
    }
    let direct = from_anchor(label, record["href"].as_str()?)?;
    // X can display the original URL as the tooltip of a t.co link.
    // Accept it only when the visible URL independently corroborates it.
    // An ordinary href can never be overwritten by a tooltip.
    if let Target::Web(short) = &direct
        && short.starts_with("https://t.co/")
        && let Some(title) = record["title"]
            .as_str()
            .filter(|s| s.starts_with("https://"))
        && let Some(target) = from_anchor(label, title)
        && !matches!(&target, Target::Web(url) if url.starts_with("https://t.co/"))
    {
        return Some(target);
    }
    Some(direct)
}

/// JS string ranges are UTF-16 code units. Convert both endpoints in a
/// single forward pass and refuse unsorted, overlapping or split-surrogate
/// spans. Only the text outside observed anchors is eligible for scanning.
fn body_links(text: &str, records: &Value) -> Option<Vec<crate::links::Link>> {
    use crate::links::{Link, scan};

    const MAX: usize = 64;
    if records.is_null() {
        return Some(scan(text));
    }
    let records = records.as_array().filter(|list| list.len() <= MAX)?;
    let mut chars = text.chars();
    let (mut units, mut bytes) = (0, 0);
    let mut byte_offset = |end: u64| {
        while units < end {
            let ch = chars.next()?;
            units += ch.len_utf16() as u64;
            bytes += ch.len_utf8();
        }
        (units == end).then_some(bytes)
    };
    let mut spans = Vec::with_capacity(records.len());
    let mut links = Vec::new();
    for record in records {
        let start = byte_offset(record["start"].as_u64()?)?;
        let end = byte_offset(record["end"].as_u64()?)?;
        if start >= end {
            return None;
        }
        let range = start..end;
        if crate::links::boundary(text, &range)
            && let Some(target) = anchor_target(record, text.get(range.clone())?)
        {
            links.push(Link {
                range: range.clone(),
                target,
            });
        }
        spans.push(range);
    }
    links.extend(scan(text).into_iter().filter(|link| {
        spans
            .iter()
            .all(|span| span.end <= link.range.start || link.range.end <= span.start)
    }));
    links.sort_unstable_by_key(|link| link.range.start);
    links.truncate(MAX);
    Some(links)
}

fn photo_description(raw: &Value) -> Option<String> {
    let text = raw.as_str()?;
    if text.len() > 4000 || text.chars().count() > 1000 {
        return None;
    }
    let mut alt = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = !alt.is_empty();
        } else if !c.is_control()
            && !matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        {
            if space {
                alt.push(' ');
                space = false;
            }
            alt.push(c);
        }
    }
    if alt.is_empty() {
        return None;
    }
    // Ignore accessibility placeholders, including numbered gallery slots.
    let label = alt.to_ascii_lowercase();
    let words = label.split_whitespace().take(5).collect::<Vec<_>>();
    let number = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let placeholder = match words.as_slice() {
        ["alt"] | ["image", "description"] | ["embedded", "image"] => true,
        ["image" | "photo" | "video" | "gif" | "media", rest @ ..] => match rest {
            [] => true,
            [n] => number(n),
            [n, "of", total] => number(n) && number(total),
            _ => false,
        },
        _ => false,
    };
    (!placeholder).then_some(alt)
}

// Validate each pair together, before dropping duplicate or untrusted URLs.
// Older snapshots contain just the URL and have no description.
fn post_photos(row: &Value) -> (Vec<String>, Vec<Option<String>>) {
    let mut photos = Vec::new();
    let mut descriptions = Vec::new();
    for entry in row["photos"].as_array().into_iter().flatten().take(4) {
        let source = entry.get("url").unwrap_or(entry);
        if let Some(url) = image_url(source, "/media/")
            && source.as_str() == Some(url.as_str())
            && !photos.contains(&url)
        {
            photos.push(url);
            descriptions.push(photo_description(&entry["alt"]));
        }
    }
    (photos, descriptions)
}

fn post(row: &Value, detail: Option<&str>) -> Option<Post> {
    let id = if row["detail"] == true {
        detail?
    } else {
        row["id"].as_str().filter(|s| valid_id(s))?
    };
    let text = row["text"].as_str()?.trim();
    let (photos, photo_descriptions) = post_photos(row);
    let video = row["video"]
        .as_object()
        .filter(|_| row["video"]["gif"].is_boolean())
        .map(|_| crate::Video::from_preview(&row["video"]["poster"], row["video"]["gif"] == true));
    let quote = quotation(&row["quote"], id);
    let link_card = (photos.is_empty() && video.is_none() && quote.is_none())
        .then(|| crate::link_card::parse(&row["link_card"]))
        .flatten()
        .map(Box::new);
    if (text.is_empty()
        && photos.is_empty()
        && video.is_none()
        && quote.is_none()
        && link_card.is_none())
        || text.chars().count() > 25_000
    {
        return None;
    }
    Some(Post {
        id: id.to_owned(),
        author: author(&row["author"])?,
        text: text.to_owned(),
        links: body_links(text, &row["anchors"]).unwrap_or_default(),
        link_card,
        truncated: !text.is_empty() && row["truncated"] == true,
        created_at: row["created_at"].as_str()?.parse().ok()?,
        replies: count(&row["replies"]).unwrap_or_default(),
        likes: count(&row["likes"]).unwrap_or_default(),
        reposts: count(&row["reposts"]).unwrap_or_default(),
        views: count(&row["views"]),
        photos,
        photo_descriptions,
        video,
        reply_to: row["reply_to"]
            .as_str()
            .filter(|s| valid_id(s))
            .map(str::to_owned),
        quote,
        reposted_by: row["reposted_by"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(128).collect()),
    })
}

// Grid links have neither a byline clock nor a row of action controls.
// A modern X status ID contains the creation timestamp. Do not substitute
// the current time, a neighboring author's metadata, or assumed reactions.
fn media_tile(row: &Value, target: &str, profile: Option<&Profile>) -> Option<Post> {
    let id = row["id"]
        .as_str()
        .filter(|s| s.len() >= 16 && valid_id(s))?;
    let millis = ((id.parse::<u64>().ok()? >> 22) as i64) + 1_288_834_974_657;
    let created_at = chrono::DateTime::from_timestamp_millis(millis)?;
    if created_at > chrono::Utc::now() + chrono::Duration::days(1) {
        return None;
    }
    let handle = row["handle"]
        .as_str()
        .filter(|s| s.eq_ignore_ascii_case(target))?;
    let (photos, photo_descriptions) = post_photos(row);
    let video = row["poster"].as_str().and_then(|poster| {
        let gif = poster.starts_with("https://pbs.twimg.com/tweet_video_thumb/");
        let video = crate::Video::from_preview(&row["poster"], gif);
        (video.poster.as_deref() == Some(poster)).then_some(video)
    });
    if photos.is_empty() && video.is_none() {
        return None;
    }
    let text = row["caption"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(1000)
        .collect();
    let author = profile.map(|p| p.author.clone()).unwrap_or_else(|| Author {
        id: String::new(),
        handle: handle.to_owned(),
        name: handle.to_owned(),
        avatar: None,
        verified: false,
    });
    Some(Post {
        id: id.to_owned(),
        author,
        text,
        links: Vec::new(),
        created_at,
        photos,
        photo_descriptions,
        video,
        replies: 0,
        reposts: 0,
        likes: 0,
        views: None,
        reply_to: None,
        quote: None,
        link_card: None,
        truncated: false,
        reposted_by: None,
    })
}

// X IDs do not fit in a JavaScript Number. Compare their canonical decimal
// representations without truncating IDs or trusting a rendered dateline.
fn older(parent: &str, child: &str) -> bool {
    (parent.len(), parent) < (child.len(), child)
}

fn ancestor_chain(rows: &[Value], focal: &Post, visible: &HashSet<String>) -> Option<Vec<Post>> {
    if rows.len() > 8 {
        return None;
    }
    let mut chain = Vec::with_capacity(rows.len());
    for row in rows {
        let parent = post(row, None)?;
        if visible.contains(&parent.id) {
            return None;
        }
        chain.push(parent);
    }
    // Validate every edge, including the last one into the selected post.
    // A partial, recycled or reordered context cannot displace a valid post.
    for (parent, child) in chain.iter().zip(chain.iter().skip(1).chain([focal])) {
        if child.reply_to.as_deref() != Some(&parent.id) || !older(&parent.id, &child.id) {
            return None;
        }
    }
    if let Some(first) = chain.first_mut() {
        first.reply_to = None;
    }
    Some(chain)
}

impl Snapshot {
    /// Keep Home rows and their associated observations together. A discarded
    /// row must not affect a newer like, repost or bookmark in another view.
    pub fn retain_home_posts(&mut self, keep: impl FnMut(&Post) -> bool) {
        if self.path != "/home" {
            return;
        }
        self.posts.retain(keep);
        let ids: HashSet<_> = self.posts.iter().map(|post| post.id.as_str()).collect();
        for states in [
            &mut self.like_known,
            &mut self.liked,
            &mut self.repost_known,
            &mut self.reposted,
            &mut self.bookmark_known,
            &mut self.bookmarked,
        ] {
            states.retain(|id| ids.contains(id.as_str()));
        }
    }

    fn reactions(&mut self, row: &Value, id: &str) {
        for (key, known, active) in [
            ("bookmarked", &mut self.bookmark_known, &mut self.bookmarked),
            ("liked", &mut self.like_known, &mut self.liked),
            ("reposted", &mut self.repost_known, &mut self.reposted),
        ] {
            if let Some(state) = row[key].as_bool() {
                known.push(id.to_owned());
                if state {
                    active.push(id.to_owned());
                }
            }
        }
    }
}

pub fn parse_snapshot(input: &str) -> Result<Snapshot, String> {
    const INVALID: &str = "Open your signed-in X Home, Mentions, profile or a post first.";
    if input.len() > 2 * 1024 * 1024 {
        return Err("The visible X timeline exceeded the snapshot size limit.".into());
    }
    let data: Value = serde_json::from_str(input).map_err(|_| INVALID)?;
    let path = data["path"]
        .as_str()
        .filter(|s| valid_feed_path(s))
        .ok_or(INVALID)?;
    let account = author(&data["account"]).ok_or(INVALID)?;
    let tab = profile_tab(path);
    if let Some((target, name)) = tab {
        if name == "likes" && !target.eq_ignore_ascii_case(&account.handle) {
            return Err(INVALID.into());
        }
        // Once the header has scrolled away, the isolated reader can
        // attest to a continuation of the original, verified timeline.
        if data["profile"].is_null()
            && !data["continued_profile"]
                .as_str()
                .is_some_and(|handle| handle.eq_ignore_ascii_case(target))
        {
            return Err(INVALID.into());
        }
    }
    let profile = if data["profile"].is_null() {
        None
    } else {
        Some(profile(&data["profile"], path, &account).ok_or(INVALID)?)
    };
    let home_tab = data["home_tab"]
        .as_str()
        .map(str::trim)
        .filter(|s| path == "/home" && !s.is_empty() && s.chars().count() <= 48)
        .map(str::to_owned);
    let rows = data["posts"]
        .as_array()
        .filter(|a| a.len() <= 24)
        .ok_or(INVALID)?;
    let thread_pending = path.contains("/status/") && data["thread_pending"] == true;
    let mut snapshot = Snapshot {
        path: path.to_owned(),
        thread_pending,
        thread_ended: path.contains("/status/") && !thread_pending && data["thread_ended"] == true,
        home_tab,
        sidebar: if path == "/home" {
            crate::home_sidebar::parse(&data["sidebar"], &account.handle)
        } else {
            Default::default()
        },
        account,
        profile,
        ancestors: Vec::new(),
        posts: Vec::new(),
        media_tiles: HashSet::new(),
        like_known: Vec::new(),
        repost_known: Vec::new(),
        bookmark_known: Vec::new(),
        bookmarked: Vec::new(),
        liked: Vec::new(),
        reposted: Vec::new(),
    };
    let detail = unlinked_detail(path, rows);
    let thread = path
        .strip_prefix('/')
        .and_then(|s| s.split_once("/status/"));
    let parents = data["ancestors"].as_array().filter(|a| !a.is_empty());
    let mut seen = HashSet::new();
    for row in rows {
        let Some(mut post) = post(row, detail) else {
            continue;
        };
        if let Some((target, name)) = tab {
            if name == "likes" {
                if row["liked"] == false {
                    continue;
                }
            } else if !target.eq_ignore_ascii_case(&post.author.handle)
                || name == "media" && post.photos.is_empty() && post.video.is_none()
            {
                continue;
            }
        }
        if let Some((handle, id)) = thread {
            post.reply_to = post.reply_to.filter(|parent| {
                if !older(parent, &post.id) {
                    return false;
                }
                let offscreen = row["parent_offscreen"] == true;
                if post.id == id {
                    snapshot.posts.is_empty()
                        && (handle == "i" || handle.eq_ignore_ascii_case(&post.author.handle))
                        && (offscreen || parents.is_some())
                } else {
                    parent == id || older(id, parent) && (seen.contains(parent) || offscreen)
                }
            });
        }
        if !seen.insert(post.id.clone()) {
            continue;
        }
        snapshot.reactions(row, &post.id);
        snapshot.posts.push(post);
    }
    if let Some((_, id)) = thread
        && let Some(focal) = snapshot.posts.first_mut()
        && focal.id == id
        && let Some(parents) = parents
    {
        if let Some(chain) = ancestor_chain(parents, focal, &seen) {
            for (row, parent) in parents.iter().zip(&chain) {
                snapshot.reactions(row, &parent.id);
            }
            snapshot.ancestors = chain;
        } else {
            focal.reply_to = None;
        }
    }
    if let Some((target, "media")) = tab
        && let Some(tiles) = data["tiles"].as_array()
    {
        if tiles.len() > 24 {
            return Err(INVALID.into());
        }
        for row in tiles {
            if snapshot.posts.len() == 24 {
                break;
            }
            if let Some(tile) = media_tile(row, target, snapshot.profile.as_ref())
                && seen.insert(tile.id.clone())
            {
                snapshot.media_tiles.insert(tile.id.clone());
                snapshot.posts.push(tile);
            }
        }
    }
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "path":"/home",
            "account":{"handle":"Owner","name":"The Reader"},
            "posts":[
                {"id":"11","author":{"handle":"Writer","name":"One"},
                 "created_at":"2026-01-01T00:00:00.000Z","text":"First","liked":true,
                 "replies":"1,234 Replies. Reply","likes":"12.3K","reposts":42},
                {"id":"34","author":{"handle":"Other_1","verified":true},
                 "created_at":"2026-01-04T00:00:00Z","text":"Second","reposted":true,
                 "reply_to":"11","photos":["https://pbs.twimg.com/media/a?format=jpg&name=medium"]}
            ]
        })
    }

    #[test]
    fn anchor_offsets_distinguish_repeated_labels_after_utf16_sequences() {
        use crate::links::Target;

        let mut data = sample();
        let text = "🧑🏾‍🎓 Café @reader example.org/ref… → example.org/ref… #Rust";
        let mut anchors = Vec::new();
        for ((pos, label), path) in text.match_indices("example.org/ref…").zip(["ref1", "ref2"]) {
            let start = text[..pos].encode_utf16().count();
            anchors.push(json!({
                "start": start, "end": start + label.encode_utf16().count(), "label":label,
                "href":format!("https://example.org/{path}")
            }));
        }
        data["posts"][0]["text"] = json!(text);
        data["posts"][0]["anchors"] = json!(anchors);
        let page = parse_snapshot(&data.to_string()).unwrap();
        let links = &page.posts[0].links;
        assert_eq!(links.len(), 4);
        assert_eq!(links[0].target, Target::Profile("reader".into()));
        assert_eq!(
            links[1].target,
            Target::Web("https://example.org/ref1".into())
        );
        assert_eq!(
            links[2].target,
            Target::Web("https://example.org/ref2".into())
        );
        assert_eq!(links[3].target, Target::Search("#Rust".into()));
        assert_eq!(&text[links[1].range.clone()], "example.org/ref…");
        assert_eq!(&text[links[2].range.clone()], "example.org/ref…");
        assert!(links.windows(2).all(|w| w[0].range.end <= w[1].range.start));
        assert!(
            !serde_json::to_string(&page.posts[0])
                .unwrap()
                .contains("ref1")
        );
    }

    #[test]
    fn a_short_url_needs_independent_confirmation_before_using_its_title() {
        use crate::links::Target;

        let short = "https://t.co/Abc9";
        let label = "x.com/bob/status/12…";
        let mut anchor =
            json!({"label":label, "href":short, "title":"https://x.com/bob/status/123"});
        assert_eq!(
            anchor_target(&anchor, label),
            Some(Target::Post("/bob/status/123".into()))
        );
        for wrong in [
            "https://x.com/other/status/123",
            "https://t.co/other",
            "javascript:alert(1)",
        ] {
            anchor["title"] = json!(wrong);
            assert_eq!(
                anchor_target(&anchor, label),
                Some(Target::Web(short.into()))
            );
        }
        anchor["href"] = json!("https://x.com/bob/status/124");
        anchor["title"] = json!("https://x.com/bob/status/123");
        assert_eq!(
            anchor_target(&anchor, label),
            Some(Target::Post("/bob/status/124".into()))
        );
        anchor["href"] = json!("https://example.org/wrong");
        assert_eq!(anchor_target(&anchor, label), None);
    }

    #[test]
    fn conflicting_clipped_and_malformed_anchors_never_become_plaintext_links() {
        let text = "🌊 @bob @bob #ok";
        let first = json!({"start":3,"end":7,"label":"@bob","href":"/someone_else"});
        let second = json!({"start":8,"end":12});
        let links = body_links(text, &json!([first, second])).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(&text[links[0].range.clone()], "#ok");
        for bad in [
            json!([{"start":1,"end":7}]),
            json!([{"start":3,"end":3}]),
            json!([{"start":3,"end":9999999}]),
            json!([second, first]),
            json!([first, first]),
            json!(vec![&first; 65]),
            json!(false),
        ] {
            assert!(body_links(text, &bad).is_none());
        }
        for (body, label, href, start, end) in [
            ("@alice", "@bob", "/bob", 0, 6),
            ("hey@bob", "@bob", "/bob", 3, 7),
            (
                "example.org.evil",
                "example.org",
                "https://example.org",
                0,
                11,
            ),
            (
                "https://example.org",
                "https://example.org",
                "https://example.com",
                0,
                19,
            ),
        ] {
            let span = json!([{"start":start,"end":end,"label":label,"href":href}]);
            assert!(body_links(body, &span).unwrap().is_empty());
        }
        assert_eq!(body_links(text, &Value::Null).unwrap().len(), 3);
    }

    #[test]
    fn profile_tabs_are_exact_read_only_paths() {
        for tab in ["with_replies", "media", "likes"] {
            let path = format!("/Reader_1/{tab}");
            assert_eq!(profile_tab(&path), Some(("Reader_1", tab)));
            assert!(valid_feed_path(&path));
            assert!(!valid_path(&path));
        }
        for path in [
            "/reader/likes/",
            "/reader/likes?q",
            "/reader/LIKES",
            "/reader/with_replies#tag",
            "/reader/%6dedia",
            "/i/media",
            "/notifications/media",
            "/reader/followers",
            "/reader/status/1/media",
            "/bad-name/media",
            "https://x.com/reader/media",
        ] {
            assert!(!valid_feed_path(path), "{path}");
        }
    }

    #[test]
    fn profiles_require_a_verified_target_and_likes_are_private_to_the_reader() {
        let mut data = sample();
        data["path"] = json!("/Writer/with_replies");
        assert!(parse_snapshot(&data.to_string()).is_err());
        data["profile"] = json!({"handle":"Other_1"});
        assert!(parse_snapshot(&data.to_string()).is_err());
        data["profile"] = json!({"handle":"writer"});
        let replies = parse_snapshot(&data.to_string()).unwrap();
        assert_eq!(replies.posts.len(), 1);
        assert_eq!(replies.posts[0].id, "11");
        assert_eq!(replies.account.handle, "Owner");
        assert!(replies.repost_known.is_empty());
        data["path"] = json!("/writer/likes");
        assert!(parse_snapshot(&data.to_string()).is_err());
        data["profile"] = Value::Null;
        data["continued_profile"] = json!("writer");
        assert!(parse_snapshot(&data.to_string()).is_err());
        data["path"] = json!("/OWNER/likes");
        assert!(parse_snapshot(&data.to_string()).is_err());
        data["continued_profile"] = json!("Owner");
        data["posts"][1]["liked"] = json!(false);
        let page = parse_snapshot(&data.to_string()).unwrap();
        assert_eq!(page.posts.len(), 1);
        assert_eq!(page.liked, ["11"]);
        assert!(page.profile.is_none());
    }

    #[test]
    fn each_photo_keeps_its_own_description_after_filtering() {
        let mut data = sample();
        let first = "https://pbs.twimg.com/media/first.jpg";
        let last = "https://pbs.twimg.com/media/last.jpg";
        data["posts"][0]["photos"] = json!([
            {"url":"https://untrusted.example/media/a", "alt":"Wrong host"},
            {"url":first, "alt":"  Frost   on\n🌻 petals "},
            {"url":first, "alt":"Duplicate"},
            {"url":last, "alt":"Sea at dawn"}
        ]);
        let page = parse_snapshot(&data.to_string()).unwrap();
        let post = &page.posts[0];
        assert_eq!(post.photos, [first, last]);
        assert_eq!(post.photo_description(0), Some("Frost on 🌻 petals"));
        assert_eq!(post.photo_description(1), Some("Sea at dawn"));
        assert_eq!(post.photo_description(2), None);
        assert_eq!(page.posts[1].photo_description(0), None);
        let saved = serde_json::to_string(post).unwrap();
        assert!(!saved.contains("Sea at dawn") && !saved.contains("photo_descriptions"));
        let restored: Post = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.photos, post.photos);
        assert_eq!(restored.photo_description(0), None);
    }

    #[test]
    fn a_gallery_slot_without_alt_never_borrows_from_another_photo() {
        let mut data = sample();
        data["path"] = json!("/writer/status/11");
        data["posts"][0]["photos"] = json!([
            {"url":"https://pbs.twimg.com/media/a", "alt":"Image 1 of 4"},
            {"url":"https://pbs.twimg.com/media/b"},
            {"url":"https://pbs.twimg.com/media/c", "alt":"🧑🏾‍🎓 outside\u{202e} school"},
            {"url":"https://pbs.twimg.com/media/d", "alt":"x".repeat(1001)}
        ]);
        let page = parse_snapshot(&data.to_string()).unwrap();
        let post = &page.posts[0];
        assert_eq!(post.photos.len(), 4);
        assert_eq!(post.photo_description(0), None);
        assert_eq!(post.photo_description(1), None);
        assert_eq!(post.photo_description(2), Some("🧑🏾‍🎓 outside school"));
        assert_eq!(post.photo_description(3), None);
    }

    #[test]
    fn photo_descriptions_are_bounded_plain_text() {
        for label in [
            "", "\u{200b}", " ALT ", "Image", "Photo 4", "Media", "gIf", "VIDEO",
        ] {
            assert_eq!(photo_description(&json!(label)), None, "{label:?}");
        }
        let full = "🪴".repeat(1000);
        assert_eq!(photo_description(&json!(full)), Some(full));
        assert_eq!(
            photo_description(&json!("Image of a moth")).as_deref(),
            Some("Image of a moth")
        );
    }

    #[test]
    fn grid_captions_have_no_engagement_and_never_replace_full_posts() {
        let mut data = sample();
        data["path"] = json!("/other_1/media");
        data["profile"] = json!({"handle": "Other_1", "name": "Artist"});
        data["posts"][1]["id"] = json!("2006697159029687507");
        data["tiles"] = json!([
            {"handle":"Other_1","id":"2006697159029687507","caption":"Partial",
             "photos":["https://pbs.twimg.com/media/image.jpg"]},
            {"handle":"other_1","id":"2006696907371447506","caption":"Caption",
             "photos":[{"url":"https://pbs.twimg.com/media/demo.jpg?name=small","alt":"A rocky coastline"},
                       {"url":"https://pbs.twimg.com/media/another.jpg","alt":"Image"}],
             "likes":123,"liked":true,"reposted":true,"bookmarked":true,"views":1234},
            {"handle":"owner","id":"2006696907371447507","photos":["https://pbs.twimg.com/media/other.jpg"]},
            {"handle":"other_1","id":"2006696907371447508","poster":"https://video.twimg.com/video.mp4"},
            {"handle":"other_1","id":"2006696907371447509","photos":["https://pbs.twimg.com/media/sample.jpg?token=1"]},
            {"handle":"other_1","id":"99","photos":["https://pbs.twimg.com/media/no-date.jpg"]},
            {"handle":"other_1","id":"18446744073709551615","photos":["https://pbs.twimg.com/media/future.jpg"]}
        ]);
        let page = parse_snapshot(&data.to_string()).unwrap();
        assert_eq!(page.posts.len(), 2);
        assert_eq!(page.posts[0].text, "Second");
        assert_eq!(page.media_tiles.len(), 1);
        let tile = &page.posts[1];
        assert!(page.media_tiles.contains(&tile.id));
        assert_eq!(tile.author.name, "Artist");
        assert_eq!(tile.text, "Caption");
        assert_eq!(tile.photo_description(0), Some("A rocky coastline"));
        assert_eq!(tile.photo_description(1), None);
        assert_eq!(tile.created_at.to_rfc3339(), "2026-01-01T12:00:00+00:00");
        assert_eq!(tile.views, None);
        assert_eq!(tile.likes, 0);
        assert!(page.like_known.is_empty() && page.bookmark_known.is_empty());
        assert_eq!(page.reposted, ["2006697159029687507"]);
        data["path"] = json!("/home");
        data["profile"] = Value::Null;
        assert!(
            parse_snapshot(&data.to_string())
                .unwrap()
                .media_tiles
                .is_empty()
        );
    }

    #[test]
    fn profile_metadata_belongs_to_the_viewed_route_and_preserves_displayed_totals() {
        let mut data = json!({
            "path":"/Artist", "account":{"handle":"reader","id":"11"}, "posts":[],
            "profile":{"handle":"artist","name":"Mina Park","verified":true,"id":"99",
                "avatar":"https://pbs.twimg.com/profile_images/123/image_400x400.jpg",
                "banner":"https://pbs.twimg.com/profile_banners/99/100/1500x500",
                "bio":"Making music 🎧", "location":"Sydney", "joined":"Joined May 2021",
                "following":"0 Following", "followers":"2.3K Followers"}
        });
        let page = parse_snapshot(&data.to_string()).unwrap();
        assert_eq!(page.account.handle, "reader");
        assert!(page.posts.is_empty());
        let details = page.profile.unwrap();
        assert_eq!(details.author.name, "Mina Park");
        assert!(details.author.verified && details.author.avatar.is_some());
        assert!(details.author.id.is_empty() && details.banner.is_some());
        assert_eq!(details.bio.as_deref(), Some("Making music 🎧"));
        assert_eq!(details.location.as_deref(), Some("Sydney"));
        assert_eq!(details.joined.as_deref(), Some("Joined May 2021"));
        assert_eq!(details.followers.as_deref(), Some("2.3K"));
        assert_eq!(details.following.as_deref(), Some("0"));
        for wrong in ["/other", "/artist/status/12", "/home", "/i/bookmarks"] {
            data["path"] = json!(wrong);
            assert!(parse_snapshot(&data.to_string()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn profile_totals_and_verified_website_targets_are_scoped_and_optional() {
        use crate::links::Target;
        let mut data = json!({
            "path":"/artist", "account":{"handle":"reader"}, "posts":[],
            "profile":{"handle":"artist", "post_count":"1,234 posts", "follows_you":true,
                "website":{"label":"example.org/music", "href":"https://t.co/Ab12", "title":"https://example.org/music"}}
        });
        let read = |value: &Value| parse_snapshot(&value.to_string()).unwrap().profile.unwrap();
        let header = read(&data);
        assert_eq!(header.post_count.as_deref(), Some("1,234"));
        assert!(header.follows_you);
        let site = header.website.unwrap();
        assert_eq!(site.label, "example.org/music");
        assert_eq!(site.target, Target::Web("https://example.org/music".into()));
        data["account"]["handle"] = json!("ARTIST");
        assert!(!read(&data).follows_you);
        data["profile"]["website"]["title"] = json!("https://example.org/fake");
        assert_eq!(
            read(&data).website.unwrap().target,
            Target::Web("https://t.co/Ab12".into())
        );
        for bad in [
            "1,23 posts",
            "9 likes",
            "1 post today",
            "12.4M",
            "2.2 posts",
        ] {
            data["profile"]["post_count"] = json!(bad);
            assert!(read(&data).post_count.is_none(), "{bad}");
        }
        for bad in [
            "https://example.org/fake",
            "https://x.com/artist",
            "file:///tmp/fake",
            "https://fake@example.org/music",
            "http://example.org/music",
        ] {
            data["profile"]["website"]["href"] = json!(bad);
            assert!(read(&data).website.is_none(), "{bad}");
        }
        data["profile"]["website"] = json!({"label":"x.com/author","href":"https://x.com/author"});
        assert_eq!(
            read(&data).website.unwrap().target,
            Target::Profile("author".into())
        );
    }

    #[test]
    fn missing_or_unsafe_profile_values_stay_absent() {
        let mut data = json!({
            "path":"/reader", "account":{"handle":"Reader","id":"42"}, "posts":[],
            "profile":{"handle":"reader", "followers":"Unknown", "following":"1..2M",
                "bio":"a".repeat(513), "location":" ", "joined":false}
        });
        for (banner, avatar) in [
            (
                "https://pbs.twimg.com/profile_banners/999/10/1500x500",
                "http://pbs.twimg.com/profile_images/1/image.jpg",
            ),
            (
                "https://pbs.twimg.com/profile_banners/42/10?token=123",
                "https://pbs.twimg.com/profile_images/1/image.jpg?name=tracking",
            ),
            (
                "https://example.org/profile_banners/42/10",
                "https://pbs.twimg.com/other/../profile_images/1/image.jpg",
            ),
            (
                "https://pbs.twimg.com@bad.test/profile_banners/42/10",
                "https://pbs.twimg.com/profile_images/1/a%2fb.png",
            ),
            (
                "https://pbs.twimg.com/profile_banners/42/10/../../11",
                "https://pbs.twimg.com/media/any.jpg",
            ),
        ] {
            data["profile"]["banner"] = json!(banner);
            data["profile"]["avatar"] = json!(avatar);
            let details = parse_snapshot(&data.to_string()).unwrap().profile.unwrap();
            assert!(details.author.avatar.is_none() && details.banner.is_none());
            assert!(details.following.is_none() && details.followers.is_none());
            assert!(
                details.joined.is_none() && details.location.is_none() && details.bio.is_none()
            );
        }
    }

    #[test]
    fn bookmarks_have_an_exact_route_and_unknown_is_distinct_from_removed() {
        let mut data = sample();
        data["path"] = json!("/i/bookmarks");
        data["posts"][0]["bookmarked"] = json!(true);
        data["posts"][1]["bookmarked"] = json!(false);
        let page = parse_snapshot(&data.to_string()).unwrap();
        assert!(page.profile.is_none());
        assert_eq!(page.bookmark_known, ["11", "34"]);
        assert_eq!(page.bookmarked, ["11"]);
        data["posts"][0]["bookmarked"] = json!("conflict");
        let page = parse_snapshot(&data.to_string()).unwrap();
        assert_eq!(page.bookmark_known, ["34"]);
        assert!(page.bookmarked.is_empty());
        for route in [
            "/i/bookmarks/",
            "/i/bookmarks/12",
            "/bookmarks",
            "/i/bookmarks?x",
        ] {
            assert!(!valid_path(route));
        }
    }

    #[test]
    fn live_previews_keep_the_target_out_of_bookmarks_and_respect_existing_media() {
        let mut data = sample();
        let card = json!({"title":"A headline","domain":"t.co",
            "displayed_domain":"example.org","url":"https://t.co/abc123"});
        data["posts"][0]["link_card"] = card.clone();
        data["posts"][0]["truncated"] = json!(true);
        data["posts"][1]["link_card"] = card;
        let parsed = parse_snapshot(&data.to_string()).unwrap();
        let p = &parsed.posts[0];
        assert!(p.truncated && p.link_card.is_some());
        assert!(parsed.posts[1].link_card.is_none());
        let local = serde_json::to_string(p).unwrap();
        for fragment in ["truncated", "t.co", "example.org", "abc123", "A headline"] {
            assert!(!local.contains(fragment));
        }
        data["posts"][0]["text"] = json!("");
        let only = parse_snapshot(&data.to_string()).unwrap().posts.remove(0);
        assert_eq!(only.id, "11");
        assert!(only.text.is_empty() && !only.truncated);
        assert_eq!(only.preview_text(), "A headline");
        data["posts"][0]["link_card"]["url"] = json!("file:///private");
        assert_eq!(parse_snapshot(&data.to_string()).unwrap().posts[0].id, "34");
    }

    #[test]
    fn silent_video_only_post_uses_validated_thumbnail_and_never_a_stream() {
        let mut data = sample();
        data["posts"][0]["text"] = json!("");
        data["posts"][0]["video"] = json!({"gif":false,"poster":"https://pbs.twimg.com/ext_tw_video_thumb/123/pu/img/frame.jpg?name=small"});
        let first = |data: &Value| parse_snapshot(&data.to_string()).unwrap().posts.remove(0);
        let post = first(&data);
        assert_eq!(post.id, "11");
        assert!(post.video.unwrap().poster.is_some());
        for url in [
            "blob:https://x.com/123",
            "https://pbs.twimg.com.example.org/media/x",
            "https://example.org/frame.jpg",
            "https://pbs.twimg.com/media/x?private=1",
            "https://video.twimg.com/video.mp4",
        ] {
            data["posts"][0]["video"] = json!({"gif":true,"poster":url});
            assert_eq!(
                first(&data).video,
                Some(crate::Video {
                    gif: true,
                    poster: None
                })
            );
        }
        data["posts"][0]["video"] = Value::Null;
        assert_eq!(first(&data).id, "34");
    }

    #[test]
    fn visible_order_account_attribution_and_reactions() {
        let mut data = sample();
        let duplicate = data["posts"][0].clone();
        data["posts"].as_array_mut().unwrap().push(duplicate);
        let snapshot = parse_snapshot(&data.to_string()).unwrap();
        assert_eq!(snapshot.account.handle, "Owner");
        assert_eq!(snapshot.account.id, "");
        assert_eq!(snapshot.posts.len(), 2);
        assert_eq!(snapshot.posts[0].author.name, "One");
        assert_eq!(snapshot.posts[0].likes, 12_300);
        assert_eq!(snapshot.posts[0].replies, 1_234);
        assert_eq!(snapshot.posts[0].reposts, 42);
        assert_eq!(snapshot.posts[1].reply_to.as_deref(), Some("11"));
        assert_eq!(snapshot.posts[1].photos.len(), 1);
        assert_eq!(snapshot.liked, ["11"]);
        assert_eq!(snapshot.reposted, ["34"]);
        data["account"]["id"] = json!("123");
        assert_eq!(parse_snapshot(&data.to_string()).unwrap().account.id, "123");
        data["account"] = Value::Null;
        assert!(parse_snapshot(&data.to_string()).is_err());
    }

    #[test]
    fn ancestor_context_requires_a_connected_ordered_chain_and_preserves_counters() {
        let mut data = sample();
        data["path"] = json!("/writer/status/11");
        data["posts"][0]["reply_to"] = json!("10");
        data["ancestors"] = json!([
            {"id":"8","author":{"handle":"Older"},"created_at":"2025-01-01T00:00:00Z",
             "text":"Root","replies":900,"reposted":true},
            {"id":"10","author":{"handle":"Writer"},"created_at":"2025-01-02T00:00:00Z",
             "text":"Parent","reply_to":"8","liked":false,"bookmarked":true}
        ]);
        let page = parse_snapshot(&data.to_string()).unwrap();
        assert_eq!(page.ancestors.len(), 2);
        assert_eq!(page.ancestors[0].id, "8");
        assert_eq!(page.ancestors[1].reply_to.as_deref(), Some("8"));
        assert_eq!(page.posts.len(), 2);
        assert_eq!(page.posts[0].id, "11");
        assert_eq!(page.posts[0].replies, 1234);
        assert_eq!(page.posts[0].reply_to.as_deref(), Some("10"));
        assert_eq!(page.posts[1].reply_to.as_deref(), Some("11"));
        assert_eq!(page.like_known, ["11", "10"]);
        assert_eq!(page.liked, ["11"]);
        assert_eq!(page.bookmarked, ["10"]);
        assert_eq!(page.reposted, ["34", "8"]);
        for route in ["/home", "/writer", "/other/status/11", "/writer/status/15"] {
            let mut wrong = data.clone();
            wrong["path"] = json!(route);
            let page = parse_snapshot(&wrong.to_string()).unwrap();
            assert!(page.ancestors.is_empty() && page.bookmarked.is_empty());
        }
        for (slot, replacement) in [
            ("/ancestors/0/id", json!("10")),
            ("/ancestors/0/id", json!("8#fragment")),
            ("/ancestors/1/id", json!("11")),
            ("/ancestors/1/author/handle", json!("invalid-name")),
            ("/ancestors/1/reply_to", Value::Null),
            ("/posts/0/reply_to", json!("8")),
        ] {
            let mut bad = data.clone();
            *bad.pointer_mut(slot).unwrap() = replacement;
            let page = parse_snapshot(&bad.to_string()).unwrap();
            assert!(
                page.ancestors.is_empty() && page.posts[0].reply_to.is_none(),
                "{slot}"
            );
            assert_eq!(page.posts.len(), 2);
            assert_eq!(page.reposted, ["34"]);
            assert!(page.bookmarked.is_empty());
        }
    }

    #[test]
    fn bounded_context_and_no_unsupported_thread_parent_ids() {
        let mut data = sample();
        data["path"] = json!("/i/status/11");
        data["posts"][0]["reply_to"] = json!("10");
        data["posts"][1]["reply_to"] = json!("13");
        let page = parse_snapshot(&data.to_string()).unwrap();
        assert!(page.posts.iter().all(|p| p.reply_to.is_none()));
        data["posts"][0]["parent_offscreen"] = json!(true);
        let page = parse_snapshot(&data.to_string()).unwrap();
        assert!(page.ancestors.is_empty());
        assert_eq!(page.posts[0].reply_to.as_deref(), Some("10"));
        data["posts"][0]["parent_offscreen"] = Value::Null;
        let rows = |first: u32| {
            (first..=10).map(|n| json!({
            "id": n.to_string(), "reply_to": (n - 1).to_string(),
            "author":{"handle":"Writer"}, "created_at":"2025-02-01T00:00:00Z","text":"Entry"
        })).collect::<Vec<_>>()
        };
        data["ancestors"] = json!(rows(3));
        let page = parse_snapshot(&data.to_string()).unwrap();
        assert_eq!(page.ancestors.len(), 8);
        assert!(page.ancestors[0].reply_to.is_none());
        data["ancestors"] = json!(rows(2));
        let page = parse_snapshot(&data.to_string()).unwrap();
        assert!(page.ancestors.is_empty() && page.posts[0].reply_to.is_none());
    }

    #[test]
    fn only_a_confirmed_terminal_status_snapshot_ends_paging() {
        let mut data = sample();
        let ended = |data: &Value| parse_snapshot(&data.to_string()).unwrap().thread_ended;
        data["thread_ended"] = json!(true);
        assert!(!ended(&data));
        data["path"] = json!("/writer/status/11");
        assert!(ended(&data));
        data["thread_pending"] = json!(true);
        assert!(!ended(&data));
        data["thread_pending"] = json!(false);
        data["posts"] = json!([]);
        assert!(ended(&data));
        for value in [Value::Null, json!("true"), json!(1), json!(false)] {
            data["thread_ended"] = value;
            assert!(!ended(&data));
        }
        data["posts"] = sample()["posts"].clone();
        data["posts"][0]["replies"] = json!(1);
        assert!(!ended(&data));
    }

    #[test]
    fn paged_context_preserves_only_an_earlier_verified_reply_parent() {
        let mut data = sample();
        data["path"] = json!("/writer/status/11");
        data["posts"].as_array_mut().unwrap().remove(0);
        let read = |data: &Value| parse_snapshot(&data.to_string()).unwrap().posts.remove(0);
        data["posts"][0]["reply_to"] = json!("23");
        assert!(read(&data).reply_to.is_none());
        data["posts"][0]["parent_offscreen"] = json!(true);
        assert_eq!(read(&data).reply_to.as_deref(), Some("23"));
        for wrong in ["9", "34", "56", "23/other"] {
            data["posts"][0]["reply_to"] = json!(wrong);
            assert!(read(&data).reply_to.is_none());
        }
    }

    #[test]
    fn pending_replies_require_an_explicit_status_loading_signal() {
        let mut data = sample();
        let pending = |data: &Value| parse_snapshot(&data.to_string()).unwrap().thread_pending;
        data["thread_pending"] = json!(true);
        assert!(!pending(&data));
        data["path"] = json!("/writer/status/11");
        assert!(pending(&data));
        for value in [Value::Null, json!("true"), json!(false), json!(1)] {
            data["thread_pending"] = value;
            assert!(!pending(&data));
        }
    }

    #[test]
    fn only_a_unique_matching_detail_row_can_use_the_route_id() {
        let mut data = sample();
        data["path"] = json!("/writer/status/99");
        data["posts"][0]["id"] = Value::Null;
        data["posts"][0]["detail"] = json!(true);
        let ids = |data: &Value| {
            parse_snapshot(&data.to_string())
                .unwrap()
                .posts
                .into_iter()
                .map(|p| p.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&data), ["99", "34"]);
        for route in [
            "/home",
            "/other/status/99",
            "/i/status/99",
            "/writer/status/34",
        ] {
            data["path"] = json!(route);
            assert_eq!(ids(&data), ["34"]);
        }
        data["path"] = json!("/writer/status/99");
        let extra = data["posts"][0].clone();
        data["posts"].as_array_mut().unwrap().push(extra);
        assert_eq!(ids(&data), ["34"]);
    }

    #[test]
    fn home_tab_is_bounded_and_only_valid_on_home() {
        let mut data = sample();
        let tab = |data: &Value| parse_snapshot(&data.to_string()).unwrap().home_tab;
        assert_eq!(tab(&data), None);
        for invalid in ["   ", &"x".repeat(49)] {
            data["home_tab"] = json!(invalid);
            assert_eq!(tab(&data), None);
        }
        data["home_tab"] = json!("  Following ");
        assert_eq!(tab(&data).as_deref(), Some("Following"));
        data["path"] = json!("/notifications/mentions");
        assert_eq!(tab(&data), None);
    }

    #[test]
    fn retaining_home_rows_drops_every_discarded_reaction_observation() {
        let mut data = sample();
        for (index, row) in data["posts"].as_array_mut().unwrap().iter_mut().enumerate() {
            row["liked"] = json!(index == 0);
            row["reposted"] = json!(true);
            row["bookmarked"] = json!(index == 0);
        }
        let mut page = parse_snapshot(&data.to_string()).unwrap();
        page.retain_home_posts(|p| p.id == "34");
        assert_eq!(page.posts.len(), 1);
        assert_eq!(page.posts[0].id, "34");
        assert_eq!(page.like_known, ["34"]);
        assert_eq!(page.repost_known, ["34"]);
        assert_eq!(page.bookmark_known, ["34"]);
        assert!(page.liked.is_empty() && page.bookmarked.is_empty());
        assert_eq!(page.reposted, ["34"]);
        page.retain_home_posts(|_| false);
        assert!(page.posts.is_empty() && page.reposted.is_empty());
        assert!(
            page.like_known.is_empty()
                && page.repost_known.is_empty()
                && page.bookmark_known.is_empty()
        );

        data["path"] = json!("/notifications/mentions");
        let mut unchanged = parse_snapshot(&data.to_string()).unwrap();
        unchanged.retain_home_posts(|_| false);
        assert_eq!(unchanged.posts.len(), 2);
        assert_eq!(unchanged.like_known, ["11", "34"]);
    }

    #[test]
    fn absent_reactions_are_distinct_from_an_explicit_false() {
        let mut data = sample();
        data["posts"][0]["reposted"] = Value::Null;
        let snapshot = parse_snapshot(&data.to_string()).unwrap();
        assert_eq!(snapshot.like_known, ["11"]);
        assert_eq!(snapshot.repost_known, ["34"]);
        data["posts"][0]["reposted"] = json!(false);
        data["posts"][1]["liked"] = json!(false);
        let snapshot = parse_snapshot(&data.to_string()).unwrap();
        assert_eq!(snapshot.like_known, ["11", "34"]);
        assert_eq!(snapshot.repost_known, ["11", "34"]);
        assert_eq!(snapshot.liked, ["11"]);
        assert_eq!(snapshot.reposted, ["34"]);
    }

    #[test]
    fn routes_exclude_sign_in_and_non_timeline_views() {
        for path in [
            "/home",
            "/notifications/mentions",
            "/reader",
            "/Reader/status/12",
            "/i/status/12",
        ] {
            assert!(valid_path(path), "{path}");
        }
        for path in [
            "",
            "/i",
            "/login",
            "/LOGIN",
            "/i/flow/login",
            "/messages",
            "/settings",
            "/signup",
            "/home?x=1",
            "/a/status/12/photo/1",
            "/i/status/abc",
            "/notifications",
            "/login/status/12",
            "https://x.com/home",
            "/invalid-name",
            "/1234567890123456",
        ] {
            assert!(!valid_path(path), "{path}");
        }
    }

    #[test]
    fn invalid_rows_and_untrusted_media_do_not_reach_the_reader() {
        let mut data = sample();
        data["account"]["avatar"] = json!("https://pbs.twimg.com@unknown.example/profile_images/a");
        data["posts"][0]["id"] = json!("11?query");
        data["posts"][1]["photos"] = json!([
            "http://pbs.twimg.com/media/a",
            "https://pbs.twimg.com.example.org/media/a",
            "https://pbs.twimg.com/profile_images/one",
            "https://pbs.twimg.com/media/../other",
            "https://pbs.twimg.com/media/a?unexpected=1"
        ]);
        let snapshot = parse_snapshot(&data.to_string()).unwrap();
        assert_eq!(snapshot.posts.len(), 1);
        assert!(snapshot.account.avatar.is_none());
        assert!(snapshot.posts[0].photos.is_empty());
        assert!(snapshot.liked.is_empty());
        data["account"]["handle"] = json!("../123");
        assert!(parse_snapshot(&data.to_string()).is_err());
    }

    #[test]
    fn views_are_optional_and_never_default_to_zero() {
        let mut data = sample();
        let views = |data: &Value| parse_snapshot(&data.to_string()).unwrap().posts[0].views;
        assert_eq!(views(&data), None);
        for (raw, expected) in [
            (json!(0), Some(0)),
            (json!("0 views"), Some(0)),
            (json!("10,243 views. View post analytics"), Some(10_243)),
            (json!("1.4K"), Some(1_400)),
            (json!("2B"), Some(2_000_000_000)),
            (Value::Null, None),
            (json!(""), None),
            (json!("View post analytics"), None),
            (json!("1..0K"), None),
            (json!("0.2"), None),
            (json!("1,00"), None),
            (json!("18446744073709551616"), None),
            (json!(-1), None),
        ] {
            data["posts"][0]["views"] = raw;
            assert_eq!(views(&data), expected, "{}", data["posts"][0]["views"]);
        }
    }

    #[test]
    fn bounded_inputs_and_abbreviated_counts() {
        assert_eq!(count(&json!("3,5M")), Some(3_500_000));
        assert_eq!(count(&json!("4\u{202f}235 Likes")), Some(4_235));
        assert_eq!(count(&json!("Like")), None);
        assert_eq!(count(&json!("💬")), None);
        let mut data = sample();
        data["posts"] = json!(vec![Value::Null; 25]);
        assert!(parse_snapshot(&data.to_string()).is_err());
        assert!(parse_snapshot(&" ".repeat(2 * 1024 * 1024 + 1)).is_err());
        assert!(parse_snapshot("null").is_err());
        assert!(parse_snapshot("{}").is_err());
    }
}
