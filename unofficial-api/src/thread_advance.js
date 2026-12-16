// This operation follows a successful snapshot. A changed owner, route,
// dialog, column or set of recycled rows invalidates the gesture.
if (window.top !== window || location.origin !== 'https://x.com' ||
    location.pathname !== path) return 'null';
const state = globalThis[Symbol.for('dev.zitter.thread-reader')];
if (state?.path !== path || !state.anchors || state.ended || state.advanced) return 'null';
state.advanced = true;
const identity = identifyOwner();
if (!identity) return 'null';
const ids = Array.from(identity.user?.querySelectorAll('[data-testid="UserId"]') || [])
  .filter(identity.shell);
if (ids.length > 1) return 'null';
const owner = ids[0]?.innerText.trim() || '';
const handle = identity.handle.toLowerCase();
if (handle !== expected.toLowerCase() || expectedId && owner !== expectedId ||
    state.owner !== handle + ':' + owner) return 'mismatch';

const root = document.scrollingElement;
if (!root) return 'null';
const bounds = el => {
  if (el.closest('[hidden],[inert],[aria-hidden="true"]')) return null;
  const r = el.getBoundingClientRect();
  let left = Math.max(0,r.left), right = Math.min(innerWidth,r.right);
  let top = Math.max(0,r.top), bottom = Math.min(innerHeight,r.bottom);
  for (let p = el; p; p = p.parentElement) {
    const s = getComputedStyle(p);
    if (s.display === 'none' || s.visibility !== 'visible' || s.opacity === '0') return null;
    if (el === p || p === root || s.overflowY === 'visible' && s.overflowX === 'visible') continue;
    const box = p.getBoundingClientRect();
    if (s.overflowY !== 'visible') {top = Math.max(top,box.top); bottom = Math.min(bottom,box.bottom);}
    if (s.overflowX !== 'visible') {left = Math.max(left,box.left); right = Math.min(right,box.right);}
  }
  return bottom > top && right > left ? {top,bottom} : null;
};
const shown = selector => Array.from(document.querySelectorAll(selector)).filter(bounds);
const popup = 'dialog[open],[role="dialog"],[aria-modal="true"]';
const dialogs = shown(popup).filter(el => !el.parentElement.closest(popup));
const primary = dialogs.length ? dialogs : shown('[data-testid="primaryColumn"]');
const columns = primary.length ? primary : shown('main,[role="main"]');
if (columns.length !== 1 || !state.column.has(columns[0])) return 'null';
const column = columns[0];
const rows = Array.from(column.querySelectorAll('article,[role="article"]'))
  .filter(row => state.anchors.has(row) && bounds(row));
const last = rows.at(-1);
if (!last || !state.verify || rows.some(row => !state.verify(row))) return 'null';

// A reply list can scroll independently of its parent. Never scroll a
// timeline behind a dialog, even if that dialog has run out of replies.
let host = last.parentElement;
while (host && host !== root) {
  const css = getComputedStyle(host);
  if (/^(auto|scroll|overlay)$/.test(css.overflowY) && host.clientHeight) {
    // A fixed reply panel can be exactly full before the next page
    // arrives. Do not borrow a longer document's scroll range.
    const height = String(host.computedStyleMap?.().get('height') || host.style.height);
    if (host.scrollHeight > host.clientHeight + 1 || css.overflowY === 'scroll' ||
        height && height !== 'auto' || host.matches('section,[role="region"],[role="feed"]')) break;
  }
  if (dialogs.length && host === column) return 'edge';
  host = host.parentElement;
}
if (!host || host === root && dialogs.length) return 'null';
const page = host === root;
const box = page ? {top:0,bottom:innerHeight} : bounds(host);
if (!box) return 'null';
const height = page ? innerHeight : host.clientHeight;
const y = () => page ? window.scrollY : host.scrollTop;
const start = y();
let remaining = host.scrollHeight - height - start;
if (host !== column && host.contains(column)) {
  remaining = Math.min(remaining, column.getBoundingClientRect().bottom - box.bottom);
}
if (remaining <= 1) return 'edge';
// Keep an overlap so a row clipped by a sticky header is seen in full.
const step = Math.floor(Math.min(height,box.bottom - box.top) * 0.75);
if (step <= 0) return 'null';
(page ? window : host).scrollTo({top:start + Math.min(step,remaining), behavior:'instant'});
return y() > start ? 'moved' : 'edge';
