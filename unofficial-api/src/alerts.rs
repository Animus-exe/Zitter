//! A one-shot observation of the visible Home navigation. No notification
//! timeline or chat is opened. Compare the handle with the active account
//! before using either badge, and discard results after navigation.
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Badge {
    /// An observed count. Zero means the visible control appears clear.
    Count(u32),
    /// A capped count such as "9+".
    AtLeast(u32),
    /// A visible indicator without a precise count.
    Unread,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub handle: String,
    pub owner_id: Option<String>,
    /// None means unavailable or ambiguous. It must not clear an existing count.
    pub notifications: Option<Badge>,
    pub chat: Option<Badge>,
}

/// A notification click needs a new owner observation. Emit the normal
/// account snapshot shape with no timeline, badges or post data.
pub const CHECK_OWNER: &str = concat!(
    r#"
(() => {
  if (location.pathname !== '/home' || document.readyState === 'loading') return 'null';
  if (Array.from(document.querySelectorAll('dialog[open],[role="dialog"],[aria-modal="true"]'))
      .some(el => el.getClientRects().length && !el.closest('[hidden],[aria-hidden="true"]')))
    return 'null';
"#,
    include_str!("owner.js"),
    r#"
  const identity = identifyOwner();
  if (!identity?.nav) return 'null';
  const {handle, shell, user} = identity;
  const ids = Array.from(user?.querySelectorAll('[data-testid="UserId"]') || []).filter(shell);
  if (ids.length > 1) return 'null';
  const id = ids[0]?.innerText.trim() || '';
  if (id && !/^[1-9]\d{0,19}$/.test(id)) return 'null';
  return JSON.stringify({path: '/home', account:{handle, id, name:handle}, posts:[]});
})()
"#
);

/// Evaluate only in the main frame of the user's signed-in Home view. The
/// returned JSON contains owner identity and badge states, never labels.
pub const SNAPSHOT: &str = concat!(
    r#"
(() => {
  if (location.pathname !== '/home') return 'null';
"#,
    include_str!("owner.js"),
    r#"
  const identity = identifyOwner();
  if (!identity?.nav) return 'null';
  const {handle, nav, shell: visible} = identity;
  const ids = Array.from(identity.user?.querySelectorAll('[data-testid="UserId"]') || []).filter(visible);
  if (ids.length > 1) return 'null';
  const owner_id = ids[0]?.innerText.trim() || null;
  const selector = 'nav,[role="navigation"]';

  // Normalize localized decimal digits and direction marks locally. Unicode
  // decimal digits are encoded in groups of ten starting at zero.
  const normalize = raw => raw.normalize('NFKC')
    .replace(/[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, '')
    .replace(/\p{Nd}/gu, c => {
      const code = c.codePointAt(0);
      let start = code;
      while (/\p{Nd}/u.test(String.fromCodePoint(start - 1))) --start;
      return String((code - start) % 10);
    }).trim().toLowerCase();
  const badge = (paths, clear) => {
    const links = Array.from(nav.querySelectorAll('a[href]')).filter(a =>
      a.closest(selector) === nav && a.origin === location.origin &&
      paths.includes(a.pathname) && visible(a));
    if (links.length !== 1) return null;
    const link = links[0];
    let plain = false, unread = false, ambiguous = false;
    let exact = null, minimum = null;
    const check = (raw, label) => {
      if (!raw) return;
      if (raw.length > 120) { ambiguous = true; return; }
      const s = normalize(raw);
      if (clear.test(s)) { plain = true; return; }
      if (/^[•●∙]$/u.test(s) || /^\d+(?:[.,]\d+)?\s*[kmb]\+?$/i.test(s)) {
        unread = true;
        return;
      }
      if (!label && !/^[+\d\s,.\u066c]+$/.test(s)) return;
      const counts = s.replace(/(\d)[,.\u066c ](?=\d{3}(?!\d))/g, '$1')
        .match(/(?:\+\s*)?\d+(?:\s*\+)?/g);
      if (!counts) {
        if (label && s) ambiguous = true;
        return;
      }
      if (counts.length !== 1 || /\d\s*[kmb]\b/i.test(s)) { ambiguous = true; return; }
      const count = Number(counts[0].replace(/[+\s]/g, ''));
      if (count > 999999) { ambiguous = true; return; }
      if (counts[0].includes('+')) {
        if (count === 0) { ambiguous = true; return; }
        minimum = Math.max(minimum || 0, count);
      } else if (exact === null || exact === count) {
        exact = count;
      } else {
        ambiguous = true;
        unread = true;
      }
    };
    check(link.getAttribute('aria-label'), true);
    const marker = '[data-testid*="badge" i],[data-testid*="unread" i],[role="status"]';
    for (const el of link.querySelectorAll(marker + ',[aria-label],span')) {
      if (!visible(el) || el.closest('a') !== link) continue;
      if (el.matches(marker)) unread = true;
      check(el.getAttribute('aria-label'), true);
      if (el.childElementCount === 0 && el.matches('span,' + marker)) {
        check(el.innerText, false);
      }
    }
    if (exact !== null && minimum !== null && exact < minimum) return 'Unread';
    if (exact !== null && exact > 0) return ambiguous && unread ? 'Unread' : {Count: exact};
    if (minimum !== null) return {AtLeast: minimum};
    if (exact === 0 && !ambiguous) return {Count: 0};
    if (unread) return 'Unread';
    return plain && !ambiguous ? {Count: 0} : null;
  };
  const notifications = badge(['/notifications'], /^(?:notifications?|notificaciones|notificações|notifiche|mitteilungen|benachrichtigungen|通知|通知訊息|알림|إشعارات|الإشعارات)$/u);
  const chat = badge(['/i/chat', '/messages'], /^(?:chat|chats|messages|direct messages|mensajes|mensagens|nachrichten|messaggi|チャット|メッセージ|聊天|消息|채팅|الدردشة|الرسائل)$/u);
  return JSON.stringify({path: '/home', handle, owner_id, notifications, chat});
})()
"#
);

/// Only accept a tightly bounded Home result, with the same handle rules as
/// the account reader. Never include WebKit output in errors.
pub fn parse_snapshot(input: &str) -> Result<Snapshot, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Wire {
        path: String,
        handle: String,
        owner_id: Option<String>,
        notifications: Option<Badge>,
        chat: Option<Badge>,
    }

    let error = "No verified X Home sidebar is visible.";
    if input.len() > 512 {
        return Err(error.into());
    }
    let wire: Wire = serde_json::from_str(input).map_err(|_| error)?;
    if wire.path != "/home"
        || wire.owner_id.as_deref().is_some_and(|id| {
            id.is_empty() || id.len() > 20 || !id.bytes().all(|b| b.is_ascii_digit())
        })
        || wire.handle.eq_ignore_ascii_case("home")
        || wire.handle.contains('/')
        || !crate::account::valid_path(&format!("/{}", wire.handle))
        || [wire.notifications, wire.chat].into_iter().any(|badge| {
            matches!(
                badge,
                Some(Badge::AtLeast(0 | 1_000_000..) | Badge::Count(1_000_000..))
            )
        })
    {
        return Err(error.into());
    }
    Ok(Snapshot {
        handle: wire.handle,
        owner_id: wire.owner_id,
        notifications: wire.notifications,
        chat: wire.chat,
    })
}

/// Offline WebKit fixture. Load with https://x.com/home as the base URL.
#[doc(hidden)]
pub const FIXTURE: &str = r#"
<meta charset="UTF-8">
<nav aria-label="Primary">
  <a data-testid="AppTabBar_Profile_Link" hidden href="/other">Hidden</a>
  <a data-testid="AppTabBar_Profile_Link" href="/reader">Profile</a>
  <a data-testid="AppTabBar_Home_Link" href="/home">Home</a>
  <a href="/notifications" style="opacity:0">Hidden <span>80</span></a>
  <a data-testid="AppTabBar_Notifications_Link" href="/notifications" aria-label="الإشعارات (١٢)">
    <span>١٢</span><span hidden>88</span>
  </a>
  <a data-testid="AppTabBar_Chat_Link" href="/i/chat" aria-label="チャット">
    <span data-testid="unreadBadge">９＋</span>
  </a>
  <a href="https://example.org/messages"><span>345</span></a>
</nav>
<main><article><a href="/notifications" aria-label="999">Ignored</a></article></main>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_unknown_zero_count_and_unread_states() {
        let clear =
            parse_snapshot(r#"{"path":"/home","handle":"My_1","chat":{"Count":0}}"#).unwrap();
        assert_eq!(clear.handle, "My_1");
        assert_eq!(clear.notifications, None);
        assert_eq!(clear.chat, Some(Badge::Count(0)));
        let dot = parse_snapshot(
            r#"{"path":"/home","handle":"reader","notifications":"Unread","chat":null}"#,
        )
        .unwrap();
        assert_eq!(dot.notifications, Some(Badge::Unread));
        assert_eq!(dot.chat, None);
        let counts = parse_snapshot(r#"{"path":"/home","handle":"reader","notifications":{"Count":12},"chat":{"AtLeast":9}}"#).unwrap();
        assert_eq!(counts.notifications, Some(Badge::Count(12)));
        assert_eq!(counts.chat, Some(Badge::AtLeast(9)));
        let known =
            parse_snapshot(r#"{"path":"/home","handle":"reader","owner_id":"42","chat":"Unread"}"#)
                .unwrap();
        assert_eq!(known.owner_id.as_deref(), Some("42"));
        let owner = crate::account::parse_snapshot(
            r#"{"path":"/home","account":{"handle":"reader","id":"42","name":"reader"},"posts":[]}"#,
        ).unwrap();
        assert_eq!(owner.account.id, "42");
        assert!(owner.posts.is_empty());
    }

    #[test]
    fn rejects_ambiguous_identity_badges_and_unexpected_data() {
        for invalid in [
            "null",
            r#"{"path":"/notifications","handle":"reader"}"#,
            r#"{"path":"/home","handle":"home"}"#,
            r#"{"path":"/home","handle":"Author/status/3"}"#,
            r#"{"path":"/home","handle":"notifications/mentions"}"#,
            r#"{"path":"/home","handle":"i"}"#,
            r#"{"path":"/home","handle":"reader","chat":{"AtLeast":0}}"#,
            r#"{"path":"/home","handle":"reader","chat":{"Count":1000000}}"#,
            r#"{"path":"/home","handle":"reader","chat":-2}"#,
            r#"{"path":"/home","handle":"reader","owner_id":"abc"}"#,
            r#"{"path":"/home","handle":"reader","unexpected":"private"}"#,
            &" ".repeat(513),
        ] {
            assert!(!parse_snapshot(invalid).unwrap_err().contains("private"));
        }
    }
}
