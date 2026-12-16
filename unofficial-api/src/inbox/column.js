const identity = identifyOwner();
if (!identity) return 'null';
const {handle} = identity;
if (handle.toLowerCase() !== expected.toLowerCase()) return 'mismatch';

// A row can be inside the browser viewport but clipped by a shorter
// timeline. Read and page against the same visible, intersected rectangle.
const viewport = el => {
  if (!el || el.closest('[hidden],[inert],[aria-hidden="true"]')) return null;
  const r = el.getBoundingClientRect();
  let left = Math.max(0,r.left), right = Math.min(innerWidth,r.right);
  let top = Math.max(0,r.top), bottom = Math.min(innerHeight,r.bottom);
  if (left >= right || top >= bottom) return null;
  for (let p = el; p; p = p.parentElement) {
    const css = getComputedStyle(p);
    if (css.visibility !== 'visible' || css.display === 'none' || css.opacity === '0') return null;
    if (p === el || p === document.scrollingElement ||
        css.overflowX === 'visible' && css.overflowY === 'visible') continue;
    const box = p.getBoundingClientRect();
    if (css.overflowX !== 'visible') {
      left = Math.max(left,box.left);
      right = Math.min(right,box.right);
    }
    if (css.overflowY !== 'visible') {
      top = Math.max(top,box.top);
      bottom = Math.min(bottom,box.bottom);
    }
    if (left >= right || top >= bottom) return null;
  }
  const clipped = left > r.left || right < r.right || top > r.top || bottom < r.bottom;
  return {left,right,top,bottom,clipped};
};
if (expectedId) {
  const ids = Array.from(identity.user?.querySelectorAll('[data-testid="UserId"]') || [])
    .filter(el => identity.shell(el) && viewport(el));
  if (ids.length !== 1) return 'null';
  const [id] = ids;
  if (id.innerText.trim() !== expectedId) return 'mismatch';
}
if (location.search || location.hash ||
    Array.from(document.querySelectorAll('dialog[open],[role="dialog"],[aria-modal="true"],[role="menu"]'))
      .some(el => viewport(el))) return 'null';
const visibleBox = el => el?.closest('[role="dialog"]') ? null : viewport(el);
const visible = el => !!visibleBox(el);
const outside = 'aside,nav,[role="navigation"],[role="complementary"],[role="tooltip"],[role="menu"],' +
  'blockquote,form,[role="listbox"],[data-testid="sidebarColumn"],[data-testid="placementTracking"],' +
  '[data-testid="UserCell"],[data-testid="promotedTweet"],[data-testid="AdBehaviorWrapper"]';
const columns = selector => Array.from(document.querySelectorAll(selector)).filter(el =>
  visible(el) && !el.closest(outside));
const primary = columns('[data-testid="primaryColumn"]');
const mains = primary.length ? primary : columns('main,[role="main"]');
if (mains.length !== 1) return 'null';
const main = mains[0];
const card = '[data-testid="notification"],[data-testid="tweet"],article,[role="article"]';
const item = 'li,[role="listitem"]';
const fallback = 'div[role="link"][tabindex="0"]';
const eligible = row => visible(row) && !row.parentElement?.closest(card) && !row.closest(outside) &&
  (row.matches(card) || !row.querySelector(card) && !row.parentElement?.closest(item + ',' + fallback) &&
   (named.length === 1 || !!row.closest('section,[role="region"],[role="feed"],[role="list"],ul,ol')));
const inColumn = sel => Array.from(main.querySelectorAll(sel)).filter(el =>
  visible(el) && !el.closest(outside) && !el.closest(card));
const normalized = s => (s || '').normalize('NFKC').toLowerCase().replace(/[\u061c\u200e\u200f\u2066-\u2069]/gu,'')
  .trim().replace(/\s+/gu,' ');
const timeline = /^(?:timeline|cronología|cronologia|fil|zeitachse|タイムライン|타임라인|时间线|時間軸|الخط الزمني)\s*:\s*/u;
const notificationName = text =>
  /^(?:notifications?|notificaciones|notificações|notifiche|benachrichtigungen|meldingen|powiadomienia|bildirimler|уведомления|通知|알림|الإشعارات|सूचनाएं)$/u.test(normalized(text).replace(timeline,''));
const sections = inColumn('section,[role="region"],[role="feed"],[role="list"],div[aria-label]').filter(el =>
  !el.closest('a,button,[role="button"]'));
const regions = sections.filter(el => notificationName(el.getAttribute('aria-label')));
const named = regions.filter(el => !regions.some(other => el !== other && el.contains(other)));
if (named.length > 1 || !named.length &&
    sections.some(el => timeline.test(normalized(el.getAttribute('aria-label'))))) return 'null';
const area = named[0] || main;
const candidates = area.querySelectorAll([card,item,fallback].join(','));
const emptyLabel = () => inColumn('h1,h2,[role="heading"],[role="status"]').some(el =>
  /^(?:no notifications(?: yet)?|you (?:don['’]t have|have no) (?:any )?notifications(?: yet)?|no tienes notificaciones|aucune notification|keine benachrichtigungen|通知はありません|暂无通知)[.!。]?$/u.test(normalized(el.innerText)));
const emptyColumn = () => inColumn('[data-testid="emptyState"],[data-testid="empty_state_header_text"]').length > 0 ||
  emptyLabel();
// X can change the location before the old Home rows leave the screen.
// Both observation and paging need evidence of the notifications column.
if (!named.length && !Array.from(area.querySelectorAll('[data-testid="notification"]')).some(eligible) &&
    !inColumn('h1,h2,[role="heading"]').some(el => notificationName(el.innerText)) &&
    !identity.shell(identity.nav?.querySelector('a[href="/notifications"][aria-current="page"]')) &&
    (candidates.length || !emptyLabel())) return 'null';
