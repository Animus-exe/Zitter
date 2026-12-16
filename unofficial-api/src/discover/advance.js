if (failed) return 'null';
if (loading) return 'pending';
if (!nodes.length) return empty ? 'end' : 'null';

// Use only the scroll port shared by the accepted results. Never advance
// an outer page when a nested list has reached its own boundary.
const root = document.scrollingElement;
if (!root) return 'null';
const scroller = node => {
  for (let el = node.parentElement; el && el !== root; el = el.parentElement) {
    if (/^(auto|scroll|overlay)$/.test(getComputedStyle(el).overflowY) &&
        el.clientHeight && el.scrollHeight > el.clientHeight + 1) return el;
  }
  return root;
};
const host = scroller(nodes[0]);
if (nodes.some(node => scroller(node) !== host)) return 'null';
const page = host === root;
const box = page ? {top:0,bottom:innerHeight} : viewport(host);
if (!box) return 'null';
const height = page ? innerHeight : host.clientHeight;
const y = () => page ? window.scrollY : host.scrollTop;
const before = y();
let remaining = host.scrollHeight - height - before;
if (host !== main && host.contains(main)) {
  remaining = Math.min(remaining, main.getBoundingClientRect().bottom - box.bottom);
}
if (remaining <= 1) return 'end';
const stride = Math.floor(Math.min(height,box.bottom - box.top) * 0.75);
if (stride <= 0) return 'null';
const target = page ? window : host;
target.scrollTo({top:before + Math.min(stride,remaining), behavior:'instant'});
return y() > before ? 'moved' : 'null';
