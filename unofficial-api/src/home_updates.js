// One transient pin per document in the isolated content world. Consume it
// before any activation, including a failed attempt. No DOM references or
// labels escape this check. A newly mounted button needs a new observation.
const slot = Symbol.for('dev.zitter.home-updates');
const pin = globalThis[slot];
delete globalThis[slot];
if (location.href !== location.origin + '/home' || main.length !== 1 || dialogs.length ||
    findAll(document,'[role="menu"],[role="listbox"]').length) return 'mismatch';
const column = main[0];
const onScreen = el => {
  const r = el.getBoundingClientRect();
  return r.width > 0 && r.height > 0 && r.left < innerWidth && r.right > 0 &&
    r.top < innerHeight && r.bottom > 0 && visible(el);
};
const active = homePair(column, onScreen)?.find(tab => tab.active);
const transition = globalThis[homeChange];
if (!active || (transition && active.name !== transition.name)) return 'waiting';
if (active.name !== request.name) return 'mismatch';

// An update is an independent button at the head of the timeline, never
// the text of a post, ad, search, recommendation, card or composer. Do not
// match "show more", "show replies", or a suggested topic's post count.
const excluded = articleSelector + ',' + quoteSelector +
  ',aside,nav,form,dialog,header,footer,a,[contenteditable],[role="link"],[role="menu"],' +
  '[role="complementary"],[role="navigation"],[role="tablist"],[role="search"],' +
  '[data-testid="sidebarColumn"],[data-testid="placementTracking"],[data-testid="promotedTweet"],' +
  '[data-testid="AdBehaviorWrapper"],[data-testid="tweetText"],[data-testid="UserCell"],[data-testid="trend"]';
const exact = raw => {
  const s = raw.trim().replace(/\s+/g,' ');
  if (/^show (?:posts|new (?:posts|tweets))$/i.test(s)) return 0;
  const m = s.match(/^show ([1-9]\d{0,3}|[1-9],\d{3}) (?:new )?(?:post|tweet)(s?)$/i);
  if (!m) return null;
  const n = Number(m[1].replace(',',''));
  return (n === 1) === (m[2] === '') ? n : null;
};
const candidates = [];
for (const node of column.querySelectorAll('button,[role="button"]')) {
  if (node.closest(excluded) || !onScreen(node)) continue;
  const labels = [node.innerText, node.getAttribute('aria-label'), node.title]
    .filter(v => v && v.trim()).map(exact);
  if (!labels.some(n => n !== null)) continue;
  const numbers = new Set(labels.filter(n => n !== 0));
  if (numbers.has(null) || numbers.size > 1 ||
      !node.matches('button,div[role="button"]') || node.form || !enabled(node) ||
      node.matches('[form],[formaction],[formtarget],[aria-haspopup],[aria-pressed],[aria-expanded],' +
                   '[aria-labelledby],[popovertarget],[commandfor],[type="submit"],[type="reset"]') ||
      node.closest('[aria-busy="true"]') || node.parentElement.closest('button,[role="button"]') ||
      node.querySelector('a,button,[role="button"],[role="link"],input,textarea,select,[contenteditable]') ||
      getComputedStyle(node).pointerEvents === 'none') return 'mismatch';
  candidates.push({button:node, count:Math.max(...labels)});
}
if (candidates.length > 1) return 'mismatch';
if (!candidates.length && !request.known) return 'none';
// As in the full Home reader, a layout wrapper with role=article
// can precede the actual post. Pin the row that owns the byline.
let row, byline;
for (const el of column.querySelectorAll(articleSelector)) {
  if (!onScreen(el) || !topLevelPost(el) || transition?.previous.has(el)) continue;
  const meta = postByline(el);
  if (!meta?.status?.[2]) continue;
  row = el;
  byline = meta;
  break;
}
if (!row) return 'waiting';
const first = byline.status[2];
if (!candidates.length) {
  // A streamed row or ambiguous header gets the regular snapshot. A
  // matching ID alone must never vouch for the author of another post.
  return request.known[0] === first && request.known[1].toLowerCase() === byline.handle.toLowerCase()
    ? 'unchanged' : 'none';
}
const {button, count} = candidates[0];
const before = (a,b) => !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
const b = button.getBoundingClientRect(), r = row.getBoundingClientRect();
const x = b.left + b.width / 2, y = b.top + b.height / 2;
if (!before(active.bar,button) || !before(button,row) || x < r.left || x > r.right ||
    !button.contains(document.elementFromPoint(x,y))) return 'mismatch';
const nodes = [column, active.bar, active.node, row, button];
