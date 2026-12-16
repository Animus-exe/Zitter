if (main.closest('[aria-busy="true"]') ||
    inColumn('[aria-busy="true"],[role="progressbar"],progress').length) return 'pending';
if (emptyColumn()) return 'end';

const rows = Array.from(candidates).filter(eligible);
if (!rows.length) return 'null';

// Only an ancestor of all currently visible activity cards can move. Never
// fall through to the page or another column at a nested scroller's end.
const root = document.scrollingElement;
if (!root) return 'null';
const scroller = row => {
  for (let p = row.parentElement; p && p !== root; p = p.parentElement) {
    if (/^(auto|scroll|overlay)$/.test(getComputedStyle(p).overflowY) &&
        p.clientHeight && p.scrollHeight > p.clientHeight + 1) return p;
  }
  return root;
};
const host = scroller(rows[0]);
if (rows.some(row => scroller(row) !== host)) return 'null';
const page = host === root;
const box = page ? {top:0,bottom:innerHeight} : viewport(host);
if (!box) return 'null';
const height = page ? innerHeight : host.clientHeight;
const y = () => page ? window.scrollY : host.scrollTop;
const before = y();
let remaining = host.scrollHeight - height - before;
if (host !== area && host.contains(area)) {
  // A longer sidebar or footer does not extend the notifications column.
  remaining = Math.min(remaining, area.getBoundingClientRect().bottom - box.bottom);
}
if (remaining <= 1) return 'end';
const stride = Math.floor(Math.min(height,box.bottom - box.top) * 0.75);
if (stride <= 0) return 'null';
const target = page ? window : host;
target.scrollTo({top:before + Math.min(stride,remaining), behavior:'instant'});
return y() > before ? 'moved' : 'null';
