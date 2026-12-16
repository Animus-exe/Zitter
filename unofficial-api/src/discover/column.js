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
  return {top,bottom};
};
const all = (root,selector) => Array.from(root.querySelectorAll(selector));
if (expectedId) {
  if (!identity.user) return 'null';
  const ids = all(identity.user,'[data-testid="UserId"]').filter(el => identity.shell(el) && viewport(el));
  if (ids.length !== 1) return 'null';
  if (ids[0].innerText.trim() !== expectedId) return 'mismatch';
}
if (all(document,'dialog[open],[role="dialog"],[aria-modal="true"],[role="menu"]').some(el => viewport(el))) return 'null';
const ignored = 'aside,nav,blockquote,[role="complementary"],[role="navigation"],[role="tooltip"],' +
  'form,input,textarea,select,[contenteditable="true"],[role="search"],[role="listbox"],' +
  '[data-testid="sidebarColumn"],[data-testid="placementTracking"]';
const visible = el => !!el && !el.closest(ignored) && !!viewport(el);
const primary = all(document,'[data-testid="primaryColumn"]').filter(visible);
const columns = primary.length ? primary : all(document,'main,[role="main"]').filter(visible);
if (columns.length !== 1) return 'null';
const main = columns[0];

// innerText on a hidden descendant can fall back to its raw textContent.
// Walk visible content only, keeping card labels separate from controls.
const label = (root, max = 160) => {
  if (!visible(root)) return '';
  let out = '';
  const visit = (node,depth) => {
    if (depth > 20 || out.length >= max * 3) return;
    if (node.nodeType === Node.TEXT_NODE) {
      out += node.nodeValue.replace(/\s+/g,' ').slice(0,max * 3);
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE || node.matches('button,script,style,svg,time') ||
        node !== root && (node.matches('[role="button"]') || !visible(node))) return;
    if (node.tagName === 'IMG') out += inlineEmoji(node);
    const block = node.matches('div,p,li,[dir="auto"]');
    if (block || node.tagName === 'BR') out += '\n';
    for (const child of node.childNodes) visit(child,depth+1);
    if (block) out += '\n';
  };
  visit(root,0);
  return Array.from(out.trim()).slice(0,max).join('');
};
